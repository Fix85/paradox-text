//! Rich typography, color, OpenType feature, hinting, and rendering style types.

use std::hash::{Hash, Hasher};

/// Linear-friendly 8-bit sRGBA color.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    /// Red channel in `[0, 255]`.
    pub r: u8,
    /// Green channel in `[0, 255]`.
    pub g: u8,
    /// Blue channel in `[0, 255]`.
    pub b: u8,
    /// Alpha channel in `[0, 255]`.
    pub a: u8,
}

impl Color {
    /// Opaque pure white.
    pub const WHITE: Self = Self::rgba(255, 255, 255, 255);
    /// Opaque pure black.
    pub const BLACK: Self = Self::rgba(0, 0, 0, 255);
    /// Fully transparent black.
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);

    /// Constructs a color from 8-bit RGBA components.
    #[inline]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Constructs an opaque color from 8-bit RGB components.
    #[inline]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Constructs an opaque color from a `0xRRGGBB` hex integer.
    #[inline]
    pub const fn from_hex(hex: u32) -> Self {
        Self::rgba(
            ((hex >> 16) & 0xFF) as u8,
            ((hex >> 8) & 0xFF) as u8,
            (hex & 0xFF) as u8,
            255,
        )
    }

    /// Constructs a color from a `0xRRGGBBAA` hex integer.
    #[inline]
    pub const fn from_hex_alpha(hex: u32) -> Self {
        Self::rgba(
            ((hex >> 24) & 0xFF) as u8,
            ((hex >> 16) & 0xFF) as u8,
            ((hex >> 8) & 0xFF) as u8,
            (hex & 0xFF) as u8,
        )
    }

    /// Packs the color into `0xAABBGGRR` (little-endian RGBA bytes for GPU vertex buffers).
    #[inline]
    pub const fn to_rgba_u32(self) -> u32 {
        (self.r as u32)
            | ((self.g as u32) << 8)
            | ((self.b as u32) << 16)
            | ((self.a as u32) << 24)
    }

    /// Returns normalized floating-point RGBA channels in `[0.0, 1.0]`.
    #[inline]
    pub fn to_f32_array(self) -> [f32; 4] {
        [
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            self.a as f32 / 255.0,
        ]
    }

    /// Returns a copy with multiplied alpha.
    #[inline]
    pub fn with_alpha(mut self, a: u8) -> Self {
        self.a = a;
        self
    }

    /// Multiplies current alpha by `factor` in `[0.0, 1.0]`.
    #[inline]
    pub fn mul_alpha(mut self, factor: f32) -> Self {
        self.a = ((self.a as f32 * factor.clamp(0.0, 1.0)).round()) as u8;
        self
    }

    /// Computes WCAG relative perceived luma in `[0.0, 1.0]` for stem-darkening polarity.
    #[inline]
    pub fn luma(self) -> f32 {
        (0.2126 * self.r as f32 + 0.7152 * self.g as f32 + 0.0722 * self.b as f32) / 255.0
    }
}

/// Generic CSS-like font family selector.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FontFamily {
    /// Named font family (matched case-insensitively).
    Named(String),
    /// Generic sans-serif family.
    SansSerif,
    /// Generic serif family.
    Serif,
    /// Generic monospace family.
    Monospace,
    /// Generic color/text emoji family.
    Emoji,
}

impl FontFamily {
    /// Creates a named font family.
    pub fn named(name: impl Into<String>) -> Self {
        Self::Named(name.into())
    }
}

/// Font weight following CSS Fonts Level 4 (`1..=1000`, standard steps `100..=900`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontWeight(pub u16);

impl FontWeight {
    /// Thin (100).
    pub const THIN: Self = Self(100);
    /// Extra Light (200).
    pub const EXTRA_LIGHT: Self = Self(200);
    /// Light (300).
    pub const LIGHT: Self = Self(300);
    /// Regular / Normal (400).
    pub const NORMAL: Self = Self(400);
    /// Medium (500).
    pub const MEDIUM: Self = Self(500);
    /// Semi Bold (600).
    pub const SEMI_BOLD: Self = Self(600);
    /// Bold (700).
    pub const BOLD: Self = Self(700);
    /// Extra Bold (800).
    pub const EXTRA_BOLD: Self = Self(800);
    /// Black (900).
    pub const BLACK: Self = Self(900);

