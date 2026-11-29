//! Multi-page 2D bin-packed texture atlas with per-glyph deallocation and
//! incremental dirty-rect tracking for minimal GPU texture uploads.

use etagere::{AllocId, BucketedAtlasAllocator, size2};

use crate::error::TextError;

/// Pixel format of an atlas page pool.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AtlasFormat {
    /// 8-bit single-channel alpha coverage mask (1 byte/pixel).
    Alpha8 = 0,
    /// 32-bit RGBA8 texture (4 bytes/pixel), used for color emoji and LCD subpixel masks.
    Rgba8 = 1,
}

impl AtlasFormat {
    /// Bytes per pixel for this format.
    #[inline]
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Alpha8 => 1,
            Self::Rgba8 => 4,
        }
    }
}

/// A live glyph slot inside an atlas page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtlasRegion {
    /// Pixel format of the owning pool.
    pub format: AtlasFormat,
    /// Page index within the pool.
    pub page: u16,
    /// Inner pixel X coordinate (excluding the 1px gutter).
    pub x: u16,
    /// Inner pixel Y coordinate (excluding the 1px gutter).
    pub y: u16,
    /// Glyph bitmap width in pixels.
    pub width: u16,
    /// Glyph bitmap height in pixels.
    pub height: u16,
    /// Left UV coordinate in `[0.0, 1.0]`.
    pub u0: f32,
    /// Top UV coordinate in `[0.0, 1.0]`.
    pub v0: f32,
    /// Right UV coordinate in `[0.0, 1.0]`.
    pub u1: f32,
    /// Bottom UV coordinate in `[0.0, 1.0]`.
    pub v1: f32,
    /// Allocator handle for individual deallocation during LRU eviction.
    pub(crate) alloc_id: AllocId,
}

/// An incremental dirty rectangle upload for a GPU texture backend (`glTexSubImage2D` / `wgpu::Queue::write_texture`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtlasUpload {
    /// Target pool format (`Alpha8` -> `R8`, `Rgba8` -> `RGBA8`).
    pub format: AtlasFormat,
    /// Target page index.
    pub page: u16,
    /// Destination X pixel coordinate on the GPU texture.
    pub x: u16,
    /// Destination Y pixel coordinate on the GPU texture.
    pub y: u16,
    /// Sub-rectangle width in pixels.
    pub width: u16,
    /// Sub-rectangle height in pixels.
    pub height: u16,
    /// Tightly packed pixel rows (`width * height * format.bytes_per_pixel()` bytes).
    pub pixels: Vec<u8>,
}

/// Snapshot of one atlas pool's memory and utilization.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AtlasPoolStats {
    /// Atlas page side length in pixels.
    pub page_size: u16,
    /// Number of currently allocated pages.
    pub pages: usize,
    /// Total allocated pixel area across live glyphs (including 1px gutters).
    pub used_pixels: u64,
    /// Total capacity in pixels across allocated pages.
    pub capacity_pixels: u64,
    /// Number of full resets triggered by severe fragmentation.
    pub resets: u64,
    /// Cumulative bytes emitted via incremental dirty-rect uploads.
    pub uploaded_bytes: u64,
}

/// Padding in pixels added around every glyph to eliminate bilinear sampling bleed.
const GUTTER: u16 = 1;

/// Maximum separate dirty rects kept per page before coalescing into a single bounding rect.
const MAX_DIRTY_RECTS_PER_PAGE: usize = 48;

#[derive(Clone, Copy, Debug)]
struct DirtyRect {
    x0: u16,
    y0: u16,
    x1: u16,
    y1: u16,
}

impl DirtyRect {
    #[inline]
    fn union(self, other: Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    #[inline]
    fn area(self) -> u32 {
        (self.x1 - self.x0) as u32 * (self.y1 - self.y0) as u32
    }

    #[inline]
    fn touches_or_overlaps(self, other: Self) -> bool {
        self.x0 <= other.x1 + 2
            && other.x0 <= self.x1 + 2
            && self.y0 <= other.y1 + 2
            && other.y0 <= self.y1 + 2
    }
}

struct AtlasPage {
    allocator: BucketedAtlasAllocator,
    pixels: Vec<u8>,
    dirty: Vec<DirtyRect>,
    used_pixels: u64,
}

impl AtlasPage {
    fn new(side: u16, bpp: usize) -> Self {
        let side_i32 = side as i32;
        Self {
            allocator: BucketedAtlasAllocator::new(size2(side_i32, side_i32)),
            pixels: vec![0u8; side as usize * side as usize * bpp],
            dirty: Vec::new(),
            used_pixels: 0,
        }
    }

