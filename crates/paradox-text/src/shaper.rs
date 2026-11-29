//! Unicode BiDi (UAX #9), Script Itemization (UAX #24), font/provider run segmentation,
//! HarfBuzz OpenType shaping (`harfrust`), and high-speed two-tier run caching.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use harfrust::{Buffer, Direction, Feature, Script, ShapeOptions, ShaperFont, Tag};
use rustc_hash::{FxHashMap, FxHasher};
use unicode_bidi::{BidiInfo, Level};
use unicode_script::{Script as UniScript, UnicodeScript};
use unicode_segmentation::UnicodeSegmentation;

use crate::font::{FontId, FontRegistry};
use crate::style::{BaseDirection, OpenTypeFeature, RichText, TextStyle};

/// Visual source of a shaped glyph.
#[derive(Clone, Debug)]
pub enum GlyphSource {
    /// Vector/color OpenType glyph from a loaded font face.
    Font {
        /// Font face id in [`FontRegistry`].
        font_id: FontId,
        /// OpenType glyph id produced by HarfBuzz.
        glyph_id: u32,
        /// True if the glyph comes from a color emoji font.
        is_color: bool,
        /// Resolved variable axis coordinates (empty for static faces).
        variations: Arc<[([u8; 4], f32)]>,
        /// Extra horizontal/vertical shift in logical pixels.
        shift: [f32; 2],
        /// Effective font size scale multiplier.
        size_scale: f32,
    },
}

/// A single shaped glyph in logical run order with exact HarfBuzz positioning.
#[derive(Clone, Debug)]
pub struct ShapedGlyph {
    /// Source font face and glyph.
    pub source: GlyphSource,
    /// Byte offset of this glyph's cluster start in the paragraph string.
    pub cluster_start: usize,
    /// Exclusive byte offset of this glyph's cluster end in the paragraph string.
    pub cluster_end: usize,
    /// Span index inside [`RichText::spans`].
    pub span_index: usize,
    /// Horizontal advance in logical pixels.
    pub x_advance: f32,
    /// Horizontal placement offset from pen in logical pixels.
    pub x_offset: f32,
    /// Vertical placement offset from baseline in logical pixels (positive downward).
    pub y_offset: f32,
    /// BiDi embedding level (even = LTR, odd = RTL).
    pub bidi_level: u8,
    /// True if this cluster represents whitespace (for line breaking & justification).
    pub is_whitespace: bool,
}

/// Cache key for a single shaped HarfBuzz word/run segment.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ShapeRunKey {
    font_gen: u64,
    font_id: FontId,
    /// Quantized font size in 1/64 px units so advances remain exact across subpixel sizes.
    size_q: u32,
    variations_hash: u64,
    features_hash: u64,
    script: u32,
    rtl: bool,
    text: String,
}

#[derive(Clone, Debug)]
struct CachedRunGlyph {
    glyph_id: u32,
    cluster: usize,
    x_advance: f32,
    x_offset: f32,
    y_offset: f32,
}

/// Bounded generational cache for shaped HarfBuzz runs + reusable [`harfrust::Buffer`].
///
/// Splits plain runs on whitespace tokens when safe so dynamic game HUD strings
/// like `"FPS: 482"` -> `"FPS: 483"` reuse the cached `"FPS: "` run and only shape `"483"`.
pub struct TextShaper {
    buffer: Buffer,
    cache_hot: FxHashMap<ShapeRunKey, Arc<[CachedRunGlyph]>>,
    cache_cold: FxHashMap<ShapeRunKey, Arc<[CachedRunGlyph]>>,
    max_entries: usize,
    hits: u64,
    misses: u64,
}

impl TextShaper {
    /// Creates a new shaper with a bounded run cache.
    pub fn new(max_entries: usize) -> Self {
        Self {
            buffer: Buffer::new(),
            cache_hot: FxHashMap::default(),
            cache_cold: FxHashMap::default(),
            max_entries: max_entries.max(64),
            hits: 0,
            misses: 0,
        }
    }

    /// Cache hit count since creation/clear.
    #[inline]
    pub fn cache_hits(&self) -> u64 {
        self.hits
    }

