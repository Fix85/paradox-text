//! `Font.prepareText` for one string: the port of `Font.PreparedTextBuilder.accept`,
//! `BakedSheetGlyph.renderChar` and `PreparedTextBuilder.visit`.
//!
//! Output quads are in the same coordinates vanilla's vertices use, relative to the origin
//! passed to `prepareText` (the host adds it back), and in vanilla's draw order: background,
//! then per glyph shadow, bold shadow, glyph, bold glyph, then underline and strikethrough with
//! their shadows. The GPU scales them with the GUI scale, exactly like vanilla's quads.

use super::glyph::{DELEGATE, GlyphDef, Pixels, WHITE, mth_ceil};
use super::lines::{Found, LineCache};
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

/// Where the quads of a string go as they are made. The string is prepared by the same code
/// whatever takes its quads: a [`Prepared`] for callers in Rust, the blocks of the output
/// layout ([`WireQuads`]) for [`McText::prepare_wire`].
trait QuadSink {
    /// Empties the sink for a new string.
    fn begin(&mut self);
    /// Makes room for `quads` more quads.
    fn reserve(&mut self, quads: usize);
    /// Appends a quad.
    fn push(&mut self, quad: Quad);
    /// Replaces the first quad: the place of the background, which is known when the string ends.
    fn set_first(&mut self, quad: Quad);
    /// Marks the string as one that changes every frame.
    fn set_volatile(&mut self);
    /// Ends the string: groups its quads into page runs and takes its bounds.
    fn finish(&mut self, bounds: Option<[f32; 4]>);
}

impl QuadSink for Prepared {
    fn begin(&mut self) {
        self.clear();
    }

    fn reserve(&mut self, quads: usize) {
        self.quads.reserve(quads);
    }

    #[inline]
    fn push(&mut self, quad: Quad) {
        self.quads.push(quad);
    }

    fn set_first(&mut self, quad: Quad) {
        self.quads[0] = quad;
    }

    fn set_volatile(&mut self) {
        self.volatile = true;
    }

    fn finish(&mut self, bounds: Option<[f32; 4]>) {
        let mut end = 0usize;
        for run in self.quads.chunk_by(|a, b| a.page == b.page) {
            end += run.len();
            self.runs.push(Run {
                page: run[0].page,
                end: end as u32,
            });
        }
        self.bounds = bounds;
    }
}

/// A string's quads as the blocks of the output layout (see [`wire`]): all their floats, all
/// their ints. A quad is written here once, as it is made, and the blocks are copied out whole;
/// there is no list of [`Quad`]s in between to build and then take apart field by field.
#[derive(Debug, Default)]
pub(super) struct WireQuads {
    /// [`wire::OUT_QUAD_FLOATS`] floats per quad.
    floats: Vec<f32>,
    /// [`wire::OUT_QUAD_INTS`] ints per quad.
    ints: Vec<u32>,
    /// The atlas page of each quad.
    pages: Vec<u16>,
    runs: Vec<Run>,
    bounds: Option<[f32; 4]>,
    volatile: bool,
}

impl WireQuads {
    #[inline]
    fn floats_of(q: &Quad) -> [f32; wire::OUT_QUAD_FLOATS] {
        [q.a[0], q.a[1], q.a[2], q.a[3], q.a[4], q.a[5], q.uv[0], q.uv[1], q.uv[2], q.uv[3], q.z]
    }

    /// Writes the string as [`wire::encode`] writes a [`Prepared`]: `Err(needed)` when `out` is
    /// too small.
    fn encode(&self, epoch: u64, uploads: bool, out: &mut [u8]) -> Result<usize, usize> {
        let head = wire::header(self.pages.len(), self.runs.len(), epoch, self.bounds, self.volatile, uploads);
        wire::encode_blocks(head, &self.runs, &self.floats, &self.ints, out)
    }
}

impl QuadSink for WireQuads {
    fn begin(&mut self) {
        self.floats.clear();
        self.ints.clear();
        self.pages.clear();
        self.runs.clear();
        self.bounds = None;
        self.volatile = false;
    }

    fn reserve(&mut self, quads: usize) {
        self.floats.reserve(quads * wire::OUT_QUAD_FLOATS);
        self.ints.reserve(quads * wire::OUT_QUAD_INTS);
        self.pages.reserve(quads);
    }

    #[inline]
    fn push(&mut self, quad: Quad) {
        self.floats.extend_from_slice(&Self::floats_of(&quad));
        self.ints.extend_from_slice(&[quad.color, quad.flags]);
        self.pages.push(quad.page);
    }

    fn set_first(&mut self, quad: Quad) {
        self.floats[..wire::OUT_QUAD_FLOATS].copy_from_slice(&Self::floats_of(&quad));
        self.ints[..wire::OUT_QUAD_INTS].copy_from_slice(&[quad.color, quad.flags]);
        self.pages[0] = quad.page;
    }

    fn set_volatile(&mut self) {
        self.volatile = true;
    }

    fn finish(&mut self, bounds: Option<[f32; 4]>) {
        let mut end = 0u32;
        for run in self.pages.chunk_by(|a, b| a == b) {
            end += run.len() as u32;
            self.runs.push(Run { page: run[0], end });
        }
        self.bounds = bounds;
    }
}

