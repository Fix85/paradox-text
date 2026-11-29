//! Font registry, WOFF/WOFF2/TTF/OTF/TTC loading, CSS Fonts L4 matching,
//! variable axis resolution, and multi-script / emoji fallback chains.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use read_fonts::TableProvider;
use rustc_hash::FxHashMap;
use skrifa::raw::FileRef;
use skrifa::{FontRef, MetadataProvider};

use crate::error::TextError;
use crate::style::{FontFamily, FontSlant, FontStretch, FontVariation, FontWeight};

/// Stable handle identifying a loaded font face inside a [`FontRegistry`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontId(pub u32);

/// Normalized per-em vertical and decoration metrics extracted from a font face.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontMetrics {
    /// Font design units per em (commonly 1000 or 2048).
    pub units_per_em: f32,
    /// Typographic ascent above baseline in ems (positive).
    pub ascent: f32,
    /// Typographic descent below baseline in ems (positive magnitude).
    pub descent: f32,
    /// Additional leading between lines in ems (non-negative).
    pub line_gap: f32,
    /// Lowercase x-height in ems.
    pub x_height: f32,
    /// Uppercase cap-height in ems.
    pub cap_height: f32,
    /// Distance below baseline for underline center in ems (positive downward).
    pub underline_offset: f32,
    /// Underline stroke thickness in ems.
    pub underline_thickness: f32,
    /// Distance above baseline for strikethrough center in ems (positive upward).
    pub strikeout_offset: f32,
    /// Strikethrough stroke thickness in ems.
    pub strikeout_thickness: f32,
    /// Whether the face is flagged as monospace in `post`.
    pub is_monospace: bool,
}

impl FontMetrics {
    /// Natural line height in ems (`ascent + descent + line_gap`).
    #[inline]
    pub fn natural_line_height(self) -> f32 {
        (self.ascent + self.descent + self.line_gap).max(1.0)
    }
}

/// Variable font axis descriptor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisInfo {
    /// Four-byte OpenType axis tag (e.g., `b"wght"`, `b"wdth"`, `b"opsz"`).
    pub tag: [u8; 4],
    /// Minimum design-space coordinate.
    pub min: f32,
    /// Default design-space coordinate.
    pub default: f32,
    /// Maximum design-space coordinate.
    pub max: f32,
}

/// A parsed, immutable font face stored in [`FontRegistry`].
pub struct FontFace {
    /// Unique identifier within its registry.
    pub id: FontId,
    /// Uncompressed SFNT/TTC backing bytes.
    data: Arc<Vec<u8>>,
    /// Face index inside a TTC/OTC collection (0 for standalone TTF/OTF).
    index: u32,
    /// Owned `harfrust::Font` (re-exported `read_fonts::model::Font`) with cached OT layout data.
    harf_font: harfrust::Font,
    /// Human-readable family name (typographic family preferred over legacy name).
    pub family_name: String,
    /// Lowercased family name for case-insensitive CSS matching.
    family_lower: String,
    /// Default CSS font weight.
    pub weight: FontWeight,
    /// Default slant style.
    pub slant: FontSlant,
    /// Default stretch percentage.
    pub stretch: FontStretch,
    /// Variable axes present in `fvar` (empty for static fonts).
    pub axes: Vec<AxisInfo>,
    /// True if the face contains `COLR`, `CBDT`, or `sbix` color tables.
    pub has_color: bool,
    /// True if the face is an emoji font (color tables or "emoji" in family name).
    pub is_emoji: bool,
    /// Normalized per-em metrics.
    pub metrics: FontMetrics,
    /// Fast ASCII (`0..128`) coverage bitset.
    ascii_mask: u128,
}