    /// Cache miss count since creation/clear.
    #[inline]
    pub fn cache_misses(&self) -> u64 {
        self.misses
    }

    /// Current cached run entry count.
    #[inline]
    pub fn cache_len(&self) -> usize {
        self.cache_hot.len() + self.cache_cold.len()
    }

    /// Clears all cached shaped runs.
    pub fn clear_cache(&mut self) {
        self.cache_hot.clear();
        self.cache_cold.clear();
    }

    /// Shapes a single logical line (without `\n`) of [`RichText`] into positioned [`ShapedGlyph`]s.
    ///
    /// Returns `(glyphs, paragraph_is_rtl)`.
    #[allow(clippy::too_many_arguments)]
    pub fn shape_line(
        &mut self,
        registry: &FontRegistry,
        rich: &RichText,
        line_byte_start: usize,
        line_byte_end: usize,
        base_direction: BaseDirection,
    ) -> (Vec<ShapedGlyph>, bool) {
        let line_str = &rich.text[line_byte_start..line_byte_end];
        if line_str.is_empty() {
            return (Vec::new(), base_direction == BaseDirection::Rtl);
        }

        // 1. Run Unicode Bidirectional Algorithm (UAX #9) on the logical line.
        let default_level = match base_direction {
            BaseDirection::Auto => None,
            BaseDirection::Ltr => Some(Level::ltr()),
            BaseDirection::Rtl => Some(Level::rtl()),
        };
        let bidi = BidiInfo::new(line_str, default_level);
        let para_rtl = bidi
            .paragraphs
            .first()
            .is_some_and(|p| p.level.is_rtl());

        // Fast-path: check if entire line is pure ASCII LTR.
        let is_ascii = line_str.is_ascii();
        let levels = &bidi.levels;

        // 2. Intersect rich text spans with BiDi levels, scripts, and resolved fonts/providers.
        let mut out = Vec::with_capacity(line_str.len());

        // Find spans overlapping `[line_byte_start, line_byte_end)`.
        for (span_idx, span) in rich.spans.iter().enumerate() {
            if span.end <= line_byte_start || span.start >= line_byte_end {
                continue;
            }
            let seg_start = span.start.max(line_byte_start);
            let seg_end = span.end.min(line_byte_end);
            if seg_start >= seg_end {
                continue;
            }

            let style = &span.style;
            let font_chain = registry.resolve_chain(
                &style.families,
                style.weight,
                style.slant,
                style.stretch,
            );

            // Walk grapheme clusters so combining marks & ZWJ emoji sequences stay atomic!
            let seg_str = &rich.text[seg_start..seg_end];
            let mut active_run: Option<PendingRun> = None;

            for (rel_off, grapheme) in seg_str.grapheme_indices(true) {
                let abs_start = seg_start + rel_off;
                let abs_end = abs_start + grapheme.len();
                let local_idx = abs_start - line_byte_start;
                let level = if is_ascii {
                    if para_rtl { 1u8 } else { 0u8 }
                } else {
                    levels.get(local_idx).map_or(0, |l| l.number())
                };

                // Standard CSS font chain fallback resolution.
                let prefer_color = wants_color_emoji(grapheme);
                let Some(font_id) = pick_font_for_grapheme(registry, &font_chain, grapheme, prefer_color) else {
                    continue;
                };
                let script = resolve_grapheme_script(grapheme);
                self.push_ttf_grapheme(
                    registry,
                    &mut active_run,
                    &rich.text,
                    style,
                    span_idx,
                    font_id,
                    [0.0, 0.0],
                    1.0,
                    script,
                    level,
                    abs_start,
                    abs_end,
                    &mut out,
                );
            }

            self.flush_run(registry, &mut active_run, &rich.text, style, span_idx, &mut out);
        }

        (out, para_rtl)
    }

