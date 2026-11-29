//! GPU-ready batched draw lists (`TextBatch`, `GlyphInstance`, `RectInstance`, `DrawCommand`)
//! designed for zero-allocation hot-path rendering and minimal draw calls.

use crate::atlas::AtlasFormat;
use crate::layout::{DecorationLayer, Rect};
use crate::raster::GlyphContent;
use crate::style::{Color, DecorationStyle};

/// Sampling filter hint for a glyph quad on the GPU.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FilterMode {
    /// Smooth bilinear filtering (anti-aliased outline and colour glyphs).
    #[default]
    Linear = 0,
    /// Pixel-exact nearest-neighbour filtering.
    Nearest = 1,
}

/// Placement, scaling, tint, opacity, clipping, and snapping controls for preparing a layout.
#[derive(Clone, Copy, Debug)]
pub struct RenderTransform {
    /// Physical pixel origin of the paragraph's top-left corner.
    pub origin: [f32; 2],
    /// Additional uniform scale multiplied on top of `ParagraphOptions::scale_factor`.
    pub scale: f32,
    /// Optional color override replacing every span's foreground color (useful for shadows/flash).
    pub color_override: Option<Color>,
    /// Global opacity multiplier in `[0.0, 1.0]`.
    pub opacity: f32,
    /// Optional physical pixel clip rectangle.
    pub clip: Option<Rect>,
    /// Snap glyph quads to exact physical pixel grid (`true` for crisp 2D UI/chat/screens,
    /// `false` for smooth zoom animations or 3D world-space nametags using the scale ladder).
    pub pixel_snap: bool,
}

impl Default for RenderTransform {
    fn default() -> Self {
        Self {
            origin: [0.0, 0.0],
            scale: 1.0,
            color_override: None,
            opacity: 1.0,
            clip: None,
            pixel_snap: true,
        }
    }
}

impl RenderTransform {
    /// Sets physical pixel origin.
    #[inline]
    pub const fn origin(mut self, x: f32, y: f32) -> Self {
        self.origin = [x, y];
        self
    }

    /// Sets uniform scale.
    #[inline]
    pub const fn scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    /// Overrides all span foreground colors.
    #[inline]
    pub const fn color_override(mut self, color: Color) -> Self {
        self.color_override = Some(color);
        self
    }

    /// Sets global opacity multiplier.
    #[inline]
    pub const fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    /// Sets a physical pixel clip rectangle.
    #[inline]
    pub const fn clip(mut self, rect: Rect) -> Self {
        self.clip = Some(rect);
        self
    }

    /// Enables or disables pixel-grid snapping.
    #[inline]
    pub const fn pixel_snap(mut self, snap: bool) -> Self {
        self.pixel_snap = snap;
        self
    }
}

/// Content shader interpretation for a [`GlyphInstance`].
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GlyphShaderKind {
    /// Single-channel alpha coverage (`Alpha8` atlas): `out = vec4(color.rgb, color.a * tex.r)`.
    AlphaMask = 0,
    /// 3-channel subpixel LCD coverage (`Rgba8` atlas): dual-source RGB coverage blend.
    SubpixelLcd = 1,
    /// Premultiplied color artwork (`Rgba8` atlas): color emoji or colored Minecraft resource-pack bitmap.
    ColorRgba = 2,
}

impl From<GlyphContent> for GlyphShaderKind {
    fn from(c: GlyphContent) -> Self {
        match c {
            GlyphContent::AlphaMask => Self::AlphaMask,
            GlyphContent::SubpixelLcd => Self::SubpixelLcd,
            GlyphContent::ColorRgba => Self::ColorRgba,
        }
    }
}

/// Packed, `#[repr(C)]` GPU-ready glyph quad instance (44 bytes).
///
/// Can be uploaded verbatim as an instanced vertex buffer to OpenGL / Vulkan / wgpu / Direct3D
/// or passed zero-copy across FFI / JNI `DirectByteBuffer`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphInstance {
    /// Destination left X in physical pixels.
    pub x: f32,
    /// Destination top Y in physical pixels.
    pub y: f32,
    /// Destination width in physical pixels.
    pub width: f32,
    /// Destination height in physical pixels.
    pub height: f32,
    /// Atlas UV left coordinate.
    pub u0: f32,
    /// Atlas UV top coordinate.
    pub v0: f32,
    /// Atlas UV right coordinate.
    pub u1: f32,
    /// Atlas UV bottom coordinate.
    pub v1: f32,
    /// Packed `0xAABBGGRR` sRGBA color tint.
    pub color_rgba: u32,
    /// Atlas page index inside the pool identified by `format`.
    pub page: u16,
    /// Atlas pool format (`0 = Alpha8`, `1 = Rgba8`).
    pub format: u8,
    /// Shader mode (`0 = AlphaMask`, `1 = SubpixelLcd`, `2 = ColorRgba`).
    pub shader_kind: u8,
    /// Sampler filter hint (`0 = Linear`, `1 = Nearest` for Minecraft pixel-art bitmaps).
    pub filter: u8,
    /// Explicit padding for 4-byte C alignment.
    pub _pad: [u8; 3],
}