impl FontFace {
    /// Returns a zero-copy [`skrifa::FontRef`] for outline/hinting/color rasterization.
    #[inline]
    pub fn font_ref(&self) -> FontRef<'_> {
        FontRef::from_index(&self.data, self.index).expect("validated font data")
    }

    /// Returns the owned [`harfrust::Font`] used for shaping.
    #[inline]
    pub fn harf_font(&self) -> &harfrust::Font {
        &self.harf_font
    }

    /// Returns the raw SFNT bytes and collection index.
    #[inline]
    pub fn raw_data(&self) -> (&[u8], u32) {
        (self.data.as_slice(), self.index)
    }

    /// Returns true if this face has any OpenType variation axes.
    #[inline]
    pub fn is_variable(&self) -> bool {
        !self.axes.is_empty()
    }

    /// Looks up a variation axis by 4-byte tag.
    #[inline]
    pub fn axis(&self, tag: [u8; 4]) -> Option<AxisInfo> {
        self.axes.iter().copied().find(|a| a.tag == tag)
    }

    /// Returns true if this face natively maps `ch` to a non-`.notdef` glyph.
    #[inline]
    pub fn has_char(&self, ch: char) -> bool {
        let cp = ch as u32;
        if cp < 128 {
            return (self.ascii_mask & (1u128 << cp)) != 0;
        }
        self.font_ref()
            .charmap()
            .map(cp)
            .is_some_and(|gid| gid.to_u32() != 0)
    }

    /// Maps a Unicode scalar value to a glyph id, or `None` if missing.
    #[inline]
    pub fn glyph_id(&self, ch: char) -> Option<skrifa::GlyphId> {
        self.font_ref().charmap().map(ch)
    }

    /// Resolves effective variation coordinates for a requested style.
    ///
    /// Automatically maps `weight` -> `wght`, `stretch` -> `wdth`, `slant` -> `ital`/`slnt`,
    /// `font_size` -> `opsz` (when `optical_sizing` is enabled), then applies explicit user overrides.
    pub fn resolve_variations(
        &self,
        weight: FontWeight,
        slant: FontSlant,
        stretch: FontStretch,
        font_size: f32,
        optical_sizing: bool,
        overrides: &[FontVariation],
    ) -> Vec<([u8; 4], f32)> {
        if self.axes.is_empty() {
            return Vec::new();
        }
        let mut coords: Vec<([u8; 4], f32)> = Vec::with_capacity(self.axes.len());
        for ax in &self.axes {
            let mut val = ax.default;
            match &ax.tag {
                b"wght" => val = weight.value() as f32,
                b"wdth" => val = stretch.0 as f32,
                b"opsz" if optical_sizing => val = font_size,
                b"ital" => {
                    val = match slant {
                        FontSlant::Normal => 0.0,
                        FontSlant::Italic | FontSlant::Oblique(_) => 1.0,
                    };
                }
                b"slnt" => {
                    val = match slant {
                        FontSlant::Normal => 0.0,
                        FontSlant::Italic => -12.0,
                        FontSlant::Oblique(tenths) => -(tenths as f32 * 0.1),
                    };
                }
                _ => {}
            }
            for ov in overrides {
                if ov.tag == ax.tag {
                    val = ov.value;
                }
            }
            let clamped = val.clamp(ax.min, ax.max);
            if (clamped - ax.default).abs() > 1e-4 {
                coords.push((ax.tag, clamped));
            }
        }
        coords
    }

    /// Returns whether synthetic emboldening should be applied for `requested_weight`.
    ///
    /// Follows Chrome/Skia rules: only embolden when requesting `>= 600`, the face has no `wght`
    /// variable axis capable of reaching `requested_weight`, and the face's own weight is `< 600`.
    #[inline]
    pub fn needs_synthetic_bold(&self, requested: FontWeight) -> bool {
        if requested.value() < 600 || self.weight.value() >= 600 {
            return false;
        }
        if let Some(ax) = self.axis(*b"wght") {
            if ax.max >= 600.0 {
                return false;
            }
        }
        true
    }

    /// Returns synthetic slant tangent (`tan(angle)`) if the face is upright but italic/oblique was requested.
    #[inline]
    pub fn synthetic_slant(&self, requested: FontSlant) -> f32 {
        if self.slant != FontSlant::Normal {
            return 0.0;
        }
        if self.axis(*b"slnt").is_some() || self.axis(*b"ital").is_some() {
            return 0.0;
        }
        match requested {
            FontSlant::Normal => 0.0,
            FontSlant::Italic => 0.249_328, // tan(14 deg), matching Chrome/Skia
            FontSlant::Oblique(tenths) => {
                let deg = (tenths as f32 * 0.1).clamp(-45.0, 45.0);
                deg.to_radians().tan()
            }
        }
    }
}