    /// Creates a clamped weight in `[1, 1000]`.
    #[inline]
    pub const fn new(value: u16) -> Self {
        if value < 1 {
            Self(1)
        } else if value > 1000 {
            Self(1000)
        } else {
            Self(value)
        }
    }

    /// Returns the numeric CSS weight value.
    #[inline]
    pub const fn value(self) -> u16 {
        self.0
    }
}

impl Default for FontWeight {
    fn default() -> Self {
        Self::NORMAL
    }
}

/// Font slant style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontSlant {
    /// Upright roman face.
    #[default]
    Normal,
    /// True italic face (or synthetic oblique fallback).
    Italic,
    /// Oblique slanted face with angle in tenths of a degree (default 140 = 14.0 deg).
    Oblique(i16),
}

/// Font width / stretch as a percentage of normal (`50..=200`, normal = `100`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontStretch(pub u16);

impl FontStretch {
    /// Condensed (75%).
    pub const CONDENSED: Self = Self(75);
    /// Normal (100%).
    pub const NORMAL: Self = Self(100);
    /// Expanded (125%).
    pub const EXPANDED: Self = Self(125);
}

impl Default for FontStretch {
    fn default() -> Self {
        Self::NORMAL
    }
}

/// OpenType layout feature tag and value (e.g., `liga=1`, `tnum=1`, `ss01=1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OpenTypeFeature {
    /// Four-byte ASCII OpenType feature tag.
    pub tag: [u8; 4],
    /// Feature value (0 = disable, 1 = enable, >1 = alternate index).
    pub value: u32,
}

impl OpenTypeFeature {
    /// Creates an enabled feature (`value = 1`).
    #[inline]
    pub const fn on(tag: [u8; 4]) -> Self {
        Self { tag, value: 1 }
    }

    /// Creates a disabled feature (`value = 0`).
    #[inline]
    pub const fn off(tag: [u8; 4]) -> Self {
        Self { tag, value: 0 }
    }

    /// Creates a feature with an explicit numeric selector value.
    #[inline]
    pub const fn with_value(tag: [u8; 4], value: u32) -> Self {
        Self { tag, value }
    }
}

/// Explicit OpenType variation axis setting (e.g., `wght`, `wdth`, `opsz`, `slnt`).
#[derive(Clone, Copy, Debug)]
pub struct FontVariation {
    /// Four-byte ASCII variation axis tag.
    pub tag: [u8; 4],
    /// Design-space coordinate value.
    pub value: f32,
}

impl PartialEq for FontVariation {
    fn eq(&self, other: &Self) -> bool {
        self.tag == other.tag && self.value.to_bits() == other.value.to_bits()
    }
}

impl Eq for FontVariation {}

impl Hash for FontVariation {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.tag.hash(state);
        self.value.to_bits().hash(state);
    }
}

/// Line height specification.
#[derive(Clone, Copy, Debug, Default)]
pub enum LineHeight {
    /// Uses font's natural `(ascent - descent + line_gap)` metrics.
    #[default]
    Normal,
    /// Multiplier applied to `font_size` (e.g., `1.35`).
    Multiple(f32),
    /// Fixed line height in logical pixels.
    Exact(f32),
}

impl PartialEq for LineHeight {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Normal, Self::Normal) => true,
            (Self::Multiple(a), Self::Multiple(b)) | (Self::Exact(a), Self::Exact(b)) => {
                a.to_bits() == b.to_bits()
            }
            _ => false,
        }
    }
}

impl Eq for LineHeight {}

impl Hash for LineHeight {
    fn hash<H: Hasher>(&self, state: &mut H) {
        core::mem::discriminant(self).hash(state);
        match *self {
            Self::Normal => {}
            Self::Multiple(v) | Self::Exact(v) => v.to_bits().hash(state),
        }
    }
}

