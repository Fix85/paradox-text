//! `paradox-text`: the Paradox Client text library, in two layers.
//!
//! - [`mc`] draws Minecraft text exactly like the game: vanilla's font stacks, provider rules and
//!   glyph geometry ported formula for formula, so any resource pack (server HUD packs with
//!   negative spaces, image glyphs and pixel fonts included) renders on the same pixels, while a
//!   string costs one table lookup per code point and a flat quad list the host can cache. The
//!   game client runs on this layer.
//! - The general engine ([`TextEngine`]) is browser-grade UI text for Lumen pages: HarfBuzz
//!   shaping (`harfrust`), UAX #9 BiDi, UAX #14 wrapping, Fontations hinting, subpixel LCD, colour
//!   emoji and a dual-format glyph atlas with incremental uploads.
//!
//! The two layers share nothing at run time: Minecraft text never goes through shaping or line
//! layout (the game's text is already in visual order), and UI text never sees resource packs.

#![forbid(unsafe_code)]

pub mod atlas;
pub mod batch;
pub mod compositor;
pub mod engine;
pub mod error;
pub mod font;
pub mod layout;
pub mod mc;
pub mod minecraft;
pub mod raster;
pub mod shaper;
pub mod style;

pub use atlas::{AtlasFormat, AtlasPoolStats, AtlasRegion, AtlasUpload};
pub use batch::{
    DrawCommand, FilterMode, GlyphInstance, GlyphShaderKind, RectInstance, RenderTransform, TextBatch,
};
pub use compositor::CpuSurface;
pub use engine::{EngineConfig, EngineStats, TextEngine, TextEngineBuilder};
pub use error::TextError;
pub use font::{AxisInfo, FontFace, FontId, FontMetrics, FontRegistry};
pub use layout::{
    DecorationLayer, HitTestResult, LayoutDecoration, LayoutLine, PlacedGlyph, Rect, TextLayout,
};
pub use minecraft::{MC_PALETTE, mc_shadow_color, parse_minecraft_text};
pub use raster::{GlyphContent, Polarity, SUBPIXEL_BINS};
pub use style::{
    BaseDirection, Color, DecorationStyle, FontFamily, FontSlant, FontStretch, FontVariation,
    FontWeight, HintingMode, LcdLayout, LineHeight, OpenTypeFeature, ParagraphOptions, RenderMode,
    RichText, TextAlign, TextDecoration, TextOutline, TextOverflow, TextShadow, TextSpan,
    TextStyle, WrapMode,
};