/// Collection of loaded fonts with CSS-compliant matching and fallback resolution.
pub struct FontRegistry {
    faces: Vec<FontFace>,
    by_family: FxHashMap<String, Vec<FontId>>,
    generic_sans: Vec<String>,
    generic_serif: Vec<String>,
    generic_mono: Vec<String>,
    generic_emoji: Vec<String>,
    fallback_order: Vec<FontId>,
    generation: u64,
}

impl Default for FontRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl FontRegistry {
    /// Creates an empty font registry with sensible cross-platform generic family defaults.
    pub fn new() -> Self {
        Self {
            faces: Vec::new(),
            by_family: FxHashMap::default(),
            generic_sans: vec![
                "inter".into(),
                "onest".into(),
                "paradox sans".into(),
                "noto sans".into(),
                "open sans".into(),
                "segoe ui".into(),
                "sf pro text".into(),
                "liberation sans".into(),
                "dejavu sans".into(),
                "adwaita sans".into(),
            ],
            generic_serif: vec![
                "noto serif".into(),
                "liberation serif".into(),
                "dejavu serif".into(),
                "georgia".into(),
                "times new roman".into(),
            ],
            generic_mono: vec![
                "jetbrains mono".into(),
                "fira code".into(),
                "noto sans mono".into(),
                "liberation mono".into(),
                "dejavu sans mono".into(),
                "adwaita mono".into(),
                "consolas".into(),
            ],
            generic_emoji: vec![
                "noto color emoji".into(),
                "segoe ui emoji".into(),
                "apple color emoji".into(),
                "twemoji".into(),
            ],
            fallback_order: Vec::new(),
            generation: 1,
        }
    }

    /// Monotonically incremented whenever fonts or generic mappings change.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Number of loaded font faces.
    #[inline]
    pub fn len(&self) -> usize {
        self.faces.len()
    }

    /// Returns true if no fonts have been loaded.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// Returns a loaded face by [`FontId`].
    #[inline]
    pub fn face(&self, id: FontId) -> Option<&FontFace> {
        self.faces.get(id.0 as usize)
    }

    /// Iterates over all loaded faces.
    pub fn faces(&self) -> &[FontFace] {
        &self.faces
    }

    /// Prepends a preferred family name for a CSS generic family (`SansSerif`, `Serif`, `Monospace`, `Emoji`).
    pub fn set_generic_family(&mut self, generic: FontFamily, family_name: impl Into<String>) {
        let lower = family_name.into().to_ascii_lowercase();
        let target = match generic {
            FontFamily::SansSerif => &mut self.generic_sans,
            FontFamily::Serif => &mut self.generic_serif,
            FontFamily::Monospace => &mut self.generic_mono,
            FontFamily::Emoji => &mut self.generic_emoji,
            FontFamily::Named(_) => return,
        };
        target.retain(|x| x != &lower);
        target.insert(0, lower);
        self.generation += 1;
    }

