//! Paragraph layout engine: UAX #14 line breaking, BiDi visual line reordering (UAX #9 L2),
//! alignment (`Left`, `Center`, `Right`, `Start`, `End`, `Justify`), `max_lines` + ellipsis,
//! exact decoration/background rectangles, and interactive hit-testing / caret / selection geometry.

use std::sync::Arc;

use unicode_linebreak::linebreaks;

use crate::font::FontRegistry;
use crate::shaper::{GlyphSource, ShapedGlyph, TextShaper};
use crate::style::{
    Color, DecorationStyle, LineHeight, ParagraphOptions, RichText, TextAlign, TextOverflow,
    TextStyle, WrapMode,
};

/// Axis-aligned rectangle in logical pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Left X coordinate.
    pub x: f32,
    /// Top Y coordinate.
    pub y: f32,
    /// Rectangle width.
    pub width: f32,
    /// Rectangle height.
    pub height: f32,
}

impl Rect {
    /// Creates a new rectangle.
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Computes intersection with another rectangle, returning `None` if disjoint.
    #[inline]
    pub fn intersect(self, other: Self) -> Option<Self> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = (self.x + self.width).min(other.x + other.width);
        let y1 = (self.y + self.height).min(other.y + other.height);
        (x1 > x0 && y1 > y0).then_some(Self::new(x0, y0, x1 - x0, y1 - y0))
    }
}

/// Draw layer for solid rectangles (span backgrounds, underlines, overlines, strikethroughs).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DecorationLayer {
    /// Span background highlight (drawn behind shadows & glyphs).
    Background = 0,
    /// Underline / overline (drawn below glyphs).
    BelowGlyphs = 1,
    /// Strikethrough (drawn above glyphs).
    AboveGlyphs = 2,
}

/// Positioned solid decoration or background rectangle produced by layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutDecoration {
    /// Rectangle in logical layout coordinates.
    pub rect: Rect,
    /// Color of the decoration or background.
    pub color: Color,
    /// Z-order layer relative to glyphs.
    pub layer: DecorationLayer,
    /// Pattern (`Solid`, `Dashed`, `Dotted`, `Wavy`).
    pub style: DecorationStyle,
    /// Rich-text span the decoration belongs to (its shadow follows the span's shadow).
    pub span_index: usize,
}

/// Positioned glyph ready for rasterization and draw-list emission.
#[derive(Clone, Debug)]
pub struct PlacedGlyph {
    /// Font or custom resource-pack provider source.
    pub source: GlyphSource,
    /// Logical pen X coordinate on the line (before glyph bearing).
    pub x: f32,
    /// Logical baseline Y coordinate (before glyph bearing).
    pub baseline_y: f32,
    /// Horizontal advance in logical pixels.
    pub advance: f32,
    /// Span index inside the paragraph's [`RichText`].
    pub span_index: usize,
    /// Cluster byte start in paragraph text.
    pub cluster_start: usize,
    /// Cluster byte end in paragraph text.
    pub cluster_end: usize,
    /// BiDi visual level (even = LTR, odd = RTL).
    pub bidi_level: u8,
    /// True if whitespace.
    pub is_whitespace: bool,
}

/// Metrics and glyph slice of one visual wrapped line.
#[derive(Clone, Debug)]
pub struct LayoutLine {
    /// Logical byte range `[byte_start, byte_end)` in the paragraph text.
    pub byte_start: usize,
    /// Exclusive byte end in the paragraph text.
    pub byte_end: usize,
    /// Index range inside [`TextLayout::glyphs`].
    pub glyph_start: usize,
    /// Exclusive end index inside [`TextLayout::glyphs`].
    pub glyph_end: usize,
    /// Visual left X offset of the line after alignment.
    pub x: f32,
    /// Visual top Y coordinate of the line box.
    pub y: f32,
    /// Measured ink/advance width of the line (excluding trailing whitespace).
    pub width: f32,
    /// Total height of the line box.
    pub height: f32,
    /// Baseline Y coordinate in paragraph space (`y + ascent_offset`).
    pub baseline_y: f32,
    /// True if truncated with an ellipsis (`…`).
    pub ellipsized: bool,
}

