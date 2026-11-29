//! Reference linear-light, gamma-correct CPU compositor with true LCD subpixel RGB blending
//! and PNG export. Used for visual inspection, golden tests, and headless verification.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use crate::atlas::AtlasFormat;
use crate::batch::{GlyphInstance, GlyphShaderKind, RectInstance, TextBatch};
use crate::engine::TextEngine;
use crate::error::TextError;
use crate::layout::DecorationLayer;
use crate::batch::FilterMode;
use crate::style::{Color, DecorationStyle};

/// RGBA8 sRGB framebuffer for CPU compositing and PNG export.
pub struct CpuSurface {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl CpuSurface {
    /// Creates a new surface filled with `background`.
    pub fn new(width: u32, height: u32, background: Color) -> Self {
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        for px in pixels.chunks_exact_mut(4) {
            px[0] = background.r;
            px[1] = background.g;
            px[2] = background.b;
            px[3] = background.a;
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// Surface width in pixels.
    #[inline]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Surface height in pixels.
    #[inline]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Direct RGBA8 pixel buffer (row-major).
    #[inline]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Mutable RGBA8 pixel buffer.
    #[inline]
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        &mut self.pixels
    }

    /// Fills an axis-aligned rectangle with alpha blending (useful for card backgrounds in examples).
    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        if color.a == 0 || w <= 0.0 || h <= 0.0 {
            return;
        }
        let x0 = x.floor().max(0.0) as u32;
        let y0 = y.floor().max(0.0) as u32;
        let x1 = (x + w).ceil().min(self.width as f32).max(0.0) as u32;
        let y1 = (y + h).ceil().min(self.height as f32).max(0.0) as u32;

        let sa = color.a as f32 / 255.0;
        let sr = srgb_to_linear(color.r);
        let sg = srgb_to_linear(color.g);
        let sb = srgb_to_linear(color.b);

        for py in y0..y1 {
            for px in x0..x1 {
                self.blend_pixel_linear(px, py, sr, sg, sb, sa);
            }
        }
    }

    /// Draws an entire [`TextBatch`] using the engine's live CPU atlas backing buffers.
    ///
    /// Performs physically accurate linear-light sRGB blending for both grayscale alpha masks
    /// and per-channel LCD RGB/BGR subpixel masks, plus nearest/bilinear sampling for bitmaps.
    pub fn draw_batch(&mut self, engine: &TextEngine, batch: &TextBatch) {
        // 1. Backgrounds and below-glyph decorations.
        for r in &batch.rects {
            if matches!(
                r.decoration_layer(),
                DecorationLayer::Background | DecorationLayer::BelowGlyphs
            ) {
                self.draw_decoration_rect(r);
            }
        }

        // 2. Glyph instances in batch order.
        for g in &batch.glyphs {
            self.draw_glyph(engine, g);
        }

        // 3. Above-glyph decorations (strikethrough).
        for r in &batch.rects {
            if r.decoration_layer() == DecorationLayer::AboveGlyphs {
                self.draw_decoration_rect(r);
            }
        }
    }

    fn draw_decoration_rect(&mut self, r: &RectInstance) {
        let color = r.color();
        match r.decoration_style() {
            DecorationStyle::Solid => self.fill_rect(r.x, r.y, r.width, r.height, color),
            DecorationStyle::Dashed => {
                let dash = (r.height * 4.0).max(4.0);
                let gap = (r.height * 2.5).max(3.0);
                let mut cx = r.x;
                let end = r.x + r.width;
                while cx < end {
                    let seg = dash.min(end - cx);
                    self.fill_rect(cx, r.y, seg, r.height, color);
                    cx += dash + gap;
                }
            }
            DecorationStyle::Dotted => {
                let dot = r.height.max(1.5);
                let step = dot * 2.0;
                let mut cx = r.x;
                let end = r.x + r.width;
                while cx < end {
                    self.fill_rect(cx, r.y, dot.min(end - cx), r.height, color);
                    cx += step;
                }
            }
            DecorationStyle::Wavy => {
                let period = (r.height * 4.0).max(5.0);
                let amp = (r.height * 0.9).max(1.2);
                let x0 = r.x.floor() as i32;
                let x1 = (r.x + r.width).ceil() as i32;
                for ix in x0..x1 {
                    let phase = ((ix as f32 - r.x) / period) * std::f32::consts::TAU;
                    let wy = r.y + phase.sin() * amp;
                    self.fill_rect(ix as f32, wy, 1.0, r.height.max(1.0), color);
                }
            }
        }
    }

