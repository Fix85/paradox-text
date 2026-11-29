//! Browser-grade glyph rasterizer built on `skrifa` (Google Fontations) and `zeno`.
//!
//! Features:
//! - TrueType bytecode & FreeType-compatible autohinting (`None`, `Slight`, `Normal`, `Lcd`)
//!   with `preserve_linear_metrics: true` so horizontal kerning stays identical to layout
//! - 4-phase horizontal subpixel positioning (`0.00`, `0.25`, `0.50`, `0.75` px)
//! - Analytic grayscale AA (`Alpha8`) and 3x horizontal LCD subpixel AA (`SubpixelRgb`/`Bgr`)
//!   with a 5-tap FreeType-grade FIR color-fringe filter
//! - Perceptual gamma-correct stem darkening / contrast LUTs (light-on-dark vs dark-on-light)
//! - Clean vector stroke outline (`TextOutline`) via `zeno::Stroke`
//! - Fast separable Gaussian shadow blur (`TextShadow`)
//! - Color glyphs: `CBDT`/`CBLC` & `sbix` embedded PNG bitmaps + `COLRv0`/`COLRv1` vector painter

use skrifa::bitmap::{BitmapData, BitmapStrikes};
use skrifa::color::{Brush, ColorGlyph, ColorPainter, ColorStop, CompositeMode, Extend, Transform as ColrTransform};
use skrifa::instance::{Location, Size};
use skrifa::outline::{DrawSettings, HintingInstance, OutlinePen, SmoothMode, Target};
use skrifa::{GlyphId, MetadataProvider};
use zeno::{Cap, Command, Fill, Format, Join, Mask, Origin, Point, Scratch, Stroke, Style, Transform};

use crate::atlas::AtlasFormat;
use crate::font::FontFace;
use crate::style::{HintingMode, LcdLayout, RenderMode};

/// Number of horizontal subpixel positioning phases per pixel (matches Skia/Chrome/DirectWrite).
pub const SUBPIXEL_BINS: u8 = 4;

/// Polarity bucket for perceptual stem darkening (matches Chrome/DirectWrite/CoreText behavior).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Polarity {
    /// Light text over a dark background (stronger stem darkening so thin strokes stay crisp).
    LightOnDark = 0,
    /// Dark text over a light background (gentler contrast curve so dark stems do not bloat).
    DarkOnLight = 1,
}

impl Polarity {
    /// Selects polarity from the text foreground luma.
    #[inline]
    pub fn from_luma(luma: f32) -> Self {
        if luma >= 0.5 {
            Self::LightOnDark
        } else {
            Self::DarkOnLight
        }
    }
}

/// Content kind of a rasterized glyph bitmap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GlyphContent {
    /// Single-channel alpha coverage (`Alpha8`), tinted by foreground color at draw time.
    AlphaMask,
    /// 3-channel RGB subpixel coverage (`Rgba8`: R, G, B coverages + max alpha in A).
    SubpixelLcd,
    /// Premultiplied color emoji / COLR artwork (`Rgba8`), drawn with its intrinsic colors.
    ColorRgba,
}

impl GlyphContent {
    /// Target atlas pool format for this content kind.
    #[inline]
    pub const fn atlas_format(self) -> AtlasFormat {
        match self {
            Self::AlphaMask => AtlasFormat::Alpha8,
            Self::SubpixelLcd | Self::ColorRgba => AtlasFormat::Rgba8,
        }
    }
}

/// Rasterized glyph bitmap and its integer pixel bearing relative to the baseline pen.
#[derive(Clone, Debug)]
pub struct RasterizedGlyph {
    /// Pixel format & semantic interpretation.
    pub content: GlyphContent,
    /// Horizontal offset from integer pen X to bitmap left edge (positive right).
    pub left: i32,
    /// Vertical offset from integer baseline Y to bitmap top edge (negative = above baseline).
    pub top: i32,
    /// Bitmap width in pixels.
    pub width: u16,
    /// Bitmap height in pixels.
    pub height: u16,
    /// Tightly packed pixel data (`width * height * bpp`).
    pub pixels: Vec<u8>,
}

/// Reusable glyph rasterizer holding scratch buffers and precomputed gamma/contrast LUTs.
pub struct GlyphRasterizer {
    scratch: Scratch,
    commands: Vec<Command>,
    lut_light_on_dark: [u8; 256],
    lut_dark_on_light: [u8; 256],
}

impl Default for GlyphRasterizer {
    fn default() -> Self {
        Self::new(0.32, 0.14)
    }
}

impl GlyphRasterizer {
    /// Creates a rasterizer with configurable perceptual contrast for light-on-dark and dark-on-light text.
    pub fn new(light_on_dark_contrast: f32, dark_on_light_contrast: f32) -> Self {
        Self {
            scratch: Scratch::new(),
            commands: Vec::with_capacity(256),
            lut_light_on_dark: build_contrast_lut(light_on_dark_contrast, 1.45),
            lut_dark_on_light: build_contrast_lut(dark_on_light_contrast, 1.15),
        }
    }