impl GlyphInstance {
    /// Decodes the packed `color_rgba` back into a [`Color`].
    #[inline]
    pub const fn color(&self) -> Color {
        Color::rgba(
            (self.color_rgba & 0xFF) as u8,
            ((self.color_rgba >> 8) & 0xFF) as u8,
            ((self.color_rgba >> 16) & 0xFF) as u8,
            ((self.color_rgba >> 24) & 0xFF) as u8,
        )
    }

    /// Returns the typed [`AtlasFormat`].
    #[inline]
    pub const fn atlas_format(&self) -> AtlasFormat {
        if self.format == 0 {
            AtlasFormat::Alpha8
        } else {
            AtlasFormat::Rgba8
        }
    }

    /// Returns the typed [`GlyphShaderKind`].
    #[inline]
    pub const fn kind(&self) -> GlyphShaderKind {
        match self.shader_kind {
            0 => GlyphShaderKind::AlphaMask,
            1 => GlyphShaderKind::SubpixelLcd,
            _ => GlyphShaderKind::ColorRgba,
        }
    }

    /// Returns the typed [`FilterMode`].
    #[inline]
    pub const fn filter_mode(&self) -> FilterMode {
        if self.filter == 1 {
            FilterMode::Nearest
        } else {
            FilterMode::Linear
        }
    }
}

/// Packed, `#[repr(C)]` GPU-ready solid decoration / background rectangle instance (24 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectInstance {
    /// Destination left X in physical pixels.
    pub x: f32,
    /// Destination top Y in physical pixels.
    pub y: f32,
    /// Destination width in physical pixels.
    pub width: f32,
    /// Destination height in physical pixels.
    pub height: f32,
    /// Packed `0xAABBGGRR` sRGBA color.
    pub color_rgba: u32,
    /// Draw layer (`0 = Background`, `1 = BelowGlyphs`, `2 = AboveGlyphs`).
    pub layer: u8,
    /// Decoration line style (`0 = Solid`, `1 = Dashed`, `2 = Dotted`, `3 = Wavy`).
    pub style: u8,
    /// Explicit padding for 4-byte C alignment.
    pub _pad: [u8; 2],
}

impl RectInstance {
    /// Decodes the packed color.
    #[inline]
    pub const fn color(&self) -> Color {
        Color::rgba(
            (self.color_rgba & 0xFF) as u8,
            ((self.color_rgba >> 8) & 0xFF) as u8,
            ((self.color_rgba >> 16) & 0xFF) as u8,
            ((self.color_rgba >> 24) & 0xFF) as u8,
        )
    }

    /// Returns typed [`DecorationLayer`].
    #[inline]
    pub const fn decoration_layer(&self) -> DecorationLayer {
        match self.layer {
            0 => DecorationLayer::Background,
            1 => DecorationLayer::BelowGlyphs,
            _ => DecorationLayer::AboveGlyphs,
        }
    }

    /// Returns typed [`DecorationStyle`].
    #[inline]
    pub const fn decoration_style(&self) -> DecorationStyle {
        match self.style {
            0 => DecorationStyle::Solid,
            1 => DecorationStyle::Dashed,
            2 => DecorationStyle::Dotted,
            _ => DecorationStyle::Wavy,
        }
    }
}

/// One GPU draw call covering a contiguous slice of [`TextBatch::glyphs`] sharing texture & pipeline state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawCommand {
    /// Bound atlas texture format (`Alpha8` or `Rgba8`).
    pub format: AtlasFormat,
    /// Bound atlas texture page index.
    pub page: u16,
    /// Active glyph shader pipeline.
    pub shader_kind: GlyphShaderKind,
    /// Active texture sampler filter mode.
    pub filter: FilterMode,
    /// Start index into [`TextBatch::glyphs`].
    pub start: u32,
    /// Number of [`GlyphInstance`] entries in this draw call.
    pub count: u32,
}

/// Reusable, zero-allocation frame batch holding all prepared glyph & decoration quads.
///
/// Call [`TextBatch::clear`] between frames to retain backing `Vec` allocations and achieve
/// zero heap allocations on steady-state frames.
#[derive(Clone, Debug, Default)]
pub struct TextBatch {
    /// Solid rectangles (backgrounds, underlines, overlines, strikethroughs).
    pub rects: Vec<RectInstance>,
    /// All glyph instances in Z-order (shadows -> outlines -> foreground glyphs).
    pub glyphs: Vec<GlyphInstance>,
    /// Merged GPU draw commands covering `glyphs` with minimal texture/pipeline switches.
    pub commands: Vec<DrawCommand>,
}

impl TextBatch {
    /// Creates an empty batch with pre-reserved capacity.
    pub fn with_capacity(glyphs: usize, rects: usize) -> Self {
        Self {
            rects: Vec::with_capacity(rects),
            glyphs: Vec::with_capacity(glyphs),
            commands: Vec::with_capacity(8),
        }
    }

    /// Clears all instances while preserving allocated capacity for the next frame.
    #[inline]
    pub fn clear(&mut self) {
        self.rects.clear();
        self.glyphs.clear();
        self.commands.clear();
    }

