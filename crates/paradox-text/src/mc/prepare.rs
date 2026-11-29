//! `Font.prepareText` for one string: the port of `Font.PreparedTextBuilder.accept`,
//! `BakedSheetGlyph.renderChar` and `PreparedTextBuilder.visit`.
//!
//! Output quads are in the same coordinates vanilla's vertices use, relative to the origin
//! passed to `prepareText` (the host adds it back), and in vanilla's draw order: background,
//! then per glyph shadow, bold shadow, glyph, bold glyph, then underline and strikethrough with
//! their shadows. The GPU scales them with the GUI scale, exactly like vanilla's quads.

use super::glyph::{DELEGATE, GlyphDef, Pixels, WHITE, mth_ceil};
use super::McText;

/// Style flag: `Style.isBold()`.
pub const BOLD: u32 = 1;
/// Style flag: `Style.isItalic()`.
pub const ITALIC: u32 = 2;
/// Style flag: `Style.isUnderlined()`.
pub const UNDERLINE: u32 = 4;
/// Style flag: `Style.isStrikethrough()`.
pub const STRIKETHROUGH: u32 = 8;
/// Style flag: `Style.isObfuscated()`.
pub const OBFUSCATED: u32 = 16;

/// A style as `PreparedTextBuilder.accept` resolves it: colours already passed through
/// `getTextColor` / `getShadowColor` (ARGB, 0 shadow = none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct StyleRef {
    /// Font id from [`McText::font_id`].
    pub font: u32,
    /// Text colour, ARGB.
    pub color: u32,
    /// Shadow colour, ARGB, or 0 for no shadow.
    pub shadow: u32,
    /// [`BOLD`] | [`ITALIC`] | [`UNDERLINE`] | [`STRIKETHROUGH`] | [`OBFUSCATED`].
    pub flags: u32,
}

/// One code point of the sequence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GlyphRef {
    /// Unicode scalar value.
    pub codepoint: u32,
    /// Index into the style table.
    pub style: u32,
    /// True when the sink received index 0 for it (`FormattedCharSink.accept(index, ...)`):
    /// vanilla starts that glyph's underline and strikethrough one unit to its left.
    pub first: bool,
}

/// Quad flag: the glyph is italic (`BakedSheetGlyph` shears the top by `1 - up / 4` and the
/// bottom by `1 - down / 4`).
pub const Q_ITALIC: u32 = 1;
/// Quad flag: bold pass, the quad grows by `0.1` on every side (`extraThickness`).
pub const Q_EXTRA: u32 = 2;
/// Quad flag: an underline, strikethrough or background rectangle (`EffectInstance`).
pub const Q_EFFECT: u32 = 4;

/// One textured quad, in the terms vanilla computes its vertices from.
///
/// The host adds the `prepareText` origin `(X, Y)` and then repeats vanilla's float operations
/// in vanilla's order, so even non-dyadic values (the bold `0.1`, a bitmap's `w / (1 / scale)`)
/// round exactly as they do in the game:
///
/// - glyph: `x = X + a[0]`, `y = Y + a[1]`, `x0 = x + a[2]`, `x1 = x + a[3]`, `y0 = y + a[4]`,
///   `y1 = y + a[5]`; corners `(x0 + top - e, y0 - e)`, `(x0 + bottom - e, y1 + e)`,
///   `(x1 + bottom + e, y1 + e)`, `(x1 + top + e, y0 - e)` with `top = 1 - 0.25 * a[4]` and
///   `bottom = 1 - 0.25 * a[5]` when italic, `e = 0.1` for [`Q_EXTRA`];
/// - effect: `x0 = (X + a[0]) + a[4]`, `y0 = (Y + a[1]) + a[4]`, `x1 = (X + a[2]) + a[4]`,
///   `y1 = (Y + a[3]) + a[4]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quad {
    /// See the type documentation.
    pub a: [f32; 6],
    /// `u0, v0, u1, v1`.
    pub uv: [f32; 4],
    /// Vertex colour, ARGB.
    pub color: u32,
    /// Z for world text; flat GUI drawing uses 0.
    pub z: f32,
    /// [`Q_ITALIC`] | [`Q_EXTRA`] | [`Q_EFFECT`].
    pub flags: u32,
    /// Atlas page.
    pub page: u16,
}