    /// Rasterizes a glyph with full hinting, variable coords, subpixel shift, synthetic styles,
    /// optional outline stroke, and optional Gaussian shadow blur.
    #[allow(clippy::too_many_arguments)]
    pub fn rasterize(
        &mut self,
        face: &FontFace,
        glyph_id: u32,
        px_size: f32,
        coords: &[([u8; 4], f32)],
        subpixel_bin: u8,
        hinting: HintingMode,
        render_mode: RenderMode,
        polarity: Polarity,
        synthetic_bold: bool,
        synthetic_slant: f32,
        stroke_px: f32,
        blur_px: f32,
    ) -> Option<RasterizedGlyph> {
        if !px_size.is_finite() || px_size <= 0.25 || px_size > 512.0 {
            return None;
        }
        let gid = GlyphId::new(glyph_id);
        let font_ref = face.font_ref();

        // 1. Color glyphs (emoji / COLRv0 / COLRv1 / CBDT / sbix) bypass grayscale outline rasterization
        // unless rendering an outline/shadow pass.
        if face.has_color && stroke_px <= 0.0 && blur_px <= 0.0 {
            if let Some(color) = self.rasterize_color(face, gid, px_size, coords) {
                return Some(color);
            }
        }

        // 2. Extract outline (hinted or unhinted) into reusable `self.commands`.
        let outlines = font_ref.outline_glyphs();
        let outline = outlines.get(gid)?;
        let size = Size::new(px_size);
        let location = build_location(&font_ref, coords);

        let sub_x = (subpixel_bin % SUBPIXEL_BINS) as f32 / SUBPIXEL_BINS as f32;

        self.commands.clear();
        let mut sink = ZenoPen {
            commands: &mut self.commands,
            slant: synthetic_slant,
        };

        let draw_result = match hinting {
            HintingMode::None => outline.draw(DrawSettings::unhinted(size, &location), &mut sink),
            _ => {
                let target = hinting_target(hinting, render_mode);
                match HintingInstance::new(&outlines, size, &location, target) {
                    Ok(hint_inst) => outline.draw(DrawSettings::hinted(&hint_inst, false), &mut sink),
                    Err(_) => outline.draw(DrawSettings::unhinted(size, &location), &mut sink),
                }
            }
        };
        draw_result.ok()?;
        if self.commands.is_empty() {
            return None;
        }

        // 3. Determine stroke / bold / LCD / grayscale rasterization strategy.
        let use_lcd = matches!(render_mode, RenderMode::SubpixelLcd(_))
            && stroke_px <= 0.0
            && blur_px <= 0.0;

        if stroke_px > 0.0 {
            // Vector outline pass (e.g., Minecraft nametags & crisp HUD legibility).
            let style = Style::Stroke(
                *Stroke::new(stroke_px * 2.0)
                    .join(Join::Round)
                    .cap(Cap::Round),
            );
            let mut mask = Mask::with_scratch(&self.commands, &mut self.scratch);
            mask.style(style)
                .origin(Origin::TopLeft)
                .format(Format::Alpha)
                .offset([sub_x, 0.0]);
            let (mut alpha, placement) = mask.render();
            if placement.width == 0 || placement.height == 0 {
                return None;
            }
            if blur_px > 0.0 {
                return apply_blur_alpha(&alpha, placement.left, placement.top, placement.width, placement.height, blur_px);
            }
            apply_lut_in_place(&mut alpha, &self.lut_dark_on_light);
            return Some(RasterizedGlyph {
                content: GlyphContent::AlphaMask,
                left: placement.left,
                top: placement.top,
                width: placement.width as u16,
                height: placement.height as u16,
                pixels: alpha,
            });
        }

        if use_lcd {
            let layout = match render_mode {
                RenderMode::SubpixelLcd(l) => l,
                RenderMode::Grayscale => LcdLayout::Rgb,
            };
            // Render at 3x horizontal resolution with a 1px horizontal pad for the 5-tap FIR filter.
            let xform = Transform::scale(3.0, 1.0);
            let mut mask = Mask::with_scratch(&self.commands, &mut self.scratch);
            mask.style(Style::Fill(Fill::NonZero))
                .origin(Origin::TopLeft)
                .format(Format::Alpha)
                .transform(Some(xform))
                .offset([sub_x * 3.0, 0.0]);
            let (mut hi_alpha, placement) = mask.render();
            if placement.width == 0 || placement.height == 0 {
                return None;
            }
            if synthetic_bold {
                let extra_3x = (synthetic_bold_px(px_size) * 3.0).max(1.0);
                hi_alpha = embolden_alpha(&hi_alpha, placement.width as usize, placement.height as usize, extra_3x);
            }

            // Convert 3x horizontal subpixel buffer -> filtered RGBA8 (R, G, B, maxA) with 5-tap FIR.
            let lut = match polarity {
                Polarity::LightOnDark => &self.lut_light_on_dark,
                Polarity::DarkOnLight => &self.lut_dark_on_light,
            };
            return downsample_lcd_fir(
                &hi_alpha,
                placement.left,
                placement.top,
                placement.width as usize,
                placement.height as usize,
                layout,
                lut,
            );
        }

        // Standard high-precision analytic grayscale coverage.
        let mut mask = Mask::with_scratch(&self.commands, &mut self.scratch);
        mask.style(Style::Fill(Fill::NonZero))
            .origin(Origin::TopLeft)
            .format(Format::Alpha)
            .offset([sub_x, 0.0]);
        let (mut alpha, placement) = mask.render();
        if placement.width == 0 || placement.height == 0 {
            return None;
        }
        let mut left = placement.left;
        let top = placement.top;
        let mut width = placement.width;
        let height = placement.height;

        if synthetic_bold {
            let extra = synthetic_bold_px(px_size);
            let pad = extra.ceil() as usize;
            let nw = width as usize + pad * 2;
            let mut padded = vec![0u8; nw * height as usize];
            for y in 0..height as usize {
                padded[y * nw + pad..y * nw + pad + width as usize]
                    .copy_from_slice(&alpha[y * width as usize..(y + 1) * width as usize]);
            }
            alpha = embolden_alpha(&padded, nw, height as usize, extra);
            left -= pad as i32;
            width = nw as u32;
        }

        if blur_px > 0.0 {
            return apply_blur_alpha(&alpha, left, top, width, height, blur_px);
        }

        let lut = match polarity {
            Polarity::LightOnDark => &self.lut_light_on_dark,
            Polarity::DarkOnLight => &self.lut_dark_on_light,
        };
        apply_lut_in_place(&mut alpha, lut);

        Some(RasterizedGlyph {
            content: GlyphContent::AlphaMask,
            left,
            top,
            width: width as u16,
            height: height as u16,
            pixels: alpha,
        })
    }

