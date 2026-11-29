//! The Minecraft text layer against vanilla's rules, on small packs built in a temp directory.
//!
//! Every expected number below comes from vanilla 26.2 code (`BitmapProvider`, `UnihexProvider`,
//! `FontSet`, `FontManager`, `BakedSheetGlyph`, `Font.PreparedTextBuilder`), not from this crate.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use paradox_text::mc::cpu::{Canvas, CpuAtlas};
use paradox_text::mc::prepare::wire;
use paradox_text::mc::provider::{decode_png, unihex_blank, unihex_rgba};
use paradox_text::mc::{
    BOLD, GlyphRef, ITALIC, McText, OBFUSCATED, Outcome, PAGE_SIDE, PackSet, Prepared, Q_EFFECT,
    Q_EXTRA, Q_ITALIC, Run, STRIKETHROUGH, StyleRef, UNDERLINE,
};

const WHITE: u32 = 0xFFFF_FFFF;
/// `ARGB.scaleRGB(0xFFFFFFFF, 0.25f)`, vanilla's drop shadow of white text.
const WHITE_SHADOW: u32 = 0xFF3F_3F3F;

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Pack {
    root: PathBuf,
}

impl Pack {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "paradox-text-mc-{}-{}-{}",
            std::process::id(),
            tag,
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn file(&self, rel: &str, bytes: &[u8]) -> &Self {
        let p = self.root.join("assets").join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
        self
    }

    fn font(&self, id: &str, providers: serde_json::Value) -> &Self {
        let (ns, name) = id.split_once(':').unwrap();
        let json = serde_json::json!({ "providers": providers });
        self.file(&format!("{ns}/font/{name}.json"), json.to_string().as_bytes())
    }

    fn png(&self, rel: &str, w: u32, h: u32, px: impl Fn(u32, u32) -> [u8; 4]) -> &Self {
        let mut data = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut data, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().unwrap();
            let mut raw = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                for x in 0..w {
                    raw.extend_from_slice(&px(x, y));
                }
            }
            wr.write_image_data(&raw).unwrap();
        }
        self.file(rel, &data)
    }
}