impl Quad {
    /// Vertex positions after adding the origin, as vanilla computes them: top-left, bottom-left,
    /// bottom-right, top-right for glyphs; `(x0, y1), (x1, y1), (x1, y0), (x0, y0)` for effects.
    pub fn corners(&self, ox: f32, oy: f32) -> [[f32; 2]; 4] {
        let a = &self.a;
        if self.flags & Q_EFFECT != 0 {
            let o = a[4];
            let x0 = (ox + a[0]) + o;
            let y0 = (oy + a[1]) + o;
            let x1 = (ox + a[2]) + o;
            let y1 = (oy + a[3]) + o;
            return [[x0, y1], [x1, y1], [x1, y0], [x0, y0]];
        }
        let x = ox + a[0];
        let y = oy + a[1];
        let x0 = x + a[2];
        let x1 = x + a[3];
        let y0 = y + a[4];
        let y1 = y + a[5];
        let italic = self.flags & Q_ITALIC != 0;
        let top = if italic { 1.0 - 0.25 * a[4] } else { 0.0 };
        let bottom = if italic { 1.0 - 0.25 * a[5] } else { 0.0 };
        let e = if self.flags & Q_EXTRA != 0 { 0.1f32 } else { 0.0 };
        [
            [x0 + top - e, y0 - e],
            [x0 + bottom - e, y1 + e],
            [x1 + bottom + e, y1 + e],
            [x1 + top + e, y0 - e],
        ]
    }
}

/// Consecutive quads on the same atlas page: one draw element on the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Run {
    /// Atlas page.
    pub page: u16,
    /// One past the last quad of the run.
    pub end: u32,
}

/// Result of preparing one string.
#[derive(Clone, Debug, Default)]
pub struct Prepared {
    /// Quads in draw order.
    pub quads: Vec<Quad>,
    /// Page runs over `quads`.
    pub runs: Vec<Run>,
    /// `PreparedText.bounds()` before rounding: left, top, right, bottom. `None` when empty.
    pub bounds: Option<[f32; 4]>,
    /// The string has obfuscated glyphs: it changes every frame and must not be cached.
    pub volatile: bool,
}

impl Prepared {
    fn clear(&mut self) {
        self.quads.clear();
        self.runs.clear();
        self.bounds = None;
        self.volatile = false;
    }
}

/// What the host should do with a prepared string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Draw the quads in [`Prepared`].
    Ready,
    /// Let the game draw this string: it needs a glyph only vanilla has (`ttf`), or the atlas is
    /// full until the next frame.
    Vanilla,
}

/// An underline or strikethrough (`EffectInstance`), drawn after all glyphs.
#[derive(Clone, Copy, Debug)]
pub(super) struct Effect {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    color: u32,
    shadow: u32,
    shadow_offset: f32,
}

#[derive(Clone, Copy)]
struct Bounds {
    l: f32,
    t: f32,
    r: f32,
    b: f32,
}

impl Bounds {
    const fn empty() -> Self {
        Self {
            l: f32::MAX,
            t: f32::MAX,
            r: -f32::MAX,
            b: -f32::MAX,
        }
    }

    #[inline]
    fn mark(&mut self, l: f32, t: f32, r: f32, b: f32) {
        self.l = self.l.min(l);
        self.t = self.t.min(t);
        self.r = self.r.max(r);
        self.b = self.b.max(b);
    }
}