    fn draw_glyph(&mut self, engine: &TextEngine, g: &GlyphInstance) {
        if g.width <= 0.0 || g.height <= 0.0 {
            return;
        }
        let format = g.atlas_format();
        let Some((page_pixels, side)) = engine.atlas_page_pixels(format, g.page as usize) else {
            return;
        };
        let side_f = side as f32;
        let side_u = side as usize;
        let color = g.color();
        if color.a == 0 {
            return;
        }
        let alpha_mul = color.a as f32 / 255.0;
        let sr = srgb_to_linear(color.r);
        let sg = srgb_to_linear(color.g);
        let sb = srgb_to_linear(color.b);

        let x0 = g.x.floor().max(0.0) as u32;
        let y0 = g.y.floor().max(0.0) as u32;
        let x1 = (g.x + g.width).ceil().min(self.width as f32).max(0.0) as u32;
        let y1 = (g.y + g.height).ceil().min(self.height as f32).max(0.0) as u32;

        let nearest = g.filter_mode() == FilterMode::Nearest;
        let kind = g.kind();

        for py in y0..y1 {
            let v_t = ((py as f32 + 0.5) - g.y) / g.height;
            if !(0.0..=1.0).contains(&v_t) {
                continue;
            }
            let tv = (g.v0 + (g.v1 - g.v0) * v_t) * side_f;

            for px in x0..x1 {
                let u_t = ((px as f32 + 0.5) - g.x) / g.width;
                if !(0.0..=1.0).contains(&u_t) {
                    continue;
                }
                let tu = (g.u0 + (g.u1 - g.u0) * u_t) * side_f;

                match (format, kind) {
                    (AtlasFormat::Alpha8, _) => {
                        let cov = if nearest {
                            sample_r8_nearest(page_pixels, side_u, tu, tv)
                        } else {
                            sample_r8_bilinear(page_pixels, side_u, tu, tv)
                        };
                        let eff_a = cov * alpha_mul;
                        if eff_a > 1e-4 {
                            self.blend_pixel_linear(px, py, sr, sg, sb, eff_a);
                        }
                    }
                    (AtlasFormat::Rgba8, GlyphShaderKind::SubpixelLcd) => {
                        let [cr, cg, cb, _] = sample_rgba8_bilinear(page_pixels, side_u, tu, tv);
                        let ar = cr * alpha_mul;
                        let ag = cg * alpha_mul;
                        let ab = cb * alpha_mul;
                        if ar.max(ag).max(ab) > 1e-4 {
                            self.blend_pixel_lcd_linear(px, py, sr, sg, sb, ar, ag, ab);
                        }
                    }
                    (AtlasFormat::Rgba8, _) => {
                        // Premultiplied RGBA8 (color emoji or colored Minecraft resource-pack icon).
                        let [pr, pg, pb, pa] = if nearest {
                            sample_rgba8_nearest(page_pixels, side_u, tu, tv)
                        } else {
                            sample_rgba8_bilinear(page_pixels, side_u, tu, tv)
                        };
                        let sa = pa * alpha_mul;
                        if sa > 1e-4 {
                            let tr = color.r as f32 / 255.0;
                            let tg = color.g as f32 / 255.0;
                            let tb = color.b as f32 / 255.0;
                            // Unpremultiply to convert cleanly into linear light, then composite.
                            let ur = (pr / pa).clamp(0.0, 1.0) * tr;
                            let ug = (pg / pa).clamp(0.0, 1.0) * tg;
                            let ub = (pb / pa).clamp(0.0, 1.0) * tb;
                            self.blend_pixel_linear(
                                px,
                                py,
                                srgb_f32_to_linear(ur),
                                srgb_f32_to_linear(ug),
                                srgb_f32_to_linear(ub),
                                sa,
                            );
                        }
                    }
                }
            }
        }
    }