    /// Loads one or more faces from TTF, OTF, TTC, OTC, WOFF, or WOFF2 bytes.
    pub fn add_font_bytes(&mut self, bytes: Vec<u8>) -> Result<Vec<FontId>, TextError> {
        let decoded = maybe_decompress_woff(bytes)?;
        let shared: Arc<Vec<u8>> = Arc::new(decoded);
        let shared_blob: Arc<dyn AsRef<[u8]> + Send + Sync> = shared.clone();

        let face_count = match FileRef::new(&shared) {
            Ok(FileRef::Font(_)) => 1u32,
            Ok(FileRef::Collection(c)) => c.len(),
            Err(e) => return Err(TextError::InvalidFont(e.to_string())),
        };

        let mut added = Vec::with_capacity(face_count as usize);
        for index in 0..face_count {
            let font_ref = FontRef::from_index(&shared, index)
                .map_err(|e| TextError::InvalidFont(e.to_string()))?;
            let harf_font = harfrust::Font::new(shared_blob.clone(), index)
                .ok_or_else(|| TextError::InvalidFont("harfrust rejected font face".into()))?;

            let metrics = extract_metrics(&font_ref)?;
            let family_name = extract_family_name(&font_ref);
            let family_lower = family_name.to_ascii_lowercase();
            let attrs = font_ref.attributes();
            let weight = FontWeight::new(attrs.weight.value().round().clamp(1.0, 1000.0) as u16);
            let slant = match attrs.style {
                skrifa::attribute::Style::Normal => FontSlant::Normal,
                skrifa::attribute::Style::Italic => FontSlant::Italic,
                skrifa::attribute::Style::Oblique(angle) => {
                    let deg = angle.map_or(14.0, |a| a.to_degrees());
                    FontSlant::Oblique((deg * 10.0).round() as i16)
                }
            };
            let stretch = FontStretch(
                (attrs.stretch.ratio() * 100.0)
                    .round()
                    .clamp(50.0, 200.0) as u16,
            );

            let axes: Vec<AxisInfo> = font_ref
                .axes()
                .iter()
                .map(|a| AxisInfo {
                    tag: a.tag().to_be_bytes(),
                    min: a.min_value(),
                    default: a.default_value(),
                    max: a.max_value(),
                })
                .collect();

            let has_color = font_ref.colr().is_ok()
                || font_ref.cbdt().is_ok()
                || font_ref.sbix().is_ok();
            let is_emoji = has_color || family_lower.contains("emoji");

            let mut ascii_mask = 0u128;
            let cmap = font_ref.charmap();
            for cp in 0u32..128 {
                if cmap.map(cp).is_some_and(|g| g.to_u32() != 0) {
                    ascii_mask |= 1u128 << cp;
                }
            }

            let id = FontId(self.faces.len() as u32);
            self.faces.push(FontFace {
                id,
                data: shared.clone(),
                index,
                harf_font,
                family_name,
                family_lower: family_lower.clone(),
                weight,
                slant,
                stretch,
                axes,
                has_color,
                is_emoji,
                metrics,
                ascii_mask,
            });
            self.by_family.entry(family_lower).or_default().push(id);
            self.fallback_order.push(id);
            added.push(id);
        }

        if !added.is_empty() {
            self.generation += 1;
        }
        Ok(added)
    }

    /// Loads a font file from disk.
    pub fn add_font_file(&mut self, path: impl AsRef<Path>) -> Result<Vec<FontId>, TextError> {
        let bytes = std::fs::read(path)?;
        self.add_font_bytes(bytes)
    }