/// Result of hit-testing a 2D point against a [`TextLayout`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitTestResult {
    /// Nearest valid UTF-8 byte index in the paragraph string.
    pub byte_index: usize,
    /// Line index containing the hit.
    pub line_index: usize,
    /// True if the point was inside the vertical and horizontal line bounds.
    pub is_inside: bool,
}

/// Immutable, reference-counted shaped and wrapped paragraph layout.
#[derive(Clone, Debug)]
pub struct TextLayout {
    /// Original rich text spans (retained for styling, shadows, outlines, hit-testing).
    pub rich: Arc<RichText>,
    /// Layout options used to build this layout.
    pub options: ParagraphOptions,
    /// Resolved paragraph base direction (`true` = RTL).
    pub is_rtl: bool,
    /// Total bounding width in logical pixels (maximum visual line width).
    pub width: f32,
    /// Total bounding height in logical pixels.
    pub height: f32,
    /// Visual wrapped lines in top-to-bottom order.
    pub lines: Vec<LayoutLine>,
    /// All positioned glyphs across all lines, in visual left-to-right order per line.
    pub glyphs: Vec<PlacedGlyph>,
    /// Backgrounds, underlines, overlines, and strikethroughs in logical coordinates.
    pub decorations: Vec<LayoutDecoration>,
    /// Font registry generation when this layout was created.
    pub font_generation: u64,
}