    /// Low-level helper rasterizing a single glyph directly from raw SFNT/TTF/OTF bytes.
    ///
    /// Designed for embedders (such as `lumen-core`) that already own font bytes and want
    /// `skrifa` Fontations bytecode/autohinting (`preserve_linear_metrics: true`) + `zeno`
    /// analytic AA + perceptual stem darkening without duplicating rasterizer code.
    #[allow(clippy::too_many_arguments)]
    pub fn rasterize_sfnt_alpha(
        &mut self,
        sfnt_bytes: &[u8],
        face_index: u32,
        glyph_id: u32,
        px_size: f32,
        sub_x: f32,
        bold_px: f32,
        blur_px: f32,
        slant: f32,
        hinting: HintingMode,
    ) -> Option<RasterizedGlyph> {
        if !px_size.is_finite() || px_size <= 0.25 || px_size > 512.0 {
            return None;
        }
        let font_ref = skrifa::FontRef::from_index(sfnt_bytes, face_index).ok()?;
        let outlines = font_ref.outline_glyphs();
        let outline = outlines.get(GlyphId::new(glyph_id))?;
        let size = Size::new(px_size);
        let location = Location::default();

        self.commands.clear();
        let mut sink = ZenoPen {
            commands: &mut self.commands,
            slant,
        };

        let draw_result = match hinting {
            HintingMode::None => outline.draw(DrawSettings::unhinted(size, &location), &mut sink),
            _ => {
                let target = hinting_target(hinting, RenderMode::Grayscale);
                match HintingInstance::new(&outlines, size, &location, target) {
                    Ok(hint_inst) => outline.draw(DrawSettings::hinted(&hint_inst, false), &mut sink),
                    Err(_) => outline.draw(DrawSettings::unhinted(size, &location), &mut sink),
                }
            }
        };
        draw_result.ok()?;
        if self.commands.is_empty() {
            return None;
        }

        let mut mask = Mask::with_scratch(&self.commands, &mut self.scratch);
        mask.style(Style::Fill(Fill::NonZero))
            .origin(Origin::TopLeft)
            .format(Format::Alpha)
            .offset([sub_x, 0.0]);
        let (mut alpha, placement) = mask.render();
        if placement.width == 0 || placement.height == 0 {
            return None;
        }
        let mut left = placement.left;
        let top = placement.top;
        let mut width = placement.width;
        let height = placement.height;

        if bold_px > 0.0 {
            let pad = bold_px.ceil() as usize;
            let nw = width as usize + pad * 2;
            let mut padded = vec![0u8; nw * height as usize];
            for y in 0..height as usize {
                padded[y * nw + pad..y * nw + pad + width as usize]
                    .copy_from_slice(&alpha[y * width as usize..(y + 1) * width as usize]);
            }
            alpha = embolden_alpha(&padded, nw, height as usize, bold_px);
            left -= pad as i32;
            width = nw as u32;
        } else if bold_px < 0.0 {
            // Subtle erosion for negative bold adjustments.
            let shrink = (-bold_px).min(1.5);
            let steps = (shrink.ceil() as usize).max(1);
            let w = width as usize;
            let h = height as usize;
            let mut eroded = vec![0u8; w * h];
            for y in 0..h {
                let row = &alpha[y * w..(y + 1) * w];
                for x in 0..w {
                    let mut min_v = row[x] as f32;
                    for k in 1..=steps {
                        let off = shrink * k as f32 / steps as f32;
                        min_v = min_v.min(sample_row_linear(row, x as f32 - off));
                    }
                    eroded[y * w + x] = min_v.round().clamp(0.0, 255.0) as u8;
                }
            }
            alpha = eroded;
        }

        if blur_px > 0.0 {
            return apply_blur_alpha(&alpha, left, top, width, height, blur_px);
        }

        apply_lut_in_place(&mut alpha, &self.lut_light_on_dark);
        Some(RasterizedGlyph {
            content: GlyphContent::AlphaMask,
            left,
            top,
            width: width as u16,
            height: height as u16,
            pixels: alpha,
        })
    }

    /// Rasterizes color glyphs from `CBDT`/`sbix` PNG strikes or `COLRv0`/`COLRv1` paint graphs.
    fn rasterize_color(
        &mut self,
        face: &FontFace,
        gid: GlyphId,
        px_size: f32,
        coords: &[([u8; 4], f32)],
    ) -> Option<RasterizedGlyph> {
        let font_ref = face.font_ref();

        // Try COLR first (vector sharp at any size).
        if let Some(colr_glyph) = font_ref.color_glyphs().get(gid) {
            if let Some(res) = self.rasterize_colr(&font_ref, colr_glyph, px_size, coords) {
                return Some(res);
            }
        }

        // Fall back to CBDT / sbix embedded PNG bitmaps.
        let strikes = BitmapStrikes::new(&font_ref);
        if !strikes.is_empty() {
            if let Some(bitmap) = strikes.glyph_for_size(Size::new(px_size), gid) {
                if let BitmapData::Png(png_bytes) = bitmap.data {
                    if let Some((src_w, src_h, rgba)) = decode_png_rgba(png_bytes) {
                        let ppem = bitmap.ppem_x.max(1.0);
                        let scale = (px_size / ppem).clamp(0.05, 4.0);
                        let target_w = ((src_w as f32 * scale).round() as u32).clamp(1, 256);
                        let target_h = ((src_h as f32 * scale).round() as u32).clamp(1, 256);
                        let resized = resize_rgba_premul(&rgba, src_w, src_h, target_w, target_h);
                        let fu_scale = px_size / face.metrics.units_per_em;
                        let left = (bitmap.bearing_x * fu_scale + bitmap.inner_bearing_x * scale)
                            .round() as i32;
                        let top = match bitmap.placement_origin {
                            skrifa::bitmap::Origin::TopLeft => {
                                -(bitmap.bearing_y * fu_scale + bitmap.inner_bearing_y * scale)
                                    .round() as i32
                            }
                            skrifa::bitmap::Origin::BottomLeft => {
                                -((bitmap.bearing_y * fu_scale + bitmap.inner_bearing_y * scale)
                                    + target_h as f32)
                                    .round() as i32
                            }
                        };
                        return Some(RasterizedGlyph {
                            content: GlyphContent::ColorRgba,
                            left,
                            top,
                            width: target_w as u16,
                            height: target_h as u16,
                            pixels: resized,
                        });
                    }
                }
            }
        }

        None
    }