impl Drop for Pack {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A 16x8 sheet with two 8x8 cells: 'A' five columns wide, 'i' one column wide.
fn letters(pack: &Pack) {
    pack.png("t/textures/font/letters.png", 16, 8, |x, y| {
        let on = if x < 8 { x < 5 && y < 7 } else { x == 8 && y < 7 };
        if on { [255, 255, 255, 255] } else { [0, 0, 0, 0] }
    });
}

fn engine(packs: &[&Pack]) -> McText {
    let mut mc = McText::new(4);
    let report = mc.load_packs(&PackSet::new(packs.iter().map(|p| p.root.clone())), false, false);
    assert!(report.rejected_files.is_empty(), "{report:?}");
    mc
}

fn style(font: u32, color: u32, shadow: u32, flags: u32) -> StyleRef {
    StyleRef { font, color, shadow, flags }
}

fn glyphs(text: &str) -> Vec<GlyphRef> {
    text.chars()
        .enumerate()
        .map(|(i, c)| GlyphRef { codepoint: c as u32, style: 0, first: i == 0 })
        .collect()
}

fn prepare(mc: &mut McText, font: u32, text: &str, st: StyleRef) -> Prepared {
    let mut out = Prepared::default();
    let s = StyleRef { font, ..st };
    assert_eq!(mc.prepare(&[s], &glyphs(text), 0, &mut out), Outcome::Ready);
    out
}

fn advance_sum(mc: &mut McText, font: u32, text: &str, bold: bool) -> f32 {
    mc.width(font, text, bold).unwrap()
}

fn letters_font(pack: &Pack) {
    letters(pack);
    pack.font("t:main", serde_json::json!([
        { "type": "bitmap", "file": "t:font/letters.png", "ascent": 7, "chars": ["Ai"] },
        { "type": "space", "advances": { " ": 4, "\u{F801}": -8 } }
    ]));
}

#[test]
fn bitmap_glyph_metrics_and_quads_match_vanilla() {
    let pack = Pack::new("bitmap");
    letters_font(&pack);
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    assert_ne!(f, 0);
    // advance = (int) (0.5 + actualWidth * scale) + 1
    assert_eq!(advance_sum(&mut mc, f, "A", false), 6.0);
    assert_eq!(advance_sum(&mut mc, f, "i", false), 2.0);
    assert_eq!(advance_sum(&mut mc, f, "A", true), 7.0);
    assert_eq!(advance_sum(&mut mc, f, " ", true), 5.0, "a bold space widens by its bold offset");

    let p = prepare(&mut mc, f, "A", style(0, WHITE, WHITE_SHADOW, 0));
    // renderChar: shadow first at (x + 1, y + 1), then the glyph; the whole 8x8 cell is the quad.
    assert_eq!(p.quads.len(), 2);
    let (sh, fg) = (p.quads[0], p.quads[1]);
    assert_eq!(sh.color, WHITE_SHADOW);
    assert_eq!(sh.corners(0.0, 0.0), [[1.0, 1.0], [1.0, 9.0], [9.0, 9.0], [9.0, 1.0]]);
    assert_eq!(fg.corners(0.0, 0.0), [[0.0, 0.0], [0.0, 8.0], [8.0, 8.0], [8.0, 0.0]]);
    assert_eq!((sh.z, fg.z), (0.0, 0.03));
    // Bounds of a shadowed glyph: right and bottom grow by the shadow offset.
    assert_eq!(p.bounds, Some([0.0, 0.0, 9.0, 9.0]));
    assert_eq!(p.runs.len(), 1);
}

#[test]
fn bold_is_two_passes_both_thicker_by_a_tenth() {
    let pack = Pack::new("bold");
    letters_font(&pack);
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    let p = prepare(&mut mc, f, "A", style(0, WHITE, 0, BOLD));
    assert_eq!(p.quads.len(), 2);
    for q in &p.quads {
        assert_ne!(q.flags & Q_EXTRA, 0);
    }
    let c0 = p.quads[0].corners(0.0, 0.0);
    let c1 = p.quads[1].corners(0.0, 0.0);
    assert_eq!(c0[0], [-0.1, -0.1]);
    assert_eq!(c1[0], [1.0 - 0.1, -0.1]);
    assert_eq!(p.quads[1].z, 0.001);
}

#[test]
fn italic_shears_by_a_quarter_of_up_and_down() {
    let pack = Pack::new("italic");
    letters_font(&pack);
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    let p = prepare(&mut mc, f, "A", style(0, WHITE, 0, ITALIC));
    let q = p.quads[0];
    assert_ne!(q.flags & Q_ITALIC, 0);
    // up = 0, down = 8: top moves by 1 - 0 = 1, bottom by 1 - 2 = -1.
    assert_eq!(q.corners(0.0, 0.0), [[1.0, 0.0], [-1.0, 8.0], [7.0, 8.0], [9.0, 0.0]]);
}

#[test]
fn higher_packs_win_and_the_first_provider_of_a_file_wins() {
    let low = Pack::new("low");
    letters(&low);
    low.font("t:main", serde_json::json!([
        { "type": "bitmap", "file": "t:font/letters.png", "ascent": 7, "chars": ["Ai"] }
    ]));
    let high = Pack::new("high");
    high.font("t:main", serde_json::json!([
        { "type": "space", "advances": { "A": 10 } },
        { "type": "space", "advances": { "A": 20, "i": 3 } }
    ]));
    let mut mc = engine(&[&low, &high]);
    let f = mc.font_id("t:main");
    assert_eq!(advance_sum(&mut mc, f, "A", false), 10.0);
    assert_eq!(advance_sum(&mut mc, f, "i", false), 3.0);
}

#[test]
fn references_insert_providers_in_place_and_missing_ones_drop_the_font() {
    let pack = Pack::new("refs");
    letters_font(&pack);
    pack.font("t:hud", serde_json::json!([
        { "type": "space", "advances": { "A": 32 } },
        { "type": "reference", "id": "t:main" }
    ]));
    pack.font("t:broken", serde_json::json!([
        { "type": "space", "advances": { "A": 32 } },
        { "type": "reference", "id": "t:nowhere" }
    ]));
    let mut mc = McText::new(4);
    let report = mc.load_packs(&PackSet::new([pack.root.clone()]), false, false);
    assert_eq!(report.unresolved, vec!["t:broken".to_string()]);
    let hud = mc.font_id("t:hud");
    assert_eq!(advance_sum(&mut mc, hud, "A", false), 32.0);
    assert_eq!(advance_sum(&mut mc, hud, "i", false), 2.0, "falls through to the referenced font");
    let broken = mc.font_id("t:broken");
    assert_eq!(advance_sum(&mut mc, broken, "A", false), 6.0, "missing glyph advance");
    // Unknown fonts are vanilla's missing font set.
    assert_eq!(mc.font_id("t:none"), 0);
    assert_eq!(advance_sum(&mut mc, 0, "Ai", false), 12.0);
}

#[test]
fn filters_follow_the_font_options() {
    let pack = Pack::new("filter");
    pack.font("t:main", serde_json::json!([
        { "type": "space", "advances": { "A": 1 }, "filter": { "uniform": true } },
        { "type": "space", "advances": { "A": 2 } }
    ]));
    let set = PackSet::new([pack.root.clone()]);
    let mut mc = McText::new(4);
    mc.load_packs(&set, false, false);
    let f = mc.font_id("t:main");
    assert_eq!(advance_sum(&mut mc, f, "A", false), 2.0);
    mc.load_packs(&set, true, false);
    let f = mc.font_id("t:main");
    assert_eq!(advance_sum(&mut mc, f, "A", false), 1.0);
}

#[test]
fn a_file_vanilla_would_reject_is_skipped_whole() {
    let low = Pack::new("lowr");
    low.font("t:main", serde_json::json!([{ "type": "space", "advances": { "A": 2 } }]));
    let high = Pack::new("highr");
    // ascent above height fails vanilla's codec, and with it the space provider beside it.
    high.font("t:main", serde_json::json!([
        { "type": "space", "advances": { "A": 9 } },
        { "type": "bitmap", "file": "t:font/x.png", "height": 8, "ascent": 9, "chars": ["B"] }
    ]));
    let mut mc = McText::new(4);
    let report = mc.load_packs(&PackSet::new([low.root.clone(), high.root.clone()]), false, false);
    assert_eq!(report.rejected_files.len(), 1);
    let f = mc.font_id("t:main");
    assert_eq!(advance_sum(&mut mc, f, "A", false), 2.0);
}

#[test]
fn negative_spaces_and_spacer_bitmaps_move_the_pen_like_vanilla() {
    let pack = Pack::new("neg");
    letters_font(&pack);
    // A 1x1 opaque pixel drawn with height -3: scale = -3, advance = (int)(0.5 + 1 * -3) + 1 = -1.
    pack.png("t/textures/font/dot.png", 1, 1, |_, _| [255, 255, 255, 255]);
    pack.font("t:spacer", serde_json::json!([
        { "type": "bitmap", "file": "t:font/dot.png", "height": -3, "ascent": -32768, "chars": ["\u{F802}"] }
    ]));
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    assert_eq!(advance_sum(&mut mc, f, "A\u{F801}A", false), 4.0);
    let p = prepare(&mut mc, f, "A\u{F801}A", style(0, WHITE, 0, 0));
    assert_eq!(p.quads.len(), 2);
    assert_eq!(p.quads[1].a[0], -2.0, "second glyph starts 8 units back from the pen at 6");
    let s = mc.font_id("t:spacer");
    assert_eq!(advance_sum(&mut mc, s, "\u{F802}", false), -1.0);
}

#[test]
fn underline_and_strikethrough_follow_glyphs_with_vanillas_offsets() {
    let pack = Pack::new("fx");
    letters_font(&pack);
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    let p = prepare(&mut mc, f, "Ai", style(0, WHITE, WHITE_SHADOW, UNDERLINE | STRIKETHROUGH));
    // 2 glyphs x (shadow + glyph), then 2 glyphs x 2 effects x (shadow + effect).
    assert_eq!(p.quads.len(), 4 + 8);
    let fx: Vec<_> = p.quads[4..].to_vec();
    assert!(fx.iter().all(|q| q.flags & Q_EFFECT != 0));
    // First glyph (index 0): strikethrough from x - 1 to x + advance at y + 3.5 .. y + 4.5,
    // shadow first.
    assert_eq!(fx[0].color, WHITE_SHADOW);
    assert_eq!(fx[0].corners(0.0, 0.0), [[0.0, 5.5], [7.0, 5.5], [7.0, 4.5], [0.0, 4.5]]);
    assert_eq!((fx[0].z, fx[1].z), (0.01, 0.04));
    assert_eq!(fx[1].corners(0.0, 0.0), [[-1.0, 4.5], [6.0, 4.5], [6.0, 3.5], [-1.0, 3.5]]);
    // Underline of the first glyph.
    assert_eq!(fx[3].corners(0.0, 0.0), [[-1.0, 9.0], [6.0, 9.0], [6.0, 8.0], [-1.0, 8.0]]);
    // Second glyph (index 1): effects start at the pen.
    assert_eq!(fx[5].corners(0.0, 0.0)[0], [6.0, 4.5]);
}

#[test]
fn background_is_drawn_first_around_the_whole_string() {
    let pack = Pack::new("bg");
    letters_font(&pack);
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    let mut out = Prepared::default();
    let st = [style(f, WHITE, 0, 0)];
    assert_eq!(mc.prepare(&st, &glyphs("Ai"), 0x8000_0000, &mut out), Outcome::Ready);
    let bg = out.quads[0];
    assert_eq!(bg.color, 0x8000_0000);
    assert_eq!(bg.z, -0.01);
    assert_eq!(bg.corners(0.0, 0.0), [[-1.0, 9.0], [8.0, 9.0], [8.0, -1.0], [-1.0, -1.0]]);
    // The glyph quads cover whole 8-unit cells: the second one spans 6..14.
    assert_eq!(out.bounds, Some([-1.0, -1.0, 14.0, 9.0]));
}

#[test]
fn ttf_glyphs_go_back_to_vanilla_and_skip_falls_through() {
    let ttf = std::fs::read(
        // Three box glyphs (space, A, i), public domain: any ttf with those code points will do.
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fonts/boxes.ttf"),
    )
    .unwrap();
    let pack = Pack::new("ttf");
    letters_font(&pack);
    pack.file("t/font/sans.ttf", &ttf);
    pack.font("t:mixed", serde_json::json!([
        { "type": "ttf", "file": "t:sans.ttf", "skip": "A" },
        { "type": "reference", "id": "t:main" }
    ]));
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:mixed");
    let mut out = Prepared::default();
    let st = [style(f, WHITE, 0, 0)];
    assert_eq!(mc.prepare(&st, &glyphs("i"), 0, &mut out), Outcome::Vanilla);
    assert_eq!(mc.prepare(&st, &glyphs("A"), 0, &mut out), Outcome::Ready, "skipped by the ttf provider");
    assert!(mc.width(f, "i", false).is_none());
}

#[test]
fn obfuscated_text_is_volatile_and_keeps_each_glyphs_width() {
    let pack = Pack::new("obf");
    pack.png("t/textures/font/row.png", 32, 8, |x, y| {
        // four 8x8 cells, all five columns wide
        if x % 8 < 5 && y < 7 { [255, 255, 255, 255] } else { [0, 0, 0, 0] }
    });
    pack.font("t:main", serde_json::json!([
        { "type": "bitmap", "file": "t:font/row.png", "ascent": 7, "chars": ["ABCD"] }
    ]));
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    let p = prepare(&mut mc, f, "AAAA", style(0, WHITE, 0, OBFUSCATED));
    assert!(p.volatile);
    assert_eq!(p.quads.len(), 4);
    let xs: Vec<f32> = p.quads.iter().map(|q| q.a[0]).collect();
    assert_eq!(xs, vec![0.0, 6.0, 12.0, 18.0]);
}

#[test]
fn unihex_size_overrides_replace_the_drawn_columns() {
    let pack = Pack::new("hex");
    pack.file(
        "t/font/glyphs.hex",
        b"0041:0000000018242442427E424242420000\n0042:00000000000000000000000000000000\n",
    );
    pack.font("t:main", serde_json::json!([
        { "type": "unihex", "hex_file": "t:font/glyphs.hex",
          "size_overrides": [ { "from": "B", "to": "B", "left": 0, "right": 3 } ] }
    ]));
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    // 'A' spans columns 1..=6: width 6, advance 6 / 2 + 1 = 4; blank 'B' overridden to 0..=3.
    assert_eq!(advance_sum(&mut mc, f, "A", false), 4.0);
    assert_eq!(advance_sum(&mut mc, f, "B", false), 3.0);
    assert_eq!(advance_sum(&mut mc, f, "A", true), 4.5, "unihex bold offset is half a unit");
}

#[test]
fn a_full_atlas_hands_strings_to_vanilla_until_the_next_frame() {
    let pack = Pack::new("full");
    pack.png("t/textures/font/big.png", 1024, 512, |x, _| if x % 512 < 500 { [255, 0, 0, 255] } else { [0, 0, 0, 0] });
    pack.font("t:main", serde_json::json!([
        { "type": "bitmap", "file": "t:font/big.png", "height": 16, "ascent": 7, "chars": ["AB"] }
    ]));
    // One page holds four 512x512 cells at most; with the special glyphs, two of these fill it.
    let mut mc = McText::new(1);
    mc.load_packs(&PackSet::new([pack.root.clone()]), false, false);
    let f = mc.font_id("t:main");
    let mut out = Prepared::default();
    let st = [style(f, WHITE, 0, 0)];
    let before = mc.begin_frame();
    let mut verdicts = Vec::new();
    for text in ["A", "B", "AB", "BA", "A"] {
        verdicts.push(mc.prepare(&st, &glyphs(text), 0, &mut out));
    }
    assert!(verdicts.contains(&Outcome::Ready));
    let after = mc.begin_frame();
    if verdicts.contains(&Outcome::Vanilla) {
        assert_eq!(after, before + 1, "the reset waits for the frame boundary");
    }
    assert_eq!(mc.prepare(&st, &glyphs("A"), 0, &mut out), Outcome::Ready);
}

#[test]
fn wire_formats_round_trip() {
    let pack = Pack::new("wire");
    letters_font(&pack);
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    let styles = [style(f, WHITE, WHITE_SHADOW, 0), style(f, 0xFFFF5555, 0, BOLD)];
    let mut gl = glyphs("AiA");
    gl[2].style = 1;
    let input = wire::encode_input(&styles, &gl, 0);
    let (mut s2, mut g2) = (Vec::new(), Vec::new());
    assert_eq!(wire::decode(&input, &mut s2, &mut g2), Some(0));
    assert_eq!((s2.as_slice(), g2.as_slice()), (&styles[..], &gl[..]));
    let mut out = Prepared::default();
    assert_eq!(mc.prepare(&s2, &g2, 0, &mut out), Outcome::Ready);
    let mut buf = vec![0u8; 8];
    let need = wire::encode(&out, mc.epoch(), false, &mut buf).unwrap_err();
    buf.resize(need, 0);
    assert_eq!(wire::encode(&out, mc.epoch(), false, &mut buf), Ok(need));
    assert_eq!(u32::from_le_bytes(buf[0..4].try_into().unwrap()) as usize, out.quads.len());
    assert_eq!(need, wire::OUT_HEADER + out.runs.len() * wire::OUT_RUN + out.quads.len() * wire::OUT_QUAD);
}

#[test]
fn pixels_come_out_like_the_text_shader_draws_them() {
    let pack = Pack::new("pixels");
    letters_font(&pack);
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    let p = prepare(&mut mc, f, "A", style(0, WHITE, WHITE_SHADOW, 0));
    let mut atlas = CpuAtlas::default();
    atlas.sync(&mut mc);
    let mut c = Canvas::new(40, 40, 0xFF00_0000);
    c.draw(&atlas, &p, 2.0, 2.0, 2.0);
    // GUI (2, 2) at scale 2 is pixel (4, 4): glyph pixel; the shadow shows at (14, 4)..: column 5
    // of the glyph is empty, so pixel x = (2 + 1 + 5) * 2 = 16 is shadow only... check a few.
    assert_eq!(c.pixel(4, 4), WHITE);
    assert_eq!(c.pixel(5, 5), WHITE);
    // Right of the 5-wide glyph: the shadow of column 4 at GUI x 2 + 1 + 4 = 7, pixel 14.
    assert_eq!(c.pixel(14, 6), WHITE_SHADOW);
    // Under the glyph's last row (row 6 -> GUI y 8): shadow row at GUI y 9, pixel 18.
    assert_eq!(c.pixel(6, 18), WHITE_SHADOW);
    assert_eq!(c.pixel(30, 30), 0xFF00_0000);
}

/// The checksum a PNG chunk ends with: CRC-32 of its type and data.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    let mut chunk = (data.len() as u32).to_be_bytes().to_vec();
    chunk.extend_from_slice(&body);
    chunk.extend_from_slice(&crc32(&body).to_be_bytes());
    chunk
}