    /// Scans common OS system font directories and loads all valid TTF/OTF/TTC files.
    ///
    /// Returns the number of newly registered faces. Unreadable or corrupt files are skipped.
    pub fn load_system_fonts(&mut self) -> usize {
        let dirs = system_font_dirs();
        let before = self.faces.len();
        let mut stack: Vec<PathBuf> = dirs;
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase());
                if matches!(ext.as_deref(), Some("ttf" | "otf" | "ttc" | "otc")) {
                    let _ = self.add_font_file(&path);
                }
            }
        }
        self.faces.len() - before
    }

    /// Resolves an ordered candidate chain of [`FontId`]s for the requested family list and style.
    ///
    /// The returned chain begins with the best matching face for each requested family, followed
    /// by emoji and general fallback faces so missing scripts/symbols seamlessly resolve.
    pub fn resolve_chain(
        &self,
        families: &[FontFamily],
        weight: FontWeight,
        slant: FontSlant,
        stretch: FontStretch,
    ) -> Vec<FontId> {
        let mut chain = Vec::with_capacity(8);

        fn push_unique(chain: &mut Vec<FontId>, id: FontId) {
            if !chain.contains(&id) {
                chain.push(id);
            }
        }

        for fam in families {
            match fam {
                FontFamily::Named(name) => {
                    let lower = name.to_ascii_lowercase();
                    if let Some(best) = self.best_in_family(&lower, weight, slant, stretch) {
                        push_unique(&mut chain, best);
                    }
                }
                FontFamily::SansSerif => {
                    for cand in &self.generic_sans {
                        if let Some(best) = self.best_in_family(cand, weight, slant, stretch) {
                            push_unique(&mut chain, best);
                        }
                    }
                }
                FontFamily::Serif => {
                    for cand in &self.generic_serif {
                        if let Some(best) = self.best_in_family(cand, weight, slant, stretch) {
                            push_unique(&mut chain, best);
                        }
                    }
                }
                FontFamily::Monospace => {
                    for cand in &self.generic_mono {
                        if let Some(best) = self.best_in_family(cand, weight, slant, stretch) {
                            push_unique(&mut chain, best);
                        }
                    }
                }
                FontFamily::Emoji => {
                    for cand in &self.generic_emoji {
                        if let Some(best) = self.best_in_family(cand, weight, slant, stretch) {
                            push_unique(&mut chain, best);
                        }
                    }
                }
            }
        }

        // Ensure emoji fonts are reachable in fallback.
        for cand in &self.generic_emoji {
            if let Some(best) = self.best_in_family(cand, FontWeight::NORMAL, FontSlant::Normal, FontStretch::NORMAL) {
                push_unique(&mut chain, best);
            }
        }

        // Finally, add non-emoji then emoji remaining faces sorted by style similarity.
        if chain.is_empty() && !self.faces.is_empty() {
            if let Some(best) = self.best_among(&self.fallback_order, weight, slant, stretch) {
                push_unique(&mut chain, best);
            }
        }

        for &id in &self.fallback_order {
            if let Some(face) = self.face(id) {
                if !face.is_emoji && !chain.contains(&id) {
                    // Add one representative (best weight/slant match) per distinct family.
                    if let Some(best) = self.best_in_family(&face.family_lower, weight, slant, stretch) {
                        push_unique(&mut chain, best);
                    }
                }
            }
        }
        for &id in &self.fallback_order {
            if let Some(face) = self.face(id)
                && face.is_emoji
            {
                push_unique(&mut chain, id);
            }
        }

        chain
    }

    /// Selects the best face within a single family using CSS Fonts Level 4 distance scoring.
    fn best_in_family(
        &self,
        family_lower: &str,
        weight: FontWeight,
        slant: FontSlant,
        stretch: FontStretch,
    ) -> Option<FontId> {
        let ids = self.by_family.get(family_lower)?;
        self.best_among(ids, weight, slant, stretch)
    }

    fn best_among(
        &self,
        ids: &[FontId],
        weight: FontWeight,
        slant: FontSlant,
        stretch: FontStretch,
    ) -> Option<FontId> {
        ids.iter()
            .copied()
            .min_by_key(|&id| {
                let f = &self.faces[id.0 as usize];
                css_face_distance(f, weight, slant, stretch)
            })
    }

    /// Picks the first face in `chain` that natively supports `ch`.
    ///
    /// When `prefer_color` is true (e.g., emoji presentation or `\u{FE0F}`), color emoji fonts
    /// are preferred over monochrome symbol fonts.
    pub fn pick_face_for_char(
        &self,
        chain: &[FontId],
        ch: char,
        prefer_color: bool,
    ) -> Option<FontId> {
        if prefer_color {
            for &id in chain {
                let f = &self.faces[id.0 as usize];
                if f.has_color && f.has_char(ch) {
                    return Some(id);
                }
            }
        }
        for &id in chain {
            let f = &self.faces[id.0 as usize];
            if f.has_char(ch) {
                return Some(id);
            }
        }
        chain.first().copied()
    }
}

