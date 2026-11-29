//! The Minecraft text layer on real data, opt-in:
//!
//! ```text
//! tools/vanilla-font-pack.py /tmp/vanilla-fonts
//! PARADOX_TEST_VANILLA=/tmp/vanilla-fonts PARADOX_TEST_RP=<extracted server pack> \
//!     cargo test --release --test mc_packs -- --nocapture
//! ```
//!
//! Without the variables the tests pass without doing anything.

use std::path::PathBuf;
use std::time::Instant;

use paradox_text::mc::cpu::{Canvas, CpuAtlas};
use paradox_text::mc::{GlyphRef, McText, Outcome, PackSet, Prepared, StyleRef};

fn vanilla() -> Option<PathBuf> {
    std::env::var_os("PARADOX_TEST_VANILLA").map(PathBuf::from)
}

fn glyphs(text: &str) -> Vec<GlyphRef> {
    text.chars()
        .enumerate()
        .map(|(i, c)| GlyphRef { codepoint: c as u32, style: 0, first: i == 0 })
        .collect()
}

fn out_dir() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/mc-packs");
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn vanilla_default_font_measures_like_the_game() {
    let Some(root) = vanilla() else { return };
    let mut mc = McText::new(16);
    let t = Instant::now();
    let report = mc.load_packs(&PackSet::new([root]), false, false);
    println!("vanilla fonts: {:?} in {:?}, {:?}", report.fonts, t.elapsed(), mc.stats());
    assert!(report.rejected_files.is_empty(), "{report:?}");
    let f = mc.font_id("minecraft:default");
    assert_ne!(f, 0);
    let w = |mc: &mut McText, s: &str, bold: bool| mc.width(f, s, bold).unwrap();
    // ascii.png
    assert_eq!(w(&mut mc, "A", false), 6.0);
    assert_eq!(w(&mut mc, "i", false), 2.0);
    assert_eq!(w(&mut mc, "l", false), 3.0);
    assert_eq!(w(&mut mc, " ", false), 4.0);
    assert_eq!(w(&mut mc, "A", true), 7.0);
    // Cyrillic sheet (nonlatin_european.png)
    assert!(w(&mut mc, "Привет", false) > 20.0);
    // unifont, with the size_overrides of include/unifont.json: CJK spans columns 0..=15.
    assert_eq!(w(&mut mc, "中", false), 9.0);
    assert_eq!(w(&mut mc, "가", false), 8.5, "Hangul syllables override left to 1");
    // A code point no provider has draws the missing box.
    assert_eq!(w(&mut mc, "\u{10FFFD}", false), 6.0);

    // Same text under Force Unicode Font: include/default is filtered out, unifont draws ASCII.
    let mut uni = McText::new(16);
    uni.load_packs(&PackSet::new([vanilla().unwrap()]), true, false);
    let fu = uni.font_id("minecraft:default");
    assert_ne!(uni.width(fu, "A", false), Some(6.0));

    let mut out = Prepared::default();
    let style = StyleRef { font: f, color: 0xFFFF_FFFF, shadow: 0xFF3F_3F3F, flags: 0 };
    assert_eq!(mc.prepare(&[style], &glyphs("Hello, World! Привет 中文 가나"), 0, &mut out), Outcome::Ready);
    let mut atlas = CpuAtlas::default();
    atlas.sync(&mut mc);
    let mut c = Canvas::new(420, 40, 0xFF20_2830);
    c.draw(&atlas, &out, 4.0, 4.0, 3.0);
    c.save_png(&out_dir().join("vanilla-default.png")).unwrap();
}

#[test]
fn every_font_of_a_server_pack_loads_and_draws() {
    let (Some(van), Some(rp)) = (vanilla(), std::env::var_os("PARADOX_TEST_RP").map(PathBuf::from)) else {
        return;
    };
    let mut mc = McText::new(16);
    let t = Instant::now();
    let report = mc.load_packs(&PackSet::new([van, rp.clone()]), false, false);
    let load = t.elapsed();
    println!(
        "server pack: {} fonts, {} providers in {:?}; rejected {:?}; failed {:?}; unresolved {:?}",
        report.fonts, report.providers, load, report.rejected_files, report.failed_providers, report.unresolved
    );
    assert!(report.fonts > 1);

    // A few glyphs of every bitmap provider of every font, as the pack-text smoke draws them.
    let mut samples = Vec::new();
    let mut walk = vec![rp.join("assets")];
    while let Some(d) = walk.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk.push(p);
                continue;
            }
            let rel = p.strip_prefix(rp.join("assets")).unwrap().to_string_lossy().replace('\\', "/");
            let mut parts = rel.splitn(3, '/');
            let (Some(ns), Some("font"), Some(name)) = (parts.next(), parts.next(), parts.next()) else { continue };
            let Some(name) = name.strip_suffix(".json") else { continue };
            let Ok(json) = serde_json::from_slice::<serde_json::Value>(&std::fs::read(&p).unwrap()) else { continue };
            let mut text = String::new();
            for prov in json["providers"].as_array().into_iter().flatten() {
                if prov["type"] == "bitmap" {
                    for row in prov["chars"].as_array().into_iter().flatten() {
                        text.extend(row.as_str().unwrap_or("").chars().filter(|c| *c != '\0').take(2));
                    }
                }
                if text.chars().count() >= 6 {
                    break;
                }
            }
            if !text.is_empty() {
                samples.push((format!("{ns}:{name}"), text.chars().take(6).collect::<String>()));
            }
        }
    }
    samples.sort();

    let mut out = Prepared::default();
    let mut atlas = CpuAtlas::default();
    let cols = 8u32;
    let rows = (samples.len() as u32).div_ceil(cols).max(1);
    let mut sheet = Canvas::new(cols * 160, rows * 140, 0xFF20_2830);
    let (mut drawn, mut empty, mut delegated) = (0, Vec::new(), Vec::new());
    let t = Instant::now();
    for (i, (font, text)) in samples.iter().enumerate() {
        let f = mc.font_id(font);
        let style = StyleRef { font: f, color: 0xFFFF_FFFF, shadow: 0xFF3F_3F3F, flags: 0 };
        match mc.prepare(&[style], &glyphs(text), 0, &mut out) {
            Outcome::Vanilla => delegated.push(font.clone()),
            Outcome::Ready if out.quads.is_empty() => empty.push(font.clone()),
            Outcome::Ready => {
                drawn += 1;
                atlas.sync(&mut mc);
                let (x, y) = ((i as u32 % cols) * 160, (i as u32 / cols) * 140);
                sheet.draw(&atlas, &out, x as f32 / 1.0 + 8.0, y as f32 + 60.0, 1.0);
            }
        }
    }
    println!(
        "{} sampled fonts: {} drawn, {} empty {:?}, {} need vanilla {:?}; prepared in {:?}; {:?}",
        samples.len(),
        drawn,
        empty.len(),
        empty,
        delegated.len(),
        delegated,
        t.elapsed(),
        mc.stats()
    );
    sheet.save_png(&out_dir().join("server-pack-fonts.png")).unwrap();
    assert!(empty.is_empty(), "fonts that draw nothing: {empty:?}");
}