/// A well-formed PNG whose header declares `w * h` RGBA pixels and whose data holds none of them.
fn png_declaring(w: u32, h: u32) -> Vec<u8> {
    let mut header: Vec<u8> = Vec::new();
    header.extend_from_slice(&w.to_be_bytes());
    header.extend_from_slice(&h.to_be_bytes());
    // 8 bits a channel, RGBA, deflate, adaptive filtering, not interlaced.
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(png_chunk(b"IHDR", &header));
    // The zlib stream of no bytes at all.
    png.extend(png_chunk(b"IDAT", &[0x78u8, 0x9C, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01]));
    png.extend(png_chunk(b"IEND", &[]));
    png
}

#[test]
fn a_sheet_too_large_for_the_game_is_refused_on_its_header_alone() {
    // Sixty-five bytes that declare a million pixels squared. stb_image, which reads sheets for
    // vanilla, refuses an image whose RGBA copy passes 2 GiB, and the provider is skipped alone.
    // The same must happen here before the header sizes a decode buffer: this one would be four
    // terabytes, and an allocator's refusal ends the process, not the call.
    let huge = png_declaring(1_000_000, 1_000_000);
    assert_eq!(huge.len(), 65);
    assert!(decode_png(&huge).is_err());
    // 32768 x 16384 RGBA is one byte more than an `int` counts.
    assert!(decode_png(&png_declaring(32_768, 16_384)).is_err());

    let pack = Pack::new("header");
    pack.file("t/textures/font/huge.png", &huge);
    pack.font("t:main", serde_json::json!([
        { "type": "bitmap", "file": "t:font/huge.png", "ascent": 7, "chars": ["A"] },
        { "type": "space", "advances": { "A": 3 } }
    ]));
    let mut mc = McText::new(4);
    let report = mc.load_packs(&PackSet::new([pack.root.clone()]), false, false);
    assert_eq!(report.failed_providers.len(), 1, "{report:?}");
    let f = mc.font_id("t:main");
    assert_eq!(advance_sum(&mut mc, f, "A", false), 3.0, "the next provider has it, as in vanilla");
}