impl TextLayout {
    /// Computes the paragraph layout for `rich` under `options`.
    pub(crate) fn compute(
        registry: &FontRegistry,
        shaper: &mut TextShaper,
        rich: Arc<RichText>,
        options: ParagraphOptions,
    ) -> Self {
        let mut lines = Vec::new();
        let mut glyphs = Vec::new();
        let mut decorations = Vec::new();
        let mut max_line_width = 0.0f32;
        let mut cursor_y = 0.0f32;
        let mut para_rtl_first = false;
        let mut first_para = true;

        // Split hard line breaks (`\n`, `\r\n`) into logical paragraphs.
        let hard_ranges = split_hard_lines(&rich.text);
        let max_lines = options.max_lines.unwrap_or(usize::MAX);

        'outer: for (hard_idx, (h_start, h_end)) in hard_ranges.iter().copied().enumerate() {
            if lines.len() >= max_lines {
                break;
            }

            let (shaped, para_rtl) = shaper.shape_line(
                registry,
                &rich,
                h_start,
                h_end,
                options.direction,
            );
            if first_para {
                para_rtl_first = para_rtl;
                first_para = false;
            }

            // Empty hard line still occupies vertical line height.
            if shaped.is_empty() {
                let fallback_style = style_at(&rich, h_start);
                let (lh, asc) = compute_line_box_metrics(registry, fallback_style);
                lines.push(LayoutLine {
                    byte_start: h_start,
                    byte_end: h_end,
                    glyph_start: glyphs.len(),
                    glyph_end: glyphs.len(),
                    x: 0.0,
                    y: cursor_y,
                    width: 0.0,
                    height: lh,
                    baseline_y: cursor_y + asc,
                    ellipsized: false,
                });
                cursor_y += lh;
                continue;
            }

            // Wrap logical glyphs into visual lines using UAX #14 break opportunities.
            let line_slices = wrap_shaped_line(&rich.text, h_start, h_end, &shaped, options);
            let total_wrapped = line_slices.len();

            for (w_idx, slice) in line_slices.into_iter().enumerate() {
                let is_last_allowed = lines.len() + 1 == max_lines;
                let has_more_content =
                    w_idx + 1 < total_wrapped || hard_idx + 1 < hard_ranges.len();
                let need_ellipsis = options.overflow == TextOverflow::Ellipsis
                    && ((is_last_allowed && has_more_content)
                        || (options.wrap == WrapMode::NoWrap
                            && options.max_width.is_some_and(|mw| slice.width > mw)));

                let mut line_glyphs: Vec<ShapedGlyph> = shaped[slice.start..slice.end].to_vec();
                let mut ellipsized = false;

                if need_ellipsis {
                    if let Some(mw) = options.max_width {
                        truncate_with_ellipsis(
                            registry,
                            shaper,
                            &rich,
                            &mut line_glyphs,
                            mw,
                        );
                        ellipsized = true;
                    }
                }

                // Trim trailing whitespace width for alignment & bounding box measurement.
                let visible_end = line_glyphs
                    .iter()
                    .rposition(|g| !g.is_whitespace)
                    .map_or(0, |i| i + 1);
                let content_width: f32 = line_glyphs[..visible_end]
                    .iter()
                    .map(|g| g.x_advance)
                    .sum::<f32>()
                    .max(0.0);

                // Compute line height & baseline from tallest span on this line.
                let (line_height, baseline_off) =
                    compute_slice_metrics(registry, &rich, &line_glyphs, h_start);

                // Apply UAX #9 Rule L2 visual BiDi reordering on this wrapped line.
                reorder_bidi_visual(&mut line_glyphs);

                // Horizontal alignment & optional justification.
                let align_box = options.max_width.unwrap_or(content_width);
                let is_last_line_of_para = w_idx + 1 == total_wrapped;
                let justify_extra = if options.align == TextAlign::Justify
                    && !is_last_line_of_para
                    && !ellipsized
                    && options.max_width.is_some()
                    && content_width < align_box
                {
                    let ws_count = line_glyphs[..visible_end]
                        .iter()
                        .filter(|g| g.is_whitespace)
                        .count();
                    if ws_count > 0 {
                        (align_box - content_width) / ws_count as f32
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };

                let effective_width = if justify_extra > 0.0 {
                    align_box
                } else {
                    content_width
                };
                let effective_align = match options.align {
                    TextAlign::Start => {
                        if para_rtl {
                            TextAlign::Right
                        } else {
                            TextAlign::Left
                        }
                    }
                    TextAlign::End => {
                        if para_rtl {
                            TextAlign::Left
                        } else {
                            TextAlign::Right
                        }
                    }
                    other => other,
                };
                let line_x = match effective_align {
                    TextAlign::Left | TextAlign::Justify | TextAlign::Start => 0.0,
                    TextAlign::Center => ((align_box - effective_width) * 0.5).max(0.0),
                    TextAlign::Right | TextAlign::End => (align_box - effective_width).max(0.0),
                };

                let glyph_start = glyphs.len();
                let baseline_y = cursor_y + baseline_off;
                let mut pen_x = line_x;

                for g in &line_glyphs {
                    let adv = if justify_extra > 0.0 && g.is_whitespace {
                        g.x_advance + justify_extra
                    } else {
                        g.x_advance
                    };
                    glyphs.push(PlacedGlyph {
                        source: g.source.clone(),
                        x: pen_x + g.x_offset,
                        baseline_y: baseline_y + g.y_offset,
                        advance: adv,
                        span_index: g.span_index,
                        cluster_start: g.cluster_start,
                        cluster_end: g.cluster_end,
                        bidi_level: g.bidi_level,
                        is_whitespace: g.is_whitespace,
                    });
                    pen_x += adv;
                }
                let glyph_end = glyphs.len();

                // Emit backgrounds, underlines, overlines, and strikethroughs grouped by contiguous spans.
                emit_line_decorations(
                    registry,
                    &rich,
                    &glyphs[glyph_start..glyph_end],
                    cursor_y,
                    line_height,
                    baseline_y,
                    &mut decorations,
                );

                let byte_start = line_glyphs
                    .iter()
                    .map(|g| g.cluster_start)
                    .min()
                    .unwrap_or(h_start);
                let byte_end = line_glyphs
                    .iter()
                    .map(|g| g.cluster_end)
                    .max()
                    .unwrap_or(byte_start);

                lines.push(LayoutLine {
                    byte_start,
                    byte_end,
                    glyph_start,
                    glyph_end,
                    x: line_x,
                    y: cursor_y,
                    width: effective_width,
                    height: line_height,
                    baseline_y,
                    ellipsized,
                });

                max_line_width = max_line_width.max(effective_width);
                cursor_y += line_height;

                if lines.len() >= max_lines {
                    break 'outer;
                }
            }
        }

        Self {
            rich,
            options,
            is_rtl: para_rtl_first,
            width: max_line_width,
            height: cursor_y,
            lines,
            glyphs,
            decorations,
            font_generation: registry.generation(),
        }
    }

