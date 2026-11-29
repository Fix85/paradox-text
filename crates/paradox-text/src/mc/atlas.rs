//! RGBA glyph pages for Minecraft text.
//!
//! Every vanilla font glyph is "coloured" (`GlyphBitmap.isColored()` is true for bitmap, unihex
//! and the special glyphs), so one RGBA8 pool holds them all and a string usually draws from a
//! single page. Glyphs are packed once and never moved; when the pool is full it is cleared as a
//! whole at the next frame boundary and the [`McAtlas::epoch`] moves, which tells the host to drop
//! every cached quad.

use etagere::{AtlasAllocator, size2};

/// Side of one atlas page in pixels.
pub const PAGE_SIDE: u32 = 1024;

/// A placed glyph: page and top-left texel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// Page index.
    pub page: u16,
    /// Left texel.
    pub x: u16,
    /// Top texel.
    pub y: u16,
}

/// Pixels to copy into a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McUpload {
    /// Page index.
    pub page: u16,
    /// Left texel.
    pub x: u16,
    /// Top texel.
    pub y: u16,
    /// Width in texels.
    pub width: u16,
    /// Height in texels.
    pub height: u16,
    /// `width * height * 4` bytes of RGBA8.
    pub rgba: Vec<u8>,
}

/// The page pool.
pub struct McAtlas {
    pages: Vec<AtlasAllocator>,
    max_pages: usize,
    uploads: Vec<McUpload>,
    epoch: u64,
    full: bool,
}

impl std::fmt::Debug for McAtlas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McAtlas")
            .field("pages", &self.pages.len())
            .field("uploads", &self.uploads.len())
            .field("epoch", &self.epoch)
            .finish()
    }
}

impl McAtlas {
    /// A pool of at most `max_pages` pages (allocated on demand).
    pub fn new(max_pages: usize) -> Self {
        Self {
            pages: Vec::new(),
            max_pages: max_pages.max(1),
            uploads: Vec::new(),
            epoch: 0,
            full: false,
        }
    }

    /// True if a page can hold `w * h` texels at all. A glyph that fails this never gets a slot,
    /// however empty the pool is, so its pixels need not be produced to find that out.
    #[inline]
    pub(super) fn fits(w: u32, h: u32) -> bool {
        w != 0 && h != 0 && w <= PAGE_SIDE && h <= PAGE_SIDE
    }

    /// Places `rgba` (`w * h` texels). `None` when the pool is full: the caller lets vanilla draw
    /// this string and the pool is cleared at the next [`McAtlas::reset_if_full`]. Also `None`,
    /// with the pool left as it is, for a size no page can hold.
    pub fn place(&mut self, w: u32, h: u32, rgba: Vec<u8>) -> Option<Slot> {
        if !Self::fits(w, h) {
            return None;
        }
        let size = size2(w as i32, h as i32);
        let mut found = None;
        for (i, page) in self.pages.iter_mut().enumerate() {
            if let Some(a) = page.allocate(size) {
                found = Some((i, a));
                break;
            }
        }
        if found.is_none() && self.pages.len() < self.max_pages {
            let mut page = AtlasAllocator::new(size2(PAGE_SIDE as i32, PAGE_SIDE as i32));
            let a = page.allocate(size);
            self.pages.push(page);
            found = a.map(|a| (self.pages.len() - 1, a));
        }
        let Some((page, alloc)) = found else {
            self.full = true;
            return None;
        };
        let slot = Slot {
            page: page as u16,
            x: alloc.rectangle.min.x as u16,
            y: alloc.rectangle.min.y as u16,
        };
        self.uploads.push(McUpload {
            page: slot.page,
            x: slot.x,
            y: slot.y,
            width: w as u16,
            height: h as u16,
            rgba,
        });
        Some(slot)
    }

    /// Clears the pool if a placement failed since the last call. Returns true when it did.
    pub fn reset_if_full(&mut self) -> bool {
        if self.full {
            self.reset();
            true
        } else {
            false
        }
    }

    /// Clears every page and moves the epoch.
    pub fn reset(&mut self) {
        self.pages.clear();
        self.uploads.clear();
        self.full = false;
        self.epoch += 1;
    }

    /// Bumped whenever placed glyphs become invalid.
    #[inline]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Pages currently in use.
    #[inline]
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Queued pixel copies, oldest first.
    pub fn uploads(&mut self) -> &mut Vec<McUpload> {
        &mut self.uploads
    }
}

/// Vanilla's UV inset: `(x + 0.01) / size` to `(x - 0.01 + width) / size`.
#[inline]
pub fn uv(slot: Slot, w: u32, h: u32) -> [f32; 4] {
    let s = PAGE_SIDE as f32;
    [
        (f32::from(slot.x) + 0.01) / s,
        (f32::from(slot.y) + 0.01) / s,
        (f32::from(slot.x) - 0.01 + w as f32) / s,
        (f32::from(slot.y) - 0.01 + h as f32) / s,
    ]
}
