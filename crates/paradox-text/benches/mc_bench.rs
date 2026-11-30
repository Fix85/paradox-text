//! Cost of the Minecraft text layer, on vanilla's real fonts when `PARADOX_TEST_VANILLA` points at
//! `tools/text/vanilla-font-pack.py` output (and a server pack when `PARADOX_TEST_RP` is set).
//!
//! `cargo bench --bench mc_bench`. The game caches prepared strings between frames, so these are
//! the cost of a cache miss: a string seen for the first time, or text that changes every frame.

use std::hint::black_box;
use std::path::PathBuf;

use criterion::{Criterion, criterion_group, criterion_main};
use paradox_text::mc::prepare::wire;
use paradox_text::mc::{GlyphRef, McText, Outcome, PackSet, Prepared, StyleRef};

fn engine() -> Option<(McText, PathBuf)> {
    let van = PathBuf::from(std::env::var_os("PARADOX_TEST_VANILLA")?);
    let mut packs = vec![van.clone()];
    if let Some(rp) = std::env::var_os("PARADOX_TEST_RP") {
        packs.push(PathBuf::from(rp));
    }
    let mut mc = McText::new(16);
    mc.load_packs(&PackSet::new(packs), false, false);
    Some((mc, van))
}

fn glyphs(text: &str, style: u32) -> Vec<GlyphRef> {
    text.chars()
        .enumerate()
        .map(|(i, c)| GlyphRef { codepoint: c as u32, style, first: i == 0 })
        .collect()
}

fn bench(c: &mut Criterion) {
    let Some((mut mc, van)) = engine() else {
        eprintln!("PARADOX_TEST_VANILLA not set: run tools/text/vanilla-font-pack.py first");
        return;
    };
    let f = mc.font_id("minecraft:default");
    let white = StyleRef { font: f, color: 0xFFFF_FFFF, shadow: 0xFF3F_3F3F, flags: 0 };
    let gold = StyleRef { font: f, color: 0xFFFF_AA00, shadow: 0xFF3F_2A00, flags: 1 };
    let mut out = Prepared::default();

    let chat = "<Fix85> Привет всем! Кто идёт на ивент в 18:00? Награда 2500 монет и кейс";
    let chat_glyphs = glyphs(chat, 0);
    mc.prepare(&[white], &chat_glyphs, 0, &mut out);
    c.bench_function("mc/prepare_chat_line_74_glyphs", |b| {
        b.iter(|| {
            let r = mc.prepare(black_box(&[white]), black_box(&chat_glyphs), 0, &mut out);
            assert_eq!(r, Outcome::Ready);
            black_box(out.quads.len())
        })
    });

    let mixed: Vec<GlyphRef> = glyphs("[ADMIN] Fix85: ", 1)
        .into_iter()
        .chain(glyphs("hello", 0).into_iter().map(|mut g| {
            g.first = false;
            g
        }))
        .collect();
    c.bench_function("mc/prepare_two_styles_20_glyphs", |b| {
        b.iter(|| {
            mc.prepare(black_box(&[white, gold]), black_box(&mixed), 0, &mut out);
            black_box(out.quads.len())
        })
    });

    // A tab list: 80 names with a group badge from the server pack when there is one.
    let badge_font = mc.font_id("custom:groups/admin");
    let tab: Vec<(Vec<StyleRef>, Vec<GlyphRef>)> = (0..80)
        .map(|i| {
            let badge = StyleRef { font: if badge_font != 0 { badge_font } else { f }, ..white };
            let mut g = glyphs("\u{E000}", 0);
            g.extend(glyphs(&format!(" Player_{i} [{}ms]", i * 7 % 100), 1).into_iter().map(|mut g| {
                g.first = false;
                g
            }));
            (vec![badge, white], g)
        })
        .collect();
    c.bench_function("mc/prepare_tab_list_80_names", |b| {
        b.iter(|| {
            for (s, g) in &tab {
                mc.prepare(black_box(s), black_box(g), 0, &mut out);
            }
            black_box(out.quads.len())
        })
    });

    // The whole JNI round trip minus the call itself: decode input, prepare, encode output.
    let input = wire::encode_input(&[white], &chat_glyphs, 0);
    let mut styles = Vec::new();
    let mut gl = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    c.bench_function("mc/wire_decode_prepare_encode_chat_line", |b| {
        b.iter(|| {
            let bg = wire::decode(black_box(&input), &mut styles, &mut gl).unwrap();
            mc.prepare(&styles, &gl, bg, &mut out);
            black_box(wire::encode(&out, 0, false, &mut buf).unwrap())
        })
    });

    // The same round trip as the game makes it: bytes in, bytes out.
    c.bench_function("mc/prepare_wire_changing_line", |b| {
        let mut line = input.clone();
        let mut n = 0u32;
        let digit = wire::IN_HEADER + wire::IN_GLYPH;
        b.iter(|| {
            // Another digit every time, like a line of the debug screen: never the line before.
            n = n.wrapping_add(1);
            let cp = u32::from(b'0') + n % 10;
            line[digit..digit + 4].copy_from_slice(&cp.to_le_bytes());
            black_box(mc.prepare_wire(black_box(&line), &mut buf))
        })
    });
    // And a line asked for again and again: answered from the bytes kept for it.
    c.bench_function("mc/prepare_wire_repeated_line", |b| {
        b.iter(|| black_box(mc.prepare_wire(black_box(&input), &mut buf)))
    });

    let mut group = c.benchmark_group("mc/reload");
    group.sample_size(10);
    group.bench_function("vanilla_fonts", |b| {
        b.iter(|| {
            let mut m = McText::new(16);
            black_box(m.load_packs(&PackSet::new([van.clone()]), false, false).providers)
        })
    });
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