/// `BakedSheetGlyph.render`: one quad of a glyph at pen (`x`, `y`).
#[inline]
#[allow(clippy::too_many_arguments)]
fn glyph_quad(
    def: &GlyphDef,
    italic: bool,
    x: f32,
    y: f32,
    z: f32,
    color: u32,
    bold_pass: bool,
    page: u16,
    uv: [f32; 4],
) -> Quad {
    Quad {
        a: [x, y, def.left, def.right, def.up, def.down],
        uv,
        color,
        z,
        flags: if italic { Q_ITALIC } else { 0 } | if bold_pass { Q_EXTRA } else { 0 },
        page,
    }
}

/// `BakedSheetGlyph.buildEffect`: a rectangle moved by `off`.
#[inline]
#[allow(clippy::too_many_arguments)]
fn effect_quad(x0: f32, y0: f32, x1: f32, y1: f32, off: f32, z: f32, color: u32, page: u16, uv: [f32; 4]) -> Quad {
    Quad {
        a: [x0, y0, x1, y1, off, 0.0],
        uv,
        color,
        z,
        flags: Q_EFFECT,
        page,
    }
}

impl McText {
    /// Prepares one string at origin (0, 0). `background` is the ARGB background colour (alpha
    /// 0 for none). Returns [`Outcome::Vanilla`] when the game must draw the string itself.
    pub fn prepare(
        &mut self,
        styles: &[StyleRef],
        glyphs: &[GlyphRef],
        background: u32,
        out: &mut Prepared,
    ) -> Outcome {
        let outcome = self.prepare_inner(styles, glyphs, background, out);
        match outcome {
            Outcome::Ready => self.prepared += 1,
            Outcome::Vanilla => {
                self.delegated += 1;
                out.clear();
            }
        }
        outcome
    }

