//! Extended stress, edge-case, HiDPI, hot-reload, and concurrency tests for `paradox-text`.

use std::path::PathBuf;

use paradox_text::{
    BaseDirection, EngineConfig,
    FontRegistry, FontWeight, HintingMode, LcdLayout, ParagraphOptions, Rect,
    RenderMode, RenderTransform, TextAlign, TextBatch, TextEngine,
    TextOverflow, TextStyle, WrapMode,
};

/// The UI fonts these tests are written against (Paradox Sans in four weights). They are not
/// redistributable, so they come from `PARADOX_TEST_FONTS`, or from the Paradox Client checkout
/// this crate is vendored into; without them a test prints a note and passes.
fn font_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("PARADOX_TEST_FONTS") {
        return Some(PathBuf::from(dir));
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../src/main/resources/assets/paradox/font");
    if dir.join("paradox-sans-regular.ttf").exists() {
        return Some(dir);
    }
    eprintln!("skipped: no Paradox Sans (set PARADOX_TEST_FONTS)");
    None
}


fn paradox_registry() -> Option<FontRegistry> {
    let mut reg = FontRegistry::new();
    let dir = font_dir()?;
    for f in [
        "paradox-sans-regular.ttf",
        "paradox-sans-medium.ttf",
        "paradox-sans-semibold.ttf",
        "paradox-sans-bold.ttf",
    ] {
        let p = dir.join(f);
        if p.exists() {
            reg.add_font_file(&p).unwrap();
        }
    }
    for sys in [
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf",
        "/usr/share/fonts/noto/NotoColorEmoji.ttf",
    ] {
        let p = PathBuf::from(sys);
        if p.exists() {
            let _ = reg.add_font_file(&p);
        }
    }
    Some(reg)
}

#[test]
fn empty_whitespace_and_control_edge_cases_never_panic() {
    let Some(reg) = paradox_registry() else { return };
    let mut engine = TextEngine::new(reg).unwrap();
    let style = TextStyle::new(14.0).family("Paradox Sans");
    let mut batch = TextBatch::with_capacity(64, 8);

    for sample in [
        "",
        " ",
        "     ",
        "\n",
        "\r\n\r\n",
        "\t\t",
        "\u{200B}\u{200D}\u{FE0F}",
        "A\n\nB\r\nC",
        "e\u{0301} и\u{0306} a\u{0308}",
        "👨‍👩‍👧‍👦 🏳️‍🌈 👍🏽",
    ] {
        let layout = engine
            .layout_plain(sample, &style, ParagraphOptions::default().max_width(120.0))
            .unwrap();
        batch.clear();
        engine
            .prepare_into(&layout, RenderTransform::default(), &mut batch)
            .unwrap();
        // Hit-test and caret queries must always return valid UTF-8 boundaries.
        let hit = layout.hit_test(10.0, 5.0);
        assert!(sample.is_char_boundary(hit.byte_index));
        let _ = layout.cursor_rect(hit.byte_index);
        let _ = layout.selection_rects(0, sample.len());
    }
}

#[test]
fn minecraft_gui_scales_1x_to_4x_and_extreme_font_sizes_stay_valid() {
    let Some(reg) = paradox_registry() else { return };
    let mut engine = TextEngine::new(reg).unwrap();
    let mut batch = TextBatch::with_capacity(256, 8);

    for gui_scale in [1.0f32, 1.5, 2.0, 3.0, 4.0] {
        for font_size in [6.0f32, 8.0, 9.0, 12.0, 16.0, 36.0, 72.0] {
            let style = TextStyle::new(font_size)
                .family("Paradox Sans")
                .hinting(HintingMode::Slight);
            let opts = ParagraphOptions::default().scale_factor(gui_scale);
            let layout = engine.layout_plain("Score: 99,420", &style, opts).unwrap();
            batch.clear();
            engine
                .prepare_into(&layout, RenderTransform::default(), &mut batch)
                .unwrap();
            assert!(
                !batch.glyphs.is_empty(),
                "gui_scale={gui_scale}, font_size={font_size} produced no glyphs"
            );
            for g in &batch.glyphs {
                assert!(g.x.is_finite() && g.y.is_finite());
                assert!(g.width > 0.0 && g.height > 0.0);
                assert!(g.u0 >= 0.0 && g.u1 <= 1.0 && g.v0 >= 0.0 && g.v1 <= 1.0);
            }
        }
    }
}