    #[inline]
    fn blend_pixel_linear(&mut self, x: u32, y: u32, sr: f32, sg: f32, sb: f32, sa: f32) {
        let idx = ((y * self.width + x) * 4) as usize;
        let dr = srgb_to_linear(self.pixels[idx]);
        let dg = srgb_to_linear(self.pixels[idx + 1]);
        let db = srgb_to_linear(self.pixels[idx + 2]);
        let da = self.pixels[idx + 3] as f32 / 255.0;

        let out_a = sa + da * (1.0 - sa);
        if out_a <= 1e-5 {
            return;
        }
        let inv = 1.0 - sa;
        let or = (sr * sa + dr * da * inv) / out_a;
        let og = (sg * sa + dg * da * inv) / out_a;
        let ob = (sb * sa + db * da * inv) / out_a;

        self.pixels[idx] = linear_to_srgb(or);
        self.pixels[idx + 1] = linear_to_srgb(og);
        self.pixels[idx + 2] = linear_to_srgb(ob);
        self.pixels[idx + 3] = (out_a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn blend_pixel_lcd_linear(
        &mut self,
        x: u32,
        y: u32,
        sr: f32,
        sg: f32,
        sb: f32,
        ar: f32,
        ag: f32,
        ab: f32,
    ) {
        let idx = ((y * self.width + x) * 4) as usize;
        let dr = srgb_to_linear(self.pixels[idx]);
        let dg = srgb_to_linear(self.pixels[idx + 1]);
        let db = srgb_to_linear(self.pixels[idx + 2]);
        let da = self.pixels[idx + 3] as f32 / 255.0;

        let or = sr * ar + dr * (1.0 - ar);
        let og = sg * ag + dg * (1.0 - ag);
        let ob = sb * ab + db * (1.0 - ab);
        let oa = ar.max(ag).max(ab) + da * (1.0 - ar.max(ag).max(ab));

        self.pixels[idx] = linear_to_srgb(or);
        self.pixels[idx + 1] = linear_to_srgb(og);
        self.pixels[idx + 2] = linear_to_srgb(ob);
        self.pixels[idx + 3] = (oa.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    }

    /// Saves the surface as an RGBA PNG file on disk.
    pub fn save_png(&self, path: impl AsRef<Path>) -> Result<(), TextError> {
        let file = File::create(path)?;
        let writer = BufWriter::new(file);
        let mut encoder = png::Encoder::new(writer, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut png_writer = encoder
            .write_header()
            .map_err(|e| TextError::Image(e.to_string()))?;
        png_writer
            .write_image_data(&self.pixels)
            .map_err(|e| TextError::Image(e.to_string()))?;
        Ok(())
    }
}

#[inline]
fn srgb_to_linear(v: u8) -> f32 {
    srgb_f32_to_linear(v as f32 / 255.0)
}

#[inline]
fn srgb_f32_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb(l: f32) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let s = if l <= 0.0031308 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

#[inline]
fn sample_r8_nearest(buf: &[u8], side: usize, u: f32, v: f32) -> f32 {
    let x = (u.floor() as isize).clamp(0, side as isize - 1) as usize;
    let y = (v.floor() as isize).clamp(0, side as isize - 1) as usize;
    buf[y * side + x] as f32 / 255.0
}

#[inline]
fn sample_r8_bilinear(buf: &[u8], side: usize, u: f32, v: f32) -> f32 {
    let fx = (u - 0.5).clamp(0.0, (side - 1) as f32);
    let fy = (v - 0.5).clamp(0.0, (side - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(side - 1);
    let y1 = (y0 + 1).min(side - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let c00 = buf[y0 * side + x0] as f32;
    let c10 = buf[y0 * side + x1] as f32;
    let c01 = buf[y1 * side + x0] as f32;
    let c11 = buf[y1 * side + x1] as f32;

    let top = c00 + (c10 - c00) * tx;
    let bot = c01 + (c11 - c01) * tx;
    (top + (bot - top) * ty) / 255.0
}

#[inline]
fn sample_rgba8_nearest(buf: &[u8], side: usize, u: f32, v: f32) -> [f32; 4] {
    let x = (u.floor() as isize).clamp(0, side as isize - 1) as usize;
    let y = (v.floor() as isize).clamp(0, side as isize - 1) as usize;
    let i = (y * side + x) * 4;
    [
        buf[i] as f32 / 255.0,
        buf[i + 1] as f32 / 255.0,
        buf[i + 2] as f32 / 255.0,
        buf[i + 3] as f32 / 255.0,
    ]
}

#[inline]
fn sample_rgba8_bilinear(buf: &[u8], side: usize, u: f32, v: f32) -> [f32; 4] {
    let fx = (u - 0.5).clamp(0.0, (side - 1) as f32);
    let fy = (v - 0.5).clamp(0.0, (side - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(side - 1);
    let y1 = (y0 + 1).min(side - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let i00 = (y0 * side + x0) * 4;
    let i10 = (y0 * side + x1) * 4;
    let i01 = (y1 * side + x0) * 4;
    let i11 = (y1 * side + x1) * 4;

    let mut out = [0.0f32; 4];
    for c in 0..4 {
        let top = buf[i00 + c] as f32 + (buf[i10 + c] as f32 - buf[i00 + c] as f32) * tx;
        let bot = buf[i01 + c] as f32 + (buf[i11 + c] as f32 - buf[i01 + c] as f32) * tx;
        out[c] = (top + (bot - top) * ty) / 255.0;
    }
    out
}
