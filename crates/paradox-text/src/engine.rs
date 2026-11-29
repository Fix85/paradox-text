//! High-level [`TextEngine`] tying together font matching, resource-pack provider stacks,
//! HarfBuzz shaping, two-tier caching, hinted/subpixel rasterization, dual-format 2D atlases,
//! LRU glyph eviction, and zero-allocation batched draw-list preparation.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHasher};

use crate::atlas::{AtlasFormat, AtlasPool, AtlasPoolStats, AtlasRegion, AtlasUpload};
use crate::batch::{
    FilterMode, GlyphInstance, GlyphShaderKind, RectInstance, RenderTransform, TextBatch, clip_glyph,
    clip_rect,
};
use crate::error::TextError;
use crate::font::{FontId, FontRegistry};
use crate::layout::{DecorationLayer, LayoutDecoration, PlacedGlyph, Rect, TextLayout};
use crate::minecraft::parse_minecraft_text;
use crate::raster::{GlyphContent, GlyphRasterizer, Polarity, SUBPIXEL_BINS};
use crate::shaper::{GlyphSource, TextShaper};
use crate::style::{
    Color, DecorationStyle, HintingMode, ParagraphOptions, RenderMode, RichText, TextStyle,
};

/// Scale-ladder raster sizes used when `pixel_snap == false` (animations & 3D world nametags)
/// so smoothly scaling text never thrashes the glyph atlas.
const SCALE_LADDER: [f32; 6] = [12.0, 24.0, 36.0, 48.0, 96.0, 192.0];

/// Configuration for [`TextEngine`].
#[derive(Clone, Copy, Debug)]
pub struct EngineConfig {
    /// Side length in pixels for Alpha8 atlas pages (power of two in `[256, 4096]`).
    pub alpha_atlas_size: u16,
    /// Maximum Alpha8 atlas pages.
    pub alpha_atlas_pages: usize,
    /// Side length in pixels for Rgba8 (color emoji, LCD subpixel, bitmap icons) atlas pages.
    pub color_atlas_size: u16,
    /// Maximum Rgba8 atlas pages.
    pub color_atlas_pages: usize,
    /// Maximum cached rasterized glyph entries before LRU eviction frees old slots.
    pub glyph_cache_capacity: usize,
    /// Maximum cached shaped HarfBuzz word/run entries.
    pub shape_cache_capacity: usize,
    /// Maximum cached full paragraph layouts.
    pub layout_cache_capacity: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            alpha_atlas_size: 1024,
            alpha_atlas_pages: 4,
            color_atlas_size: 1024,
            color_atlas_pages: 4,
            glyph_cache_capacity: 16_384,
            shape_cache_capacity: 8_192,
            layout_cache_capacity: 2_048,
        }
    }
}

/// Builder for [`TextEngine`].
#[derive(Clone, Debug, Default)]
pub struct TextEngineBuilder {
    config: EngineConfig,
}

impl TextEngineBuilder {
    /// Creates a builder with default capacities.
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the full configuration.
    pub const fn config(mut self, config: EngineConfig) -> Self {
        self.config = config;
        self
    }

    /// Sets Alpha8 atlas page side length and page cap.
    pub const fn alpha_atlas(mut self, size: u16, max_pages: usize) -> Self {
        self.config.alpha_atlas_size = size;
        self.config.alpha_atlas_pages = max_pages;
        self
    }

    /// Sets Rgba8 (color/LCD/icon) atlas page side length and page cap.
    pub const fn color_atlas(mut self, size: u16, max_pages: usize) -> Self {
        self.config.color_atlas_size = size;
        self.config.color_atlas_pages = max_pages;
        self
    }

    /// Sets rasterized glyph cache capacity.
    pub const fn glyph_cache_capacity(mut self, cap: usize) -> Self {
        self.config.glyph_cache_capacity = cap;
        self
    }

    /// Sets shaped run cache capacity.
    pub const fn shape_cache_capacity(mut self, cap: usize) -> Self {
        self.config.shape_cache_capacity = cap;
        self
    }