#[test]
fn a_size_override_costs_the_same_whatever_span_it_declares() {
    let pack = Pack::new("span");
    pack.file(
        "t/font/glyphs.hex",
        b"0041:0000000018242442427E424242420000\n0042:00000000000000000000000000000000\n",
    );
    // Vanilla's codec takes any two integers as `left` and `right`. Neither decides how long the
    // font takes to load, and a glyph is not unpacked at a width no atlas page has: at sixty-four
    // bytes a column the first span below would be 128 GB of pixels.
    let span = |left: i32, right: i32| {
        serde_json::json!([
            { "type": "unihex", "hex_file": "t:font/glyphs.hex",
              "size_overrides": [ { "from": "A", "to": "B", "left": left, "right": right } ] }
        ])
    };
    pack.font("t:wide", span(0, 2_000_000_000));
    pack.font("t:all", span(i32::MIN, i32::MAX));
    // A range of code points wider than the provider still reaches each of its glyphs.
    pack.font("t:every", serde_json::json!([
        { "type": "unihex", "hex_file": "t:font/glyphs.hex",
          "size_overrides": [ { "from": "\u{0}", "to": "\u{10FFFF}", "left": 0, "right": 3 } ] }
    ]));
    let mut mc = engine(&[&pack]);
    let mut out = Prepared::default();
    for font in ["t:wide", "t:all"] {
        let f = mc.font_id(font);
        assert_ne!(f, 0, "{font}");
        let st = [style(f, WHITE, 0, 0)];
        // 'A' has pixels and no atlas page has that width: vanilla draws the string.
        assert_eq!(mc.prepare(&st, &glyphs("A"), 0, &mut out), Outcome::Vanilla, "{font}");
        // 'B' has none at any width: there is nothing to place, only the pen moves.
        assert_eq!(mc.prepare(&st, &glyphs("B"), 0, &mut out), Outcome::Ready, "{font}");
        assert!(out.quads.is_empty(), "{font}");
    }
    assert!(mc.uploads().is_empty(), "no glyph was unpacked");
    assert_eq!(mc.stats().pages, 0);
    let f = mc.font_id("t:every");
    assert_eq!(advance_sum(&mut mc, f, "A", false), 3.0);
    assert_eq!(advance_sum(&mut mc, f, "B", false), 3.0);
}