    fn rasterize_colr(
        &mut self,
        font_ref: &skrifa::FontRef<'_>,
        colr_glyph: ColorGlyph<'_>,
        px_size: f32,
        coords: &[([u8; 4], f32)],
    ) -> Option<RasterizedGlyph> {
        let upem = font_ref
            .metrics(Size::unscaled(), skrifa::instance::LocationRef::default())
            .units_per_em as f32;
        if upem <= 0.0 {
            return None;
        }
        let scale = px_size / upem;
        let location = build_location(font_ref, coords);
        let palettes = font_ref.color_palettes();
        let palette_colors = palettes.get(0).map(|p| p.colors().to_vec()).unwrap_or_default();

        // Compute conservative canvas bounds from clip box or font metrics.
        let (left, top, width, height) = if let Some(bb) =
            colr_glyph.bounding_box(&location, Size::new(px_size))
        {
            let x0 = bb.x_min.floor() as i32 - 1;
            let x1 = bb.x_max.ceil() as i32 + 1;
            let y0 = (-bb.y_max).floor() as i32 - 1;
            let y1 = (-bb.y_min).ceil() as i32 + 1;
            let w = (x1 - x0).clamp(1, 256) as u32;
            let h = (y1 - y0).clamp(1, 256) as u32;
            (x0, y0, w, h)
        } else {
            let m = font_ref.metrics(Size::new(px_size), &location);
            let w = (px_size * 1.35).ceil().clamp(1.0, 256.0) as u32;
            let h = ((m.ascent - m.descent).ceil() as u32 + 4).clamp(1, 256);
            (-1, -(m.ascent.ceil() as i32) - 1, w, h)
        };

        let mut painter = ColrCpuPainter {
            font_ref,
            location: &location,
            palette: &palette_colors,
            scale,
            left,
            top,
            width: width as usize,
            height: height as usize,
            transforms: vec![ColrTransform::IDENTITY],
            clips: Vec::new(),
            layers: vec![vec![0.0f32; width as usize * height as usize * 4]],
            layer_modes: Vec::new(),
            scratch: &mut self.scratch,
        };

        colr_glyph.paint(&location, &mut painter).ok()?;
        let canvas = painter.layers.pop()?;

        // Trim transparent border and quantize premultiplied RGBA8.
        let w = width as usize;
        let h = height as usize;
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0usize, 0usize);
        for y in 0..h {
            for x in 0..w {
                if canvas[(y * w + x) * 4 + 3] > (0.5 / 255.0) {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x + 1);
                    max_y = max_y.max(y + 1);
                }
            }
        }
        if min_x >= max_x || min_y >= max_y {
            return None;
        }
        let tw = max_x - min_x;
        let th = max_y - min_y;
        let mut pixels = vec![0u8; tw * th * 4];
        for y in 0..th {
            for x in 0..tw {
                let si = ((min_y + y) * w + (min_x + x)) * 4;
                let di = (y * tw + x) * 4;
                for c in 0..4 {
                    pixels[di + c] = (canvas[si + c].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                }
            }
        }

        Some(RasterizedGlyph {
            content: GlyphContent::ColorRgba,
            left: left + min_x as i32,
            top: top + min_y as i32,
            width: tw as u16,
            height: th as u16,
            pixels,
        })
    }
}

/// Sink forwarding `skrifa` outline commands (Y-up) into `zeno::Command` (Y-down `Origin::TopLeft`)
/// with optional oblique shear.
struct ZenoPen<'a> {
    commands: &'a mut Vec<Command>,
    slant: f32,
}

impl ZenoPen<'_> {
    #[inline]
    fn pt(&self, x: f32, y: f32) -> Point {
        // Font outlines are Y-up; negate Y for TopLeft screen space so placement.top is exact.
        Point::new(x + self.slant * y, -y)
    }
}

impl OutlinePen for ZenoPen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.commands.push(Command::MoveTo(self.pt(x, y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.commands.push(Command::LineTo(self.pt(x, y)));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.commands
            .push(Command::QuadTo(self.pt(cx0, cy0), self.pt(x, y)));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.commands.push(Command::CurveTo(
            self.pt(cx0, cy0),
            self.pt(cx1, cy1),
            self.pt(x, y),
        ));
    }
    fn close(&mut self) {
        self.commands.push(Command::Close);
    }
}

/// Unflipped Y-up outline collector for COLR clip glyphs where `Transform` already negates Y.
struct RawOutlinePen<'a> {
    commands: &'a mut Vec<Command>,
}

