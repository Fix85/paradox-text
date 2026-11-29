//! A CPU stand-in for the GPU: draws [`Prepared`] quads the way vanilla's `rendertype_text`
//! shader and the rasteriser do (pixel-centre sampling, NEAREST texels, `alpha < 0.1` discard,
//! source-over blending), for tests and offline renders of resource packs.

use super::{McText, McUpload, PAGE_SIDE, Prepared};

/// Atlas pages mirrored on the CPU, fed from [`McText::uploads`].
#[derive(Default)]
pub struct CpuAtlas {
    pages: Vec<Vec<u8>>,
}

impl CpuAtlas {
    /// Applies every queued upload of `mc`.
    pub fn sync(&mut self, mc: &mut McText) {
        let uploads: Vec<McUpload> = mc.uploads().drain(..).collect();
        for u in uploads {
            let page = u.page as usize;
            while self.pages.len() <= page {
                self.pages.push(vec![0u8; (PAGE_SIDE * PAGE_SIDE * 4) as usize]);
            }
            let dst = &mut self.pages[page];
            let w = u.width as usize;
            for row in 0..u.height as usize {
                let d = ((u.y as usize + row) * PAGE_SIDE as usize + u.x as usize) * 4;
                dst[d..d + w * 4].copy_from_slice(&u.rgba[row * w * 4..(row + 1) * w * 4]);
            }
        }
    }

    fn texel(&self, page: u16, u: f32, v: f32) -> [f32; 4] {
        let Some(p) = self.pages.get(page as usize) else {
            return [0.0; 4];
        };
        let s = PAGE_SIDE as f32;
        let x = ((u * s).floor() as i64).clamp(0, PAGE_SIDE as i64 - 1) as usize;
        let y = ((v * s).floor() as i64).clamp(0, PAGE_SIDE as i64 - 1) as usize;
        let o = (y * PAGE_SIDE as usize + x) * 4;
        [
            f32::from(p[o]) / 255.0,
            f32::from(p[o + 1]) / 255.0,
            f32::from(p[o + 2]) / 255.0,
            f32::from(p[o + 3]) / 255.0,
        ]
    }
}

/// An RGBA8 framebuffer.
pub struct Canvas {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Straight RGBA8.
    pub rgba: Vec<u8>,
}

impl Canvas {
    /// A canvas filled with `argb`.
    pub fn new(width: u32, height: u32, argb: u32) -> Self {
        let px = [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8, (argb >> 24) as u8];
        Self {
            width,
            height,
            rgba: px.repeat((width * height) as usize),
        }
    }

    /// Draws `p` with its origin at GUI (`ox`, `oy`) and `scale` pixels per GUI unit.
    pub fn draw(&mut self, atlas: &CpuAtlas, p: &Prepared, ox: f32, oy: f32, scale: f32) {
        for q in &p.quads {
            let c = q.corners(ox, oy);
            // Corners: TL, BL, BR, TR for glyphs; (x0,y1), (x1,y1), (x1,y0), (x0,y0) for effects.
            let effect = q.flags & super::Q_EFFECT != 0;
            let (tl, bl, br, tr) = if effect { (c[3], c[0], c[1], c[2]) } else { (c[0], c[1], c[2], c[3]) };
            let y0 = tl[1] * scale;
            let y1 = bl[1] * scale;
            let row0 = (y0 - 0.5).ceil().max(0.0) as i64;
            let row1 = ((y1 - 0.5).ceil() as i64).min(self.height as i64);
            let col = [
                ((q.color >> 16) & 255) as f32 / 255.0,
                ((q.color >> 8) & 255) as f32 / 255.0,
                (q.color & 255) as f32 / 255.0,
                (q.color >> 24) as f32 / 255.0,
            ];
            for py in row0..row1 {
                let cy = py as f32 + 0.5;
                let t = (cy - y0) / (y1 - y0);
                let left = (tl[0] + (bl[0] - tl[0]) * t) * scale;
                let right = (tr[0] + (br[0] - tr[0]) * t) * scale;
                let v = q.uv[1] + (q.uv[3] - q.uv[1]) * t;
                let col0 = (left - 0.5).ceil().max(0.0) as i64;
                let col1 = ((right - 0.5).ceil() as i64).min(self.width as i64);
                for px in col0..col1 {
                    let cx = px as f32 + 0.5;
                    let s = (cx - left) / (right - left);
                    let u = q.uv[0] + (q.uv[2] - q.uv[0]) * s;
                    let tex = atlas.texel(q.page, u, v);
                    let src = [tex[0] * col[0], tex[1] * col[1], tex[2] * col[2], tex[3] * col[3]];
                    if src[3] < 0.1 {
                        continue;
                    }
                    let o = ((py as u32 * self.width + px as u32) * 4) as usize;
                    for k in 0..3 {
                        let d = f32::from(self.rgba[o + k]) / 255.0;
                        self.rgba[o + k] = ((src[k] * src[3] + d * (1.0 - src[3])) * 255.0).round() as u8;
                    }
                    let da = f32::from(self.rgba[o + 3]) / 255.0;
                    self.rgba[o + 3] = ((src[3] + da * (1.0 - src[3])) * 255.0).round() as u8;
                }
            }
        }
    }

    /// Writes the canvas as a PNG.
    pub fn save_png(&self, path: &std::path::Path) -> std::io::Result<()> {
        let file = std::fs::File::create(path)?;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), self.width, self.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().map_err(std::io::Error::other)?;
        w.write_image_data(&self.rgba).map_err(std::io::Error::other)?;
        Ok(())
    }

    /// The pixel at (`x`, `y`) as ARGB.
    pub fn pixel(&self, x: u32, y: u32) -> u32 {
        let o = ((y * self.width + x) * 4) as usize;
        u32::from(self.rgba[o + 3]) << 24
            | u32::from(self.rgba[o]) << 16
            | u32::from(self.rgba[o + 1]) << 8
            | u32::from(self.rgba[o + 2])
    }
}