#[test]
fn unihex_columns_outside_a_row_are_empty_at_any_distance() {
    for c in 0..32i32 {
        // One pixel, in column `c` of the last row.
        let mut rows = [0u32; 16];
        rows[15] = 1u32 << (31 - c);
        for left in [i32::MIN, -40, -1, 0, 1, c - 1, c, c + 1, 31, 32, 40] {
            for right in [i32::MIN, -1, 0, c - 1, c, c + 1, 31, 32, 40, 2_000_000_000, i32::MAX] {
                let inside = (left..=right).contains(&c);
                assert_eq!(unihex_blank(&rows, left, right), !inside, "column {c} of {left}..={right}");
            }
        }
    }
    // The image is as wide as the span says, and only the 32 columns a row has can be set in it.
    let rows = [0x8000_0001u32; 16];
    let px = unihex_rgba(&rows, -3, 40);
    assert_eq!(px.len(), 44 * 16 * 4);
    for (i, p) in px.chunks_exact(4).enumerate() {
        let col = (i % 44) as i32 - 3;
        let want = if col == 0 || col == 31 { [255u8; 4] } else { [0u8; 4] };
        assert_eq!(p, &want[..], "row {} column {col}", i / 44);
    }
}

#[test]
fn a_cell_no_atlas_page_can_hold_goes_back_to_vanilla_untouched() {
    let pack = Pack::new("strip");
    // One opaque cell, a pixel wider than an atlas page.
    pack.png("t/textures/font/strip.png", PAGE_SIDE + 1, 2, |_, _| [255, 255, 255, 255]);
    pack.font("t:main", serde_json::json!([
        { "type": "bitmap", "file": "t:font/strip.png", "height": 2, "ascent": 1, "chars": ["A"] }
    ]));
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    let mut out = Prepared::default();
    let st = [style(f, WHITE, 0, 0)];
    let epoch = mc.begin_frame();
    assert_eq!(mc.prepare(&st, &glyphs("A"), 0, &mut out), Outcome::Vanilla);
    assert!(mc.uploads().is_empty(), "the cell was not copied out of its sheet");
    assert_eq!(mc.stats().pages, 0);
    // The atlas is not full, only too small for this glyph: nothing is cleared for it.
    assert_eq!(mc.begin_frame(), epoch);
}