    /// Hit-tests a logical `(x, y)` coordinate and returns the nearest UTF-8 caret byte offset.
    pub fn hit_test(&self, x: f32, y: f32) -> HitTestResult {
        if self.lines.is_empty() {
            return HitTestResult {
                byte_index: 0,
                line_index: 0,
                is_inside: false,
            };
        }

        // Find the line containing `y`, clamping to first/last line.
        let line_idx = self
            .lines
            .iter()
            .position(|l| y < l.y + l.height)
            .unwrap_or(self.lines.len() - 1);
        let line = &self.lines[line_idx];
        let is_inside = y >= line.y
            && y <= line.y + line.height
            && x >= line.x
            && x <= line.x + line.width;

        let line_glyphs = &self.glyphs[line.glyph_start..line.glyph_end];
        if line_glyphs.is_empty() {
            return HitTestResult {
                byte_index: line.byte_start,
                line_index: line_idx,
                is_inside,
            };
        }

        for g in line_glyphs {
            let mid = g.x + g.advance * 0.5;
            if x < mid {
                let idx = if (g.bidi_level & 1) == 1 {
                    g.cluster_end
                } else {
                    g.cluster_start
                };
                return HitTestResult {
                    byte_index: idx,
                    line_index: line_idx,
                    is_inside,
                };
            }
        }

        let last = line_glyphs.last().unwrap();
        let idx = if (last.bidi_level & 1) == 1 {
            last.cluster_start
        } else {
            last.cluster_end
        };
        HitTestResult {
            byte_index: idx,
            line_index: line_idx,
            is_inside,
        }
    }

    /// Computes a caret rectangle (1px wide) at the given UTF-8 byte index.
    pub fn cursor_rect(&self, byte_index: usize) -> Rect {
        if self.lines.is_empty() {
            return Rect::new(0.0, 0.0, 1.0, 16.0);
        }
        let target = byte_index.min(self.rich.text.len());
        let line = self
            .lines
            .iter()
            .find(|l| target >= l.byte_start && target <= l.byte_end)
            .or_else(|| self.lines.last())
            .unwrap();

        let line_glyphs = &self.glyphs[line.glyph_start..line.glyph_end];
        for g in line_glyphs {
            if target >= g.cluster_start && target < g.cluster_end {
                let cx = if (g.bidi_level & 1) == 1 {
                    g.x + g.advance
                } else {
                    g.x
                };
                return Rect::new(cx, line.y, 1.0, line.height);
            }
        }
        Rect::new(line.x + line.width, line.y, 1.0, line.height)
    }

    /// Computes visual selection highlight rectangles covering UTF-8 byte range `start..end`.
    pub fn selection_rects(&self, start: usize, end: usize) -> Vec<Rect> {
        let (sel_start, sel_end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        if sel_start == sel_end {
            return Vec::new();
        }
        let mut rects = Vec::new();
        for line in &self.lines {
            let line_glyphs = &self.glyphs[line.glyph_start..line.glyph_end];
            let mut run_x0: Option<f32> = None;
            let mut run_x1 = 0.0f32;

            for g in line_glyphs {
                let selected = g.cluster_start < sel_end && g.cluster_end > sel_start;
                if selected {
                    let gx0 = g.x;
                    let gx1 = g.x + g.advance;
                    match run_x0 {
                        Some(_) => run_x1 = run_x1.max(gx1),
                        None => {
                            run_x0 = Some(gx0);
                            run_x1 = gx1;
                        }
                    }
                } else if let Some(x0) = run_x0.take() {
                    if run_x1 > x0 {
                        rects.push(Rect::new(x0, line.y, run_x1 - x0, line.height));
                    }
                }
            }
            if let Some(x0) = run_x0 {
                if run_x1 > x0 {
                    rects.push(Rect::new(x0, line.y, run_x1 - x0, line.height));
                }
            }
        }
        rects
    }
}

fn split_hard_lines(text: &str) -> Vec<(usize, usize)> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut start = 0usize;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            let end = if i > start && bytes[i - 1] == b'\r' {
                i - 1
            } else {
                i
            };
            ranges.push((start, end));
            start = i + 1;
        }
        i += 1;
    }
    ranges.push((start, text.len()));
    ranges
}