/// Paragraph horizontal alignment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextAlign {
    /// Align to the visual left edge (or paragraph start when `Start`).
    #[default]
    Left,
    /// Center each line horizontally.
    Center,
    /// Align to the visual right edge.
    Right,
    /// Align to paragraph logical start (Left for LTR, Right for RTL).
    Start,
    /// Align to paragraph logical end (Right for LTR, Left for RTL).
    End,
    /// Stretch inter-word spaces to fill `max_width` on non-final lines.
    Justify,
}

/// Base paragraph direction for the Unicode Bidirectional Algorithm (UAX #9).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BaseDirection {
    /// Auto-detect from the first strong directional character (Unicode UAX #9 P2/P3).
    #[default]
    Auto,
    /// Force Left-to-Right base direction.
    Ltr,
    /// Force Right-to-Left base direction.
    Rtl,
}

/// Line wrapping policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WrapMode {
    /// Wrap on UAX #14 word boundaries; break an overlong word by grapheme if needed.
    #[default]
    WordOrChar,
    /// Wrap strictly on UAX #14 word boundaries; overlong words overflow.
    Word,
    /// Allow breaks between any grapheme cluster (like CSS `word-break: break-all`).
    Anywhere,
    /// Never wrap automatically (only explicit line breaks `\n`).
    NoWrap,
}

/// Overflow behavior when text exceeds `max_lines` or `max_width`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextOverflow {
    /// Keep all lines without truncation.
    #[default]
    Clip,
    /// Truncate the last visible line and append an ellipsis (`…`).
    Ellipsis,
}

/// Outline hinting strategy matching FreeType/Skia/Chrome options.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HintingMode {
    /// No hinting: pure geometric outlines (best for high-DPI > 2x or rotated/3D text).
    None,
    /// Vertical-only light hinting preserving exact linear horizontal metrics (Chrome/Linux/macOS sweet spot).
    #[default]
    Slight,
    /// Full TrueType bytecode or smooth autohinting with linear horizontal metrics.
    Normal,
    /// LCD-targeted hinting optimized for horizontal subpixel rendering.
    Lcd,
}

/// Subpixel LCD stripe geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LcdLayout {
    /// Horizontal Red-Green-Blue subpixels (standard desktop LCD monitors).
    #[default]
    Rgb,
    /// Horizontal Blue-Green-Red subpixels.
    Bgr,
}

/// Glyph rasterization mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RenderMode {
    /// High-precision analytic grayscale antialiasing stored in an R8 atlas.
    #[default]
    Grayscale,
    /// 3x horizontal subpixel LCD antialiasing with 5-tap FIR de-fringing filter stored in an RGBA8 atlas.
    SubpixelLcd(LcdLayout),
}

/// Decoration line style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DecorationStyle {
    /// Single solid stroke.
    #[default]
    Solid,
    /// Dashed segments.
    Dashed,
    /// Dotted segments.
    Dotted,
    /// Wavy squiggle line.
    Wavy,
}

/// Text decoration lines (underline, overline, strikethrough).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextDecoration {
    /// Draw an underline below the baseline.
    pub underline: bool,
    /// Draw an overline above ascent.
    pub overline: bool,
    /// Draw a strikethrough across the middle of the glyphs.
    pub strikethrough: bool,
    /// Stroke pattern for decorations.
    pub style: DecorationStyle,
    /// Optional explicit decoration color (defaults to the span's text color).
    pub color: Option<Color>,
    /// Optional thickness override in hundredths of a logical pixel (0 = font metric).
    pub thickness_centipx: u16,
}

impl TextDecoration {
    /// Returns true if no decoration line is enabled.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        !self.underline && !self.overline && !self.strikethrough
    }
}

/// CSS-like text drop shadow or glow.
#[derive(Clone, Copy, Debug)]
pub struct TextShadow {
    /// Horizontal offset in logical pixels.
    pub offset_x: f32,
    /// Vertical offset in logical pixels.
    pub offset_y: f32,
    /// Gaussian blur radius in logical pixels (`0.0` = crisp Minecraft/pixel-sharp shadow).
    pub blur_radius: f32,
    /// Shadow color.
    pub color: Color,
}

impl TextShadow {
    /// Classic crisp 1px game/Minecraft drop shadow.
    #[inline]
    pub const fn crisp(offset_x: f32, offset_y: f32, color: Color) -> Self {
        Self {
            offset_x,
            offset_y,
            blur_radius: 0.0,
            color,
        }
    }