/// The output buffer as `wire` documents it, written one field after another.
fn wire_bytes(p: &Prepared, epoch: u64, flags: u32) -> Vec<u8> {
    fn put(v: &mut Vec<u8>, x: u32) {
        v.extend_from_slice(&x.to_le_bytes());
    }
    let mut v = Vec::new();
    put(&mut v, p.quads.len() as u32);
    put(&mut v, p.runs.len() as u32);
    put(&mut v, epoch as u32);
    put(&mut v, (epoch >> 32) as u32);
    for b in p.bounds.unwrap_or([0.0; 4]) {
        put(&mut v, b.to_bits());
    }
    put(&mut v, flags);
    put(&mut v, 0);
    for r in &p.runs {
        put(&mut v, u32::from(r.page));
        put(&mut v, r.end);
    }
    for q in &p.quads {
        for f in [q.a[0], q.a[1], q.a[2], q.a[3], q.a[4], q.a[5], q.uv[0], q.uv[1], q.uv[2], q.uv[3], q.z] {
            put(&mut v, f.to_bits());
        }
    }
    for q in &p.quads {
        put(&mut v, q.color);
        put(&mut v, q.flags);
    }
    v
}

#[test]
fn the_output_buffer_is_laid_out_as_the_host_reads_it() {
    let pack = Pack::new("layout");
    letters_font(&pack);
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    // Every kind of quad: background, shadows, bold passes, an italic glyph, underlines.
    let styles = [style(f, WHITE, WHITE_SHADOW, BOLD | UNDERLINE), style(f, 0xFFFF_5555, 0, ITALIC)];
    let mut gl = glyphs("Ai A");
    gl[1].style = 1;
    let mut out = Prepared::default();
    assert_eq!(mc.prepare(&styles, &gl, 0x4000_0000, &mut out), Outcome::Ready);
    assert!(out.quads.len() > 8 && out.bounds.is_some());

    let epoch = 0x0123_4567_89AB_CDEFu64;
    let need = wire::encoded_len(&out);
    // In a buffer with room to spare, the bytes after the string stay as they were.
    let mut buf = vec![0xA5u8; need + 16];
    assert_eq!(wire::encode(&out, epoch, true, &mut buf), Ok(need));
    assert_eq!(buf[..need], wire_bytes(&out, epoch, 2 | 4)[..]);
    assert!(buf[need..].iter().all(|&b| b == 0xA5));
    // One byte short: the size to come back with, and nothing written.
    let mut short = vec![0xA5u8; need - 1];
    assert_eq!(wire::encode(&out, epoch, true, &mut short), Err(need));
    assert!(short.iter().all(|&b| b == 0xA5));

    // A string without quads is the header alone; flag 1 marks text that changes every frame.
    let empty = Prepared { volatile: true, ..Prepared::default() };
    let mut head = [0xA5u8; wire::OUT_HEADER];
    assert_eq!(wire::encode(&empty, 7, false, &mut head), Ok(wire::OUT_HEADER));
    assert_eq!(head[..], wire_bytes(&empty, 7, 1)[..]);
}

#[test]
fn a_malformed_input_buffer_is_refused_and_leaves_nothing_behind() {
    let styles = [style(3, WHITE, WHITE_SHADOW, BOLD), style(0, 1, 2, UNDERLINE)];
    let mut gl = glyphs("Ai");
    gl[0].codepoint = 0x10_FFFF;
    gl[1].style = 1;
    let input = wire::encode_input(&styles, &gl, 0x8011_2233);
    assert_eq!(input.len(), wire::IN_HEADER + 2 * wire::IN_GLYPH + 2 * wire::IN_STYLE);
    // The index-0 mark shares the code point's word: bit 31.
    assert_eq!(input[wire::IN_HEADER..wire::IN_HEADER + 4], 0x8010_FFFFu32.to_le_bytes());

    // Bytes after the declared records are not part of the string, and what the vectors held
    // before is gone.
    let (mut s, mut g) = (vec![styles[0]; 5], vec![gl[0]; 5]);
    let mut long = input.clone();
    long.extend_from_slice(&[0xFF; 7]);
    assert_eq!(wire::decode(&long, &mut s, &mut g), Some(0x8011_2233));
    assert_eq!((s.as_slice(), g.as_slice()), (&styles[..], &gl[..]));

    // Every shorter buffer is refused, and the previous string does not survive it.
    for len in 0..input.len() {
        assert_eq!(wire::decode(&input[..len], &mut s, &mut g), None, "{len} bytes");
        assert!(s.is_empty() && g.is_empty(), "{len} bytes");
    }
    // So are counts the buffer does not hold, up to ones whose size overflows.
    for (n_glyphs, n_styles) in [(3u32, 2u32), (2, 3), (u32::MAX, 0), (0, u32::MAX), (u32::MAX, u32::MAX)] {
        let mut bad = input.clone();
        bad[0..4].copy_from_slice(&n_glyphs.to_le_bytes());
        bad[4..8].copy_from_slice(&n_styles.to_le_bytes());
        assert_eq!(wire::decode(&bad, &mut s, &mut g), None, "{n_glyphs} glyphs, {n_styles} styles");
        assert!(s.is_empty() && g.is_empty());
    }

    // No glyphs and no styles is a string too: the empty one.
    let none = wire::encode_input(&[], &[], 0);
    assert_eq!(none.len(), wire::IN_HEADER);
    assert_eq!(wire::decode(&none, &mut s, &mut g), Some(0));
    assert!(s.is_empty() && g.is_empty());
}