    #[allow(clippy::too_many_arguments)]
    fn push_ttf_grapheme(
        &mut self,
        registry: &FontRegistry,
        active: &mut Option<PendingRun>,
        full_text: &str,
        style: &TextStyle,
        span_idx: usize,
        font_id: FontId,
        shift: [f32; 2],
        size_scale: f32,
        script: UniScript,
        level: u8,
        abs_start: usize,
        abs_end: usize,
        out: &mut Vec<ShapedGlyph>,
    ) {
        let can_extend = if let Some(run) = active.as_mut() {
            let compatible_script = run.script == script
                || script == UniScript::Common
                || script == UniScript::Inherited
                || run.script == UniScript::Common
                || run.script == UniScript::Inherited;
            if run.font_id == font_id
                && run.level == level
                && run.end == abs_start
                && run.shift == shift
                && run.size_scale.to_bits() == size_scale.to_bits()
                && compatible_script
            {
                if matches!(run.script, UniScript::Common | UniScript::Inherited)
                    && !matches!(script, UniScript::Common | UniScript::Inherited)
                {
                    run.script = script;
                }
                run.end = abs_end;
                true
            } else {
                false
            }
        } else {
            false
        };

        if !can_extend {
            self.flush_run(registry, active, full_text, style, span_idx, out);
            *active = Some(PendingRun {
                font_id,
                shift,
                size_scale,
                script,
                level,
                start: abs_start,
                end: abs_end,
            });
        }
    }