    fn prepare_inner(
        &mut self,
        styles: &[StyleRef],
        glyphs: &[GlyphRef],
        background: u32,
        out: &mut Prepared,
    ) -> Outcome {
        out.clear();
        let mut effects = std::mem::take(&mut self.scratch_effects);
        effects.clear();
        // A glyph is a quad, one more for its shadow, and both again when bold: room for the most
        // any style of this string can ask for, so no push in the loop below grows the vector.
        let mut per_glyph = 1usize;
        for s in styles {
            let passes = (1 + usize::from(s.shadow != 0)) * (1 + usize::from(s.flags & BOLD != 0));
            per_glyph = per_glyph.max(passes);
        }
        out.quads.reserve(glyphs.len() * per_glyph + 1);

        let has_bg = background >> 24 != 0;
        let mut size = Bounds::empty();
        let mut bg = Bounds::empty();
        let y = 0.0f32;
        let mut x = 0.0f32;
        // The constructor calls markBackground(x, y, 0).
        if has_bg {
            bg.mark(x - 1.0, y - 1.0, x, y + 9.0);
            size.mark(bg.l, bg.t, bg.r, bg.b);
            // visit() draws the background first: its slot is filled in at the end.
            out.quads.push(Quad::default());
        }

        let mut outcome = Outcome::Ready;
        // Glyphs come in runs of one style: the table is read when the index changes, not per
        // glyph. No index equals the initial value, so the first glyph always reads it.
        let mut style_at = u64::MAX;
        let mut st = StyleRef::default();
        for g in glyphs {
            if u64::from(g.style) != style_at {
                let Some(&s) = styles.get(g.style as usize) else {
                    outcome = Outcome::Vanilla;
                    break;
                };
                st = s;
                style_at = u64::from(g.style);
            }
            let mut gi = self.resolve(st.font, g.codepoint);
            if st.flags & OBFUSCATED != 0 && g.codepoint != u32::from(b' ') {
                if gi == DELEGATE {
                    outcome = Outcome::Vanilla;
                    break;
                }
                let w = mth_ceil(self.glyphs[gi as usize].advance_for(false));
                gi = self.random_glyph(st.font, w);
                out.volatile = true;
            }
            if gi == DELEGATE {
                outcome = Outcome::Vanilla;
                break;
            }
            let def = self.glyphs[gi as usize];
            let bold = st.flags & BOLD != 0;
            let italic = st.flags & ITALIC != 0;
            let advance = def.advance_for(bold);
            // `index == 0 ? x - 1 : x`: only the first glyph's effects reach one unit to the left.
            let effect_x0 = if g.first { x - 1.0 } else { x };
            let so = def.shadow_offset;
            let bo = if bold { def.bold_offset } else { 0.0 };
            let has_shadow = st.shadow != 0;

            if !matches!(def.pixels, Pixels::Empty) {
                // TextRenderable.Styled bounds of BakedSheetGlyph.GlyphInstance.
                let top = 1.0 - 0.25 * def.up;
                let bottom = 1.0 - 0.25 * def.down;
                let e = if bold { 0.1 } else { 0.0 };
                let l = x + def.left + if italic { top.min(bottom) } else { 0.0 } - e;
                let t = y + def.up - e;
                let r = x + def.right + if has_shadow { so } else { 0.0 } + if italic { top.max(bottom) } else { 0.0 } + e;
                let b = y + def.down + if has_shadow { so } else { 0.0 } + e;
                size.mark(l, t, r, b);

                if def.draws() {
                    let Some((page, uv)) = self.ensure_slot(gi) else {
                        outcome = Outcome::Vanilla;
                        break;
                    };
                    let mut z = 0.0f32;
                    if has_shadow {
                        out.quads.push(glyph_quad(&def, italic, x + so, y + so, 0.0, st.shadow, bold, page, uv));
                        if bold {
                            out.quads.push(glyph_quad(&def, italic, x + bo + so, y + so, 0.001, st.shadow, true, page, uv));
                        }
                        z = 0.03;
                    }
                    out.quads.push(glyph_quad(&def, italic, x, y, z, st.color, bold, page, uv));
                    if bold {
                        out.quads.push(glyph_quad(&def, italic, x + bo, y, z + 0.001, st.color, true, page, uv));
                    }
                }
            }

            if has_bg {
                bg.mark(x - 1.0, y - 1.0, x + advance, y + 9.0);
                size.mark(bg.l, bg.t, bg.r, bg.b);
            }
            if st.flags & STRIKETHROUGH != 0 {
                let e = Effect {
                    x0: effect_x0,
                    y0: y + 4.5 - 1.0,
                    x1: x + advance,
                    y1: y + 4.5,
                    color: st.color,
                    shadow: st.shadow,
                    shadow_offset: so,
                };
                mark_effect(&mut size, &e);
                effects.push(e);
            }
            if st.flags & UNDERLINE != 0 {
                let e = Effect {
                    x0: effect_x0,
                    y0: y + 9.0 - 1.0,
                    x1: x + advance,
                    y1: y + 9.0,
                    color: st.color,
                    shadow: st.shadow,
                    shadow_offset: so,
                };
                mark_effect(&mut size, &e);
                effects.push(e);
            }
            x += advance;
        }

        if outcome == Outcome::Ready && (has_bg || !effects.is_empty()) {
            match self.ensure_slot(WHITE) {
                Some((page, uv)) => {
                    // visit(): background, glyphs, effects.
                    if has_bg {
                        out.quads[0] = effect_quad(bg.l, bg.t, bg.r, bg.b, 0.0, -0.01, background, page, uv);
                    }
                    out.quads.reserve(effects.len() * 2);
                    for e in &effects {
                        let mut z = 0.01f32;
                        if e.shadow != 0 {
                            out.quads.push(effect_quad(e.x0, e.y0, e.x1, e.y1, e.shadow_offset, z, e.shadow, page, uv));
                            z += 0.03;
                        }
                        out.quads.push(effect_quad(e.x0, e.y0, e.x1, e.y1, 0.0, z, e.color, page, uv));
                    }
                }
                None => outcome = Outcome::Vanilla,
            }
        }

        self.scratch_effects = effects;
        if outcome == Outcome::Vanilla {
            return outcome;
        }

        let mut end = 0usize;
        for run in out.quads.chunk_by(|a, b| a.page == b.page) {
            end += run.len();
            out.runs.push(Run {
                page: run[0].page,
                end: end as u32,
            });
        }
        out.bounds = (size.l < size.r && size.t < size.b).then_some([size.l, size.t, size.r, size.b]);
        Outcome::Ready
    }
}