#[test]
fn a_style_index_outside_the_table_goes_back_to_vanilla() {
    let pack = Pack::new("nostyle");
    letters_font(&pack);
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    let st = [style(f, WHITE, 0, 0)];
    let mut out = Prepared::default();
    for bad in [1, 2, u32::MAX] {
        // On the first glyph, and after glyphs that were fine.
        for at in [0usize, 2] {
            let mut gl = glyphs("AiA");
            gl[at].style = bad;
            assert_eq!(mc.prepare(&st, &gl, 0x8000_0000, &mut out), Outcome::Vanilla, "style {bad} at {at}");
            assert!(out.quads.is_empty() && out.runs.is_empty() && out.bounds.is_none());
        }
    }
    // Without a style table only the empty string can be drawn.
    assert_eq!(mc.prepare(&[], &glyphs("A"), 0, &mut out), Outcome::Vanilla);
    assert_eq!(mc.prepare(&[], &[], 0, &mut out), Outcome::Ready);
    assert!(out.quads.is_empty() && out.runs.is_empty() && out.bounds.is_none());
    let stats = mc.stats();
    assert_eq!((stats.prepared, stats.delegated), (1, 7));
}

#[test]
fn every_glyph_is_drawn_with_its_own_style_however_they_alternate() {
    let pack = Pack::new("styles");
    letters_font(&pack);
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    let st = [style(f, WHITE, 0, 0), style(f, 0xFFFF_5555, 0, ITALIC), style(f, WHITE, 0, 0)];
    // Back and forth between entries, runs of one entry, and two entries with the same content.
    let order = [0u32, 1, 0, 1, 1, 2, 0];
    let gl: Vec<GlyphRef> = order
        .iter()
        .enumerate()
        .map(|(i, &s)| GlyphRef { codepoint: 'A' as u32, style: s, first: i == 0 })
        .collect();
    let mut out = Prepared::default();
    assert_eq!(mc.prepare(&st, &gl, 0, &mut out), Outcome::Ready);
    assert_eq!(out.quads.len(), order.len());
    for (i, (q, &s)) in out.quads.iter().zip(&order).enumerate() {
        let want = st[s as usize];
        assert_eq!(q.color, want.color, "glyph {i}");
        assert_eq!(q.flags & Q_ITALIC != 0, want.flags & ITALIC != 0, "glyph {i}");
        assert_eq!(q.a[0], 6.0 * i as f32, "glyph {i}");
    }
}

#[test]
fn a_bold_shadowed_glyph_is_four_quads_in_vanillas_order() {
    let pack = Pack::new("boldshadow");
    letters_font(&pack);
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    let p = prepare(&mut mc, f, "Ai", style(0, WHITE, WHITE_SHADOW, BOLD));
    // renderChar: the shadow, the shadow moved by the bold offset, the glyph, the glyph moved.
    assert_eq!(p.quads.len(), 8);
    let colors: Vec<u32> = p.quads.iter().map(|q| q.color).collect();
    assert_eq!(colors, [WHITE_SHADOW, WHITE_SHADOW, WHITE, WHITE].repeat(2));
    let zs: Vec<f32> = p.quads[..4].iter().map(|q| q.z).collect();
    assert_eq!(zs, vec![0.0, 0.001, 0.03, 0.03f32 + 0.001]);
    // 'A' at the pen 0, 'i' after its bold advance of 6 + 1; shadows one unit right and down.
    let xs: Vec<f32> = p.quads.iter().map(|q| q.a[0]).collect();
    assert_eq!(xs, vec![1.0, 2.0, 0.0, 1.0, 8.0, 9.0, 7.0, 8.0]);
    let ys: Vec<f32> = p.quads.iter().map(|q| q.a[1]).collect();
    assert_eq!(ys, [1.0f32, 1.0, 0.0, 0.0].repeat(2));
    assert!(p.quads.iter().all(|q| q.flags == Q_EXTRA));
    assert_eq!(p.runs, vec![Run { page: p.quads[0].page, end: 8 }]);
    // Bounds: a tenth around the bold glyph, the shadow offset on the right and bottom.
    assert_eq!(p.bounds, Some([-0.1, -0.1, 16.0 + 0.1, 9.0 + 0.1]));
}