impl OutlinePen for RawOutlinePen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.commands.push(Command::MoveTo(Point::new(x, y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.commands.push(Command::LineTo(Point::new(x, y)));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.commands
            .push(Command::QuadTo(Point::new(cx0, cy0), Point::new(x, y)));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.commands.push(Command::CurveTo(
            Point::new(cx0, cy0),
            Point::new(cx1, cy1),
            Point::new(x, y),
        ));
    }
    fn close(&mut self) {
        self.commands.push(Command::Close);
    }
}

fn hinting_target(mode: HintingMode, render_mode: RenderMode) -> Target {
    let smooth_mode = match (mode, render_mode) {
        (HintingMode::Lcd, _) | (_, RenderMode::SubpixelLcd(_)) => SmoothMode::Lcd,
        (HintingMode::Slight, _) => SmoothMode::Light,
        (HintingMode::Normal, _) => SmoothMode::Normal,
        (HintingMode::None, _) => SmoothMode::Light,
    };
    Target::Smooth {
        mode: smooth_mode,
        symmetric_rendering: true,
        // Critical for browser-grade kerning: snap stems vertically without distorting linear advances.
        preserve_linear_metrics: true,
    }
}

fn build_location(font_ref: &skrifa::FontRef<'_>, coords: &[([u8; 4], f32)]) -> Location {
    if coords.is_empty() {
        return Location::default();
    }
    let pairs: Vec<(skrifa::Tag, f32)> = coords
        .iter()
        .map(|&(tag, v)| (skrifa::Tag::new(&tag), v))
        .collect();
    font_ref.axes().location(pairs)
}

/// Skia/Chrome synthetic bold formula: `1/24 * em` at <= 9px transitioning to `1/32 * em` at >= 36px.
#[inline]
fn synthetic_bold_px(px: f32) -> f32 {
    let t = ((px - 9.0) / 27.0).clamp(0.0, 1.0);
    px * (1.0 / 24.0 + t * (1.0 / 32.0 - 1.0 / 24.0))
}

/// Builds a perceptual stem-darkening & contrast LUT (inspired by Skia/DirectWrite).
fn build_contrast_lut(contrast: f32, gamma_boost: f32) -> [u8; 256] {
    let mut lut = [0u8; 256];
    let inv_gamma = 1.0 / gamma_boost.max(0.5);
    for (i, slot) in lut.iter_mut().enumerate() {
        let a = i as f32 / 255.0;
        // Blend mild gamma stem darkening with contrast S-boost; endpoints 0 and 1 stay exact.
        let darkened = a.powf(inv_gamma);
        let blended = a * (1.0 - contrast) + darkened * contrast;
        let enhanced = blended + (1.0 - blended) * (contrast * 0.35) * blended;
        *slot = (enhanced.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    }
    lut[0] = 0;
    lut[255] = 255;
    lut
}

#[inline]
fn apply_lut_in_place(buf: &mut [u8], lut: &[u8; 256]) {
    for px in buf.iter_mut() {
        *px = lut[*px as usize];
    }
}

/// Horizontal fractional dilation for synthetic bold without blurring vertical edges.
fn embolden_alpha(src: &[u8], w: usize, h: usize, extra_x: f32) -> Vec<u8> {
    if extra_x <= 0.0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let steps = (extra_x.ceil() as usize).max(1);
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        for x in 0..w {
            let mut max_v = row[x] as f32;
            for k in 1..=steps {
                let off = extra_x * k as f32 / steps as f32;
                let sx = x as f32 - off;
                let s = sample_row_linear(row, sx);
                if s > max_v {
                    max_v = s;
                }
            }
            out[y * w + x] = max_v.round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

#[inline]
fn sample_row_linear(row: &[u8], x: f32) -> f32 {
    let x0 = x.floor() as isize;
    let frac = x - x0 as f32;
    let a = if x0 >= 0 && (x0 as usize) < row.len() {
        row[x0 as usize] as f32
    } else {
        0.0
    };
    let b = if x0 + 1 >= 0 && ((x0 + 1) as usize) < row.len() {
        row[(x0 + 1) as usize] as f32
    } else {
        0.0
    };
    a * (1.0 - frac) + b * frac
}

/// Converts a 3x horizontally oversampled alpha buffer into an LCD RGB/BGR RGBA8 mask using
/// FreeType's standard 5-tap symmetric FIR filter `[0x08, 0x4D, 0x56, 0x4D, 0x08] / 256`
/// to remove color fringing while preserving 3x horizontal sharpness.
fn downsample_lcd_fir(
    src_3x: &[u8],
    left_3x: i32,
    top: i32,
    w_3x: usize,
    h: usize,
    layout: LcdLayout,
    lut: &[u8; 256],
) -> Option<RasterizedGlyph> {
    // Expand by 2 subpixels on each side for the 5-tap filter support.
    let fir_left_3x = left_3x - 2;
    let fir_right_3x = left_3x + w_3x as i32 + 2;

    let px_left = fir_left_3x.div_euclid(3);
    let px_right = (fir_right_3x + 2).div_euclid(3);
    let out_w = (px_right - px_left).max(0) as usize;
    if out_w == 0 || h == 0 || out_w > 1024 || h > 1024 {
        return None;
    }

    const KERNEL: [u32; 5] = [8, 77, 86, 77, 8]; // Sums to 256 (FreeType FT_LCD_FILTER_DEFAULT)
    let mut pixels = vec![0u8; out_w * h * 4];

    for y in 0..h {
        let row = &src_3x[y * w_3x..(y + 1) * w_3x];
        let sample = |sub_x: i32| -> u32 {
            let idx = sub_x - left_3x;
            if idx >= 0 && (idx as usize) < w_3x {
                row[idx as usize] as u32
            } else {
                0
            }
        };
        let filter_at = |sub_x: i32| -> u8 {
            let acc = sample(sub_x - 2) * KERNEL[0]
                + sample(sub_x - 1) * KERNEL[1]
                + sample(sub_x) * KERNEL[2]
                + sample(sub_x + 1) * KERNEL[3]
                + sample(sub_x + 2) * KERNEL[4];
            let v = ((acc + 128) >> 8).min(255) as u8;
            lut[v as usize]
        };

        for x in 0..out_w {
            let base_3x = (px_left + x as i32) * 3;
            let c0 = filter_at(base_3x);
            let c1 = filter_at(base_3x + 1);
            let c2 = filter_at(base_3x + 2);
            let (r, g, b) = match layout {
                LcdLayout::Rgb => (c0, c1, c2),
                LcdLayout::Bgr => (c2, c1, c0),
            };
            let a = r.max(g).max(b);
            let dst = (y * out_w + x) * 4;
            pixels[dst] = r;
            pixels[dst + 1] = g;
            pixels[dst + 2] = b;
            pixels[dst + 3] = a;
        }
    }

    Some(RasterizedGlyph {
        content: GlyphContent::SubpixelLcd,
        left: px_left,
        top,
        width: out_w as u16,
        height: h as u16,
        pixels,
    })
}

/// Applies separable Gaussian blur (`sigma = blur_radius * 0.5`) to an alpha mask.
fn apply_blur_alpha(
    src: &[u8],
    left: i32,
    top: i32,
    w: u32,
    h: u32,
    blur_radius: f32,
) -> Option<RasterizedGlyph> {
    let sigma = (blur_radius * 0.5).clamp(0.4, 16.0);
    let radius = (sigma * 3.0).ceil() as usize;
    let pw = w as usize + radius * 2;
    let ph = h as usize + radius * 2;
    if pw > 1024 || ph > 1024 {
        return None;
    }

    let mut kernel = Vec::with_capacity(radius * 2 + 1);
    let mut sum = 0.0f32;
    let inv_2s2 = 1.0 / (2.0 * sigma * sigma);
    for k in -(radius as isize)..=(radius as isize) {
        let v = (-(k * k) as f32 * inv_2s2).exp();
        kernel.push(v);
        sum += v;
    }
    for v in &mut kernel {
        *v /= sum;
    }

    // Pad input into float buffer.
    let mut tmp = vec![0.0f32; pw * ph];
    let mut horiz = vec![0.0f32; pw * ph];
    for y in 0..h as usize {
        for x in 0..w as usize {
            tmp[(y + radius) * pw + (x + radius)] = src[y * w as usize + x] as f32 / 255.0;
        }
    }

    // Horizontal pass.
    let r_i = radius as isize;
    for y in 0..ph {
        let row_off = y * pw;
        for x in 0..pw {
            let mut acc = 0.0f32;
            for (ki, &kw) in kernel.iter().enumerate() {
                let sx = x as isize + ki as isize - r_i;
                if sx >= 0 && (sx as usize) < pw {
                    acc += tmp[row_off + sx as usize] * kw;
                }
            }
            horiz[row_off + x] = acc;
        }
    }

    // Vertical pass.
    let mut out = vec![0u8; pw * ph];
    for y in 0..ph {
        for x in 0..pw {
            let mut acc = 0.0f32;
            for (ki, &kw) in kernel.iter().enumerate() {
                let sy = y as isize + ki as isize - r_i;
                if sy >= 0 && (sy as usize) < ph {
                    acc += horiz[sy as usize * pw + x] * kw;
                }
            }
            out[y * pw + x] = (acc.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }

    Some(RasterizedGlyph {
        content: GlyphContent::AlphaMask,
        left: left - radius as i32,
        top: top - radius as i32,
        width: pw as u16,
        height: ph as u16,
        pixels: out,
    })
}

fn decode_png_rgba(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    let (w, h) = (info.width, info.height);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    match info.color_type {
        png::ColorType::Rgba => rgba.copy_from_slice(raw),
        png::ColorType::Rgb => {
            for (dst, src) in rgba.chunks_exact_mut(4).zip(raw.chunks_exact(3)) {
                dst[0] = src[0];
                dst[1] = src[1];
                dst[2] = src[2];
                dst[3] = 255;
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for (dst, src) in rgba.chunks_exact_mut(4).zip(raw.chunks_exact(2)) {
                dst[0] = src[0];
                dst[1] = src[0];
                dst[2] = src[0];
                dst[3] = src[1];
            }
        }
        png::ColorType::Grayscale => {
            for (dst, &v) in rgba.chunks_exact_mut(4).zip(raw.iter()) {
                dst[0] = v;
                dst[1] = v;
                dst[2] = v;
                dst[3] = 255;
            }
        }
        _ => return None,
    }
    Some((w, h, rgba))
}

/// Premultiplied area-weighted bilinear/box resampling for color emoji bitmaps.
fn resize_rgba_premul(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dw * dh * 4) as usize];
    let sx_ratio = sw as f32 / dw as f32;
    let sy_ratio = sh as f32 / dh as f32;

    for dy in 0..dh {
        let y0 = dy as f32 * sy_ratio;
        let y1 = (dy + 1) as f32 * sy_ratio;
        let iy0 = (y0.floor() as u32).min(sh - 1);
        let iy1 = (y1.ceil() as u32).clamp(iy0 + 1, sh);

        for dx in 0..dw {
            let x0 = dx as f32 * sx_ratio;
            let x1 = (dx + 1) as f32 * sx_ratio;
            let ix0 = (x0.floor() as u32).min(sw - 1);
            let ix1 = (x1.ceil() as u32).clamp(ix0 + 1, sw);

            let mut acc = [0.0f32; 4];
            let mut weight_sum = 0.0f32;
            for sy in iy0..iy1 {
                let wy = ((sy as f32 + 1.0).min(y1) - (sy as f32).max(y0)).max(0.0);
                for sx in ix0..ix1 {
                    let wx = ((sx as f32 + 1.0).min(x1) - (sx as f32).max(x0)).max(0.0);
                    let w = wx * wy;
                    let i = ((sy * sw + sx) * 4) as usize;
                    let a = src[i + 3] as f32 / 255.0;
                    acc[0] += (src[i] as f32 / 255.0) * a * w;
                    acc[1] += (src[i + 1] as f32 / 255.0) * a * w;
                    acc[2] += (src[i + 2] as f32 / 255.0) * a * w;
                    acc[3] += a * w;
                    weight_sum += w;
                }
            }
            let oi = ((dy * dw + dx) * 4) as usize;
            if weight_sum > 0.0 {
                let inv = 1.0 / weight_sum;
                // Store premultiplied RGBA8 for clean linear blending without dark fringes.
                for c in 0..4 {
                    out[oi + c] = ((acc[c] * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                }
            }
        }
    }
    out
}

/// CPU painter for `COLRv0` and `COLRv1` color glyphs (solid, linear/radial/sweep gradients, transforms, clips, layers).
struct ColrCpuPainter<'a> {
    font_ref: &'a skrifa::FontRef<'a>,
    location: &'a Location,
    palette: &'a [skrifa::color::Color],
    scale: f32,
    left: i32,
    top: i32,
    width: usize,
    height: usize,
    transforms: Vec<ColrTransform>,
    clips: Vec<Vec<f32>>,
    layers: Vec<Vec<f32>>,
    layer_modes: Vec<CompositeMode>,
    scratch: &'a mut Scratch,
}

impl ColrCpuPainter<'_> {
    fn cur_transform(&self) -> ColrTransform {
        *self.transforms.last().unwrap_or(&ColrTransform::IDENTITY)
    }

    fn palette_color(&self, palette_index: u16, alpha: f32) -> [f32; 4] {
        if palette_index == 0xFFFF {
            // Foreground sentinel: default to white so tint/emoji stays visible.
            return [1.0, 1.0, 1.0, alpha.clamp(0.0, 1.0)];
        }
        if let Some(c) = self.palette.get(palette_index as usize) {
            [
                c.red as f32 / 255.0,
                c.green as f32 / 255.0,
                c.blue as f32 / 255.0,
                (c.alpha as f32 / 255.0) * alpha.clamp(0.0, 1.0),
            ]
        } else {
            [0.0, 0.0, 0.0, alpha.clamp(0.0, 1.0)]
        }
    }

    fn rasterize_clip_glyph(&mut self, gid: GlyphId) -> Vec<f32> {
        let mut cmds = Vec::new();
        let outlines = self.font_ref.outline_glyphs();
        if let Some(outline) = outlines.get(gid) {
            let mut pen = RawOutlinePen {
                commands: &mut cmds,
            };
            let _ = outline.draw(DrawSettings::unhinted(Size::unscaled(), self.location), &mut pen);
        }
        let m = self.cur_transform();
        // Map font units -> canvas pixels (Y flipped downward, shifted by -left, -top).
        let xform = Transform::new(
            m.xx * self.scale,
            -m.yx * self.scale,
            m.xy * self.scale,
            -m.yy * self.scale,
            m.dx * self.scale - self.left as f32,
            -m.dy * self.scale - self.top as f32,
        );
        let mut alpha_u8 = vec![0u8; self.width * self.height];
        if !cmds.is_empty() {
            let mut mask = Mask::with_scratch(&cmds, self.scratch);
            mask.style(Style::Fill(Fill::NonZero))
                .origin(Origin::TopLeft)
                .format(Format::Alpha)
                .transform(Some(xform))
                .size(self.width as u32, self.height as u32);
            mask.render_into(&mut alpha_u8, None);
        }
        alpha_u8.into_iter().map(|v| v as f32 / 255.0).collect()
    }

    fn eval_stops(&self, stops: &[ColorStop], t: f32, extend: Extend) -> [f32; 4] {
        if stops.is_empty() {
            return [0.0; 4];
        }
        if stops.len() == 1 {
            return self.palette_color(stops[0].palette_index, stops[0].alpha);
        }
        let t = match extend {
            Extend::Pad => t.clamp(0.0, 1.0),
            Extend::Repeat => t.rem_euclid(1.0),
            Extend::Reflect => {
                let m = t.rem_euclid(2.0);
                if m <= 1.0 { m } else { 2.0 - m }
            }
            _ => t.clamp(0.0, 1.0),
        };
        if t <= stops[0].offset {
            return self.palette_color(stops[0].palette_index, stops[0].alpha);
        }
        for pair in stops.windows(2) {
            if t <= pair[1].offset {
                let span = (pair[1].offset - pair[0].offset).max(1e-6);
                let f = ((t - pair[0].offset) / span).clamp(0.0, 1.0);
                let c0 = self.palette_color(pair[0].palette_index, pair[0].alpha);
                let c1 = self.palette_color(pair[1].palette_index, pair[1].alpha);
                return [
                    c0[0] + (c1[0] - c0[0]) * f,
                    c0[1] + (c1[1] - c0[1]) * f,
                    c0[2] + (c1[2] - c0[2]) * f,
                    c0[3] + (c1[3] - c0[3]) * f,
                ];
            }
        }
        let last = stops.last().unwrap();
        self.palette_color(last.palette_index, last.alpha)
    }
}

impl ColorPainter for ColrCpuPainter<'_> {
    fn push_transform(&mut self, transform: ColrTransform) {
        let cur = self.cur_transform();
        let combined = ColrTransform {
            xx: cur.xx * transform.xx + cur.xy * transform.yx,
            yx: cur.yx * transform.xx + cur.yy * transform.yx,
            xy: cur.xx * transform.xy + cur.xy * transform.yy,
            yy: cur.yx * transform.xy + cur.yy * transform.yy,
            dx: cur.xx * transform.dx + cur.xy * transform.dy + cur.dx,
            dy: cur.yx * transform.dx + cur.yy * transform.dy + cur.dy,
        };
        self.transforms.push(combined);
    }

    fn pop_transform(&mut self) {
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        let mut mask = self.rasterize_clip_glyph(glyph_id);
        if let Some(prev) = self.clips.last() {
            for (m, &p) in mask.iter_mut().zip(prev.iter()) {
                *m *= p;
            }
        }
        self.clips.push(mask);
    }

    fn push_clip_box(&mut self, clip_box: skrifa::raw::types::BoundingBox<f32>) {
        let mut mask = vec![0.0f32; self.width * self.height];
        let x0 = (clip_box.x_min * self.scale - self.left as f32).floor().max(0.0) as usize;
        let x1 = (clip_box.x_max * self.scale - self.left as f32).ceil().clamp(0.0, self.width as f32) as usize;
        let y0 = (-clip_box.y_max * self.scale - self.top as f32).floor().max(0.0) as usize;
        let y1 = (-clip_box.y_min * self.scale - self.top as f32).ceil().clamp(0.0, self.height as f32) as usize;
        for y in y0..y1 {
            for x in x0..x1 {
                mask[y * self.width + x] = 1.0;
            }
        }
        if let Some(prev) = self.clips.last() {
            for (m, &p) in mask.iter_mut().zip(prev.iter()) {
                *m *= p;
            }
        }
        self.clips.push(mask);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        let Some(mut dst) = self.layers.pop() else {
            return;
        };
        let m = self.cur_transform();
        // Invert transform to map canvas pixel (px, py) -> font-unit brush space.
        let det = m.xx * m.yy - m.xy * m.yx;
        let inv_ok = det.abs() > 1e-8;
        let inv_det = if inv_ok { 1.0 / det } else { 0.0 };

        for y in 0..self.height {
            for x in 0..self.width {
                let idx = y * self.width + x;
                let cov = self.clips.last().map_or(1.0, |c| c[idx]);
                if cov <= 1e-4 {
                    continue;
                }
                let rgba = match &brush {
                    Brush::Solid { palette_index, alpha } => {
                        self.palette_color(*palette_index, *alpha)
                    }
                    Brush::LinearGradient { p0, p1, color_stops, extend } => {
                        let fu_x = (x as f32 + 0.5 + self.left as f32) / self.scale;
                        let fu_y = -(y as f32 + 0.5 + self.top as f32) / self.scale;
                        let (bx, by) = if inv_ok {
                            let rx = fu_x - m.dx;
                            let ry = fu_y - m.dy;
                            ((m.yy * rx - m.xy * ry) * inv_det, (-m.yx * rx + m.xx * ry) * inv_det)
                        } else {
                            (fu_x, fu_y)
                        };
                        let dx = p1.x - p0.x;
                        let dy = p1.y - p0.y;
                        let len2 = dx * dx + dy * dy;
                        let t = if len2 > 1e-6 {
                            ((bx - p0.x) * dx + (by - p0.y) * dy) / len2
                        } else {
                            0.0
                        };
                        self.eval_stops(color_stops, t, *extend)
                    }
                    Brush::RadialGradient { c0, r0, c1, r1, color_stops, extend } => {
                        let fu_x = (x as f32 + 0.5 + self.left as f32) / self.scale;
                        let fu_y = -(y as f32 + 0.5 + self.top as f32) / self.scale;
                        let (bx, by) = if inv_ok {
                            let rx = fu_x - m.dx;
                            let ry = fu_y - m.dy;
                            ((m.yy * rx - m.xy * ry) * inv_det, (-m.yx * rx + m.xx * ry) * inv_det)
                        } else {
                            (fu_x, fu_y)
                        };
                        let d = ((bx - c1.x).powi(2) + (by - c1.y).powi(2)).sqrt();
                        let span = (r1 - r0).abs().max(1e-4);
                        let t = ((d - r0.min(*r1)) / span).max(0.0);
                        let _ = c0;
                        self.eval_stops(color_stops, t, *extend)
                    }
                    Brush::SweepGradient { c0, start_angle, end_angle, color_stops, extend } => {
                        let fu_x = (x as f32 + 0.5 + self.left as f32) / self.scale;
                        let fu_y = -(y as f32 + 0.5 + self.top as f32) / self.scale;
                        let (bx, by) = if inv_ok {
                            let rx = fu_x - m.dx;
                            let ry = fu_y - m.dy;
                            ((m.yy * rx - m.xy * ry) * inv_det, (-m.yx * rx + m.xx * ry) * inv_det)
                        } else {
                            (fu_x, fu_y)
                        };
                        let ang = (by - c0.y).atan2(bx - c0.x).to_degrees().rem_euclid(360.0);
                        let span = (end_angle - start_angle).max(1e-4);
                        let t = (ang - start_angle) / span;
                        self.eval_stops(color_stops, t, *extend)
                    }
                };
                let sa = rgba[3] * cov;
                if sa <= 1e-4 {
                    continue;
                }
                let p = idx * 4;
                let inv = 1.0 - sa;
                dst[p] = rgba[0] * sa + dst[p] * inv;
                dst[p + 1] = rgba[1] * sa + dst[p + 1] * inv;
                dst[p + 2] = rgba[2] * sa + dst[p + 2] * inv;
                dst[p + 3] = sa + dst[p + 3] * inv;
            }
        }
        self.layers.push(dst);
    }

    fn push_layer(&mut self, composite_mode: CompositeMode) {
        self.layer_modes.push(composite_mode);
        self.layers.push(vec![0.0f32; self.width * self.height * 4]);
    }

    fn pop_layer(&mut self) {
        let Some(src) = self.layers.pop() else {
            return;
        };
        let _mode = self.layer_modes.pop();
        let Some(dst) = self.layers.last_mut() else {
            return;
        };
        // Standard premultiplied SrcOver compositing onto parent layer.
        for i in (0..src.len()).step_by(4) {
            let sa = src[i + 3];
            if sa <= 1e-4 {
                continue;
            }
            let inv = 1.0 - sa;
            dst[i] = src[i] + dst[i] * inv;
            dst[i + 1] = src[i + 1] + dst[i + 1] * inv;
            dst[i + 2] = src[i + 2] + dst[i + 2] * inv;
            dst[i + 3] = sa + dst[i + 3] * inv;
        }
    }
}
