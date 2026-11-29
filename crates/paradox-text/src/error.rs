//! Error types for `paradox-text`.

use thiserror::Error;

/// Errors returned by font loading, engine configuration, layout, or rendering.
#[derive(Debug, Error)]
pub enum TextError {
    /// Engine or atlas configuration parameter is out of valid bounds.
    #[error("invalid configuration: {0}")]
    InvalidConfig(&'static str),

    /// Font bytes could not be decoded or parsed as TTF/OTF/TTC/WOFF/WOFF2.
    #[error("failed to parse font data: {0}")]
    InvalidFont(String),

    /// Requested font identifier does not exist in the registry.
    #[error("unknown font id: {0}")]
    UnknownFont(u32),

    /// No usable fonts are registered in the font collection.
    #[error("no fonts loaded in registry")]
    NoFontsLoaded,

    /// Input parameters (font size, scale, width) are non-finite or invalid.
    #[error("invalid metric value: {0}")]
    InvalidMetric(&'static str),

    /// I/O error while reading font files or writing rendered output.
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    /// Image encoding/decoding error.
    #[error("image error: {0}")]
    Image(String),
}