/// `EffectInstance` bounds: the shadow widens the right and bottom edges.
fn mark_effect(size: &mut Bounds, e: &Effect) {
    let so = if e.shadow != 0 { e.shadow_offset } else { 0.0 };
    size.mark(e.x0, e.y0, e.x1 + so, e.y1 + so);
}

/// Byte layouts shared with the JNI bridge (little endian throughout).
///
/// Input:
/// ```text
/// u32 glyph_count, u32 style_count, u32 background_argb, u32 reserved
/// glyph_count x { u32 codepoint | first << 31, u32 style }
/// style_count x { u32 font, u32 color_argb, u32 shadow_argb, u32 flags }
/// ```
/// Output:
/// ```text
/// u32 quad_count, u32 run_count, u64 epoch, f32 left, f32 top, f32 right, f32 bottom,
/// u32 flags (1 = volatile, 2 = has bounds, 4 = glyph uploads pending), u32 reserved
/// run_count x { u32 page, u32 end }
/// quad_count x { f32 a[6], u0, v0, u1, v1, z }      (floats of all quads, one block)
/// quad_count x { u32 argb, u32 flags }               (ints of all quads, one block)
/// ```
pub mod wire {
    use super::{GlyphRef, Prepared, StyleRef};

    /// Input header size in bytes.
    pub const IN_HEADER: usize = 16;
    /// Bytes per input style.
    pub const IN_STYLE: usize = 16;
    /// Bytes per input glyph.
    pub const IN_GLYPH: usize = 8;
    /// Output header size in bytes.
    pub const OUT_HEADER: usize = 40;
    /// Bytes per output run.
    pub const OUT_RUN: usize = 8;
    /// Floats per output quad.
    pub const OUT_QUAD_FLOATS: usize = 11;
    /// Ints per output quad.
    pub const OUT_QUAD_INTS: usize = 2;
    /// Bytes per output quad.
    pub const OUT_QUAD: usize = (OUT_QUAD_FLOATS + OUT_QUAD_INTS) * 4;

    #[inline]
    fn u32_at(b: &[u8], o: usize) -> u32 {
        u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
    }

    /// Decodes an input buffer into reusable vectors. Returns the background colour.
    pub fn decode(bytes: &[u8], styles: &mut Vec<StyleRef>, glyphs: &mut Vec<GlyphRef>) -> Option<u32> {
        styles.clear();
        glyphs.clear();
        if bytes.len() < IN_HEADER {
            return None;
        }
        let n_glyphs = u32_at(bytes, 0) as usize;
        let n_styles = u32_at(bytes, 4) as usize;
        let background = u32_at(bytes, 8);
        let styles_at = IN_HEADER.checked_add(n_glyphs.checked_mul(IN_GLYPH)?)?;
        let need = styles_at.checked_add(n_styles.checked_mul(IN_STYLE)?)?;
        if bytes.len() < need {
            return None;
        }
        // Whole records of a known size: each vector is sized once and filled without a bounds
        // check per byte.
        glyphs.extend(bytes[IN_HEADER..styles_at].chunks_exact(IN_GLYPH).map(|g| {
            let cp = u32_at(g, 0);
            GlyphRef {
                codepoint: cp & 0x7FFF_FFFF,
                style: u32_at(g, 4),
                first: cp >> 31 != 0,
            }
        }));
        styles.extend(bytes[styles_at..need].chunks_exact(IN_STYLE).map(|s| StyleRef {
            font: u32_at(s, 0),
            color: u32_at(s, 4),
            shadow: u32_at(s, 8),
            flags: u32_at(s, 12),
        }));
        Some(background)
    }