    /// Soft blurred CSS-like drop shadow.
    #[inline]
    pub const fn soft(offset_x: f32, offset_y: f32, blur_radius: f32, color: Color) -> Self {
        Self {
            offset_x,
            offset_y,
            blur_radius,
            color,
        }
    }
}

impl PartialEq for TextShadow {
    fn eq(&self, other: &Self) -> bool {
        self.offset_x.to_bits() == other.offset_x.to_bits()
            && self.offset_y.to_bits() == other.offset_y.to_bits()
            && self.blur_radius.to_bits() == other.blur_radius.to_bits()
            && self.color == other.color
    }
}

impl Eq for TextShadow {}

impl Hash for TextShadow {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.offset_x.to_bits().hash(state);
        self.offset_y.to_bits().hash(state);
        self.blur_radius.to_bits().hash(state);
        self.color.hash(state);
    }
}

/// Vector stroke outline around glyphs (ideal for Minecraft nametags and HUD labels over bright scenes).
#[derive(Clone, Copy, Debug)]
pub struct TextOutline {
    /// Stroke thickness in logical pixels.
    pub width: f32,
    /// Outline color.
    pub color: Color,
}

impl PartialEq for TextOutline {
    fn eq(&self, other: &Self) -> bool {
        self.width.to_bits() == other.width.to_bits() && self.color == other.color
    }
}

impl Eq for TextOutline {}

impl Hash for TextOutline {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.width.to_bits().hash(state);
        self.color.hash(state);
    }
}

/// Complete typographic style for a text span or paragraph base.
#[derive(Clone, Debug)]
pub struct TextStyle {
    /// Ordered font family preference stack (CSS `font-family`).
    pub families: Vec<FontFamily>,
    /// Font size in logical pixels.
    pub font_size: f32,
    /// Font weight (`100..=900`, continuous for variable fonts).
    pub weight: FontWeight,
    /// Upright, italic, or oblique slant.
    pub slant: FontSlant,
    /// Font width / stretch percentage (`100` = normal).
    pub stretch: FontStretch,
    /// Line height strategy.
    pub line_height: LineHeight,
    /// Extra tracking between clusters in logical pixels.
    pub letter_spacing: f32,
    /// Extra spacing added to word spaces in logical pixels.
    pub word_spacing: f32,
    /// Foreground text color.
    pub color: Color,
    /// Optional span highlight background color.
    pub background: Option<Color>,
    /// Text decorations (underline, overline, strikethrough).
    pub decoration: TextDecoration,
    /// Optional drop shadow / glow.
    pub shadow: Option<TextShadow>,
    /// Optional vector outline around glyphs.
    pub outline: Option<TextOutline>,
    /// OpenType feature overrides (default kerning and standard ligatures are enabled by HarfBuzz).
    pub features: Vec<OpenTypeFeature>,
    /// Explicit variable font axis overrides.
    pub variations: Vec<FontVariation>,
    /// Automatically feed `font_size` into the variable `opsz` axis when present.
    pub optical_sizing: bool,
    /// Hinting mode for rasterization.
    pub hinting: HintingMode,
    /// Grayscale vs LCD subpixel rendering mode.
    pub render_mode: RenderMode,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            families: vec![FontFamily::SansSerif],
            font_size: 16.0,
            weight: FontWeight::NORMAL,
            slant: FontSlant::Normal,
            stretch: FontStretch::NORMAL,
            line_height: LineHeight::Normal,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            color: Color::WHITE,
            background: None,
            decoration: TextDecoration::default(),
            shadow: None,
            outline: None,
            features: Vec::new(),
            variations: Vec::new(),
            optical_sizing: true,
            hinting: HintingMode::Slight,
            render_mode: RenderMode::Grayscale,
        }
    }
}

impl TextStyle {
    /// Creates a new default style at the given logical pixel size.
    pub fn new(font_size: f32) -> Self {
        Self {
            font_size,
            ..Self::default()
        }
    }

    /// Sets the font family stack to a single named family followed by `SansSerif`.
    pub fn family(mut self, name: impl Into<String>) -> Self {
        self.families = vec![FontFamily::Named(name.into()), FontFamily::SansSerif];
        self
    }