    fn clear(&mut self, side: u16) {
        self.allocator.clear();
        self.pixels.fill(0);
        self.used_pixels = 0;
        self.dirty.clear();
        self.dirty.push(DirtyRect {
            x0: 0,
            y0: 0,
            x1: side,
            y1: side,
        });
    }

    fn record_dirty(&mut self, rect: DirtyRect) {
        // Coalesce with an existing rect if they touch/overlap or merging wastes minimal area.
        for existing in &mut self.dirty {
            if existing.touches_or_overlaps(rect) {
                let merged = existing.union(rect);
                if merged.area() <= (existing.area() + rect.area()) * 2 {
                    *existing = merged;
                    return;
                }
            }
        }
        self.dirty.push(rect);
        if self.dirty.len() > MAX_DIRTY_RECTS_PER_PAGE {
            let mut acc = self.dirty[0];
            for &r in &self.dirty[1..] {
                acc = acc.union(r);
            }
            self.dirty.clear();
            self.dirty.push(acc);
        }
    }
}

/// Multi-page 2D dynamic atlas pool for a single pixel format (`Alpha8` or `Rgba8`).
pub struct AtlasPool {
    format: AtlasFormat,
    side: u16,
    max_pages: usize,
    pages: Vec<AtlasPage>,
    resets: u64,
    uploaded_bytes: u64,
    revision: u64,
}

impl AtlasPool {
    /// Creates a new atlas pool with `side x side` pages capped at `max_pages`.
    pub fn new(format: AtlasFormat, side: u16, max_pages: usize) -> Result<Self, TextError> {
        if !(256..=4096).contains(&side) || !side.is_power_of_two() {
            return Err(TextError::InvalidConfig(
                "atlas page size must be a power of two in [256, 4096]",
            ));
        }
        if max_pages == 0 || max_pages > 64 {
            return Err(TextError::InvalidConfig(
                "atlas max_pages must be in [1, 64]",
            ));
        }
        Ok(Self {
            format,
            side,
            max_pages,
            pages: Vec::new(),
            resets: 0,
            uploaded_bytes: 0,
            revision: 0,
        })
    }

    /// Format of this pool.
    #[inline]
    pub fn format(&self) -> AtlasFormat {
        self.format
    }

    /// Page side length in pixels.
    #[inline]
    pub fn side(&self) -> u16 {
        self.side
    }

    /// Number of allocated pages.
    #[inline]
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Monotonic revision bumped on every mutation.
    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Direct read-only view of a page's CPU backing buffer (row-major, `side * side * bpp`).
    #[inline]
    pub fn page_pixels(&self, page: usize) -> Option<&[u8]> {
        self.pages.get(page).map(|p| p.pixels.as_slice())
    }