    /// Returns true if no glyphs or decoration rectangles were emitted.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty() && self.rects.is_empty()
    }

    /// Appends a glyph instance and extends or opens the corresponding [`DrawCommand`].
    #[inline]
    pub(crate) fn push_glyph(&mut self, inst: GlyphInstance) {
        let idx = self.glyphs.len() as u32;
        let fmt = inst.atlas_format();
        let kind = inst.kind();
        let filter = inst.filter_mode();
        self.glyphs.push(inst);

        if let Some(last) = self.commands.last_mut()
            && last.format == fmt
            && last.page == inst.page
            && last.shader_kind == kind
            && last.filter == filter
            && last.start + last.count == idx
        {
            last.count += 1;
        } else {
            self.commands.push(DrawCommand {
                format: fmt,
                page: inst.page,
                shader_kind: kind,
                filter,
                start: idx,
                count: 1,
            });
        }
    }

    /// Appends a decoration/background rectangle.
    #[inline]
    pub(crate) fn push_rect(&mut self, rect: RectInstance) {
        self.rects.push(rect);
    }

    /// Compacts adjacent draw calls inside a single pass by sorting `(format, page, shader_kind, filter)`
    /// while keeping shadows/outlines strictly behind foreground glyphs.
    ///
    /// Runs strictly in O(K log K) over the newly appended range `glyph_range_start..` (O(N) total
    /// across an entire frame of many paragraphs).
    pub(crate) fn finalize_layer_range(&mut self, glyph_range_start: usize) {
        let slice = &mut self.glyphs[glyph_range_start..];
        if slice.is_empty() {
            return;
        }
        if slice.len() > 1 {
            // Stable sort groups same-texture quads into 1 draw call without disrupting intra-page order.
            slice.sort_by_key(|g| (g.format, g.page, g.shader_kind, g.filter));
        }

        // Roll back only the commands covering `glyph_range_start..` and re-emit them incrementally.
        let range_start_u32 = glyph_range_start as u32;
        while let Some(last) = self.commands.last_mut() {
            if last.start >= range_start_u32 {
                self.commands.pop();
            } else if last.start + last.count > range_start_u32 {
                last.count = range_start_u32 - last.start;
                break;
            } else {
                break;
            }
        }

        for i in glyph_range_start..self.glyphs.len() {
            let g = &self.glyphs[i];
            let fmt = g.atlas_format();
            let kind = g.kind();
            let filter = g.filter_mode();
            let idx = i as u32;
            if let Some(last) = self.commands.last_mut()
                && last.format == fmt
                && last.page == g.page
                && last.shader_kind == kind
                && last.filter == filter
                && last.start + last.count == idx
            {
                last.count += 1;
            } else {
                self.commands.push(DrawCommand {
                    format: fmt,
                    page: g.page,
                    shader_kind: kind,
                    filter,
                    start: idx,
                    count: 1,
                });
            }
        }
    }

    /// Rebuilds the draw-command list from the current `self.glyphs` vector.
    pub fn rebuild_commands(&mut self) {
        self.commands.clear();
        for (i, g) in self.glyphs.iter().enumerate() {
            let fmt = g.atlas_format();
            let kind = g.kind();
            let filter = g.filter_mode();
            if let Some(last) = self.commands.last_mut()
                && last.format == fmt
                && last.page == g.page
                && last.shader_kind == kind
                && last.filter == filter
            {
                last.count += 1;
            } else {
                self.commands.push(DrawCommand {
                    format: fmt,
                    page: g.page,
                    shader_kind: kind,
                    filter,
                    start: i as u32,
                    count: 1,
                });
            }
        }
    }
}

/// Clips a glyph quad against `clip`, adjusting UV coordinates proportionally.
#[inline]
pub(crate) fn clip_glyph(mut inst: GlyphInstance, clip: Rect) -> Option<GlyphInstance> {
    if inst.width <= 0.0 || inst.height <= 0.0 {
        return None;
    }
    let src = Rect::new(inst.x, inst.y, inst.width, inst.height);
    let inter = src.intersect(clip)?;
    if inter == src {
        return Some(inst);
    }
    let du = (inst.u1 - inst.u0) / inst.width;
    let dv = (inst.v1 - inst.v0) / inst.height;
    inst.u0 += (inter.x - inst.x) * du;
    inst.v0 += (inter.y - inst.y) * dv;
    inst.u1 = inst.u0 + inter.width * du;
    inst.v1 = inst.v0 + inter.height * dv;
    inst.x = inter.x;
    inst.y = inter.y;
    inst.width = inter.width;
    inst.height = inter.height;
    Some(inst)
}

/// Clips a solid rectangle against `clip`.
#[inline]
pub(crate) fn clip_rect(mut inst: RectInstance, clip: Rect) -> Option<RectInstance> {
    let inter = Rect::new(inst.x, inst.y, inst.width, inst.height).intersect(clip)?;
    inst.x = inter.x;
    inst.y = inter.y;
    inst.width = inter.width;
    inst.height = inter.height;
    Some(inst)
}
