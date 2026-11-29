//! Criterion performance benchmarks for `paradox-text`.

use std::hint::black_box;
use std::path::PathBuf;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use paradox_text::{
    Color, FontRegistry, HintingMode, LcdLayout, ParagraphOptions, RenderMode, RenderTransform,
    TextBatch, TextEngine, TextOutline, TextShadow, TextStyle,
};

fn build_engine() -> TextEngine {
    // Paradox Sans is not redistributable: PARADOX_TEST_FONTS, or the Paradox Client checkout
    // this crate is vendored into.
    let font_dir = std::env::var_os("PARADOX_TEST_FONTS").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../src/main/resources/assets/paradox/font")
    });
    assert!(font_dir.join("paradox-sans-regular.ttf").exists(), "text_bench needs Paradox Sans: set PARADOX_TEST_FONTS");
    let mut reg = FontRegistry::new();
    for name in [
        "paradox-sans-regular.ttf",
        "paradox-sans-bold.ttf",
    ] {
        let p = font_dir.join(name);
        if p.exists() {
            reg.add_font_file(&p).unwrap();
        }
    }
    TextEngine::new(reg).unwrap()
}

fn bench_text_pipeline(c: &mut Criterion) {
    let style_ui = TextStyle::new(14.0).family("Paradox Sans");
    let style_lcd = TextStyle::new(14.0)
        .family("Paradox Sans")
        .hinting(HintingMode::Lcd)
        .render_mode(RenderMode::SubpixelLcd(LcdLayout::Rgb));

    // 1. Warm cached HUD label layout + zero-alloc batch prepare (steady-state frame!).
    {
        let mut engine = build_engine();
        let text = "Paradox Client 1.21.11 | 842 FPS | 14 ms";
        let layout = engine
            .layout_plain(text, &style_ui, ParagraphOptions::default())
            .unwrap();
        let mut batch = TextBatch::with_capacity(256, 16);
        engine
            .prepare_into(&layout, RenderTransform::default(), &mut batch)
            .unwrap();

        let mut group = c.benchmark_group("steady_state_frame");
        group.throughput(Throughput::Elements(batch.glyphs.len() as u64));
        group.bench_function("warm_layout_and_prepare_into", |b| {
            b.iter(|| {
                let l = engine
                    .layout_plain(black_box(text), &style_ui, ParagraphOptions::default())
                    .unwrap();
                batch.clear();
                engine
                    .prepare_into(&l, RenderTransform::default(), &mut batch)
                    .unwrap();
                black_box(batch.glyphs.len())
            })
        });
        group.finish();
    }

    // 2. Dynamic HUD counter churn (text changes EVERY single frame: FPS/coords!).
    {
        let mut engine = build_engine();
        let mut batch = TextBatch::with_capacity(256, 16);
        // Warm up digit glyphs in atlas.
        for d in 0..10 {
            let s = format!("FPS: {d}{d}{d}  XYZ: {d}42.5 / 64.0 / -{d}12.3");
            let l = engine
                .layout_plain(&s, &style_ui, ParagraphOptions::default())
                .unwrap();
            batch.clear();
            engine
                .prepare_into(&l, RenderTransform::default(), &mut batch)
                .unwrap();
        }
        let mut frame = 0u32;
        c.bench_function("dynamic_hud_counter_per_frame", |b| {
            b.iter(|| {
                frame = frame.wrapping_add(1);
                let fps = 200 + (frame % 700);
                let x = 100 + (frame % 400);
                let text = format!("FPS: {fps}  XYZ: {x}.5 / 64.0 / -512.3");
                let l = engine
                    .layout_plain(black_box(&text), &style_ui, ParagraphOptions::default())
                    .unwrap();
                batch.clear();
                engine
                    .prepare_into(&l, RenderTransform::default(), &mut batch)
                    .unwrap();
                black_box(batch.glyphs.len())
            })
        });
    }

    // 3. Full Minecraft Chat Screen (25 styled `§`-formatted lines with crisp drop shadows!).
    {
        let mut engine = build_engine();
        let lines: Vec<String> = (0..25)
            .map(|i| {
                format!(
                    "§6§l[MVP+] §bPlayer{i}§7: §fThis is a realistic Minecraft chat message #{i} with §aColors§f and §e12345!"
                )
            })
            .collect();
        let opts = ParagraphOptions::default().max_width(480.0);
        let mut batch = TextBatch::with_capacity(4096, 128);
        // Pre-warm all 25 chat lines.
        for (idx, line) in lines.iter().enumerate() {
            let l = engine
                .layout_minecraft(line, &style_ui, true, opts)
                .unwrap();
            engine
                .prepare_into(
                    &l,
                    RenderTransform::default().origin(10.0, idx as f32 * 20.0),
                    &mut batch,
                )
                .unwrap();
        }
        let total_glyphs = batch.glyphs.len();

        let mut group = c.benchmark_group("minecraft_chat_25_lines");
        group.throughput(Throughput::Elements(total_glyphs as u64));
        group.bench_function("warm_frame_all_25_lines", |b| {
            b.iter(|| {
                batch.clear();
                for (idx, line) in lines.iter().enumerate() {
                    let l = engine
                        .layout_minecraft(black_box(line), &style_ui, true, opts)
                        .unwrap();
                    engine
                        .prepare_into(
                            &l,
                            RenderTransform::default().origin(10.0, idx as f32 * 20.0),
                            &mut batch,
                        )
                        .unwrap();
                }
                black_box((batch.glyphs.len(), batch.commands.len()))
            })
        });
        group.finish();
    }

    // 4. Cold paragraph shaping + wrapping (cache cleared every iteration).
    {
        let mut engine = build_engine();
        let para = "Paradox Client replaces Minecraft's slow per-character glyph pipeline with a HarfBuzz + Fontations text engine delivering browser-sharp typography, subpixel positioning, resource-pack support, and single-draw-call GPU batching across every screen.";
        let opts = ParagraphOptions::default().max_width(420.0);

        c.bench_function("cold_paragraph_shape_and_wrap_240_chars", |b| {
            b.iter(|| {
                engine.clear_caches();
                let l = engine
                    .layout_plain(black_box(para), &style_ui, opts)
                    .unwrap();
                black_box(l.lines.len())
            })
        });
    }

    // 5. Cold rasterization + atlas packing: Grayscale vs LCD Subpixel vs Vector Outline + Shadow.
    {
        let sample = "The quick brown fox jumps over 0123456789 lazy dogs! Привет Мир!";
        let style_fx = TextStyle::new(16.0)
            .family("Paradox Sans")
            .outline(TextOutline {
                width: 1.5,
                color: Color::BLACK,
            })
            .shadow(TextShadow::soft(1.0, 2.0, 2.0, Color::rgba(0, 0, 0, 160)));

        let mut engine = build_engine();
        let mut batch = TextBatch::with_capacity(512, 16);

        let mut group = c.benchmark_group("cold_rasterize_64_chars");
        group.bench_function("grayscale_slight_hinted", |b| {
            b.iter(|| {
                engine.clear_caches();
                batch.clear();
                let l = engine
                    .layout_plain(sample, &style_ui, ParagraphOptions::default())
                    .unwrap();
                engine
                    .prepare_into(&l, RenderTransform::default(), &mut batch)
                    .unwrap();
                black_box(engine.take_atlas_uploads().len())
            })
        });
        group.bench_function("lcd_subpixel_fir_5tap", |b| {
            b.iter(|| {
                engine.clear_caches();
                batch.clear();
                let l = engine
                    .layout_plain(sample, &style_lcd, ParagraphOptions::default())
                    .unwrap();
                engine
                    .prepare_into(&l, RenderTransform::default(), &mut batch)
                    .unwrap();
                black_box(engine.take_atlas_uploads().len())
            })
        });
        group.bench_function("vector_outline_and_blurred_shadow", |b| {
            b.iter(|| {
                engine.clear_caches();
                batch.clear();
                let l = engine
                    .layout_plain(sample, &style_fx, ParagraphOptions::default())
                    .unwrap();
                engine
                    .prepare_into(&l, RenderTransform::default(), &mut batch)
                    .unwrap();
                black_box(engine.take_atlas_uploads().len())
            })
        });
        group.finish();
    }
}

criterion_group!(benches, bench_text_pipeline);
criterion_main!(benches);