    /// Sets paragraph layout cache capacity.
    pub const fn layout_cache_capacity(mut self, cap: usize) -> Self {
        self.config.layout_cache_capacity = cap;
        self
    }

    /// Builds a [`TextEngine`] owning `registry`.
    pub fn build(self, registry: FontRegistry) -> Result<TextEngine, TextError> {
        TextEngine::with_config(registry, self.config)
    }
}

/// Runtime telemetry snapshot for profiling and diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EngineStats {
    /// Paragraph layout cache hits.
    pub layout_hits: u64,
    /// Paragraph layout cache misses.
    pub layout_misses: u64,
    /// Live entries in the paragraph layout cache.
    pub layout_entries: usize,
    /// HarfBuzz run cache hits.
    pub shape_hits: u64,
    /// HarfBuzz run cache misses.
    pub shape_misses: u64,
    /// Live entries in the shape cache.
    pub shape_entries: usize,
    /// Rasterized glyph atlas hits.
    pub glyph_hits: u64,
    /// Rasterized glyph atlas misses.
    pub glyph_misses: u64,
    /// Total glyphs evicted by LRU.
    pub glyph_evictions: u64,
    /// Live cached glyph entries.
    pub glyph_entries: usize,
    /// Alpha8 atlas pool utilization.
    pub alpha_atlas: AtlasPoolStats,
    /// Rgba8 atlas pool utilization.
    pub color_atlas: AtlasPoolStats,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct LayoutCacheKey {
    font_gen: u64,
    rich: RichText,
    options: ParagraphOptions,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct McLayoutCacheKey {
    font_gen: u64,
    mc_text: String,
    base_style: TextStyle,
    auto_shadow: bool,
    options: ParagraphOptions,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum GlyphCacheKey {
    Font {
        font_gen: u64,
        font_id: FontId,
        glyph_id: u32,
        /// Physical pixel size quantized to 1/4 px.
        px_q: u32,
        variations_hash: u64,
        subpixel_bin: u8,
        hinting: HintingMode,
        render_mode: RenderMode,
        polarity: Polarity,
        synthetic_bold: bool,
        slant_q: i16,
        /// Stroke width quantized to 1/4 px (`0` = fill).
        stroke_q: u16,
        /// Blur radius quantized to 1/2 px (`0` = crisp).
        blur_q: u16,
    },
}

#[derive(Clone, Copy, Debug)]
struct CachedGlyph {
    region: Option<AtlasRegion>,
    content: GlyphContent,
    left: i32,
    top: i32,
    last_used: u64,
}

/// Complete text layout, shaping, rasterization, and GPU atlas engine.
pub struct TextEngine {
    registry: FontRegistry,
    shaper: TextShaper,
    rasterizer: GlyphRasterizer,
    alpha_atlas: AtlasPool,
    color_atlas: AtlasPool,
    glyph_cache: FxHashMap<GlyphCacheKey, CachedGlyph>,
    glyph_cache_capacity: usize,
    clock: u64,
    glyph_hits: u64,
    glyph_misses: u64,
    glyph_evictions: u64,
    atlas_epoch: u64,
    layout_hot: FxHashMap<LayoutCacheKey, Arc<TextLayout>>,
    layout_cold: FxHashMap<LayoutCacheKey, Arc<TextLayout>>,
    mc_layout_hot: FxHashMap<McLayoutCacheKey, Arc<TextLayout>>,
    mc_layout_cold: FxHashMap<McLayoutCacheKey, Arc<TextLayout>>,
    layout_cache_capacity: usize,
    layout_hits: u64,
    layout_misses: u64,
}

impl TextEngine {
    /// Creates a new engine with default capacities.
    pub fn new(registry: FontRegistry) -> Result<Self, TextError> {
        Self::with_config(registry, EngineConfig::default())
    }

    /// Creates a new engine with explicit capacities.
    pub fn with_config(registry: FontRegistry, config: EngineConfig) -> Result<Self, TextError> {
        if config.glyph_cache_capacity == 0
            || config.shape_cache_capacity == 0
            || config.layout_cache_capacity == 0
        {
            return Err(TextError::InvalidConfig(
                "cache capacities must be at least 1",
            ));
        }
        let alpha_atlas = AtlasPool::new(
            AtlasFormat::Alpha8,
            config.alpha_atlas_size,
            config.alpha_atlas_pages,
        )?;
        let color_atlas = AtlasPool::new(
            AtlasFormat::Rgba8,
            config.color_atlas_size,
            config.color_atlas_pages,
        )?;
        Ok(Self {
            registry,
            shaper: TextShaper::new(config.shape_cache_capacity),
            rasterizer: GlyphRasterizer::default(),
            alpha_atlas,
            color_atlas,
            glyph_cache: FxHashMap::default(),
            glyph_cache_capacity: config.glyph_cache_capacity,
            clock: 0,
            glyph_hits: 0,
            glyph_misses: 0,
            glyph_evictions: 0,
            atlas_epoch: 0,
            layout_hot: FxHashMap::default(),
            layout_cold: FxHashMap::default(),
            mc_layout_hot: FxHashMap::default(),
            mc_layout_cold: FxHashMap::default(),
            layout_cache_capacity: config.layout_cache_capacity,
            layout_hits: 0,
            layout_misses: 0,
        })
    }

    /// Read-only access to the font registry.
    #[inline]
    pub fn fonts(&self) -> &FontRegistry {
        &self.registry
    }

    /// Mutable access to the font registry (automatically invalidates caches if generation changes).
    #[inline]
    pub fn fonts_mut(&mut self) -> &mut FontRegistry {
        &mut self.registry
    }

    /// Lays out a plain string with a single style.
    pub fn layout_plain(
        &mut self,
        text: &str,
        style: &TextStyle,
        options: ParagraphOptions,
    ) -> Result<Arc<TextLayout>, TextError> {
        let rich = RichText::plain(text, style.clone());
        self.layout_rich(rich, options)
    }

    /// Lays out a Minecraft `§`-formatted string (with optional crisp 1px drop shadow).
    ///
    /// Cached directly by raw Minecraft string so warm frames skip `§`-parsing and span allocation.
    pub fn layout_minecraft(
        &mut self,
        mc_text: &str,
        base_style: &TextStyle,
        auto_shadow: bool,
        options: ParagraphOptions,
    ) -> Result<Arc<TextLayout>, TextError> {
        let mc_key = McLayoutCacheKey {
            font_gen: self.registry.generation(),
            mc_text: mc_text.to_owned(),
            base_style: base_style.clone(),
            auto_shadow,
            options,
        };
        if let Some(hit) = self.mc_layout_hot.get(&mc_key) {
            self.layout_hits += 1;
            return Ok(Arc::clone(hit));
        }
        if let Some(hit) = self.mc_layout_cold.remove(&mc_key) {
            self.layout_hits += 1;
            let arc = Arc::clone(&hit);
            self.insert_mc_layout_cache(mc_key, hit);
            return Ok(arc);
        }

        let rich = parse_minecraft_text(mc_text, base_style, auto_shadow);
        let computed = self.layout_internal(rich, options)?;
        self.insert_mc_layout_cache(mc_key, Arc::clone(&computed));
        Ok(computed)
    }

    fn insert_mc_layout_cache(&mut self, key: McLayoutCacheKey, val: Arc<TextLayout>) {
        if self.mc_layout_hot.len() >= self.layout_cache_capacity {
            std::mem::swap(&mut self.mc_layout_hot, &mut self.mc_layout_cold);
            self.mc_layout_hot.clear();
        }
        self.mc_layout_hot.insert(key, val);
    }

    /// Lays out a multi-span [`RichText`] paragraph.
    pub fn layout_rich(
        &mut self,
        rich: RichText,
        options: ParagraphOptions,
    ) -> Result<Arc<TextLayout>, TextError> {
        self.layout_internal(rich, options)
    }

    fn layout_internal(
        &mut self,
        rich: RichText,
        options: ParagraphOptions,
    ) -> Result<Arc<TextLayout>, TextError> {
        if self.registry.is_empty() {
            return Err(TextError::NoFontsLoaded);
        }
        if !options.scale_factor.is_finite() || options.scale_factor <= 0.0 {
            return Err(TextError::InvalidMetric("scale_factor must be finite and > 0"));
        }
        if let Some(mw) = options.max_width {
            if !mw.is_finite() || mw < 0.0 {
                return Err(TextError::InvalidMetric("max_width must be finite and >= 0"));
            }
        }
        for s in &rich.spans {
            if !s.style.font_size.is_finite() || s.style.font_size <= 0.0 {
                return Err(TextError::InvalidMetric("font_size must be finite and > 0"));
            }
        }

        let key = LayoutCacheKey {
            font_gen: self.registry.generation(),
            rich,
            options,
        };

        if let Some(hit) = self.layout_hot.get(&key) {
            self.layout_hits += 1;
            return Ok(Arc::clone(hit));
        }
        if let Some(hit) = self.layout_cold.remove(&key) {
            self.layout_hits += 1;
            let arc = Arc::clone(&hit);
            self.insert_layout_cache(key, hit);
            return Ok(arc);
        }

        self.layout_misses += 1;
        let rich_arc = Arc::new(key.rich.clone());
        let computed = Arc::new(TextLayout::compute(
            &self.registry,
            &mut self.shaper,
            rich_arc,
            options,
        ));
        self.insert_layout_cache(key, Arc::clone(&computed));
        Ok(computed)
    }

    fn insert_layout_cache(&mut self, key: LayoutCacheKey, val: Arc<TextLayout>) {
        if self.layout_hot.len() >= self.layout_cache_capacity {
            std::mem::swap(&mut self.layout_hot, &mut self.layout_cold);
            self.layout_hot.clear();
        }
        self.layout_hot.insert(key, val);
    }

    /// Prepares a standalone [`TextBatch`] for `layout`.
    pub fn prepare(
        &mut self,
        layout: &TextLayout,
        transform: RenderTransform,
    ) -> Result<TextBatch, TextError> {
        let mut batch = TextBatch::with_capacity(layout.glyphs.len(), layout.decorations.len());
        self.prepare_into(layout, transform, &mut batch)?;
        Ok(batch)
    }

    /// Appends prepared glyph & decoration quads into a reusable [`TextBatch`] (zero-alloc on warm frames).
    ///
    /// Emits passes in strict visual Z-order:
    /// 1. Span backgrounds & below-glyph decorations
    /// 2. Drop shadows (crisp or Gaussian blurred)
    /// 3. Vector outlines (for Minecraft nametags & HUD legibility)
    /// 4. Foreground glyphs (hinted grayscale, LCD subpixel, color emoji, and Minecraft bitmaps)
    /// 5. Above-glyph decorations (strikethrough)
    pub fn prepare_into(
        &mut self,
        layout: &TextLayout,
        transform: RenderTransform,
        batch: &mut TextBatch,
    ) -> Result<(), TextError> {
        if !transform.scale.is_finite() || transform.scale <= 0.0 {
            return Err(TextError::InvalidMetric("transform scale must be finite and > 0"));
        }
        if transform.opacity <= 0.0 {
            return Ok(());
        }

        let total_scale = layout.options.scale_factor * transform.scale;
        let ox = transform.origin[0];
        let oy = transform.origin[1];

        // 1. Decorations & backgrounds. An underline or strikethrough casts the same shadow as a glyph.
        let mut dec_shadows: Vec<LayoutDecoration> = Vec::new();
        for dec in &layout.decorations {
            if dec.layer != DecorationLayer::Background {
                if let Some(shadow) = layout.rich.spans.get(dec.span_index).and_then(|s| s.style.shadow) {
                    let mut sh = *dec;
                    sh.color = shadow.color;
                    sh.rect.x += shadow.offset_x;
                    sh.rect.y += shadow.offset_y;
                    dec_shadows.push(sh);
                }
            }
        }
        for dec in dec_shadows.iter().chain(layout.decorations.iter()) {
            let color = dec.color.mul_alpha(transform.opacity);
            if color.a == 0 {
                continue;
            }
            let mut rx = ox + dec.rect.x * total_scale;
            let mut ry = oy + dec.rect.y * total_scale;
            let rw = dec.rect.width * total_scale;
            let mut rh = (dec.rect.height * total_scale).max(1.0);
            if transform.pixel_snap {
                rx = rx.round();
                ry = ry.round();
                rh = rh.round().max(1.0);
            }
            let inst = RectInstance {
                x: rx,
                y: ry,
                width: rw,
                height: rh,
                color_rgba: color.to_rgba_u32(),
                layer: dec.layer as u8,
                style: match dec.style {
                    DecorationStyle::Solid => 0,
                    DecorationStyle::Dashed => 1,
                    DecorationStyle::Dotted => 2,
                    DecorationStyle::Wavy => 3,
                },
                _pad: [0; 2],
            };
            if let Some(clip) = transform.clip {
                if let Some(clipped) = clip_rect(inst, clip) {
                    batch.push_rect(clipped);
                }
            } else {
                batch.push_rect(inst);
            }
        }

        // Check whether any span uses shadow or outline to skip empty passes instantly.
        let has_shadows = layout.rich.spans.iter().any(|s| s.style.shadow.is_some());
        let has_outlines = layout.rich.spans.iter().any(|s| s.style.outline.is_some());

        // 2. Shadow pass.
        if has_shadows {
            let start = batch.glyphs.len();
            for placed in &layout.glyphs {
                let Some(span) = layout.rich.spans.get(placed.span_index) else {
                    continue;
                };
                let Some(shadow) = span.style.shadow else {
                    continue;
                };
                let color = shadow.color.mul_alpha(transform.opacity);
                if color.a == 0 {
                    continue;
                }
                self.emit_glyph(
                    placed,
                    &span.style,
                    ox + shadow.offset_x * total_scale,
                    oy + shadow.offset_y * total_scale,
                    total_scale,
                    color,
                    transform.pixel_snap,
                    transform.clip,
                    0.0,
                    shadow.blur_radius * total_scale,
                    true,
                    batch,
                );
            }
            batch.finalize_layer_range(start);
        }

        // 3. Vector outline pass.
        if has_outlines {
            let start = batch.glyphs.len();
            for placed in &layout.glyphs {
                let Some(span) = layout.rich.spans.get(placed.span_index) else {
                    continue;
                };
                let Some(outline) = span.style.outline else {
                    continue;
                };
                if outline.width <= 0.0 {
                    continue;
                }
                let color = outline.color.mul_alpha(transform.opacity);
                if color.a == 0 {
                    continue;
                }
                self.emit_glyph(
                    placed,
                    &span.style,
                    ox,
                    oy,
                    total_scale,
                    color,
                    transform.pixel_snap,
                    transform.clip,
                    outline.width * total_scale,
                    0.0,
                    true,
                    batch,
                );
            }
            batch.finalize_layer_range(start);
        }

        // 4. Foreground glyph pass.
        let fg_start = batch.glyphs.len();
        for placed in &layout.glyphs {
            let Some(span) = layout.rich.spans.get(placed.span_index) else {
                continue;
            };
            let base_color = transform.color_override.unwrap_or(span.style.color);
            let color = base_color.mul_alpha(transform.opacity);
            if color.a == 0 {
                continue;
            }
            self.emit_glyph(
                placed,
                &span.style,
                ox,
                oy,
                total_scale,
                color,
                transform.pixel_snap,
                transform.clip,
                0.0,
                0.0,
                false,
                batch,
            );
        }
        batch.finalize_layer_range(fg_start);

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_glyph(
        &mut self,
        placed: &PlacedGlyph,
        style: &TextStyle,
        ox: f32,
        oy: f32,
        total_scale: f32,
        color: Color,
        pixel_snap: bool,
        clip: Option<Rect>,
        stroke_px: f32,
        blur_px: f32,
        force_alpha: bool,
        batch: &mut TextBatch,
    ) {
        match &placed.source {
            GlyphSource::Font {
                font_id,
                glyph_id,
                is_color,
                variations,
                size_scale,
                ..
            } => {
                if placed.is_whitespace {
                    return;
                }
                if *is_color && (stroke_px > 0.0 || blur_px > 0.0) {
                    return;
                }

                let target_px = (style.font_size * *size_scale * total_scale).max(0.5);
                let (raster_px, draw_scale, subpixel_bin, hinting, render_mode) = if pixel_snap {
                    // Exact screen-pixel rasterization + 4-phase subpixel bin (Chrome/Skia path).
                    let phys_x = ox + placed.x * total_scale;
                    let frac = phys_x.rem_euclid(1.0);
                    let bin = ((frac * SUBPIXEL_BINS as f32).round() as u8) % SUBPIXEL_BINS;
                    let rm = if force_alpha || *is_color {
                        RenderMode::Grayscale
                    } else {
                        style.render_mode
                    };
                    (target_px, 1.0f32, bin, style.hinting, rm)
                } else {
                    // Scale-ladder rasterization for smooth 2D zoom / 3D world-space nametags.
                    let ladder_px = SCALE_LADDER
                        .iter()
                        .copied()
                        .find(|&s| target_px <= s)
                        .unwrap_or(192.0);
                    (
                        ladder_px,
                        target_px / ladder_px,
                        0,
                        HintingMode::None,
                        RenderMode::Grayscale,
                    )
                };

                let polarity = Polarity::from_luma(color.luma());
                let cached = self.ensure_font_glyph(
                    *font_id,
                    *glyph_id,
                    raster_px,
                    variations,
                    subpixel_bin,
                    hinting,
                    render_mode,
                    polarity,
                    style,
                    stroke_px / draw_scale,
                    blur_px / draw_scale,
                );
                let Some(region) = cached.region else {
                    return;
                };

                let phys_x = ox + placed.x * total_scale;
                let phys_y = oy + placed.baseline_y * total_scale;

                let (gx, gy, gw, gh) = if pixel_snap {
                    // Align pen to integer pixel + quantized subpixel bin; bitmap lands 1:1 on pixels!
                    let whole_x = (phys_x + 0.5 / SUBPIXEL_BINS as f32).floor();
                    let snap_y = phys_y.round();
                    (
                        whole_x + cached.left as f32,
                        snap_y + cached.top as f32,
                        region.width as f32,
                        region.height as f32,
                    )
                } else {
                    (
                        phys_x + cached.left as f32 * draw_scale,
                        phys_y + cached.top as f32 * draw_scale,
                        region.width as f32 * draw_scale,
                        region.height as f32 * draw_scale,
                    )
                };

                let eff_color = if cached.content == GlyphContent::ColorRgba {
                    Color::WHITE.with_alpha(color.a)
                } else {
                    color
                };

                let inst = GlyphInstance {
                    x: gx,
                    y: gy,
                    width: gw,
                    height: gh,
                    u0: region.u0,
                    v0: region.v0,
                    u1: region.u1,
                    v1: region.v1,
                    color_rgba: eff_color.to_rgba_u32(),
                    page: region.page,
                    format: region.format as u8,
                    shader_kind: GlyphShaderKind::from(cached.content) as u8,
                    filter: FilterMode::Linear as u8,
                    _pad: [0; 3],
                };
                if let Some(c) = clip {
                    if let Some(clipped) = clip_glyph(inst, c) {
                        batch.push_glyph(clipped);
                    }
                } else {
                    batch.push_glyph(inst);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn ensure_font_glyph(
        &mut self,
        font_id: FontId,
        glyph_id: u32,
        raster_px: f32,
        variations: &[([u8; 4], f32)],
        subpixel_bin: u8,
        hinting: HintingMode,
        render_mode: RenderMode,
        polarity: Polarity,
        style: &TextStyle,
        stroke_px: f32,
        blur_px: f32,
    ) -> CachedGlyph {
        self.clock = self.clock.wrapping_add(1);
        let now = self.clock;

        let Some(face) = self.registry.face(font_id) else {
            return CachedGlyph {
                region: None,
                content: GlyphContent::AlphaMask,
                left: 0,
                top: 0,
                last_used: now,
            };
        };

        let px_q = ((raster_px * 4.0).round() as u32).max(1);
        let quant_px = px_q as f32 * 0.25;
        let synthetic_bold = face.needs_synthetic_bold(style.weight);
        let slant = face.synthetic_slant(style.slant);
        let slant_q = (slant * 1000.0).round() as i16;
        let stroke_q = if stroke_px > 0.0 {
            ((stroke_px * 4.0).round() as u16).max(1)
        } else {
            0
        };
        let blur_q = if blur_px > 0.0 {
            ((blur_px * 2.0).round() as u16).clamp(1, 64)
        } else {
            0
        };

        let mut vh = FxHasher::default();
        variations.len().hash(&mut vh);
        for &(tag, val) in variations {
            tag.hash(&mut vh);
            val.to_bits().hash(&mut vh);
        }

        let key = GlyphCacheKey::Font {
            font_gen: self.registry.generation(),
            font_id,
            glyph_id,
            px_q,
            variations_hash: vh.finish(),
            subpixel_bin,
            hinting,
            render_mode,
            polarity,
            synthetic_bold,
            slant_q,
            stroke_q,
            blur_q,
        };

        if let Some(entry) = self.glyph_cache.get_mut(&key) {
            entry.last_used = now;
            self.glyph_hits += 1;
            return *entry;
        }

        self.glyph_misses += 1;
        let rasterized = self.rasterizer.rasterize(
            face,
            glyph_id,
            quant_px,
            variations,
            subpixel_bin,
            hinting,
            render_mode,
            polarity,
            synthetic_bold,
            slant,
            stroke_q as f32 * 0.25,
            blur_q as f32 * 0.5,
        );

        let entry = match rasterized {
            Some(bitmap) => {
                let fmt = bitmap.content.atlas_format();
                let region =
                    self.allocate_with_eviction(fmt, bitmap.width, bitmap.height, &bitmap.pixels);
                CachedGlyph {
                    region,
                    content: bitmap.content,
                    left: bitmap.left,
                    top: bitmap.top,
                    last_used: now,
                }
            }
            None => CachedGlyph {
                region: None,
                content: GlyphContent::AlphaMask,
                left: 0,
                top: 0,
                last_used: now,
            },
        };

        self.insert_glyph_cache(key, entry);
        entry
    }

    fn insert_glyph_cache(&mut self, key: GlyphCacheKey, entry: CachedGlyph) {
        if self.glyph_cache.len() >= self.glyph_cache_capacity {
            // Evict oldest 10% of glyph entries and free their atlas slots immediately.
            let target_evict = (self.glyph_cache_capacity / 10).max(1);
            self.evict_lru_glyphs(None, target_evict);
        }
        self.glyph_cache.insert(key, entry);
    }

    fn allocate_with_eviction(
        &mut self,
        format: AtlasFormat,
        width: u16,
        height: u16,
        pixels: &[u8],
    ) -> Option<AtlasRegion> {
        if let Some(r) = self.pool_mut(format).allocate(width, height, pixels) {
            return Some(r);
        }
        // Pool full: evict oldest 25% of glyphs belonging to this pool and retry.
        let pool_count = self
            .glyph_cache
            .values()
            .filter(|v| v.region.is_some_and(|r| r.format == format))
            .count();
        let evict_n = (pool_count / 4).max(16);
        self.evict_lru_glyphs(Some(format), evict_n);
        if let Some(r) = self.pool_mut(format).allocate(width, height, pixels) {
            return Some(r);
        }
        // Severe fragmentation fallback: clear this pool and drop its cached entries.
        self.atlas_epoch += 1;
        self.glyph_cache
            .retain(|_, v| !v.region.is_some_and(|r| r.format == format));
        self.pool_mut(format).clear();
        self.pool_mut(format).allocate(width, height, pixels)
    }

    fn evict_lru_glyphs(&mut self, only_format: Option<AtlasFormat>, count: usize) {
        // Glyphs touched in the last few thousand lookups may still be referenced by quads of the
        // frame being built: freeing their slot would repaint it under those quads.
        let recent = (self.glyph_cache_capacity as u64 / 4).min(4096);
        let protect_after = self.clock.saturating_sub(recent);
        let mut candidates: Vec<(u64, GlyphCacheKey)> = self
            .glyph_cache
            .iter()
            .filter(|(_, v)| v.last_used <= protect_after)
            .filter(|(_, v)| match only_format {
                Some(fmt) => v.region.is_some_and(|r| r.format == fmt),
                None => true,
            })
            .map(|(k, v)| (v.last_used, k.clone()))
            .collect();
        if candidates.is_empty() {
            return;
        }
        self.atlas_epoch += 1;
        let n = count.min(candidates.len());
        candidates.select_nth_unstable_by_key(n - 1, |&(ts, _)| ts);
        for (_, key) in candidates.into_iter().take(n) {
            if let Some(entry) = self.glyph_cache.remove(&key) {
                if let Some(region) = entry.region {
                    self.pool_mut(region.format).deallocate(region);
                }
                self.glyph_evictions += 1;
            }
        }
    }

    #[inline]
    fn pool_mut(&mut self, format: AtlasFormat) -> &mut AtlasPool {
        match format {
            AtlasFormat::Alpha8 => &mut self.alpha_atlas,
            AtlasFormat::Rgba8 => &mut self.color_atlas,
        }
    }

    /// Drains all incremental dirty-rect GPU upload patches across both Alpha8 and Rgba8 atlases.
    ///
    /// A GPU host uploads only these tight sub-rectangles (`glTexSubImage2D` / `wgpu::Queue::write_texture`),
    /// avoiding full-page copies on new glyph insertions.
    pub fn take_atlas_uploads(&mut self) -> Vec<AtlasUpload> {
        let mut uploads = Vec::new();
        self.alpha_atlas.take_uploads(&mut uploads);
        self.color_atlas.take_uploads(&mut uploads);
        uploads
    }

    /// Returns direct read-only access to a CPU atlas page buffer and its side length in pixels.
    pub fn atlas_page_pixels(&self, format: AtlasFormat, page: usize) -> Option<(&[u8], u16)> {
        let pool = match format {
            AtlasFormat::Alpha8 => &self.alpha_atlas,
            AtlasFormat::Rgba8 => &self.color_atlas,
        };
        pool.page_pixels(page).map(|p| (p, pool.side()))
    }

    /// Counter bumped whenever any atlas slot is freed or reassigned. A host that caches emitted
    /// quads (UVs and pages) must drop them when this value changes.
    #[inline]
    pub fn atlas_epoch(&self) -> u64 {
        self.atlas_epoch
    }

    /// Clears layout, shape, and glyph caches as well as atlas pages.
    pub fn clear_caches(&mut self) {
        self.atlas_epoch += 1;
        self.shaper.clear_cache();
        self.layout_hot.clear();
        self.layout_cold.clear();
        self.mc_layout_hot.clear();
        self.mc_layout_cold.clear();
        self.glyph_cache.clear();
        self.alpha_atlas.clear();
        self.color_atlas.clear();
    }

    /// Returns a snapshot of cache hit rates and atlas utilization statistics.
    pub fn stats(&self) -> EngineStats {
        EngineStats {
            layout_hits: self.layout_hits,
            layout_misses: self.layout_misses,
            layout_entries: self.layout_hot.len() + self.layout_cold.len(),
            shape_hits: self.shaper.cache_hits(),
            shape_misses: self.shaper.cache_misses(),
            shape_entries: self.shaper.cache_len(),
            glyph_hits: self.glyph_hits,
            glyph_misses: self.glyph_misses,
            glyph_evictions: self.glyph_evictions,
            glyph_entries: self.glyph_cache.len(),
            alpha_atlas: self.alpha_atlas.stats(),
            color_atlas: self.color_atlas.stats(),
        }
    }
}
