//! The Minecraft text layer against vanilla's rules, on small packs built in a temp directory.
//!
//! Every expected number below comes from vanilla 26.2 code (`BitmapProvider`, `UnihexProvider`,
//! `FontSet`, `FontManager`, `BakedSheetGlyph`, `Font.PreparedTextBuilder`), not from this crate.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use paradox_text::mc::cpu::{Canvas, CpuAtlas};
use paradox_text::mc::prepare::wire;
use paradox_text::mc::{
    BOLD, GlyphRef, ITALIC, McText, OBFUSCATED, Outcome, PackSet, Prepared, Q_EFFECT, Q_EXTRA,
    Q_ITALIC, STRIKETHROUGH, StyleRef, UNDERLINE,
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