struct WrappedSlice {
    start: usize,
    end: usize,
    width: f32,
}

fn wrap_shaped_line(
    full_text: &str,
    h_start: usize,
    h_end: usize,
    shaped: &[ShapedGlyph],
    options: ParagraphOptions,
) -> Vec<WrappedSlice> {
    let total_w: f32 = shaped.iter().map(|g| g.x_advance).sum();
    let Some(max_width) = options.max_width else {
        return vec![WrappedSlice {
            start: 0,
            end: shaped.len(),
            width: total_w,
        }];
    };
    if options.wrap == WrapMode::NoWrap || total_w <= max_width {
        return vec![WrappedSlice {
            start: 0,
            end: shaped.len(),
            width: total_w,
        }];
    }

    // Precompute UAX #14 legal line-break byte offsets within this hard line.
    let mut break_offsets = Vec::new();
    for (rel_off, _) in linebreaks(&full_text[h_start..h_end]) {
        break_offsets.push(h_start + rel_off);
    }

    let is_uax14_break = |byte_pos: usize| break_offsets.binary_search(&byte_pos).is_ok();

    let mut result = Vec::new();
    let mut line_start = 0usize;
    let mut i = 0usize;
    let mut line_w = 0.0f32;
    let mut last_break: Option<(usize, f32)> = None;

    while i < shaped.len() {
        // Group glyphs belonging to the same cluster so a ligature/mark is never split across lines.
        let c_start = shaped[i].cluster_start;
        let mut c_end_idx = i + 1;
        while c_end_idx < shaped.len() && shaped[c_end_idx].cluster_start == c_start {
            c_end_idx += 1;
        }
        let cluster_adv: f32 = shaped[i..c_end_idx].iter().map(|g| g.x_advance).sum();
        let cluster_ws = shaped[i..c_end_idx].iter().all(|g| g.is_whitespace);
        let cluster_byte_end = shaped[i..c_end_idx]
            .iter()
            .map(|g| g.cluster_end)
            .max()
            .unwrap_or(c_start);

        let would_overflow = line_w + cluster_adv > max_width && !cluster_ws && i > line_start;

        if would_overflow {
            match options.wrap {
                WrapMode::Word | WrapMode::WordOrChar => {
                    if let Some((brk_idx, brk_w)) = last_break {
                        result.push(WrappedSlice {
                            start: line_start,
                            end: brk_idx,
                            width: brk_w,
                        });
                        // Skip leading spaces on the next line only if they were already trailing on previous?
                        // UAX #14 breaks *after* spaces, so `brk_idx` already starts at the next word!
                        line_start = brk_idx;
                        i = brk_idx;
                        line_w = 0.0;
                        last_break = None;
                        continue;
                    } else if options.wrap == WrapMode::WordOrChar {
                        // Emergency mid-word grapheme break.
                        result.push(WrappedSlice {
                            start: line_start,
                            end: i,
                            width: line_w,
                        });
                        line_start = i;
                        line_w = 0.0;
                        last_break = None;
                        continue;
                    }
                }
                WrapMode::Anywhere => {
                    result.push(WrappedSlice {
                        start: line_start,
                        end: i,
                        width: line_w,
                    });
                    line_start = i;
                    line_w = 0.0;
                    last_break = None;
                    continue;
                }
                WrapMode::NoWrap => {}
            }
        }

        line_w += cluster_adv;
        if is_uax14_break(cluster_byte_end) || cluster_ws {
            last_break = Some((c_end_idx, line_w));
        }
        i = c_end_idx;
    }

    if line_start < shaped.len() {
        result.push(WrappedSlice {
            start: line_start,
            end: shaped.len(),
            width: line_w,
        });
    }

    result
}

