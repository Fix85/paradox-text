//! End-to-end integration tests for `paradox-text`.

use std::path::PathBuf;

use paradox_text::{
    AtlasFormat, BaseDirection, Color, CpuSurface, DecorationStyle, EngineConfig,
    FontFamily, FontRegistry,
    FontSlant, FontWeight, GlyphShaderKind, HintingMode, LcdLayout, OpenTypeFeature,
    ParagraphOptions, Rect, RenderMode, RenderTransform,
    TextAlign, TextBatch, TextDecoration, TextEngine, TextOutline, TextOverflow,
    TextShadow, TextStyle, WrapMode, parse_minecraft_text,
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

fn load_paradox_fonts() -> Option<FontRegistry> {
    let mut reg = FontRegistry::new();
    let font_dir = font_dir()?;
    for name in [
        "paradox-sans-regular.ttf",
        "paradox-sans-medium.ttf",
        "paradox-sans-semibold.ttf",
        "paradox-sans-bold.ttf",
        "custom.ttf",
    ] {
        let p = font_dir.join(name);
        if p.exists() {
            reg.add_font_file(&p)
                .unwrap_or_else(|e| panic!("failed to load {}: {e}", p.display()));
        }
    }
    assert!(!reg.is_empty(), "expected Paradox Sans in {}", font_dir.display());
    Some(reg)
}

fn load_multilingual_registry() -> Option<FontRegistry> {
    let mut reg = load_paradox_fonts()?;
    // Add system fonts if available on the host (Arabic, Emoji, CJK, Inter/Onest).
    for path in [
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf",
        "/usr/share/fonts/noto/NotoKufiArabic-Regular.ttf",
        "/usr/share/fonts/noto/NotoColorEmoji.ttf",
        "/usr/share/fonts/Onest-Regular.ttf",
        "/usr/share/fonts/Onest-Bold.ttf",
    ] {
        let p = PathBuf::from(path);
        if p.exists() {
            let _ = reg.add_font_file(&p);
        }
    }
    Some(reg)
}

#[test]
fn font_loading_rejects_corrupt_bytes_and_matches_css_weights() {
    let Some(mut reg) = load_paradox_fonts() else { return };
    assert!(reg.add_font_bytes(b"not a valid font".to_vec()).is_err());

    let chain_reg = reg.resolve_chain(
        &[FontFamily::named("Paradox Sans")],
        FontWeight::NORMAL,
        FontSlant::Normal,
        Default::default(),
    );
    let chain_bold = reg.resolve_chain(
        &[FontFamily::named("Paradox Sans")],
        FontWeight::BOLD,
        FontSlant::Normal,
        Default::default(),
    );
    assert!(!chain_reg.is_empty());
    assert!(!chain_bold.is_empty());
    let f_reg = reg.face(chain_reg[0]).unwrap();
    let f_bold = reg.face(chain_bold[0]).unwrap();
    assert!(
        f_bold.weight.value() >= f_reg.weight.value(),
        "bold match ({}) should be at least as heavy as regular ({})",
        f_bold.weight.value(),
        f_reg.weight.value()
    );
}

#[test]
fn harfbuzz_kerning_and_opentype_features_affect_layout() {
    let Some(reg) = load_paradox_fonts() else { return };
    let mut engine = TextEngine::new(reg).unwrap();

    let style_kern_on = TextStyle::new(24.0)
        .family("Paradox Sans")
        .feature(OpenTypeFeature::on(*b"kern"));
    let style_kern_off = TextStyle::new(24.0)
        .family("Paradox Sans")
        .feature(OpenTypeFeature::off(*b"kern"));

    let l_on = engine
        .layout_plain("AVATAR To Wa Yo", &style_kern_on, ParagraphOptions::default())
        .unwrap();
    let l_off = engine
        .layout_plain("AVATAR To Wa Yo", &style_kern_off, ParagraphOptions::default())
        .unwrap();

    assert!(l_on.width > 0.0 && l_off.width > 0.0);
    // Kerning should tighten pairs or keep them identical if the font has no GPOS kern table.
    assert!(l_on.width <= l_off.width + 0.01);
}

#[test]
fn small_text_hinting_keeps_stems_crisp_and_dense() {
    let Some(reg) = load_paradox_fonts() else { return };
    let mut engine = TextEngine::new(reg).unwrap();

    for size in [8.0f32, 9.0, 10.0, 11.0, 12.0, 14.0] {
        let style = TextStyle::new(size)
            .family("Paradox Sans")
            .color(Color::WHITE)
            .hinting(HintingMode::Slight);
        let layout = engine
            .layout_plain("Hello HUD 12345 Привет", &style, ParagraphOptions::default())
            .unwrap();
        let batch = engine
            .prepare(&layout, RenderTransform::default().origin(8.0, 8.0))
            .unwrap();
        assert!(!batch.glyphs.is_empty(), "size {size} emitted no glyphs");

        let mut surface = CpuSurface::new(320, 48, Color::rgb(16, 18, 24));
        surface.draw_batch(&engine, &batch);

        // Verify peak brightness on dark background stays sharp and never washed out.
        let max_luma = surface
            .pixels()
            .chunks_exact(4)
            .map(|p| p[0].max(p[1]).max(p[2]))
            .max()
            .unwrap_or(0);
        assert!(
            max_luma >= 210,
            "small text at {size}px looked washed out (peak luma = {max_luma})"
        );
    }
}

#[test]
fn lcd_subpixel_rendering_packs_into_rgba_atlas_and_blends() {
    let Some(reg) = load_paradox_fonts() else { return };
    let mut engine = TextEngine::new(reg).unwrap();

    let style = TextStyle::new(13.0)
        .family("Paradox Sans")
        .color(Color::rgb(20, 20, 24))
        .hinting(HintingMode::Lcd)
        .render_mode(RenderMode::SubpixelLcd(LcdLayout::Rgb));

    let layout = engine
        .layout_plain("Subpixel LCD Sharpness Test", &style, ParagraphOptions::default())
        .unwrap();
    let batch = engine
        .prepare(&layout, RenderTransform::default().origin(10.0, 10.0))
        .unwrap();

    assert!(!batch.glyphs.is_empty());
    assert!(
        batch
            .glyphs
            .iter()
            .all(|g| g.atlas_format() == AtlasFormat::Rgba8
                && g.kind() == GlyphShaderKind::SubpixelLcd)
    );
    // All LCD glyphs on page 0 collapse into 1 draw call.
    assert_eq!(batch.commands.len(), 1);

    let mut surface = CpuSurface::new(360, 48, Color::rgb(245, 247, 250));
    surface.draw_batch(&engine, &batch);
    let min_channel = surface
        .pixels()
        .chunks_exact(4)
        .map(|p| p[0].min(p[1]).min(p[2]))
        .min()
        .unwrap_or(255);
    assert!(min_channel < 40, "expected crisp dark ink on light surface");
}

#[test]
fn wrapping_alignment_ellipsis_hittest_and_selection_work_together() {
    let Some(reg) = load_paradox_fonts() else { return };
    let mut engine = TextEngine::new(reg).unwrap();
    let style = TextStyle::new(16.0).family("Paradox Sans");

    let text = "Paradox Client renders crisp browser-grade typography at high frame rates across every Minecraft screen.";
    let wrapped = engine
        .layout_plain(
            text,
            &style,
            ParagraphOptions::default()
                .max_width(220.0)
                .align(TextAlign::Justify)
                .wrap(WrapMode::WordOrChar),
        )
        .unwrap();

    assert!(wrapped.lines.len() >= 3);
    assert!(wrapped.width <= 221.0);

    // Ellipsis truncation at max_lines = 2.
    let truncated = engine
        .layout_plain(
            text,
            &style,
            ParagraphOptions::default()
                .max_width(220.0)
                .max_lines(2)
                .overflow(TextOverflow::Ellipsis),
        )
        .unwrap();
    assert_eq!(truncated.lines.len(), 2);
    assert!(truncated.lines[1].ellipsized);

    // Hit-test + caret + multi-line selection rects.
    let hit_start = wrapped.hit_test(1.0, 4.0);
    assert_eq!(hit_start.line_index, 0);
    assert_eq!(hit_start.byte_index, 0);

    let hit_line2 = wrapped.hit_test(40.0, wrapped.lines[1].y + 4.0);
    assert_eq!(hit_line2.line_index, 1);
    assert!(hit_line2.byte_index > 0);

    let caret = wrapped.cursor_rect(hit_line2.byte_index);
    assert!(caret.height > 10.0);

    let sels = wrapped.selection_rects(0, text.len());
    assert_eq!(sels.len(), wrapped.lines.len());
}

#[test]
fn bidi_arabic_and_mixed_scripts_reorder_visually() {
    let Some(reg) = load_multilingual_registry() else { return };
    let mut engine = TextEngine::new(reg).unwrap();
    let style = TextStyle::new(18.0);

    let text = "Hello مرحبا 2026";
    let layout = engine
        .layout_plain(
            text,
            &style,
            ParagraphOptions::default().direction(BaseDirection::Ltr),
        )
        .unwrap();

    assert_eq!(layout.lines.len(), 1);
    // Verify RTL glyphs exist in the line and visual X advances monotonically left-to-right.
    assert!(layout.glyphs.iter().any(|g| (g.bidi_level & 1) == 1));
    for pair in layout.glyphs.windows(2) {
        assert!(
            pair[1].x >= pair[0].x - 20.0,
            "visual glyph X positions should progress left-to-right"
        );
    }
}

#[test]
fn minecraft_legacy_and_hex_codes_parse_into_styled_spans() {
    let base = TextStyle::new(14.0).family("Paradox Sans");
    let input = "§6§l[MVP+] §bFix85§7: &#FF55AAHello §x§0§0§F§F§8§8World§r §nunderlined §mstruck";
    let rich = parse_minecraft_text(input, &base, true);

    assert_eq!(rich.text, "[MVP+] Fix85: Hello World underlined struck");
    assert!(rich.spans.len() >= 6);
    assert_eq!(rich.spans[0].style.color, Color::rgb(0xFF, 0xAA, 0x00));
    assert_eq!(rich.spans[0].style.weight, FontWeight::BOLD);
    assert!(rich.spans[0].style.shadow.is_some());

    // Check `&#FF55AA` span.
    let pink = rich
        .spans
        .iter()
        .find(|s| &rich.text[s.start..s.end] == "Hello ")
        .expect("expected pink Hello span");
    assert_eq!(pink.style.color, Color::rgb(0xFF, 0x55, 0xAA));

    // Check BungeeCord `§x§0§0§F§F§8§8` span.
    let mint = rich
        .spans
        .iter()
        .find(|s| &rich.text[s.start..s.end] == "World")
        .expect("expected mint World span");
    assert_eq!(mint.style.color, Color::rgb(0x00, 0xFF, 0x88));

    // Check underline & strikethrough spans.
    assert!(rich.spans.iter().any(|s| s.style.decoration.underline));
    assert!(rich.spans.iter().any(|s| s.style.decoration.strikethrough));
}

#[test]
fn incremental_dirty_rects_and_lru_eviction_stay_bounded_and_minimal() {
    let Some(reg) = load_paradox_fonts() else { return };
    // Deliberately tight 256x256 single-page atlas to exercise individual LRU slot eviction!
    let mut engine = TextEngine::with_config(
        reg,
        EngineConfig {
            alpha_atlas_size: 256,
            alpha_atlas_pages: 1,
            color_atlas_size: 256,
            color_atlas_pages: 1,
            glyph_cache_capacity: 64,
            shape_cache_capacity: 256,
            layout_cache_capacity: 128,
        },
    )
    .unwrap();

    let style = TextStyle::new(14.0).family("Paradox Sans");
    let layout = engine
        .layout_plain("Hello", &style, ParagraphOptions::default())
        .unwrap();
    let _batch = engine.prepare(&layout, RenderTransform::default()).unwrap();

    let uploads_first = engine.take_atlas_uploads();
    assert!(!uploads_first.is_empty());
    let first_bytes: usize = uploads_first.iter().map(|u| u.pixels.len()).sum();
    // Full 256x256 page is 65,536 bytes; 4 unique glyphs should upload only a tiny fraction!
    assert!(
        first_bytes < 4_096,
        "expected tiny incremental dirty rects, got {first_bytes} bytes"
    );

    // Warm frame emits ZERO uploads and hits caches.
    let mut reused_batch = TextBatch::with_capacity(64, 8);
    engine
        .prepare_into(&layout, RenderTransform::default(), &mut reused_batch)
        .unwrap();
    assert!(engine.take_atlas_uploads().is_empty());
    assert_eq!(reused_batch.commands.len(), 1);

    // Stress-test LRU eviction across many sizes & characters.
    for size in [12.0, 18.0, 26.0, 34.0, 44.0] {
        let s = TextStyle::new(size).family("Paradox Sans");
        let l = engine
            .layout_plain(
                "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyz",
                &s,
                ParagraphOptions::default(),
            )
            .unwrap();
        reused_batch.clear();
        engine
            .prepare_into(&l, RenderTransform::default(), &mut reused_batch)
            .unwrap();
    }

    let stats = engine.stats();
    assert!(stats.glyph_evictions > 0, "expected LRU evictions under tight capacity");
    assert!(stats.glyph_entries <= 64);
}

#[test]
fn clipping_and_effects_shadows_outlines_decorations_render_cleanly() {
    let Some(reg) = load_paradox_fonts() else { return };
    let mut engine = TextEngine::new(reg).unwrap();

    let style = TextStyle::new(20.0)
        .family("Paradox Sans")
        .color(Color::WHITE)
        .background(Color::rgba(40, 80, 160, 128))
        .decoration(TextDecoration {
            underline: true,
            overline: false,
            strikethrough: true,
            style: DecorationStyle::Wavy,
            color: Some(Color::rgb(255, 190, 60)),
            thickness_centipx: 150,
        })
        .shadow(TextShadow::soft(2.0, 2.0, 3.0, Color::rgba(0, 0, 0, 180)))
        .outline(TextOutline {
            width: 1.5,
            color: Color::rgb(12, 12, 16),
        });

    let layout = engine
        .layout_plain("Nametag + Shadow + Outline", &style, ParagraphOptions::default())
        .unwrap();

    let full_batch = engine
        .prepare(&layout, RenderTransform::default().origin(20.0, 20.0))
        .unwrap();
    // 3 glyph layers (shadow + outline + foreground); rects: bg, underline, strike and the shadow
    // each of the two lines casts, as in vanilla.
    assert!(full_batch.glyphs.len() >= 3 * 20);
    assert_eq!(full_batch.rects.len(), 5);

    // Clip to a narrow box and verify glyphs outside are dropped and partial glyphs stay within bounds.
    let clip = Rect::new(20.0, 20.0, 80.0, 32.0);
    let clipped_batch = engine
        .prepare(
            &layout,
            RenderTransform::default().origin(20.0, 20.0).clip(clip),
        )
        .unwrap();
    assert!(clipped_batch.glyphs.len() < full_batch.glyphs.len());
    for g in &clipped_batch.glyphs {
        assert!(g.x >= clip.x - 0.01);
        assert!(g.y >= clip.y - 0.01);
        assert!(g.x + g.width <= clip.x + clip.width + 0.01);
        assert!(g.y + g.height <= clip.y + clip.height + 0.01);
    }

    // Scale-ladder (non-pixel-snapped) mode for smooth 3D nametags.
    let anim_batch = engine
        .prepare(
            &layout,
            RenderTransform::default()
                .origin(20.0, 20.0)
                .scale(1.37)
                .pixel_snap(false),
        )
        .unwrap();
    assert!(!anim_batch.glyphs.is_empty());
}

#[test]
fn baseline_alignment_places_descenders_and_commas_below_x_height() {
    let Some(reg) = load_paradox_fonts() else { return };
    let mut engine = TextEngine::new(reg).unwrap();
    let style = TextStyle::new(24.0).family("Paradox Sans");

    // Measure vertical screen bounds of 'H' (cap), 'x' (x-height), 'p' (descender), ',' (baseline).
    let layout = engine
        .layout_plain("Hxp,", &style, ParagraphOptions::default())
        .unwrap();
    let batch = engine
        .prepare(&layout, RenderTransform::default().origin(10.0, 10.0))
        .unwrap();
    assert_eq!(batch.glyphs.len(), 4);

    let g_h = batch.glyphs[0];
    let g_x = batch.glyphs[1];
    let g_p = batch.glyphs[2];
    let g_comma = batch.glyphs[3];

    // 'H' top is higher (smaller Y) than 'x' top.
    assert!(g_h.y < g_x.y, "cap H top {} should be above lowercase x top {}", g_h.y, g_x.y);
    // 'x' and 'p' share x-height top within 2px.
    assert!(
        (g_x.y - g_p.y).abs() <= 2.0,
        "x top ({}) and p top ({}) must align on x-height",
        g_x.y,
        g_p.y
    );
    // 'p' bottom extends significantly below 'x' bottom (descender goes downward!).
    assert!(
        g_p.y + g_p.height > g_x.y + g_x.height + 2.0,
        "p descender bottom ({}) must extend below x baseline ({})",
        g_p.y + g_p.height,
        g_x.y + g_x.height
    );
    // ',' sits near the baseline, NOT floating at cap height!
    assert!(
        g_comma.y > g_x.y + g_x.height * 0.4,
        "comma top ({}) must sit near baseline, not near x-height ({})",
        g_comma.y,
        g_x.y
    );
}

#[test]
fn arabic_rtl_clusters_progress_right_to_left_without_double_reversal() {
    let Some(reg) = load_multilingual_registry() else { return };
    let mut engine = TextEngine::new(reg).unwrap();
    let style = TextStyle::new(20.0).families(vec![
        FontFamily::named("Noto Sans Arabic"),
        FontFamily::SansSerif,
    ]);

    let layout = engine
        .layout_plain("مرحبا", &style, ParagraphOptions::default())
        .unwrap();
    assert!(layout.is_rtl);
    assert!(layout.glyphs.len() >= 4);
    // In visual left-to-right order, the first logical Arabic letter ('م', byte 0)
    // must appear on the RIGHT (higher cluster_start on the left, byte 0 on the right).
    let leftmost = &layout.glyphs[0];
    let rightmost = layout.glyphs.last().unwrap();
    assert!(
        leftmost.cluster_start > rightmost.cluster_start,
        "visual leftmost glyph (cluster {}) must come logically AFTER rightmost glyph (cluster {}) in RTL",
        leftmost.cluster_start,
        rightmost.cluster_start
    );
}

#[test]
fn color_emoji_bitmap_sits_on_baseline_aligned_with_text() {
    let Some(reg) = load_multilingual_registry() else { return };
    if !reg.faces().iter().any(|f| f.has_color) {
        return;
    }
    let mut engine = TextEngine::new(reg).unwrap();
    let style = TextStyle::new(18.0).families(vec![
        FontFamily::named("Paradox Sans"),
        FontFamily::Emoji,
    ]);
    let layout = engine
        .layout_plain("Hi 🚀", &style, ParagraphOptions::default())
        .unwrap();
    let batch = engine
        .prepare(&layout, RenderTransform::default().origin(10.0, 20.0))
        .unwrap();
    let text_g = batch
        .glyphs
        .iter()
        .find(|g| g.kind() == GlyphShaderKind::AlphaMask)
        .expect("expected text glyph");
    let emoji_g = batch
        .glyphs
        .iter()
        .find(|g| g.kind() == GlyphShaderKind::ColorRgba)
        .expect("expected color emoji glyph");
    assert!(
        (emoji_g.y - text_g.y).abs() <= 6.0,
        "emoji top ({}) should sit near text cap top ({}), not below baseline",
        emoji_g.y,
        text_g.y
    );
}