/// What [`McText::prepare_wire`] keeps between strings: the buffers a string is prepared in,
/// and the lines it was asked for before.
#[derive(Debug, Default)]
pub(super) struct WireScratch {
    quads: WireQuads,
    styles: Vec<StyleRef>,
    lines: LineCache,
}

impl WireScratch {
    /// Forgets the outputs kept for repeated lines: the fonts changed, or the atlas was cleared.
    pub(super) fn forget_lines(&mut self) {
        self.lines.clear();
    }

    /// Strings answered with a kept output.
    pub(super) fn repeated_lines(&self) -> u64 {
        self.lines.hits()
    }
}

/// What [`McText::prepare_wire`] did with a string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireAnswer {
    /// The string is in the output buffer: this many bytes of it, laid out as [`wire`] says.
    Written(usize),
    /// The output buffer is too small. Nothing was written; the string needs this many bytes.
    Grow(usize),
    /// Let the game draw this string, as for [`Outcome::Vanilla`].
    Vanilla,
    /// The input is not a string in the layout [`wire`] describes.
    Malformed,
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
        let outcome = self.prepare_core(styles, glyphs.iter().copied(), glyphs.len(), background, out);
        match outcome {
            Outcome::Ready => self.prepared += 1,
            Outcome::Vanilla => {
                self.delegated += 1;
                out.clear();
            }
        }
        outcome
    }

    /// Prepares one string from the bytes the host sends and writes its quads as the bytes the
    /// host reads (both layouts in [`wire`]): what [`wire::decode`], [`McText::prepare`] and
    /// [`wire::encode`] do one after the other, byte for byte, without the lists in between.
    /// The glyph records are read where they are, and each quad is written once, into the
    /// blocks of the output.
    ///
    /// A string asked for again gets the output kept for it the time before (see
    /// [`McText::repeated_lines`]); text that changes every frame is never kept. The header's
    /// "glyph uploads pending" flag always tells whether [`McText::uploads`] has pixels waiting
    /// now.
    pub fn prepare_wire(&mut self, input: &[u8], out: &mut [u8]) -> WireAnswer {
        // The scratch leaves `self` for the call, so the string can borrow both.
        let mut scratch = std::mem::take(&mut self.wire);
        let answer = self.prepare_wire_in(input, out, &mut scratch);
        self.wire = scratch;
        match answer {
            WireAnswer::Written(_) => self.prepared += 1,
            WireAnswer::Vanilla => self.delegated += 1,
            WireAnswer::Grow(_) | WireAnswer::Malformed => {}
        }
        answer
    }

    fn prepare_wire_in(&mut self, input: &[u8], out: &mut [u8], scratch: &mut WireScratch) -> WireAnswer {
        let Some(parts) = wire::split(input) else {
            return WireAnswer::Malformed;
        };
        // Bytes after the declared records are not part of the string.
        let line = &input[..parts.len];
        let found = scratch.lines.find(line, self.atlas.epoch());
        match found {
            Found::Ready(at) => {
                let kept = scratch.lines.output(at);
                if out.len() < kept.len() {
                    return WireAnswer::Grow(kept.len());
                }
                out[..kept.len()].copy_from_slice(kept);
                // The kept bytes say what was pending then.
                let pending = !self.atlas.uploads().is_empty();
                wire::set_uploads_pending(&mut out[..kept.len()], pending);
                return WireAnswer::Written(kept.len());
            }
            Found::Vanilla => return WireAnswer::Vanilla,
            Found::Untracked | Found::New(_) | Found::Seen(_) => {}
        }

        scratch.styles.clear();
        scratch.styles.extend(parts.styles.chunks_exact(wire::IN_STYLE).map(wire::style_at));
        let glyphs = parts.glyphs.chunks_exact(wire::IN_GLYPH).map(wire::glyph_at);
        let count = parts.glyphs.len() / wire::IN_GLYPH;
        let outcome = self.prepare_core(&scratch.styles, glyphs, count, parts.background, &mut scratch.quads);
        if outcome == Outcome::Vanilla {
            match found {
                Found::New(at) => scratch.lines.note(at, line),
                Found::Seen(at) => scratch.lines.keep_vanilla(at),
                _ => {}
            }
            return WireAnswer::Vanilla;
        }
        let pending = !self.atlas.uploads().is_empty();
        match scratch.quads.encode(self.atlas.epoch(), pending, out) {
            Ok(written) => {
                match found {
                    Found::New(at) => scratch.lines.note(at, line),
                    // Asked for a second time: worth keeping, unless it differs every time.
                    Found::Seen(at) if !scratch.quads.volatile => scratch.lines.keep(at, &out[..written]),
                    _ => {}
                }
                WireAnswer::Written(written)
            }
            Err(needed) => {
                if let Found::New(at) = found {
                    scratch.lines.note(at, line);
                }
                WireAnswer::Grow(needed)
            }
        }
    }

    /// The port itself: one pass over the glyphs, quads into `out` in vanilla's draw order.
    fn prepare_core<S: QuadSink>(
        &mut self,
        styles: &[StyleRef],
        glyphs: impl Iterator<Item = GlyphRef>,
        glyph_count: usize,
        background: u32,
        out: &mut S,
    ) -> Outcome {
        out.begin();
        let mut effects = std::mem::take(&mut self.scratch_effects);
        effects.clear();
        // A glyph is a quad, one more for its shadow, and both again when bold: room for the most
        // any style of this string can ask for, so no push in the loop below grows the vector.
        let mut per_glyph = 1usize;
        for s in styles {
            let passes = (1 + usize::from(s.shadow != 0)) * (1 + usize::from(s.flags & BOLD != 0));
            per_glyph = per_glyph.max(passes);
        }
        out.reserve(glyph_count * per_glyph + 1);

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
            out.push(Quad::default());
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
                out.set_volatile();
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
                        out.push(glyph_quad(&def, italic, x + so, y + so, 0.0, st.shadow, bold, page, uv));
                        if bold {
                            out.push(glyph_quad(&def, italic, x + bo + so, y + so, 0.001, st.shadow, true, page, uv));
                        }
                        z = 0.03;
                    }
                    out.push(glyph_quad(&def, italic, x, y, z, st.color, bold, page, uv));
                    if bold {
                        out.push(glyph_quad(&def, italic, x + bo, y, z + 0.001, st.color, true, page, uv));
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
                        out.set_first(effect_quad(bg.l, bg.t, bg.r, bg.b, 0.0, -0.01, background, page, uv));
                    }
                    out.reserve(effects.len() * 2);
                    for e in &effects {
                        let mut z = 0.01f32;
                        if e.shadow != 0 {
                            out.push(effect_quad(e.x0, e.y0, e.x1, e.y1, e.shadow_offset, z, e.shadow, page, uv));
                            z += 0.03;
                        }
                        out.push(effect_quad(e.x0, e.y0, e.x1, e.y1, 0.0, z, e.color, page, uv));
                    }
                }
                None => outcome = Outcome::Vanilla,
            }
        }

        self.scratch_effects = effects;
        if outcome == Outcome::Vanilla {
            return outcome;
        }

        out.finish((size.l < size.r && size.t < size.b).then_some([size.l, size.t, size.r, size.b]));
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
    use super::{GlyphRef, Prepared, Run, StyleRef};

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
    /// Offset of the output header's flags word.
    pub const OUT_FLAGS: usize = 32;
    /// Output flag: the string changes every frame and must not be cached.
    pub const FLAG_VOLATILE: u32 = 1;
    /// Output flag: the header holds the string's bounds.
    pub const FLAG_BOUNDS: u32 = 2;
    /// Output flag: glyph pixels are waiting to be uploaded.
    pub const FLAG_UPLOADS: u32 = 4;

    #[inline]
    fn u32_at(b: &[u8], o: usize) -> u32 {
        u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
    }

    /// A well-formed input buffer, as the parts of it: nothing is copied.
    pub(super) struct Input<'a> {
        /// The background colour.
        pub(super) background: u32,
        /// The glyph records, [`IN_GLYPH`] bytes each.
        pub(super) glyphs: &'a [u8],
        /// The style records, [`IN_STYLE`] bytes each.
        pub(super) styles: &'a [u8],
        /// Bytes of the whole string: header, glyphs and styles. The buffer may be longer.
        pub(super) len: usize,
    }

    /// Checks an input buffer against the counts in its header. `None` when it is too short
    /// for them, or for a header.
    pub(super) fn split(bytes: &[u8]) -> Option<Input<'_>> {
        if bytes.len() < IN_HEADER {
            return None;
        }
        let n_glyphs = u32_at(bytes, 0) as usize;
        let n_styles = u32_at(bytes, 4) as usize;
        let styles_at = IN_HEADER.checked_add(n_glyphs.checked_mul(IN_GLYPH)?)?;
        let len = styles_at.checked_add(n_styles.checked_mul(IN_STYLE)?)?;
        if bytes.len() < len {
            return None;
        }
        Some(Input {
            background: u32_at(bytes, 8),
            glyphs: &bytes[IN_HEADER..styles_at],
            styles: &bytes[styles_at..len],
            len,
        })
    }

    /// One glyph record.
    #[inline]
    pub(super) fn glyph_at(record: &[u8]) -> GlyphRef {
        let cp = u32_at(record, 0);
        GlyphRef {
            codepoint: cp & 0x7FFF_FFFF,
            style: u32_at(record, 4),
            first: cp >> 31 != 0,
        }
    }

    /// One style record.
    #[inline]
    pub(super) fn style_at(record: &[u8]) -> StyleRef {
        StyleRef {
            font: u32_at(record, 0),
            color: u32_at(record, 4),
            shadow: u32_at(record, 8),
            flags: u32_at(record, 12),
        }
    }

    /// Decodes an input buffer into reusable vectors. Returns the background colour.
    pub fn decode(bytes: &[u8], styles: &mut Vec<StyleRef>, glyphs: &mut Vec<GlyphRef>) -> Option<u32> {
        styles.clear();
        glyphs.clear();
        let input = split(bytes)?;
        // Whole records of a known size: each vector is sized once and filled without a bounds
        // check per byte.
        glyphs.extend(input.glyphs.chunks_exact(IN_GLYPH).map(glyph_at));
        styles.extend(input.styles.chunks_exact(IN_STYLE).map(style_at));
        Some(input.background)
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
        let words = header(p.quads.len(), p.runs.len(), epoch, p.bounds, p.volatile, uploads);
        // The four blocks are split off once, so the loops below write records of a known size.
        let (head, rest) = out[..need].split_at_mut(OUT_HEADER);
        for (dst, v) in head.chunks_exact_mut(4).zip(words) {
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

    /// The words of the output header.
    pub(super) fn header(
        quads: usize,
        runs: usize,
        epoch: u64,
        bounds: Option<[f32; 4]>,
        volatile: bool,
        uploads: bool,
    ) -> [u32; OUT_HEADER / 4] {
        let b = bounds.unwrap_or([0.0; 4]);
        let mut flags = 0;
        if volatile {
            flags |= FLAG_VOLATILE;
        }
        if bounds.is_some() {
            flags |= FLAG_BOUNDS;
        }
        if uploads {
            flags |= FLAG_UPLOADS;
        }
        [
            quads as u32,
            runs as u32,
            epoch as u32,
            (epoch >> 32) as u32,
            b[0].to_bits(),
            b[1].to_bits(),
            b[2].to_bits(),
            b[3].to_bits(),
            flags,
            0,
        ]
    }

    /// Writes a string whose quads are already in the two blocks of the layout: `floats` holds
    /// [`OUT_QUAD_FLOATS`] per quad, `ints` [`OUT_QUAD_INTS`]. The same bytes [`encode`] writes
    /// for the same quads; `Err(needed)` when `out` is too small, and then nothing is written.
    pub(super) fn encode_blocks(
        head: [u32; OUT_HEADER / 4],
        runs: &[Run],
        floats: &[f32],
        ints: &[u32],
        out: &mut [u8],
    ) -> Result<usize, usize> {
        let need = OUT_HEADER + runs.len() * OUT_RUN + (floats.len() + ints.len()) * 4;
        if out.len() < need {
            return Err(need);
        }
        let (h, rest) = out[..need].split_at_mut(OUT_HEADER);
        for (dst, v) in h.chunks_exact_mut(4).zip(head) {
            dst.copy_from_slice(&v.to_le_bytes());
        }
        let (r, rest) = rest.split_at_mut(runs.len() * OUT_RUN);
        for (dst, run) in r.chunks_exact_mut(OUT_RUN).zip(runs) {
            dst[..4].copy_from_slice(&u32::from(run.page).to_le_bytes());
            dst[4..].copy_from_slice(&run.end.to_le_bytes());
        }
        // Each block is one run of four-byte words: a plain copy where the target is little endian.
        let (f, i) = rest.split_at_mut(floats.len() * 4);
        for (dst, v) in f.chunks_exact_mut(4).zip(floats) {
            dst.copy_from_slice(&v.to_le_bytes());
        }
        for (dst, v) in i.chunks_exact_mut(4).zip(ints) {
            dst.copy_from_slice(&v.to_le_bytes());
        }
        Ok(need)
    }

    /// Sets or clears [`FLAG_UPLOADS`] in an encoded string. `out` holds at least a header.
    pub(super) fn set_uploads_pending(out: &mut [u8], pending: bool) {
        let mut word = [0u8; 4];
        word.copy_from_slice(&out[OUT_FLAGS..OUT_FLAGS + 4]);
        let flags = u32::from_le_bytes(word);
        let flags = if pending { flags | FLAG_UPLOADS } else { flags & !FLAG_UPLOADS };
        out[OUT_FLAGS..OUT_FLAGS + 4].copy_from_slice(&flags.to_le_bytes());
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

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::*;
    use crate::mc::glyph::MISSING;

    const WHITE_TEXT: u32 = 0xFFFF_FFFF;
    const WHITE_SHADOW: u32 = 0xFF3F_3F3F;
    /// The colour and the line background of the debug screen.
    const DEBUG_TEXT: u32 = 0xFFE0_E0E0;
    const DEBUG_BACKGROUND: u32 = 0x9050_5050;

    /// The columns of the ASCII glyph `cp` in [`ascii_font`]: eight wide at most, and which of
    /// them are set depends on the code point, so the glyphs differ in width.
    fn ascii_bits(cp: u32) -> u8 {
        cp as u8 | 0x10
    }

    /// Vanilla's advance of that glyph: half its drawn width, plus one.
    fn ascii_advance(cp: u32) -> f32 {
        let bits = ascii_bits(cp);
        let (left, right) = (bits.leading_zeros(), 7 - bits.trailing_zeros());
        (right - left + 1) as f32 / 2.0 + 1.0
    }

    /// The advance of the space in [`ascii_font`]: wider than any glyph, so an obfuscated glyph,
    /// which is replaced by one of its own width, is never replaced by a space.
    const SPACE: f32 = 9.0;

    /// A font with a glyph for every printable ASCII character and for `é`, a space, a negative
    /// space, and one code point only the game can draw.
    fn ascii_font(mc: &mut McText, name: &str) -> u32 {
        let f = mc.define_font(name);
        mc.add_space(f, &[(u32::from(b' '), SPACE), (0xF801, -8.0)]);
        let mut hex = String::new();
        for cp in (0x21u32..0x7F).chain([0xE9]) {
            write!(hex, "{cp:04X}:").unwrap();
            for row in 0..16 {
                let bits = if (4..12).contains(&row) { ascii_bits(cp) } else { 0 };
                write!(hex, "{bits:02X}").unwrap();
            }
            hex.push('\n');
        }
        assert_eq!(mc.add_unihex(f, hex.as_bytes(), &[]), 0x7F - 0x21 + 1);
        mc.add_delegate(f, &[0x4E2D]);
        f
    }

    /// `count` glyphs of 32 x 16 pixels from `from` on: some two thousand of them fill a page.
    fn wide_glyphs(mc: &mut McText, font: u32, from: u32, count: u32) {
        let mut hex = String::new();
        for cp in from..from + count {
            write!(hex, "{cp:04X}:").unwrap();
            for _ in 0..16 {
                hex.push_str("FFFFFFFF");
            }
            hex.push('\n');
        }
        assert_eq!(mc.add_unihex(font, hex.as_bytes(), &[]), count as usize);
    }

    fn engine() -> (McText, u32) {
        let mut mc = McText::new(4);
        mc.begin_reload();
        let f = ascii_font(&mut mc, "t:main");
        mc.end_reload();
        (mc, f)
    }

    fn style(font: u32, color: u32, shadow: u32, flags: u32) -> StyleRef {
        StyleRef { font, color, shadow, flags }
    }

    /// The input for `runs` of text, each in the style of its index; like a component, every run
    /// starts at index 0.
    fn input(styles: &[StyleRef], runs: &[(&str, u32)], background: u32) -> Vec<u8> {
        let mut glyphs = Vec::new();
        for &(text, style) in runs {
            for (i, c) in text.chars().enumerate() {
                glyphs.push(GlyphRef { codepoint: c as u32, style, first: i == 0 });
            }
        }
        wire::encode_input(styles, &glyphs, background)
    }

    /// A line of the debug screen: one style, no shadow.
    fn debug_line(font: u32, text: &str) -> Vec<u8> {
        input(&[style(font, DEBUG_TEXT, 0, 0)], &[(text, 0)], 0)
    }

    /// A name in the tab list: white with its shadow.
    fn tab_name(font: u32, text: &str) -> Vec<u8> {
        input(&[style(font, WHITE_TEXT, WHITE_SHADOW, 0)], &[(text, 0)], 0)
    }

    /// The long way round, which `prepare_wire` must match byte for byte: decode, prepare,
    /// encode. `None` when the game draws the string.
    fn reference(mc: &mut McText, input: &[u8]) -> Option<Vec<u8>> {
        let (mut styles, mut glyphs) = (Vec::new(), Vec::new());
        let background = wire::decode(input, &mut styles, &mut glyphs).expect("a well-formed input");
        let mut prepared = Prepared::default();
        if mc.prepare(&styles, &glyphs, background, &mut prepared) == Outcome::Vanilla {
            return None;
        }
        let pending = !mc.uploads().is_empty();
        let mut out = vec![0u8; wire::encoded_len(&prepared)];
        assert_eq!(wire::encode(&prepared, mc.epoch(), pending, &mut out), Ok(out.len()));
        Some(out)
    }

    /// `prepare_wire` into a buffer with room to spare, which it must leave alone past the string.
    fn fast(mc: &mut McText, input: &[u8]) -> Option<Vec<u8>> {
        let mut out = vec![0xA5u8; 1 << 16];
        match mc.prepare_wire(input, &mut out) {
            WireAnswer::Written(n) => {
                assert!(out[n..].iter().all(|&b| b == 0xA5), "bytes after the string were written");
                out.truncate(n);
                Some(out)
            }
            WireAnswer::Vanilla => None,
            other => panic!("{other:?}"),
        }
    }

    fn word(out: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([out[at], out[at + 1], out[at + 2], out[at + 3]])
    }

    fn quad_count(out: &[u8]) -> usize {
        word(out, 0) as usize
    }

    fn epoch_of(out: &[u8]) -> u64 {
        u64::from(word(out, 8)) | (u64::from(word(out, 12)) << 32)
    }

    fn advance(mc: &mut McText, font: u32, cp: u32) -> f32 {
        let g = mc.resolve(font, cp);
        mc.glyph(g).unwrap().advance
    }

    fn flags_of(out: &[u8]) -> u32 {
        word(out, wire::OUT_FLAGS)
    }

    #[test]
    fn the_bytes_are_those_of_decode_prepare_and_encode() {
        // Two engines in the same state: one goes the long way, the other straight through.
        let (mut long, f) = engine();
        let (mut direct, f2) = engine();
        assert_eq!(f, f2);
        let plain = style(f, DEBUG_TEXT, 0, 0);
        let shadowed = style(f, WHITE_TEXT, WHITE_SHADOW, 0);
        let gold = style(f, 0xFFFF_AA00, 0xFF3F_2A00, BOLD);
        let mut beyond = input(&[plain], &[("ab", 0)], 0);
        // A code point past the last one there is: vanilla draws its missing-glyph box.
        beyond[wire::IN_HEADER + wire::IN_GLYPH..wire::IN_HEADER + wire::IN_GLYPH + 4]
            .copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
        let cases: Vec<Vec<u8>> = vec![
            debug_line(f, "XYZ: 12.345 / 64.00000 / -7.891"),
            input(&[plain], &[("Minecraft 26.2 (vanilla/release)", 0)], DEBUG_BACKGROUND),
            tab_name(f, "Player_17"),
            input(&[gold, shadowed], &[("[ADMIN] ", 0), ("Fix85", 1)], 0),
            input(&[style(f, 0x90FF_FFFF, 0, ITALIC)], &[("spectator", 0)], 0),
            input(&[style(f, WHITE_TEXT, WHITE_SHADOW, BOLD | ITALIC)], &[("Bold, slanted", 0)], 0),
            input(&[style(f, 0xFF55_55FF, WHITE_SHADOW, UNDERLINE | STRIKETHROUGH)], &[("a link", 0)], 0x8000_0000),
            // Styles that alternate glyph by glyph, and one that is never used.
            input(&[plain, gold, shadowed], &[("a", 0), ("b", 1), ("c", 0), ("d", 1)], 0),
            input(&[plain], &[], 0),
            input(&[], &[], 0),
            input(&[], &[], DEBUG_BACKGROUND),
            input(&[shadowed], &[("   ", 0)], 0),
            // Past ASCII, a negative space, and a code point no provider has.
            input(&[shadowed], &[("caf\u{E9} \u{F801}!\u{1F600}", 0)], 0),
            beyond,
            input(&[style(f, WHITE_TEXT, WHITE_SHADOW, OBFUSCATED)], &[("secret text", 0)], 0),
            // The game draws these: a glyph only it has, a style the table does not hold.
            input(&[shadowed], &[("ab\u{4E2D}", 0)], 0),
            input(&[plain], &[("ab", 0), ("c", 5)], 0),
            // A font nobody defined is vanilla's missing font set.
            input(&[style(99, WHITE_TEXT, 0, 0)], &[("??", 0)], 0),
        ];
        // Three times each: new, seen, and then the bytes kept the second time.
        for round in 0..3 {
            for (i, case) in cases.iter().enumerate() {
                assert_eq!(fast(&mut direct, case), reference(&mut long, case), "case {i}, round {round}");
            }
        }
        // Same glyphs placed, same strings counted, whichever way they went.
        assert_eq!(direct.stats(), long.stats());
        assert_eq!(long.repeated_lines(), 0);
        // The third time a line is answered from what was kept, unless another line took its
        // place in between; the obfuscated one never is.
        assert!(direct.repeated_lines() >= 1);
        assert!(direct.repeated_lines() < cases.len() as u64);
    }

    #[test]
    fn a_line_asked_for_again_is_answered_from_the_bytes_kept() {
        let (mut mc, f) = engine();
        let name = tab_name(f, "Steve");
        let first = fast(&mut mc, &name).unwrap();
        // Shadow and glyph for each of five letters.
        assert_eq!(quad_count(&first), 10);
        assert_eq!(mc.repeated_lines(), 0);
        assert_eq!(fast(&mut mc, &name).unwrap(), first);
        assert_eq!(mc.repeated_lines(), 0, "the second time it is prepared, and kept");
        for n in 1..=5 {
            assert_eq!(fast(&mut mc, &name).unwrap(), first);
            assert_eq!(mc.repeated_lines(), n);
        }
        // The same letters in another colour are another line.
        let red = input(&[style(f, 0xFFFF_5555, WHITE_SHADOW, 0)], &[("Steve", 0)], 0);
        assert_ne!(fast(&mut mc, &red).unwrap(), first);
        assert_eq!(mc.repeated_lines(), 5);
        // Every answer counts as a string prepared.
        assert_eq!(mc.stats().prepared, 8);
    }

    #[test]
    fn bytes_after_the_string_are_not_part_of_the_line() {
        let (mut mc, f) = engine();
        let name = tab_name(f, "Alex");
        let mut longer = name.clone();
        longer.extend_from_slice(&[0xEE; 24]);
        let first = fast(&mut mc, &name).unwrap();
        assert_eq!(fast(&mut mc, &longer).unwrap(), first);
        assert_eq!(fast(&mut mc, &name).unwrap(), first);
        assert_eq!(mc.repeated_lines(), 1, "the same line with or without the bytes after it");
    }

    #[test]
    fn lines_that_change_every_frame_are_prepared_and_never_kept() {
        let (mut long, f) = engine();
        let (mut direct, _) = engine();
        for frame in 0..300u32 {
            // What the debug screen shows while the player walks: the same shape, other digits.
            let x = frame as f32 * 0.217;
            for line in [format!("XYZ: {x:.3} / 64.00000 / -7.891"), format!("Chunk: {} 0 {}", frame % 16, frame / 16)] {
                let line = debug_line(f, &line);
                assert_eq!(fast(&mut direct, &line), reference(&mut long, &line), "frame {frame}");
            }
        }
        assert_eq!(direct.repeated_lines(), 0);
        assert_eq!(direct.stats(), long.stats());
    }

    #[test]
    fn obfuscated_text_is_prepared_every_time() {
        let (mut mc, f) = engine();
        let line = input(&[style(f, WHITE_TEXT, 0, OBFUSCATED)], &[("abcdefgh", 0)], 0);
        let mut seen = Vec::new();
        for _ in 0..8 {
            let out = fast(&mut mc, &line).unwrap();
            assert_eq!(flags_of(&out) & wire::FLAG_VOLATILE, wire::FLAG_VOLATILE);
            assert_eq!(quad_count(&out), 8);
            seen.push(out);
        }
        assert_eq!(mc.repeated_lines(), 0);
        // Eight glyphs picked at random eight times over: were the bytes kept, all would be equal.
        assert!(seen.iter().any(|out| *out != seen[0]));
    }

    #[test]
    fn a_string_the_game_draws_is_kept_as_that() {
        let (mut mc, f) = engine();
        let line = tab_name(f, "\u{4E2D}\u{6587}");
        let mut out = [0xA5u8; 256];
        for asked in 1..=4u64 {
            assert_eq!(mc.prepare_wire(&line, &mut out), WireAnswer::Vanilla);
            assert_eq!(mc.repeated_lines(), asked.saturating_sub(2));
            assert_eq!(mc.stats().delegated, asked);
        }
        assert!(out.iter().all(|&b| b == 0xA5), "nothing is written for a string the game draws");
        assert_eq!(mc.stats().prepared, 0);
    }

    #[test]
    fn the_pending_flag_tells_what_waits_now_not_what_waited_then() {
        let (mut mc, f) = engine();
        let name = tab_name(f, "Notch");
        // New glyphs were placed: their pixels wait, and stay waiting while nobody takes them.
        assert_eq!(flags_of(&fast(&mut mc, &name).unwrap()) & wire::FLAG_UPLOADS, wire::FLAG_UPLOADS);
        let kept = fast(&mut mc, &name).unwrap();
        assert_eq!(flags_of(&kept) & wire::FLAG_UPLOADS, wire::FLAG_UPLOADS);
        // The host takes them. The bytes kept say "pending"; the answer must not.
        mc.uploads().clear();
        let after = fast(&mut mc, &name).unwrap();
        assert_eq!(mc.repeated_lines(), 1);
        assert_eq!(flags_of(&after) & wire::FLAG_UPLOADS, 0);
        assert_eq!(flags_of(&after), flags_of(&kept) & !wire::FLAG_UPLOADS);
        assert_eq!(after[..wire::OUT_FLAGS], kept[..wire::OUT_FLAGS]);
        assert_eq!(after[wire::OUT_FLAGS + 4..], kept[wire::OUT_FLAGS + 4..]);
        // Another string places a glyph: now pixels wait again, also for the line that was kept.
        assert!(fast(&mut mc, &tab_name(f, "Q")).is_some());
        assert_eq!(flags_of(&fast(&mut mc, &name).unwrap()) & wire::FLAG_UPLOADS, wire::FLAG_UPLOADS);
        assert_eq!(mc.repeated_lines(), 2);
    }

    #[test]
    fn an_output_too_small_is_told_its_size_and_left_alone() {
        let (mut mc, f) = engine();
        let line = debug_line(f, "Facing: north (Towards negative Z)");
        let whole = fast(&mut mc, &line).unwrap();
        let need = whole.len();
        // Prepared (the first two times) or copied from what was kept (after that), the answer
        // to a buffer that is one byte short, or empty, is the same.
        for round in 0..4 {
            for short in [need - 1, wire::OUT_HEADER, 1, 0] {
                let mut out = vec![0xA5u8; short];
                assert_eq!(mc.prepare_wire(&line, &mut out), WireAnswer::Grow(need), "round {round}, {short} bytes");
                assert!(out.iter().all(|&b| b == 0xA5), "round {round}, {short} bytes");
            }
            let mut exact = vec![0u8; need];
            assert_eq!(mc.prepare_wire(&line, &mut exact), WireAnswer::Written(need), "round {round}");
            assert_eq!(exact, whole, "round {round}");
        }
        // Only what was written counts as a string prepared.
        assert_eq!(mc.stats().prepared, 5);
        // The empty string is a header, and needs room for one.
        mc.uploads().clear();
        let empty = input(&[], &[], 0);
        let mut out = [0u8; wire::OUT_HEADER];
        assert_eq!(mc.prepare_wire(&empty, &mut out[..wire::OUT_HEADER - 1]), WireAnswer::Grow(wire::OUT_HEADER));
        assert_eq!(mc.prepare_wire(&empty, &mut out), WireAnswer::Written(wire::OUT_HEADER));
        assert_eq!((quad_count(&out), word(&out, 4), flags_of(&out)), (0, 0, 0));
    }

    #[test]
    fn a_malformed_input_is_refused_before_anything_is_done() {
        let (mut mc, f) = engine();
        let line = input(&[style(f, WHITE_TEXT, WHITE_SHADOW, BOLD), style(f, 1, 2, UNDERLINE)], &[("Ai", 0), ("x", 1)], 0);
        let mut out = [0xA5u8; 1024];
        // Every shorter buffer, down to nothing.
        for len in 0..line.len() {
            assert_eq!(mc.prepare_wire(&line[..len], &mut out), WireAnswer::Malformed, "{len} bytes");
        }
        // Counts the buffer does not hold, up to ones whose size overflows.
        for (n_glyphs, n_styles) in [(4u32, 2u32), (3, 3), (u32::MAX, 0), (0, u32::MAX), (u32::MAX, u32::MAX)] {
            let mut bad = line.clone();
            bad[0..4].copy_from_slice(&n_glyphs.to_le_bytes());
            bad[4..8].copy_from_slice(&n_styles.to_le_bytes());
            assert_eq!(mc.prepare_wire(&bad, &mut out), WireAnswer::Malformed, "{n_glyphs} glyphs, {n_styles} styles");
        }
        assert!(out.iter().all(|&b| b == 0xA5));
        let stats = mc.stats();
        assert_eq!((stats.prepared, stats.delegated, stats.placed), (0, 0, 0));
        // The whole string is fine, and a malformed one before it left nothing behind.
        assert!(matches!(mc.prepare_wire(&line, &mut out), WireAnswer::Written(_)));
    }

    #[test]
    fn kept_lines_do_not_outlive_the_fonts() {
        let (mut mc, f) = engine();
        let name = tab_name(f, "Herobrine");
        let before = fast(&mut mc, &name).unwrap();
        assert_eq!(fast(&mut mc, &name).unwrap(), before);
        assert_eq!(fast(&mut mc, &name).unwrap(), before);
        assert_eq!(mc.repeated_lines(), 1);
        assert_eq!(quad_count(&before), 18);

        // A reload gives the same font id to a font in which every letter is a space.
        mc.begin_reload();
        let again = mc.define_font("t:main");
        assert_eq!(again, f);
        let spaces: Vec<(u32, f32)> = (0x20u32..0x7F).map(|cp| (cp, 3.0)).collect();
        mc.add_space(again, &spaces);
        mc.end_reload();
        let after = fast(&mut mc, &name).unwrap();
        assert_eq!(mc.repeated_lines(), 1, "the line is prepared again with the new font");
        assert_eq!(quad_count(&after), 0);
        assert_eq!(epoch_of(&after), mc.epoch());
        assert_ne!(epoch_of(&after), epoch_of(&before));
    }

    #[test]
    fn kept_lines_do_not_outlive_the_atlas() {
        // One page, and more glyphs of 32 x 16 than it holds.
        let mut mc = McText::new(1);
        mc.begin_reload();
        let f = ascii_font(&mut mc, "t:main");
        wide_glyphs(&mut mc, f, 0x5000, 3000);
        mc.end_reload();
        let epoch = mc.begin_frame();

        let name = tab_name(f, "Dinnerbone");
        let before = fast(&mut mc, &name).unwrap();
        assert_eq!(fast(&mut mc, &name).unwrap(), before);
        assert_eq!(fast(&mut mc, &name).unwrap(), before);
        assert_eq!(mc.repeated_lines(), 1);
        assert_eq!(epoch_of(&before), epoch);

        // A string of all the wide glyphs fills the page: the game draws that one.
        let wide: String = (0x5000u32..0x5000 + 3000).filter_map(char::from_u32).collect();
        assert_eq!(wide.chars().count(), 3000);
        assert_eq!(fast(&mut mc, &tab_name(f, &wide)), None);
        // Until the frame ends the page is what it was, and so is the line kept from it.
        assert_eq!(mc.epoch(), epoch);
        assert_eq!(fast(&mut mc, &name).unwrap(), before);
        assert_eq!(mc.repeated_lines(), 2);

        // The next frame starts with an empty page: the quads kept point at glyphs that are gone.
        assert_eq!(mc.begin_frame(), epoch + 1);
        let after = fast(&mut mc, &name).unwrap();
        assert_eq!(mc.repeated_lines(), 2, "the line is prepared again on the new page");
        assert_eq!(epoch_of(&after), epoch + 1);
        assert_eq!(flags_of(&after) & wire::FLAG_UPLOADS, wire::FLAG_UPLOADS, "its glyphs are placed anew");
        assert_eq!(Some(after), reference(&mut mc, &name));
    }

    #[test]
    fn ascii_and_the_rest_resolve_to_the_same_glyphs_cold_and_cached() {
        let (mut mc, f) = engine();
        for pass in 0..2 {
            for cp in 0x21u32..0x7F {
                assert_eq!(advance(&mut mc, f, cp), ascii_advance(cp), "U+{cp:04X}, pass {pass}");
            }
            // The space provider comes first, for the space and far past ASCII.
            assert_eq!(advance(&mut mc, f, 0x20), SPACE);
            assert_eq!(advance(&mut mc, f, 0xF801), -8.0);
            assert_eq!(advance(&mut mc, f, 0xE9), ascii_advance(0xE9));
            // What no provider has is the missing glyph, on both sides of the last ASCII code point.
            for cp in [0, 0x1F, 0x7F, 0x80, 0xFF, 0x100, 0x10_FFFF, 0x11_0000, u32::MAX] {
                assert_eq!(mc.resolve(f, cp), MISSING, "U+{cp:04X}, pass {pass}");
            }
            assert_eq!(mc.resolve(f, 0x4E2D), DELEGATE, "pass {pass}");
            // Font 0, and a font nobody defined, draw the missing glyph for everything.
            for font in [0, 77, u32::MAX] {
                assert_eq!(mc.resolve(font, u32::from(b'A')), MISSING);
                assert_eq!(mc.resolve(font, 0x4E2D), MISSING);
            }
        }
        // A width is the sum of the same advances.
        let want: f32 = "F3: 60 fps".chars().map(|c| if c == ' ' { SPACE } else { ascii_advance(c as u32) }).sum();
        assert_eq!(mc.width(f, "F3: 60 fps", false), Some(want));
        assert_eq!(mc.width(f, "\u{4E2D}", false), None);
    }

    #[test]
    fn a_delegated_ascii_code_point_stays_delegated() {
        let mut mc = McText::new(4);
        mc.begin_reload();
        let f = mc.define_font("t:ttf");
        mc.add_delegate(f, &[u32::from(b'A'), 0x100]);
        mc.end_reload();
        for _ in 0..2 {
            assert_eq!(mc.resolve(f, u32::from(b'A')), DELEGATE);
            assert_eq!(mc.resolve(f, 0x100), DELEGATE);
            assert_eq!(mc.resolve(f, u32::from(b'B')), MISSING);
        }
        let mut out = [0u8; 512];
        assert_eq!(mc.prepare_wire(&tab_name(f, "BAB"), &mut out), WireAnswer::Vanilla);
        assert!(matches!(mc.prepare_wire(&tab_name(f, "BB"), &mut out), WireAnswer::Written(_)));
    }
}