    fn flush_run(
        &mut self,
        registry: &FontRegistry,
        active: &mut Option<PendingRun>,
        full_text: &str,
        style: &TextStyle,
        span_idx: usize,
        out: &mut Vec<ShapedGlyph>,
    ) {
        let Some(run) = active.take() else {
            return;
        };
        let Some(face) = registry.face(run.font_id) else {
            return;
        };

        let rtl = (run.level & 1) == 1;
        let run_text = &full_text[run.start..run.end];
        let eff_size = (style.font_size * run.size_scale).max(0.5);
        let variations: Arc<[([u8; 4], f32)]> = face
            .resolve_variations(
                style.weight,
                style.slant,
                style.stretch,
                eff_size,
                style.optical_sizing,
                &style.variations,
            )
            .into();

        // Word-level sub-splitting for LTR Latin/Cyrillic/Greek runs makes dynamic HUD strings
        // ("FPS: 144" -> "FPS: 145") hit the shape cache for invariant tokens!
        let can_word_split = !rtl
            && matches!(
                run.script,
                UniScript::Latin | UniScript::Cyrillic | UniScript::Greek | UniScript::Common
            )
            && run_text.len() > 16;

        if can_word_split {
            let mut sub_start = 0usize;
            for (idx, ch) in run_text.char_indices() {
                if ch == ' ' {
                    let split_end = idx + 1;
                    self.shape_subrun(
                        registry,
                        face,
                        &run,
                        &run_text[sub_start..split_end],
                        run.start + sub_start,
                        eff_size,
                        &variations,
                        style,
                        span_idx,
                        rtl,
                        out,
                    );
                    sub_start = split_end;
                }
            }
            if sub_start < run_text.len() {
                self.shape_subrun(
                    registry,
                    face,
                    &run,
                    &run_text[sub_start..],
                    run.start + sub_start,
                    eff_size,
                    &variations,
                    style,
                    span_idx,
                    rtl,
                    out,
                );
            }
        } else {
            self.shape_subrun(
                registry,
                face,
                &run,
                run_text,
                run.start,
                eff_size,
                &variations,
                style,
                span_idx,
                rtl,
                out,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shape_subrun(
        &mut self,
        registry: &FontRegistry,
        face: &crate::font::FontFace,
        run: &PendingRun,
        text: &str,
        abs_offset: usize,
        eff_size: f32,
        variations: &Arc<[([u8; 4], f32)]>,
        style: &TextStyle,
        span_idx: usize,
        rtl: bool,
        out: &mut Vec<ShapedGlyph>,
    ) {
        if text.is_empty() {
            return;
        }
        let hb_script = to_harfrust_script(run.script);
        let key = ShapeRunKey {
            font_gen: registry.generation(),
            font_id: run.font_id,
            size_q: (eff_size * 64.0).round() as u32,
            variations_hash: hash_variations(variations),
            features_hash: hash_features(&style.features),
            script: hb_script.map_or(0, |s| u32::from_be_bytes(s.tag().to_be_bytes())),
            rtl,
            text: text.to_owned(),
        };

        let cached = if let Some(hit) = self.cache_hot.get(&key) {
            self.hits += 1;
            Arc::clone(hit)
        } else if let Some(hit) = self.cache_cold.remove(&key) {
            self.hits += 1;
            let cloned = Arc::clone(&hit);
            self.insert_cache(key, hit);
            cloned
        } else {
            self.misses += 1;
            let shaped = self.run_harfrust(
                face,
                text,
                eff_size,
                variations,
                &style.features,
                hb_script,
                rtl,
            );
            let arc: Arc<[CachedRunGlyph]> = shaped.into();
            self.insert_cache(key, Arc::clone(&arc));
            arc
        };

        // Reconstruct cluster end offsets (always in logical cluster order since RTL runs
        // are normalized to logical order in `run_harfrust` before UAX #9 L2 visual reordering).
        let n = cached.len();
        for i in 0..n {
            let g = &cached[i];
            let cluster_start = abs_offset + g.cluster;
            let mut next_rel = text.len();
            for other in &cached[i + 1..] {
                if other.cluster > g.cluster {
                    next_rel = other.cluster;
                    break;
                }
            }
            let cluster_end = abs_offset + next_rel;

            let cluster_str = &text[g.cluster..cluster_end.saturating_sub(abs_offset).min(text.len())];
            let is_ws = !cluster_str.is_empty() && cluster_str.chars().all(char::is_whitespace);
            let is_cluster_boundary = if i + 1 < n {
                cached[i + 1].cluster != g.cluster
            } else {
                true
            };

            let mut x_advance = g.x_advance;
            if is_cluster_boundary {
                x_advance += style.letter_spacing;
                if is_ws {
                    x_advance += style.word_spacing;
                }
            }

            out.push(ShapedGlyph {
                source: GlyphSource::Font {
                    font_id: run.font_id,
                    glyph_id: g.glyph_id,
                    is_color: face.has_color,
                    variations: Arc::clone(variations),
                    shift: run.shift,
                    size_scale: run.size_scale,
                },
                cluster_start,
                cluster_end: cluster_end.max(cluster_start),
                span_index: span_idx,
                x_advance,
                x_offset: g.x_offset + run.shift[0],
                y_offset: g.y_offset + run.shift[1],
                bidi_level: run.level,
                is_whitespace: is_ws,
            });
        }
    }

    fn insert_cache(&mut self, key: ShapeRunKey, val: Arc<[CachedRunGlyph]>) {
        if self.cache_hot.len() >= self.max_entries {
            std::mem::swap(&mut self.cache_hot, &mut self.cache_cold);
            self.cache_hot.clear();
        }
        self.cache_hot.insert(key, val);
    }

    #[allow(clippy::too_many_arguments)]
    fn run_harfrust(
        &mut self,
        face: &crate::font::FontFace,
        text: &str,
        eff_size: f32,
        variations: &[([u8; 4], f32)],
        features: &[OpenTypeFeature],
        script: Option<Script>,
        rtl: bool,
    ) -> Vec<CachedRunGlyph> {
        self.buffer.reset();
        self.buffer.push_str(text);
        self.buffer.set_direction(if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        if let Some(s) = script {
            self.buffer.set_script(Some(s));
        } else {
            self.buffer.guess_segment_properties();
        }

        let hb_features: Vec<Feature> = features
            .iter()
            .map(|f| Feature::new(Tag::new(&f.tag), f.value, ..))
            .collect();

        // Apply variable font coordinates via HarfRust InstanceBuilder when non-default.
        let varied_font = if !variations.is_empty() {
            let var_settings: Vec<(Tag, f32)> = variations
                .iter()
                .map(|&(t, v)| (Tag::new(&t), v))
                .collect();
            Some(face.harf_font().instance_builder().variations(var_settings).build())
        } else {
            None
        };
        let font_ref = varied_font.as_ref().unwrap_or_else(|| face.harf_font());
        let shaper_font = ShaperFont::new(font_ref);

        let opts = ShapeOptions::new()
            .features(&hb_features)
            .point_size(Some(eff_size));
        let _ = harfrust::shape(&shaper_font, &mut self.buffer, opts);

        let scale = eff_size / face.metrics.units_per_em;
        let infos = self.buffer.glyph_infos();
        let positions = self.buffer.glyph_positions();

        let mut out = Vec::with_capacity(infos.len());
        for (info, pos) in infos.iter().zip(positions.iter()) {
            out.push(CachedRunGlyph {
                glyph_id: info.glyph_id,
                cluster: info.cluster as usize,
                x_advance: pos.x_advance as f32 * scale,
                x_offset: pos.x_offset as f32 * scale,
                // HarfBuzz Y is up; layout Y is down.
                y_offset: -(pos.y_offset as f32 * scale),
            });
        }
        // HarfBuzz emits RTL runs in visual left-to-right order. Reverse back to logical order
        // here so line wrapping happens in logical order and UAX #9 L2 reverses once into visual order!
        if rtl {
            out.reverse();
        }
        out
    }
}

struct PendingRun {
    font_id: FontId,
    shift: [f32; 2],
    size_scale: f32,
    script: UniScript,
    level: u8,
    start: usize,
    end: usize,
}

fn hash_variations(vars: &[([u8; 4], f32)]) -> u64 {
    let mut h = FxHasher::default();
    vars.len().hash(&mut h);
    for &(tag, val) in vars {
        tag.hash(&mut h);
        val.to_bits().hash(&mut h);
    }
    h.finish()
}

fn hash_features(feats: &[OpenTypeFeature]) -> u64 {
    let mut h = FxHasher::default();
    feats.hash(&mut h);
    h.finish()
}

fn wants_color_emoji(grapheme: &str) -> bool {
    let mut has_fe0e = false;
    let mut has_fe0f = false;
    let mut has_zwj = false;
    let mut has_emoji_block = false;
    for ch in grapheme.chars() {
        match ch {
            '\u{FE0E}' => has_fe0e = true,
            '\u{FE0F}' => has_fe0f = true,
            '\u{200D}' => has_zwj = true,
            c if is_emoji_scalar(c) => has_emoji_block = true,
            _ => {}
        }
    }
    if has_fe0e {
        return false;
    }
    has_fe0f || has_zwj || has_emoji_block
}

#[inline]
fn is_emoji_scalar(c: char) -> bool {
    let cp = c as u32;
    matches!(
        cp,
        0x1F300..=0x1FAFF
            | 0x2600..=0x27BF
            | 0x1F1E6..=0x1F1FF
            | 0x231A..=0x231B
            | 0x23E9..=0x23FA
            | 0x25FD..=0x25FE
            | 0x2B50
            | 0x2B55
    )
}

fn pick_font_for_grapheme(
    registry: &FontRegistry,
    chain: &[FontId],
    grapheme: &str,
    prefer_color: bool,
) -> Option<FontId> {
    // Pick the primary visible base character (skip variation selectors / ZWJ if needed).
    let base = grapheme
        .chars()
        .find(|&c| !matches!(c, '\u{FE0E}' | '\u{FE0F}' | '\u{200D}'))
        .or_else(|| grapheme.chars().next())?;
    registry.pick_face_for_char(chain, base, prefer_color)
}

fn resolve_grapheme_script(grapheme: &str) -> UniScript {
    for ch in grapheme.chars() {
        let s = ch.script();
        if !matches!(s, UniScript::Common | UniScript::Inherited | UniScript::Unknown) {
            return s;
        }
    }
    UniScript::Common
}

fn to_harfrust_script(s: UniScript) -> Option<Script> {
    let tag_bytes: &[u8; 4] = match s {
        UniScript::Latin => b"Latn",
        UniScript::Cyrillic => b"Cyrl",
        UniScript::Greek => b"Grek",
        UniScript::Arabic => b"Arab",
        UniScript::Hebrew => b"Hebr",
        UniScript::Devanagari => b"Deva",
        UniScript::Bengali => b"Beng",
        UniScript::Thai => b"Thai",
        UniScript::Han => b"Hani",
        UniScript::Hiragana => b"Hira",
        UniScript::Katakana => b"Kana",
        UniScript::Hangul => b"Hang",
        UniScript::Armenian => b"Armn",
        UniScript::Georgian => b"Geor",
        _ => return None,
    };
    Script::from_iso15924_tag(Tag::new(tag_bytes))
}