    /// Sets an explicit ordered list of font families.
    pub fn families(mut self, families: Vec<FontFamily>) -> Self {
        self.families = families;
        self
    }

    /// Sets logical font size in pixels.
    pub fn size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    /// Sets font weight.
    pub fn weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }

    /// Sets font slant.
    pub fn slant(mut self, slant: FontSlant) -> Self {
        self.slant = slant;
        self
    }

    /// Sets line height.
    pub fn line_height(mut self, line_height: LineHeight) -> Self {
        self.line_height = line_height;
        self
    }

    /// Sets extra letter spacing in logical pixels.
    pub fn letter_spacing(mut self, px: f32) -> Self {
        self.letter_spacing = px;
        self
    }

    /// Sets extra word spacing in logical pixels.
    pub fn word_spacing(mut self, px: f32) -> Self {
        self.word_spacing = px;
        self
    }

    /// Sets foreground text color.
    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Sets span background highlight color.
    pub fn background(mut self, color: Color) -> Self {
        self.background = Some(color);
        self
    }

    /// Sets text decoration.
    pub fn decoration(mut self, decoration: TextDecoration) -> Self {
        self.decoration = decoration;
        self
    }

    /// Sets a drop shadow.
    pub fn shadow(mut self, shadow: TextShadow) -> Self {
        self.shadow = Some(shadow);
        self
    }

    /// Sets a vector glyph outline.
    pub fn outline(mut self, outline: TextOutline) -> Self {
        self.outline = Some(outline);
        self
    }

    /// Appends an OpenType feature setting.
    pub fn feature(mut self, feature: OpenTypeFeature) -> Self {
        self.features.push(feature);
        self
    }

    /// Appends a variation axis override.
    pub fn variation(mut self, tag: [u8; 4], value: f32) -> Self {
        self.variations.push(FontVariation { tag, value });
        self
    }

    /// Sets hinting mode.
    pub fn hinting(mut self, hinting: HintingMode) -> Self {
        self.hinting = hinting;
        self
    }

    /// Sets render mode (grayscale vs LCD subpixel).
    pub fn render_mode(mut self, mode: RenderMode) -> Self {
        self.render_mode = mode;
        self
    }
}

impl PartialEq for TextStyle {
    fn eq(&self, other: &Self) -> bool {
        self.families == other.families
            && self.font_size.to_bits() == other.font_size.to_bits()
            && self.weight == other.weight
            && self.slant == other.slant
            && self.stretch == other.stretch
            && self.line_height == other.line_height
            && self.letter_spacing.to_bits() == other.letter_spacing.to_bits()
            && self.word_spacing.to_bits() == other.word_spacing.to_bits()
            && self.color == other.color
            && self.background == other.background
            && self.decoration == other.decoration
            && self.shadow == other.shadow
            && self.outline == other.outline
            && self.features == other.features
            && self.variations == other.variations
            && self.optical_sizing == other.optical_sizing
            && self.hinting == other.hinting
            && self.render_mode == other.render_mode
    }
}

impl Eq for TextStyle {}

impl Hash for TextStyle {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.families.hash(state);
        self.font_size.to_bits().hash(state);
        self.weight.hash(state);
        self.slant.hash(state);
        self.stretch.hash(state);
        self.line_height.hash(state);
        self.letter_spacing.to_bits().hash(state);
        self.word_spacing.to_bits().hash(state);
        self.color.hash(state);
        self.background.hash(state);
        self.decoration.hash(state);
        self.shadow.hash(state);
        self.outline.hash(state);
        self.features.hash(state);
        self.variations.hash(state);
        self.optical_sizing.hash(state);
        self.hinting.hash(state);
        self.render_mode.hash(state);
    }
}

/// Paragraph-level layout constraints.
#[derive(Clone, Copy, Debug)]
pub struct ParagraphOptions {
    /// Maximum line width in logical pixels (`None` = unconstrained single line unless `\n`).
    pub max_width: Option<f32>,
    /// Maximum visible line count (`None` = unlimited).
    pub max_lines: Option<usize>,
    /// Horizontal line alignment.
    pub align: TextAlign,
    /// Base Unicode BiDi direction.
    pub direction: BaseDirection,
    /// Line wrapping mode.
    pub wrap: WrapMode,
    /// Overflow handling when `max_lines` or `max_width` is exceeded.
    pub overflow: TextOverflow,
    /// Display pixel scale factor (e.g., `1.0`, `1.5`, `2.0` for Retina/HiDPI).
    pub scale_factor: f32,
}