#[test]
fn an_obfuscated_pick_is_the_first_glyph_without_a_fishy_advance() {
    let ttf = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fonts/boxes.ttf")).unwrap();
    let pack = Pack::new("fishy");
    letters(&pack);
    pack.file("t/font/sans.ttf", &ttf);
    // In each font 'A' first comes from a space provider with an advance over 32, a fishy one:
    // that is the glyph plain text gets, and never the one a `§k` pick draws.
    pack.font("t:next", serde_json::json!([
        { "type": "space", "advances": { "A": 40 } },
        { "type": "bitmap", "file": "t:font/letters.png", "ascent": 7, "chars": ["Ai"] }
    ]));
    pack.font("t:only", serde_json::json!([
        { "type": "space", "advances": { "A": 40 } }
    ]));
    pack.font("t:ttf", serde_json::json!([
        { "type": "space", "advances": { "A": 40 } },
        { "type": "ttf", "file": "t:sans.ttf" }
    ]));
    let mut mc = engine(&[&pack]);
    let mut out = Prepared::default();

    // The next provider's 'A' is the only glyph of that width: every pick draws it, on every
    // frame, and the pen moves by its advance.
    let f = mc.font_id("t:next");
    assert_eq!(mc.width(f, "A", false), Some(40.0));
    let st = [style(f, WHITE, 0, OBFUSCATED)];
    for frame in 0..4 {
        assert_eq!(mc.prepare(&st, &glyphs("AA"), 0, &mut out), Outcome::Ready, "frame {frame}");
        assert!(out.volatile);
        let xs: Vec<f32> = out.quads.iter().map(|q| q.a[0]).collect();
        assert_eq!(xs, vec![0.0, 6.0], "frame {frame}");
    }

    // No provider has it without a fishy advance: the missing glyph's box.
    let f = mc.font_id("t:only");
    let st = [style(f, WHITE, 0, OBFUSCATED)];
    assert_eq!(mc.prepare(&st, &glyphs("A"), 0, &mut out), Outcome::Ready);
    assert_eq!(out.quads.len(), 1);
    assert_eq!(out.quads[0].a, [0.0, 0.0, 0.0, 5.0, 0.0, 8.0]);

    // The next provider is one only vanilla draws: the plain string is ours, the obfuscated one
    // is not.
    let f = mc.font_id("t:ttf");
    assert_eq!(mc.prepare(&[style(f, WHITE, 0, 0)], &glyphs("A"), 0, &mut out), Outcome::Ready);
    assert!(out.quads.is_empty() && !out.volatile);
    assert_eq!(mc.prepare(&[style(f, WHITE, 0, OBFUSCATED)], &glyphs("A"), 0, &mut out), Outcome::Vanilla);
}

#[test]
fn quads_are_grouped_into_runs_wherever_the_page_changes() {
    let pack = Pack::new("pages");
    // Two cells of 600 x 600: over half a page each way, so each takes a page of its own.
    pack.png("t/textures/font/wide.png", 1200, 600, |_, _| [255, 255, 255, 255]);
    pack.font("t:main", serde_json::json!([
        { "type": "bitmap", "file": "t:font/wide.png", "height": 8, "ascent": 7, "chars": ["AB"] }
    ]));
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    let st = [style(f, WHITE, 0, UNDERLINE)];
    let mut out = Prepared::default();
    assert_eq!(mc.prepare(&st, &glyphs("ABBA"), 0x8000_0000, &mut out), Outcome::Ready);
    // The background, four glyphs, four underlines.
    assert_eq!(out.quads.len(), 9);
    let pages: Vec<u16> = out.quads.iter().map(|q| q.page).collect();
    assert_ne!(pages[1], pages[2], "the two cells are on different pages");
    assert_eq!((pages[4], pages[3]), (pages[1], pages[2]));
    // A run ends where the next quad is on another page, and the last one with the string.
    let mut want = Vec::new();
    for (i, &page) in pages.iter().enumerate() {
        if i + 1 == pages.len() || pages[i + 1] != page {
            want.push(Run { page, end: i as u32 + 1 });
        }
    }
    assert!(want.len() >= 3, "{want:?}");
    assert_eq!(out.runs, want);

    // The runs cross the boundary as they are.
    let mut buf = vec![0u8; wire::encoded_len(&out)];
    assert_eq!(wire::encode(&out, mc.epoch(), false, &mut buf), Ok(buf.len()));
    assert_eq!(buf, wire_bytes(&out, mc.epoch(), 2));
}

#[test]
fn a_reused_output_holds_only_the_last_string() {
    let pack = Pack::new("reuse");
    letters_font(&pack);
    let mut mc = engine(&[&pack]);
    let f = mc.font_id("t:main");
    let long = [style(f, WHITE, WHITE_SHADOW, BOLD | UNDERLINE | STRIKETHROUGH)];
    let short = [style(f, WHITE, 0, 0)];
    let mut reused = Prepared::default();
    assert_eq!(mc.prepare(&long, &glyphs("AiAiAiAi"), 0x8000_0000, &mut reused), Outcome::Ready);
    // Eight glyphs of four quads, sixteen effects with their shadows, the background.
    assert_eq!(reused.quads.len(), 8 * 4 + 16 * 2 + 1);
    assert_eq!(mc.prepare(&short, &glyphs("i"), 0, &mut reused), Outcome::Ready);
    let mut fresh = Prepared::default();
    assert_eq!(mc.prepare(&short, &glyphs("i"), 0, &mut fresh), Outcome::Ready);
    assert_eq!((&reused.quads, &reused.runs, reused.bounds), (&fresh.quads, &fresh.runs, fresh.bounds));
    assert_eq!(reused.quads.len(), 1);
}