/// Truncates `line_glyphs` in place and appends a shaped `'…'` so width fits inside `max_width`.
fn truncate_with_ellipsis(
    registry: &FontRegistry,
    shaper: &mut TextShaper,
    rich: &RichText,
    line_glyphs: &mut Vec<ShapedGlyph>,
    max_width: f32,
) {
    let tail_span_ref = line_glyphs
        .last()
        .and_then(|g| rich.spans.get(g.span_index));
    let tail_style = tail_span_ref
        .map(|s| s.style.clone())
        .or_else(|| rich.spans.first().map(|s| s.style.clone()))
        .unwrap_or_default();
    let tail_span = line_glyphs.last().map_or(0, |g| g.span_index);

    let chain = registry.resolve_chain(
        &tail_style.families,
        tail_style.weight,
        tail_style.slant,
        tail_style.stretch,
    );
    let has_unicode_ellipsis = chain
        .iter()
        .any(|&id| registry.face(id).is_some_and(|f| f.has_char('…')));
    let ell_str = if has_unicode_ellipsis { "…" } else { "..." };
    let mut ell_rich = RichText::new();
    ell_rich.push(ell_str, tail_style);
    let (mut ell_glyphs, _) = shaper.shape_line(
        registry,
        &ell_rich,
        0,
        ell_rich.text.len(),
        crate::style::BaseDirection::Ltr,
    );
    let ell_w: f32 = ell_glyphs.iter().map(|g| g.x_advance).sum();

    // Pop trailing whitespace and overflowing glyphs until `kept_w + ell_w <= max_width`.
    let mut kept_w: f32 = line_glyphs.iter().map(|g| g.x_advance).sum();
    while !line_glyphs.is_empty() && (kept_w + ell_w > max_width || line_glyphs.last().is_some_and(|g| g.is_whitespace)) {
        if let Some(removed) = line_glyphs.pop() {
            kept_w -= removed.x_advance;
        }
    }

    let anchor_byte = line_glyphs.last().map_or(0, |g| g.cluster_end);
    for g in &mut ell_glyphs {
        g.span_index = tail_span;
        g.cluster_start = anchor_byte;
        g.cluster_end = anchor_byte;
    }
    line_glyphs.extend(ell_glyphs);
}

/// UAX #9 Rule L2: reverses contiguous runs at or above each BiDi level from `max_level` down to `1`.
fn reorder_bidi_visual(glyphs: &mut [ShapedGlyph]) {
    let max_level = glyphs.iter().map(|g| g.bidi_level).max().unwrap_or(0);
    if max_level == 0 {
        return;
    }
    for lvl in (1..=max_level).rev() {
        let mut i = 0;
        while i < glyphs.len() {
            if glyphs[i].bidi_level >= lvl {
                let start = i;
                while i < glyphs.len() && glyphs[i].bidi_level >= lvl {
                    i += 1;
                }
                glyphs[start..i].reverse();
            } else {
                i += 1;
            }
        }
    }
}

fn style_at(rich: &RichText, byte_offset: usize) -> Option<&TextStyle> {
    rich.spans
        .iter()
        .find(|s| byte_offset >= s.start && byte_offset < s.end)
        .or_else(|| rich.spans.first())
        .map(|s| &s.style)
}

fn compute_line_box_metrics(registry: &FontRegistry, style: Option<&TextStyle>) -> (f32, f32) {
    let default_style = TextStyle::default();
    let style = style.unwrap_or(&default_style);
    let chain = registry.resolve_chain(&style.families, style.weight, style.slant, style.stretch);
    let (ascent_em, natural_em) = chain
        .first()
        .and_then(|&id| registry.face(id))
        .map_or((0.8, 1.25), |f| (f.metrics.ascent, f.metrics.natural_line_height()));

    let line_h = match style.line_height {
        LineHeight::Normal => natural_em * style.font_size,
        LineHeight::Multiple(m) => (m * style.font_size).max(1.0),
        LineHeight::Exact(px) => px.max(1.0),
    };
    let baseline = ((line_h - natural_em * style.font_size) * 0.5) + ascent_em * style.font_size;
    (line_h, baseline.max(ascent_em * style.font_size * 0.5))
}

