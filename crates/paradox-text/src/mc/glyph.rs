//! Glyph metrics in the exact units and float formulas of vanilla's `GlyphInfo`, `GlyphBitmap`
//! and `BakedSheetGlyph`.
//!
//! Every number here is computed with the same operations, in the same order and at the same
//! precision as the game does it, so a glyph built from the same resource-pack data lands on the
//! same pixels. Where Java truncates (`(int)` of a double, `Mth.ceil`) the Rust code does too.

/// Index of vanilla's missing-glyph box in every [`super::McText`] glyph table.
pub const MISSING: u32 = 0;
/// Index of the white glyph that underline, strikethrough and backgrounds are drawn with.
pub const WHITE: u32 = 1;
/// Resolution result for a code point that only vanilla can draw (a `ttf` provider, an unknown
/// provider type): the whole string is handed back to the game.
pub const DELEGATE: u32 = u32::MAX;

/// Where the pixels of a glyph come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixels {
    /// A glyph that never produces a quad (`space` providers).
    Empty,
    /// One cell of a decoded `bitmap` sprite sheet.
    Sheet {
        /// Index into the sheet table.
        sheet: u32,
        /// Cell origin in sheet pixels.
        x: u32,
        /// Cell origin in sheet pixels.
        y: u32,
        /// Cell width in pixels (the whole cell, like vanilla, not the trimmed width).
        w: u16,
        /// Cell height in pixels.
        h: u16,
    },
    /// A GNU Unifont glyph: sixteen left-aligned rows in the unihex row pool, drawn from column
    /// `left` to column `right` inclusive.
    Unihex {
        /// Offset of the first of sixteen rows in the row pool.
        rows: u32,
        /// First drawn column (may be outside `0..32`, those columns are blank).
        left: i32,
        /// Last drawn column, inclusive.
        right: i32,
    },
    /// Vanilla's 5x8 missing-glyph box (`SpecialGlyphs.MISSING`).
    Missing,
    /// Vanilla's 5x8 white rectangle (`SpecialGlyphs.WHITE`).
    White,
}

/// A glyph as vanilla's `BakedSheetGlyph` sees it, relative to the pen position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphDef {
    /// `GlyphInfo.getAdvance()`.
    pub advance: f32,
    /// `GlyphInfo.getBoldOffset()`: added to the advance and to the second bold pass.
    pub bold_offset: f32,
    /// `GlyphInfo.getShadowOffset()`.
    pub shadow_offset: f32,
    /// `GlyphBitmap.getLeft()`.
    pub left: f32,
    /// `GlyphBitmap.getRight()`.
    pub right: f32,
    /// `GlyphBitmap.getTop()` (named `up` in `BakedSheetGlyph`).
    pub up: f32,
    /// `GlyphBitmap.getBottom()` (named `down` in `BakedSheetGlyph`).
    pub down: f32,
    /// Pixel source.
    pub pixels: Pixels,
    /// True when every pixel is fully transparent: vanilla draws an invisible quad (the text
    /// shader discards it), here no quad is emitted at all. Bounds still count it.
    pub blank: bool,
}

impl GlyphDef {
    /// `GlyphInfo.getAdvance(boolean bold)`.
    #[inline]
    pub fn advance_for(&self, bold: bool) -> f32 {
        self.advance + if bold { self.bold_offset } else { 0.0 }
    }

    /// `FontSet.hasFishyAdvance`: an advance below zero or above 32, plain or bold. Written as
    /// comparisons, like vanilla, so a NaN advance is not fishy.
    #[allow(clippy::manual_range_contains)]
    pub fn is_fishy(&self) -> bool {
        let plain = self.advance_for(false);
        let bold = self.advance_for(true);
        plain < 0.0 || plain > 32.0 || bold < 0.0 || bold > 32.0
    }

    /// True if the glyph produces a quad.
    #[inline]
    pub fn draws(&self) -> bool {
        !matches!(self.pixels, Pixels::Empty) && !self.blank
    }

    /// Texture size of the glyph in pixels (`GlyphBitmap.getPixelWidth/Height`).
    pub fn pixel_size(&self) -> (u32, u32) {
        match self.pixels {
            Pixels::Empty => (0, 0),
            Pixels::Sheet { w, h, .. } => (u32::from(w), u32::from(h)),
            Pixels::Unihex { left, right, .. } => (unihex_width(left, right).max(0) as u32, 16),
            Pixels::Missing | Pixels::White => (5, 8),
        }
    }