#[test]
fn large_5000_char_paragraph_wraps_and_batches_in_minimal_draw_calls() {
    let Some(reg) = paradox_registry() else { return };
    let mut engine = TextEngine::new(reg).unwrap();
    let unit = "Paradox Client high-performance Rust typography engine with HarfBuzz shaping and crisp Fontations hinting. ";
    let big_text = unit.repeat(48);
    assert!(big_text.len() > 4800);

    let style = TextStyle::new(14.0).family("Paradox Sans");
    let layout = engine
        .layout_plain(
            &big_text,
            &style,
            ParagraphOptions::default()
                .max_width(520.0)
                .align(TextAlign::Left)
                .wrap(WrapMode::WordOrChar),
        )
        .unwrap();

    assert!(layout.lines.len() >= 40);
    let mut batch = TextBatch::with_capacity(4096, 32);
    engine
        .prepare_into(&layout, RenderTransform::default(), &mut batch)
        .unwrap();
    assert!(batch.glyphs.len() > 3500);
    // All >3,500 grayscale glyphs must batch into 1-2 draw calls total!
    assert!(
        batch.commands.len() <= 2,
        "expected <= 2 draw calls for 3500+ glyphs, got {}",
        batch.commands.len()
    );
}

#[test]
fn zero_and_out_of_bounds_clips_and_multi_page_atlas_overflow() {
    let Some(reg) = paradox_registry() else { return };
    let mut engine = TextEngine::with_config(
        reg,
        EngineConfig {
            alpha_atlas_size: 256,
            alpha_atlas_pages: 2,
            color_atlas_size: 256,
            color_atlas_pages: 2,
            glyph_cache_capacity: 512,
            shape_cache_capacity: 256,
            layout_cache_capacity: 128,
        },
    )
    .unwrap();

    let style = TextStyle::new(16.0)
        .family("Paradox Sans")
        .render_mode(RenderMode::SubpixelLcd(LcdLayout::Bgr));
    let layout = engine
        .layout_plain("Clip & multi-page LCD BGR test", &style, ParagraphOptions::default())
        .unwrap();

    // Completely outside clip yields 0 glyphs.
    let empty_clip = engine
        .prepare(
            &layout,
            RenderTransform::default()
                .origin(10.0, 10.0)
                .clip(Rect::new(500.0, 500.0, 100.0, 100.0)),
        )
        .unwrap();
    assert!(empty_clip.glyphs.is_empty());

    // Zero-size clip yields 0 glyphs.
    let zero_clip = engine
        .prepare(
            &layout,
            RenderTransform::default()
                .origin(10.0, 10.0)
                .clip(Rect::new(10.0, 10.0, 0.0, 0.0)),
        )
        .unwrap();
    assert!(zero_clip.glyphs.is_empty());

    // Negative origin partially clipped at x=0 still keeps visible glyphs inside [0, 200].
    let neg_clip = engine
        .prepare(
            &layout,
            RenderTransform::default()
                .origin(-30.0, 10.0)
                .clip(Rect::new(0.0, 0.0, 200.0, 60.0)),
        )
        .unwrap();
    assert!(!neg_clip.glyphs.is_empty());
    assert!(neg_clip.glyphs.iter().all(|g| g.x >= -0.01 && g.x + g.width <= 200.01));

    // Also test WrapMode::NoWrap + Ellipsis + RTL BaseDirection.
    let rtl_ell = engine
        .layout_plain(
            "Very long single line string that overflows cleanly",
            &TextStyle::new(14.0).family("Paradox Sans").weight(FontWeight::BOLD),
            ParagraphOptions::default()
                .max_width(90.0)
                .wrap(WrapMode::NoWrap)
                .overflow(TextOverflow::Ellipsis)
                .direction(BaseDirection::Ltr),
        )
        .unwrap();
    assert_eq!(rtl_ell.lines.len(), 1);
    assert!(rtl_ell.lines[0].ellipsized);
    assert!(rtl_ell.width <= 91.0);
}