/// CSS Fonts Level 4 style matching distance (lower is better).
fn css_face_distance(
    face: &FontFace,
    target_weight: FontWeight,
    target_slant: FontSlant,
    target_stretch: FontStretch,
) -> (u32, u32, u32) {
    // 1. Stretch distance
    let stretch_dist = if let Some(ax) = face.axis(*b"wdth") {
        let t = target_stretch.0 as f32;
        if t >= ax.min && t <= ax.max {
            0
        } else {
            (t - t.clamp(ax.min, ax.max)).abs() as u32
        }
    } else {
        target_stretch.0.abs_diff(face.stretch.0) as u32
    };

    // 2. Slant distance
    let slant_dist = match (target_slant, face.slant) {
        (FontSlant::Normal, FontSlant::Normal) => 0,
        (FontSlant::Italic, FontSlant::Italic) => 0,
        (FontSlant::Oblique(_), FontSlant::Oblique(_)) => 0,
        (FontSlant::Italic, FontSlant::Oblique(_)) | (FontSlant::Oblique(_), FontSlant::Italic) => 1,
        (_, FontSlant::Normal) if face.axis(*b"ital").is_some() || face.axis(*b"slnt").is_some() => 0,
        (FontSlant::Normal, _) => 10,
        _ => 5,
    };

    // 3. Weight distance (variable fonts covering the exact requested weight score 0!)
    let weight_dist = if let Some(ax) = face.axis(*b"wght") {
        let t = target_weight.value() as f32;
        if t >= ax.min && t <= ax.max {
            0
        } else {
            (t - t.clamp(ax.min, ax.max)).abs() as u32
        }
    } else {
        target_weight.value().abs_diff(face.weight.value()) as u32
    };

    (slant_dist, weight_dist, stretch_dist)
}

fn maybe_decompress_woff(bytes: Vec<u8>) -> Result<Vec<u8>, TextError> {
    if bytes.len() >= 4 {
        match &bytes[0..4] {
            b"wOFF" => {
                return wuff::decompress_woff1(&bytes)
                    .map_err(|e| TextError::InvalidFont(format!("WOFF1 decode failed: {e:?}")));
            }
            b"wOF2" => {
                return wuff::decompress_woff2(&bytes)
                    .map_err(|e| TextError::InvalidFont(format!("WOFF2 decode failed: {e:?}")));
            }
            _ => {}
        }
    }
    Ok(bytes)
}

fn extract_family_name(font: &FontRef<'_>) -> String {
    use skrifa::string::StringId;
    for id in [StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME] {
        if let Some(s) = font.localized_strings(id).english_or_first() {
            let name: String = s.chars().collect();
            if !name.is_empty() {
                return name;
            }
        }
    }
    "Unknown".into()
}

fn extract_metrics(font: &FontRef<'_>) -> Result<FontMetrics, TextError> {
    let m = font.metrics(
        skrifa::instance::Size::unscaled(),
        skrifa::instance::LocationRef::default(),
    );
    let upem = m.units_per_em as f32;
    if !upem.is_finite() || upem <= 0.0 {
        return Err(TextError::InvalidFont("units_per_em must be positive".into()));
    }
    let ascent = (m.ascent / upem).max(0.1);
    let descent = (-m.descent / upem).max(0.0);
    let line_gap = (m.leading / upem).max(0.0);
    let x_height = m.x_height.map_or(ascent * 0.55, |v| (v / upem).max(0.1));
    let cap_height = m.cap_height.map_or(ascent * 0.78, |v| (v / upem).max(0.2));

    let (underline_offset, underline_thickness) = m
        .underline
        .map_or((0.12, 0.06), |u| ((-u.offset / upem).max(0.02), (u.thickness / upem).max(0.03)));
    let (strikeout_offset, strikeout_thickness) = m
        .strikeout
        .map_or((x_height * 0.55, underline_thickness), |s| {
            ((s.offset / upem).max(0.05), (s.thickness / upem).max(0.03))
        });
    let is_monospace = m.is_monospace;

    Ok(FontMetrics {
        units_per_em: upem,
        ascent,
        descent,
        line_gap,
        x_height,
        cap_height,
        underline_offset,
        underline_thickness,
        strikeout_offset,
        strikeout_thickness,
        is_monospace,
    })
}

fn system_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "linux")]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(&home).join(".local/share/fonts"));
            dirs.push(PathBuf::from(&home).join(".fonts"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(&home).join("Library/Fonts"));
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(windir) = std::env::var("WINDIR") {
            dirs.push(PathBuf::from(windir).join("Fonts"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join("Microsoft/Windows/Fonts"));
        }
    }
    dirs
}