    /// A `space` provider entry: `GlyphInfo.simple(advance)` baked as `EmptyGlyph`.
    pub fn space(advance: f32) -> Self {
        Self {
            advance,
            bold_offset: 1.0,
            shadow_offset: 1.0,
            left: 0.0,
            right: 0.0,
            up: 0.0,
            down: 0.0,
            pixels: Pixels::Empty,
            blank: true,
        }
    }

    /// A `bitmap` provider cell (`BitmapProvider.Glyph` and its anonymous `GlyphBitmap`).
    ///
    /// `scale` is `height / cellHeight` as a float, `advance` is the already truncated integer
    /// advance, `ascent` the provider's integer ascent.
    pub fn bitmap(scale: f32, advance: i32, ascent: i32, pixels: Pixels, blank: bool) -> Self {
        let (w, h) = match pixels {
            Pixels::Sheet { w, h, .. } => (i32::from(w), i32::from(h)),
            _ => (0, 0),
        };
        // getOversample() = 1.0f / scale
        let oversample = 1.0f32 / scale;
        let left = 0.0f32;
        let right = left + w as f32 / oversample;
        // getTop() = 7.0f - getBearingTop(), getBearingTop() = (float) ascent
        let up = 7.0f32 - ascent as f32;
        let down = up + h as f32 / oversample;
        Self {
            advance: advance as f32,
            bold_offset: 1.0,
            shadow_offset: 1.0,
            left,
            right,
            up,
            down,
            pixels,
            blank,
        }
    }

    /// A `unihex` glyph (`UnihexProvider.Glyph`): half-pixel offsets, oversample 2, 16 rows.
    pub fn unihex(rows: u32, left: i32, right: i32, blank: bool) -> Self {
        let width = unihex_width(left, right);
        let oversample = 2.0f32;
        let l = 0.0f32;
        Self {
            advance: width as f32 / 2.0 + 1.0,
            bold_offset: 0.5,
            shadow_offset: 0.5,
            left: l,
            right: l + width as f32 / oversample,
            // getTop() = 7 - getBearingTop(), and the bearing is the default 7.
            up: 0.0,
            down: 0.0 + 16.0 / oversample,
            pixels: Pixels::Unihex { rows, left, right },
            blank,
        }
    }

    /// `SpecialGlyphs.MISSING` / `SpecialGlyphs.WHITE`: a 5x8 image, `GlyphInfo.simple(width + 1)`.
    pub fn special(pixels: Pixels) -> Self {
        Self {
            advance: 6.0,
            bold_offset: 1.0,
            shadow_offset: 1.0,
            left: 0.0,
            right: 5.0,
            up: 0.0,
            down: 8.0,
            pixels,
            blank: false,
        }
    }
}

/// Java's `Mth.ceil(float)`.
#[inline]
pub fn mth_ceil(v: f32) -> i32 {
    let i = v as i32;
    if v > i as f32 { i + 1 } else { i }
}

/// `UnihexProvider.Glyph.width()`: `right - left + 1` in Java's wrapping `int`. A pack's
/// `size_overrides` may put any two integers here, so the subtraction must not trap.
#[inline]
pub fn unihex_width(left: i32, right: i32) -> i32 {
    right.wrapping_sub(left).wrapping_add(1)
}

/// The advance of a bitmap cell: `(int) (0.5 + (double) (actualWidth * scale)) + 1`.
#[inline]
pub fn bitmap_advance(actual_width: i32, scale: f32) -> i32 {
    let scaled = actual_width as f32 * scale;
    (0.5f64 + f64::from(scaled)) as i32 + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmap_advance_truncates_like_java() {
        assert_eq!(bitmap_advance(5, 1.0), 6);
        assert_eq!(bitmap_advance(0, 1.0), 1);
        // 16px cell drawn at height 8: scale 0.5
        assert_eq!(bitmap_advance(7, 0.5), 5);
        // Negative heights (spacer glyphs): Java's (int) truncates toward zero, floor would not.
        assert_eq!(bitmap_advance(1, -3.0), -1);
        assert_eq!(bitmap_advance(3, -1.0), -1);
    }

    #[test]
    fn unihex_metrics_match_vanilla() {
        let g = GlyphDef::unihex(0, 1, 6, false);
        assert_eq!(g.advance, 4.0);
        assert_eq!(g.right, 3.0);
        assert_eq!(g.down, 8.0);
        assert_eq!(g.bold_offset, 0.5);
    }

    #[test]
    fn ceil_matches_mth() {
        assert_eq!(mth_ceil(4.0), 4);
        assert_eq!(mth_ceil(4.5), 5);
        assert_eq!(mth_ceil(-1.5), -1);
    }
}