impl Default for ParagraphOptions {
    fn default() -> Self {
        Self {
            max_width: None,
            max_lines: None,
            align: TextAlign::Left,
            direction: BaseDirection::Auto,
            wrap: WrapMode::WordOrChar,
            overflow: TextOverflow::Clip,
            scale_factor: 1.0,
        }
    }
}

impl ParagraphOptions {
    /// Sets maximum wrap width in logical pixels.
    pub const fn max_width(mut self, width: f32) -> Self {
        self.max_width = Some(width);
        self
    }

    /// Sets maximum line count.
    pub const fn max_lines(mut self, lines: usize) -> Self {
        self.max_lines = Some(lines);
        self
    }

    /// Sets horizontal alignment.
    pub const fn align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    /// Sets base BiDi direction.
    pub const fn direction(mut self, direction: BaseDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Sets wrapping mode.
    pub const fn wrap(mut self, wrap: WrapMode) -> Self {
        self.wrap = wrap;
        self
    }

    /// Sets overflow truncation mode.
    pub const fn overflow(mut self, overflow: TextOverflow) -> Self {
        self.overflow = overflow;
        self
    }

    /// Sets HiDPI display scale factor.
    pub const fn scale_factor(mut self, scale_factor: f32) -> Self {
        self.scale_factor = scale_factor;
        self
    }
}

impl PartialEq for ParagraphOptions {
    fn eq(&self, other: &Self) -> bool {
        self.max_width.map(f32::to_bits) == other.max_width.map(f32::to_bits)
            && self.max_lines == other.max_lines
            && self.align == other.align
            && self.direction == other.direction
            && self.wrap == other.wrap
            && self.overflow == other.overflow
            && self.scale_factor.to_bits() == other.scale_factor.to_bits()
    }
}

impl Eq for ParagraphOptions {}

impl Hash for ParagraphOptions {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.max_width.map(f32::to_bits).hash(state);
        self.max_lines.hash(state);
        self.align.hash(state);
        self.direction.hash(state);
        self.wrap.hash(state);
        self.overflow.hash(state);
        self.scale_factor.to_bits().hash(state);
    }
}

/// A styled byte range inside a [`RichText`] paragraph.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextSpan {
    /// Start byte index in the paragraph string.
    pub start: usize,
    /// Exclusive end byte index in the paragraph string.
    pub end: usize,
    /// Style applied to this byte range.
    pub style: TextStyle,
}

/// Multi-span rich text paragraph (mixed fonts, colors, weights, shadows, decorations).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RichText {
    /// Full UTF-8 text buffer.
    pub text: String,
    /// Contiguous non-overlapping spans covering `0..text.len()`.
    pub spans: Vec<TextSpan>,
}

impl RichText {
    /// Creates an empty rich text builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a single-span rich text from plain text and a style.
    pub fn plain(text: impl Into<String>, style: TextStyle) -> Self {
        let text = text.into();
        let len = text.len();
        let spans = if len > 0 {
            vec![TextSpan {
                start: 0,
                end: len,
                style,
            }]
        } else {
            Vec::new()
        };
        Self { text, spans }
    }

    /// Appends a styled span to this paragraph.
    pub fn push(&mut self, segment: &str, style: TextStyle) -> &mut Self {
        if segment.is_empty() {
            return self;
        }
        let start = self.text.len();
        self.text.push_str(segment);
        let end = self.text.len();
        if let Some(last) = self.spans.last_mut()
            && last.end == start
            && last.style == style
        {
            last.end = end;
        } else {
            self.spans.push(TextSpan { start, end, style });
        }
        self
    }

    /// Builder-style span append.
    pub fn with_span(mut self, segment: &str, style: TextStyle) -> Self {
        self.push(segment, style);
        self
    }

    /// Returns true if the text is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}