fn compute_slice_metrics(
    registry: &FontRegistry,
    rich: &RichText,
    glyphs: &[ShapedGlyph],
    fallback_byte: usize,
) -> (f32, f32) {
    let mut max_h = 0.0f32;
    let mut max_asc = 0.0f32;
    let mut seen_span = usize::MAX;

    for g in glyphs {
        if g.span_index != seen_span {
            seen_span = g.span_index;
            let (h, a) = compute_line_box_metrics(registry, rich.spans.get(g.span_index).map(|s| &s.style));
            max_h = max_h.max(h);
            max_asc = max_asc.max(a);
        }
    }

    if max_h <= 0.0 {
        compute_line_box_metrics(registry, style_at(rich, fallback_byte))
    } else {
        (max_h, max_asc)
    }
}

fn emit_line_decorations(
    registry: &FontRegistry,
    rich: &RichText,
    line_glyphs: &[PlacedGlyph],
    line_y: f32,
    line_h: f32,
    baseline_y: f32,
    out: &mut Vec<LayoutDecoration>,
) {
    if line_glyphs.is_empty() {
        return;
    }

    let mut i = 0;
    while i < line_glyphs.len() {
        let span_idx = line_glyphs[i].span_index;
        let run_start = i;
        while i < line_glyphs.len() && line_glyphs[i].span_index == span_idx {
            i += 1;
        }
        let Some(span) = rich.spans.get(span_idx) else {
            continue;
        };
        let style = &span.style;
        if style.background.is_none() && style.decoration.is_empty() {
            continue;
        }

        let x0 = line_glyphs[run_start].x;
        let last = &line_glyphs[i - 1];
        let x1 = last.x + last.advance;
        let w = (x1 - x0).max(0.0);
        if w <= 0.0 {
            continue;
        }

        if let Some(bg) = style.background {
            out.push(LayoutDecoration {
                rect: Rect::new(x0, line_y, w, line_h),
                color: bg,
                layer: DecorationLayer::Background,
                style: DecorationStyle::Solid,
                span_index: span_idx,
            });
        }

        if !style.decoration.is_empty() {
            let dec = style.decoration;
            let dec_color = dec.color.unwrap_or(style.color);

            // Look up font decoration metrics from the first font glyph in this span run.
            let metrics = line_glyphs[run_start..i]
                .iter()
                .find_map(|g| match g.source {
                    GlyphSource::Font { font_id, .. } => registry.face(font_id).map(|f| f.metrics),
                });

            let size = style.font_size;
            // Vanilla starts its underline and strikethrough one unit left of the first glyph.
            let lead = size / 8.0;
            let explicit_thick = if dec.thickness_centipx > 0 {
                Some(dec.thickness_centipx as f32 / 100.0)
            } else {
                None
            };

            let (u_off, u_thick, s_off, s_thick, asc_em) = metrics.map_or(
                (size / 8.0, size / 8.0, 3.5 * size / 8.0, size / 8.0, 0.8),
                |m| {
                    (
                        m.underline_offset * size,
                        (m.underline_thickness * size).max(1.0),
                        m.strikeout_offset * size,
                        (m.strikeout_thickness * size).max(1.0),
                        m.ascent,
                    )
                },
            );

            if dec.underline {
                let thick = explicit_thick.unwrap_or(u_thick);
                out.push(LayoutDecoration {
                    rect: Rect::new(x0 - lead, baseline_y + u_off, w + lead, thick),
                    color: dec_color,
                    layer: DecorationLayer::BelowGlyphs,
                    style: dec.style,
                    span_index: span_idx,
                });
            }
            if dec.overline {
                let thick = explicit_thick.unwrap_or(u_thick);
                out.push(LayoutDecoration {
                    rect: Rect::new(x0 - lead, baseline_y - asc_em * size, w + lead, thick),
                    color: dec_color,
                    layer: DecorationLayer::BelowGlyphs,
                    style: dec.style,
                    span_index: span_idx,
                });
            }
            if dec.strikethrough {
                let thick = explicit_thick.unwrap_or(s_thick);
                out.push(LayoutDecoration {
                    rect: Rect::new(x0 - lead, baseline_y - s_off, w + lead, thick),
                    color: dec_color,
                    layer: DecorationLayer::AboveGlyphs,
                    style: dec.style,
                    span_index: span_idx,
                });
            }
        }
    }
}
