//! Visual typography showcase rendering a high-DPI PNG demonstrating:
//! - Dark vs Light theme perceptual stem darkening
//! - Razor-sharp small text ramp (8px..28px)
//! - Grayscale vs LCD Subpixel RGB rendering
//! - Multilingual BiDi (English, Russian, Arabic, Color Emoji)
//! - Minecraft `§`-formatted chat, crisp shadows and outlined name tags in UI fonts (game text itself goes through `paradox_text::mc`)
//! - Justified paragraph wrapping, ellipsis truncation, and wavy/dashed/solid decorations

use std::path::PathBuf;

use paradox_text::{
    BaseDirection, Color, CpuSurface, DecorationStyle, FontFamily, FontRegistry, FontSlant, FontWeight, HintingMode, LcdLayout,
    ParagraphOptions, RenderMode, RenderTransform, RichText,
    TextAlign, TextBatch, TextDecoration, TextEngine, TextOutline, TextOverflow, TextShadow,
    TextStyle, WrapMode,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent().unwrap();
    let assets_dir = repo_root.join("src/main/resources/assets/paradox");

    let mut reg = FontRegistry::new();
    for f in [
        "paradox-sans-regular.ttf",
        "paradox-sans-medium.ttf",
        "paradox-sans-semibold.ttf",
        "paradox-sans-bold.ttf",
    ] {
        let p = assets_dir.join("font").join(f);
        if p.exists() {
            reg.add_font_file(&p)?;
        }
    }
    for sys in [
        "/usr/share/fonts/Onest-Regular.ttf",
        "/usr/share/fonts/Onest-Medium.ttf",
        "/usr/share/fonts/Onest-SemiBold.ttf",
        "/usr/share/fonts/Onest-Bold.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf",
        "/usr/share/fonts/noto/NotoColorEmoji.ttf",
    ] {
        let p = PathBuf::from(sys);
        if p.exists() {
            let _ = reg.add_font_file(&p);
        }
    }

    let mut engine = TextEngine::new(reg)?;

    let mut surface = CpuSurface::new(1440, 960, Color::rgb(13, 15, 20));
    let mut batch = TextBatch::with_capacity(2048, 64);

    // Card backgrounds: Left = Dark Theme (Paradox UI), Right = Light Theme (Browser Paper)
    surface.fill_rect(24.0, 24.0, 684.0, 912.0, Color::rgb(20, 23, 30));
    surface.fill_rect(732.0, 24.0, 684.0, 912.0, Color::rgb(246, 247, 250));

    // Helper function to draw plain text quickly.
    fn draw(
        engine: &mut TextEngine,
        batch: &mut TextBatch,
        text: &str,
        style: &TextStyle,
        opts: ParagraphOptions,
        x: f32,
        y: f32,
    ) -> f32 {
        let layout = engine.layout_plain(text, style, opts).unwrap();
        engine
            .prepare_into(&layout, RenderTransform::default().origin(x, y), batch)
            .unwrap();
        layout.height
    }

    // --- LEFT PANEL: DARK THEME + MINECRAFT + SMALL TEXT SHARPNESS ---
    let h1 = TextStyle::new(26.0)
        .family("Paradox Sans")
        .weight(FontWeight::BOLD)
        .color(Color::rgb(242, 245, 252));
    draw(&mut engine, &mut batch, "paradox-text: Browser-Grade Engine", &h1, ParagraphOptions::default(), 48.0, 44.0);

    let sub = TextStyle::new(13.0)
        .family("Paradox Sans")
        .color(Color::rgb(148, 160, 184));
    draw(
        &mut engine,
        &mut batch,
        "HarfBuzz (harfrust) + Fontations hinting (skrifa) + subpixel AA + Minecraft resource packs",
        &sub,
        ParagraphOptions::default(),
        48.0,
        80.0,
    );

    // Small-size sharpness ladder (8px to 20px) on dark background.
    let mut y = 118.0;
    for px in [8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 20.0] {
        let s = TextStyle::new(px)
            .family("Paradox Sans")
            .color(Color::rgb(232, 236, 244))
            .hinting(HintingMode::Slight);
        let line = format!("{px:>2.0}px  FPS: 842  XYZ: 128.4 / 64.0 / -512.8  Привет Мир!  AVATAR fi fl");
        let h = draw(&mut engine, &mut batch, &line, &s, ParagraphOptions::default(), 48.0, y);
        y += h + 5.0;
    }

    // Minecraft Chat + Resource Pack Badges (`\u{E000}`, `\u{E001}`) + Crisp 1px Shadows!
    surface.fill_rect(48.0, 344.0, 636.0, 204.0, Color::rgb(12, 14, 19));
    let mc_base = TextStyle::new(15.0)
        .family("Paradox Sans")
        .color(Color::WHITE);
    let chat_lines = [
        "§6§l[Paradox+] §fFix85§7: §aЧёткий текст даже на 8-12px!",
        "§d§l[PLUS] §bAlex§7: &#FF77CCRGB hex §x§6§6§F§F§B§Bи BungeeCord цвета работают",
        "§8[14:22] §eSystem§7: §fПеренос длинных сообщений чата работает по стандарту §bUAX #14 §fи §nподчёркивания§r / §mзачёркивания§r",
        "§a✔ §fРесурспаки: §ebitmap§7, §espace (-shift)§7, §ettf§7, §eunihex§7, §ereference",
    ];
    let mut cy = 358.0;
    for line in chat_lines {
        let l = engine
            .layout_minecraft(
                line,
                &mc_base,
                true,
                ParagraphOptions::default().max_width(608.0),
            )
            .unwrap();
        engine
            .prepare_into(&l, RenderTransform::default().origin(62.0, cy), &mut batch)
            .unwrap();
        cy += l.height + 8.0;
    }

    // Outlined Minecraft Nametag over a bright sky swatch (proves crisp vector stroke legibility!).
    surface.fill_rect(48.0, 568.0, 636.0, 88.0, Color::rgb(112, 178, 245));
    let nametag_style = TextStyle::new(22.0)
        .family("Paradox Sans")
        .weight(FontWeight::BOLD)
        .color(Color::WHITE)
        .outline(TextOutline {
            width: 1.8,
            color: Color::rgba(14, 16, 22, 245),
        })
        .shadow(TextShadow::soft(0.0, 2.0, 3.0, Color::rgba(0, 0, 0, 140)));
    let nt = engine
        .layout_rich(
            RichText::plain("Fix85  [20 HP]", nametag_style),
            ParagraphOptions::default().align(TextAlign::Center).max_width(636.0),
        )
        .unwrap();
    engine
        .prepare_into(&nt, RenderTransform::default().origin(48.0, 594.0), &mut batch)
        .unwrap();

    // Multilingual BiDi + Emoji card on dark theme.
    surface.fill_rect(48.0, 676.0, 636.0, 236.0, Color::rgb(28, 32, 42));
    let multi_title = TextStyle::new(14.0)
        .family("Paradox Sans")
        .weight(FontWeight::SEMI_BOLD)
        .color(Color::rgb(138, 180, 248));
    draw(&mut engine, &mut batch, "Multilingual Shaping, Unicode BiDi (UAX #9) & Color Emoji", &multi_title, ParagraphOptions::default(), 64.0, 692.0);

    let multi_body = TextStyle::new(17.0)
        .families(vec![
            FontFamily::named("Onest"),
            FontFamily::named("Noto Sans"),
            FontFamily::named("Noto Sans Arabic"),
            FontFamily::Emoji,
        ])
        .color(Color::rgb(236, 240, 248));
    let multi_text = "English + Русский + العربية (مرحبا بالعالم 2026) 🚀🔥⚔️💎\nMixed BiDi: Player «محمد» joined the lobby with 120 FPS!";
    draw(
        &mut engine,
        &mut batch,
        multi_text,
        &multi_body,
        ParagraphOptions::default()
            .max_width(604.0)
            .direction(BaseDirection::Ltr),
        64.0,
        724.0,
    );

    // Rich inline spans + decorations + ellipsis truncation.
    let mut rich = RichText::new();
    rich.push("Decorations: ", TextStyle::new(15.0).family("Paradox Sans").color(Color::rgb(190, 200, 218)))
        .push(
            "Solid Underline",
            TextStyle::new(15.0)
                .family("Paradox Sans")
                .color(Color::rgb(110, 200, 255))
                .decoration(TextDecoration {
                    underline: true,
                    style: DecorationStyle::Solid,
                    ..Default::default()
                }),
        )
        .push("  ", TextStyle::new(15.0).family("Paradox Sans"))
        .push(
            "Wavy Warning",
            TextStyle::new(15.0)
                .family("Paradox Sans")
                .color(Color::rgb(255, 190, 90))
                .decoration(TextDecoration {
                    underline: true,
                    style: DecorationStyle::Wavy,
                    color: Some(Color::rgb(255, 100, 100)),
                    ..Default::default()
                }),
        )
        .push("  ", TextStyle::new(15.0).family("Paradox Sans"))
        .push(
            "Strikethrough",
            TextStyle::new(15.0)
                .family("Paradox Sans")
                .color(Color::rgb(150, 160, 175))
                .decoration(TextDecoration {
                    strikethrough: true,
                    style: DecorationStyle::Solid,
                    ..Default::default()
                }),
        );
    let dec_layout = engine.layout_rich(rich, ParagraphOptions::default()).unwrap();
    engine
        .prepare_into(&dec_layout, RenderTransform::default().origin(64.0, 814.0), &mut batch)
        .unwrap();

    let ell_style = TextStyle::new(14.0)
        .family("Paradox Sans")
        .color(Color::rgb(180, 190, 210));
    draw(
        &mut engine,
        &mut batch,
        "Ellipsis test: this long description automatically wraps and truncates cleanly at exactly two lines with an ellipsis glyph at the end so cards never overflow their bounding container in tight UI layouts.",
        &ell_style,
        ParagraphOptions::default()
            .max_width(480.0)
            .max_lines(2)
            .overflow(TextOverflow::Ellipsis),
        64.0,
        850.0,
    );

    // --- RIGHT PANEL: LIGHT THEME + LCD SUBPIXEL + WEIGHTS + JUSTIFIED PARAGRAPH ---
    let light_h1 = TextStyle::new(26.0)
        .family("Paradox Sans")
        .weight(FontWeight::BOLD)
        .color(Color::rgb(18, 22, 30))
        .hinting(HintingMode::Lcd)
        .render_mode(RenderMode::SubpixelLcd(LcdLayout::Rgb));
    draw(&mut engine, &mut batch, "Light Theme & Subpixel LCD RGB", &light_h1, ParagraphOptions::default(), 756.0, 44.0);

    let light_sub = TextStyle::new(13.0)
        .family("Paradox Sans")
        .color(Color::rgb(90, 102, 120))
        .hinting(HintingMode::Lcd)
        .render_mode(RenderMode::SubpixelLcd(LcdLayout::Rgb));
    draw(
        &mut engine,
        &mut batch,
        "5-tap FreeType FIR filter + linear-light per-channel sRGB compositing (no color fringing)",
        &light_sub,
        ParagraphOptions::default(),
        756.0,
        80.0,
    );

    // Grayscale vs LCD Subpixel comparison at small UI sizes (10..15px).
    let mut ly = 122.0;
    for (label, mode, hint) in [
        ("Grayscale Slight (10-14px)", RenderMode::Grayscale, HintingMode::Slight),
        ("Subpixel LCD RGB (10-14px)", RenderMode::SubpixelLcd(LcdLayout::Rgb), HintingMode::Lcd),
    ] {
        let lbl = TextStyle::new(13.0)
            .family("Paradox Sans")
            .weight(FontWeight::SEMI_BOLD)
            .color(Color::rgb(46, 98, 210));
        draw(&mut engine, &mut batch, label, &lbl, ParagraphOptions::default(), 756.0, ly);
        ly += 22.0;

        for px in [10.0, 11.0, 12.0, 14.0] {
            let s = TextStyle::new(px)
                .family("Paradox Sans")
                .color(Color::rgb(22, 25, 32))
                .hinting(hint)
                .render_mode(mode);
            let txt = format!("{px:.0}px  The quick brown fox jumps over 12345 lazy dogs. Съешь ещё этих мягких булок!");
            let h = draw(&mut engine, &mut batch, &txt, &s, ParagraphOptions::default(), 756.0, ly);
            ly += h + 4.0;
        }
        ly += 16.0;
    }

    // Weight & Slant showcase.
    let weights_hdr = TextStyle::new(14.0)
        .family("Paradox Sans")
        .weight(FontWeight::BOLD)
        .color(Color::rgb(30, 36, 48));
    draw(&mut engine, &mut batch, "Weights, Synthetic Oblique & Justified Editorial Layout", &weights_hdr, ParagraphOptions::default(), 756.0, 392.0);

    let mut wy = 422.0;
    for (name, w, slant) in [
        ("Regular 400", FontWeight::NORMAL, FontSlant::Normal),
        ("Medium 500", FontWeight::MEDIUM, FontSlant::Normal),
        ("SemiBold 600", FontWeight::SEMI_BOLD, FontSlant::Normal),
        ("Bold 700", FontWeight::BOLD, FontSlant::Normal),
        ("Italic (14 deg oblique)", FontWeight::NORMAL, FontSlant::Italic),
    ] {
        let s = TextStyle::new(17.0)
            .family("Paradox Sans")
            .weight(w)
            .slant(slant)
            .color(Color::rgb(24, 28, 36))
            .hinting(HintingMode::Lcd)
            .render_mode(RenderMode::SubpixelLcd(LcdLayout::Rgb));
        let h = draw(
            &mut engine,
            &mut batch,
            &format!("{name}: Typography, kerning AV To Wa, numbers 0123456789"),
            &s,
            ParagraphOptions::default(),
            756.0,
            wy,
        );
        wy += h + 6.0;
    }

    // Justified multi-line editorial paragraph (browser quality).
    surface.fill_rect(756.0, 586.0, 636.0, 326.0, Color::rgb(255, 255, 255));
    let para_style = TextStyle::new(15.0)
        .family("Paradox Sans")
        .color(Color::rgb(28, 32, 40))
        .hinting(HintingMode::Lcd)
        .render_mode(RenderMode::SubpixelLcd(LcdLayout::Rgb));
    let para = "Unlike Minecraft's legacy glyph renderer, paradox-text shapes every run through HarfBuzz (harfrust), snaps horizontal stems cleanly via Google Fontations (skrifa) while preserving exact linear horizontal kerning, positions glyphs at four subpixel phases per pixel, and packs all grayscale masks into an R8 atlas while color emoji, LCD masks, and resource-pack icons share a dedicated RGBA8 atlas.\n\nEach frame emits flat #[repr(C)] GlyphInstance buffers sorted into minimal GPU draw calls, and incremental dirty-rect tracking uploads only the few hundred bytes of newly rasterized glyphs rather than copying entire megabyte texture pages.";
    draw(
        &mut engine,
        &mut batch,
        para,
        &para_style,
        ParagraphOptions::default()
            .max_width(596.0)
            .align(TextAlign::Justify)
            .wrap(WrapMode::WordOrChar),
        776.0,
        608.0,
    );

    surface.draw_batch(&engine, &batch);

    let out_path = manifest_dir.join("target/paradox_text_showcase.png");
    std::fs::create_dir_all(out_path.parent().unwrap())?;
    surface.save_png(&out_path)?;

    let uploads = engine.take_atlas_uploads();
    let upload_bytes: usize = uploads.iter().map(|u| u.pixels.len()).sum();
    let stats = engine.stats();
    println!("Saved visual showcase to {}", out_path.display());
    println!(
        "Glyphs emitted: {}, Rects: {}, GPU draw calls: {}",
        batch.glyphs.len(),
        batch.rects.len(),
        batch.commands.len()
    );
    println!(
        "Incremental atlas uploads: {} patches ({:.1} KiB total across Alpha8 {}p + Rgba8 {}p)",
        uploads.len(),
        upload_bytes as f64 / 1024.0,
        stats.alpha_atlas.pages,
        stats.color_atlas.pages,
    );
    println!(
        "Cache stats: layout hits/misses={}/{}, shape hits/misses={}/{}, glyph hits/misses={}/{}",
        stats.layout_hits,
        stats.layout_misses,
        stats.shape_hits,
        stats.shape_misses,
        stats.glyph_hits,
        stats.glyph_misses,
    );

    Ok(())
}