    /// Bytes [`encode`] needs for `p`.
    pub fn encoded_len(p: &Prepared) -> usize {
        OUT_HEADER + p.runs.len() * OUT_RUN + p.quads.len() * OUT_QUAD
    }

    /// Encodes `p` into `out`. `Err(needed)` when `out` is too small. `uploads` sets the
    /// "glyph uploads pending" flag, so the host only drains uploads when there are some.
    pub fn encode(p: &Prepared, epoch: u64, uploads: bool, out: &mut [u8]) -> Result<usize, usize> {
        let need = encoded_len(p);
        if out.len() < need {
            return Err(need);
        }
        let b = p.bounds.unwrap_or([0.0; 4]);
        let flags = u32::from(p.volatile) | if p.bounds.is_some() { 2 } else { 0 } | if uploads { 4 } else { 0 };
        let header: [u32; OUT_HEADER / 4] = [
            p.quads.len() as u32,
            p.runs.len() as u32,
            epoch as u32,
            (epoch >> 32) as u32,
            b[0].to_bits(),
            b[1].to_bits(),
            b[2].to_bits(),
            b[3].to_bits(),
            flags,
            0,
        ];
        // The four blocks are split off once, so the loops below write records of a known size.
        let (head, rest) = out[..need].split_at_mut(OUT_HEADER);
        for (dst, v) in head.chunks_exact_mut(4).zip(header) {
            dst.copy_from_slice(&v.to_le_bytes());
        }
        let (runs, rest) = rest.split_at_mut(p.runs.len() * OUT_RUN);
        for (dst, r) in runs.chunks_exact_mut(OUT_RUN).zip(&p.runs) {
            dst[..4].copy_from_slice(&u32::from(r.page).to_le_bytes());
            dst[4..].copy_from_slice(&r.end.to_le_bytes());
        }
        // One pass over the quads fills both of their blocks.
        let (floats, ints) = rest.split_at_mut(p.quads.len() * OUT_QUAD_FLOATS * 4);
        let records = floats.chunks_exact_mut(OUT_QUAD_FLOATS * 4).zip(ints.chunks_exact_mut(OUT_QUAD_INTS * 4));
        for ((f, i), q) in records.zip(&p.quads) {
            let v = [q.a[0], q.a[1], q.a[2], q.a[3], q.a[4], q.a[5], q.uv[0], q.uv[1], q.uv[2], q.uv[3], q.z];
            for (dst, x) in f.chunks_exact_mut(4).zip(v) {
                dst.copy_from_slice(&x.to_le_bytes());
            }
            i[..4].copy_from_slice(&q.color.to_le_bytes());
            i[4..].copy_from_slice(&q.flags.to_le_bytes());
        }
        Ok(need)
    }

    /// Encodes an input buffer (used by tests and benchmarks; the game builds it in Java).
    pub fn encode_input(styles: &[StyleRef], glyphs: &[GlyphRef], background: u32) -> Vec<u8> {
        let mut v = Vec::with_capacity(IN_HEADER + styles.len() * IN_STYLE + glyphs.len() * IN_GLYPH);
        for x in [glyphs.len() as u32, styles.len() as u32, background, 0] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        for g in glyphs {
            v.extend_from_slice(&(g.codepoint | (u32::from(g.first) << 31)).to_le_bytes());
            v.extend_from_slice(&g.style.to_le_bytes());
        }
        for s in styles {
            for x in [s.font, s.color, s.shadow, s.flags] {
                v.extend_from_slice(&x.to_le_bytes());
            }
        }
        v
    }
}