    /// Allocates space and copies `src_pixels` (tightly packed `width * height * bpp`) into the atlas.
    ///
    /// Returns `None` if the glyph exceeds page dimensions or all `max_pages` are full.
    pub fn allocate(&mut self, width: u16, height: u16, src_pixels: &[u8]) -> Option<AtlasRegion> {
        if width == 0 || height == 0 {
            return None;
        }
        let padded_w = width.checked_add(GUTTER * 2)?;
        let padded_h = height.checked_add(GUTTER * 2)?;
        if padded_w > self.side || padded_h > self.side {
            return None;
        }
        let bpp = self.format.bytes_per_pixel();
        let expected_len = width as usize * height as usize * bpp;
        if src_pixels.len() < expected_len {
            return None;
        }

        let req = size2(padded_w as i32, padded_h as i32);

        let mut chosen: Option<(usize, etagere::Allocation)> = None;
        for (idx, page) in self.pages.iter_mut().enumerate() {
            if let Some(alloc) = page.allocator.allocate(req) {
                chosen = Some((idx, alloc));
                break;
            }
        }

        if chosen.is_none() && self.pages.len() < self.max_pages {
            let mut new_page = AtlasPage::new(self.side, bpp);
            let alloc = new_page.allocator.allocate(req)?;
            let idx = self.pages.len();
            self.pages.push(new_page);
            chosen = Some((idx, alloc));
        }

        let (page_idx, alloc) = chosen?;
        let page = &mut self.pages[page_idx];
        let ox = alloc.rectangle.min.x as u16;
        let oy = alloc.rectangle.min.y as u16;
        let gx = ox + GUTTER;
        let gy = oy + GUTTER;

        let side_usize = self.side as usize;
        // Clear the padded rectangle (guarantees zero-alpha gutter even when reusing freed slots).
        for row in 0..padded_h as usize {
            let dst_start = ((oy as usize + row) * side_usize + ox as usize) * bpp;
            let dst_end = dst_start + padded_w as usize * bpp;
            page.pixels[dst_start..dst_end].fill(0);
        }

        // Copy glyph pixels into the inner region.
        let src_stride = width as usize * bpp;
        for row in 0..height as usize {
            let src_start = row * src_stride;
            let dst_start = ((gy as usize + row) * side_usize + gx as usize) * bpp;
            page.pixels[dst_start..dst_start + src_stride]
                .copy_from_slice(&src_pixels[src_start..src_start + src_stride]);
        }

        page.used_pixels += padded_w as u64 * padded_h as u64;
        page.record_dirty(DirtyRect {
            x0: ox,
            y0: oy,
            x1: ox + padded_w,
            y1: oy + padded_h,
        });
        self.revision += 1;

        let inv = 1.0 / self.side as f32;
        Some(AtlasRegion {
            format: self.format,
            page: page_idx as u16,
            x: gx,
            y: gy,
            width,
            height,
            u0: gx as f32 * inv,
            v0: gy as f32 * inv,
            u1: (gx + width) as f32 * inv,
            v1: (gy + height) as f32 * inv,
            alloc_id: alloc.id,
        })
    }

    /// Frees an individual glyph slot so subsequent allocations can reuse its space immediately.
    pub fn deallocate(&mut self, region: AtlasRegion) {
        if let Some(page) = self.pages.get_mut(region.page as usize) {
            page.allocator.deallocate(region.alloc_id);
            let padded = (region.width as u64 + GUTTER as u64 * 2)
                * (region.height as u64 + GUTTER as u64 * 2);
            page.used_pixels = page.used_pixels.saturating_sub(padded);
            self.revision += 1;
        }
    }

    /// Clears all pages in this pool (e.g., on font reload or unrecoverable fragmentation).
    pub fn clear(&mut self) {
        let side = self.side;
        for page in &mut self.pages {
            page.clear(side);
        }
        self.resets += 1;
        self.revision += 1;
    }

    /// Drains all pending incremental dirty rectangles into tightly packed [`AtlasUpload`] patches.
    pub fn take_uploads(&mut self, out: &mut Vec<AtlasUpload>) {
        let bpp = self.format.bytes_per_pixel();
        let side_usize = self.side as usize;

        for (page_idx, page) in self.pages.iter_mut().enumerate() {
            if page.dirty.is_empty() {
                continue;
            }
            for rect in page.dirty.drain(..) {
                let w = rect.x1 - rect.x0;
                let h = rect.y1 - rect.y0;
                if w == 0 || h == 0 {
                    continue;
                }
                let row_bytes = w as usize * bpp;
                let mut pixels = vec![0u8; row_bytes * h as usize];
                for r in 0..h as usize {
                    let src_start = ((rect.y0 as usize + r) * side_usize + rect.x0 as usize) * bpp;
                    let dst_start = r * row_bytes;
                    pixels[dst_start..dst_start + row_bytes]
                        .copy_from_slice(&page.pixels[src_start..src_start + row_bytes]);
                }
                self.uploaded_bytes += pixels.len() as u64;
                out.push(AtlasUpload {
                    format: self.format,
                    page: page_idx as u16,
                    x: rect.x0,
                    y: rect.y0,
                    width: w,
                    height: h,
                    pixels,
                });
            }
        }
    }

    /// Returns utilization statistics for this pool.
    pub fn stats(&self) -> AtlasPoolStats {
        let used_pixels: u64 = self.pages.iter().map(|p| p.used_pixels).sum();
        let capacity_pixels = self.pages.len() as u64 * self.side as u64 * self.side as u64;
        AtlasPoolStats {
            page_size: self.side,
            pages: self.pages.len(),
            used_pixels,
            capacity_pixels,
            resets: self.resets,
            uploaded_bytes: self.uploaded_bytes,
        }
    }
}
