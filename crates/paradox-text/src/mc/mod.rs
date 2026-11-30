//! Minecraft text, drawn exactly as the game draws it.
//!
//! This is the half of `paradox-text` the game client runs on. It reproduces vanilla's font
//! pipeline (`FontManager` stacks, `FontSet` glyph selection, `BitmapProvider`,
//! `UnihexProvider`, `SpaceProvider`, `BakedSheetGlyph` geometry and
//! `Font.PreparedTextBuilder`) with the same formulas, so text from any resource pack, server
//! HUD packs with negative spaces and image glyphs included, lands on the same pixels. What
//! changes is the cost:
//!
//! - glyph lookups go through a two-level code point table per font, built once, instead of
//!   per-call provider walks and object allocation;
//! - a string is prepared into a flat quad list grouped by atlas page (one draw element per
//!   page instead of one object per glyph), and the host caches that list between frames;
//! - all glyphs share a few large RGBA pages, so a whole screen of text is a handful of draws.
//!
//! Glyphs from `ttf` providers are not rasterised here: FreeType's hinting cannot be matched
//! bit for bit, so a string that needs one is reported back ([`prepare::Outcome::Vanilla`]) and
//! the game draws it itself.

pub mod atlas;
pub mod cpu;
pub mod glyph;
mod lines;
pub mod loader;
pub mod prepare;
pub mod provider;

use rustc_hash::{FxHashMap, FxHashSet};

pub use atlas::{McAtlas, McUpload, PAGE_SIDE, Slot};
pub use glyph::{DELEGATE, GlyphDef, MISSING, Pixels, WHITE};
pub use loader::{LoadReport, PackSet};
pub use prepare::{
    BOLD, GlyphRef, ITALIC, OBFUSCATED, Outcome, Prepared, Q_EFFECT, Q_EXTRA, Q_ITALIC, Quad, Run,
    STRIKETHROUGH, StyleRef, UNDERLINE, WireAnswer,
};
pub use provider::{Provider, Sheet};

use glyph::mth_ceil;

const PAGE_COUNT: usize = 0x11_0000 >> 8;
/// Code points below this are resolved through [`FontSet::ascii`].
const ASCII: usize = 128;
/// Resolution cache entry: not looked up yet.
const UNRESOLVED: u32 = 0;
/// Resolution cache entry: drawn by vanilla.
const CACHED_DELEGATE: u32 = 1;

/// One font (`assets/<ns>/font/<name>.json` after all packs and references are merged).
#[derive(Debug)]
struct FontSet {
    /// Provider indices, highest priority first.
    providers: Vec<u32>,
    /// The resolution cache of the code points below [`ASCII`], in the font itself: most of what
    /// a HUD draws (every line of the debug screen, names and numbers of the tab list) is found
    /// with one read here instead of a walk down the page table. Entries as in `cache`.
    ascii: [u32; ASCII],
    /// Code point page table for the rest: `cache[cp >> 8][cp & 255]`, see [`UNRESOLVED`].
    cache: Vec<Option<Box<[u32; 256]>>>,
    /// For `§k` (built on first use): the font's code points in order, grouped by the
    /// `ceil(advance)` of their glyph, each already as the glyph a pick of it draws.
    by_width: Option<FxHashMap<i32, Vec<u32>>>,
}

impl Default for FontSet {
    fn default() -> Self {
        Self {
            providers: Vec::new(),
            ascii: [UNRESOLVED; ASCII],
            cache: Vec::new(),
            by_width: None,
        }
    }
}

/// Counters for diagnostics and the benchmark report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct McStats {
    /// Fonts defined by the last reload.
    pub fonts: usize,
    /// Providers loaded.
    pub providers: usize,
    /// Glyph definitions (all providers).
    pub glyphs: usize,
    /// Glyphs placed in the atlas since the last reset.
    pub placed: usize,
    /// Atlas pages in use.
    pub pages: usize,
    /// Strings prepared.
    pub prepared: u64,
    /// Strings handed back to vanilla.
    pub delegated: u64,
}

/// The Minecraft text engine: fonts, glyphs, atlas.
#[derive(Debug)]
pub struct McText {
    glyphs: Vec<GlyphDef>,
    /// Placed glyphs: page and UVs, by glyph index.
    slots: Vec<Option<(u16, [f32; 4])>>,
    sheets: Vec<Sheet>,
    unihex_rows: Vec<u32>,
    providers: Vec<Provider>,
    fonts: Vec<FontSet>,
    names: FxHashMap<String, u32>,
    atlas: McAtlas,
    rng: u64,
    placed: usize,
    prepared: u64,
    delegated: u64,
    scratch_effects: Vec<prepare::Effect>,
    /// What [`McText::prepare_wire`] keeps between strings.
    wire: prepare::WireScratch,
}

impl Default for McText {
    fn default() -> Self {
        Self::new(32)
    }
}

impl McText {
    /// An engine whose atlas may grow to `max_pages` pages of [`PAGE_SIDE`] squared.
    pub fn new(max_pages: usize) -> Self {
        let mut s = Self {
            glyphs: Vec::new(),
            slots: Vec::new(),
            sheets: Vec::new(),
            unihex_rows: Vec::new(),
            providers: Vec::new(),
            fonts: Vec::new(),
            names: FxHashMap::default(),
            atlas: McAtlas::new(max_pages),
            rng: 0x9E37_79B9_7F4A_7C15,
            placed: 0,
            prepared: 0,
            delegated: 0,
            scratch_effects: Vec::new(),
            wire: prepare::WireScratch::default(),
        };
        s.clear_tables();
        s
    }

    fn clear_tables(&mut self) {
        self.glyphs.clear();
        self.slots.clear();
        self.sheets.clear();
        self.unihex_rows.clear();
        self.providers.clear();
        self.fonts.clear();
        self.names.clear();
        self.glyphs.push(GlyphDef::special(Pixels::Missing));
        self.glyphs.push(GlyphDef::special(Pixels::White));
        // Font 0 is vanilla's missing font set: every code point draws the missing glyph.
        self.fonts.push(FontSet::default());
        self.atlas.reset();
        self.slots.resize(self.glyphs.len(), None);
        self.placed = 0;
        self.wire.forget_lines();
    }

    /// Starts a resource reload: forgets every font and glyph and clears the atlas.
    pub fn begin_reload(&mut self) {
        self.clear_tables();
    }

    /// Finishes a reload.
    pub fn end_reload(&mut self) {
        self.slots.resize(self.glyphs.len(), None);
        self.sheets.shrink_to_fit();
        self.unihex_rows.shrink_to_fit();
    }

    /// Returns the id of font `name` (for example `minecraft:default`), creating it if needed.
    pub fn define_font(&mut self, name: &str) -> u32 {
        if let Some(&id) = self.names.get(name) {
            return id;
        }
        let id = self.fonts.len() as u32;
        self.fonts.push(FontSet::default());
        self.names.insert(name.to_owned(), id);
        id
    }

    /// The id of font `name`, or 0 (the missing font set) if no pack defines it.
    pub fn font_id(&self, name: &str) -> u32 {
        self.names.get(name).copied().unwrap_or(0)
    }

    fn push_provider(&mut self, font: u32, provider: Provider) -> usize {
        let n = provider.map.len();
        let idx = self.providers.len() as u32;
        self.providers.push(provider);
        if let Some(f) = self.fonts.get_mut(font as usize) {
            if font != 0 {
                f.providers.push(idx);
            }
        }
        n
    }

    fn push_glyph(&mut self, g: GlyphDef) -> u32 {
        let idx = self.glyphs.len() as u32;
        self.glyphs.push(g);
        idx
    }

    /// Appends a `space` provider: `(code point, advance)` pairs.
    pub fn add_space(&mut self, font: u32, entries: &[(u32, f32)]) -> usize {
        let mut p = Provider::default();
        for &(cp, adv) in entries {
            let g = self.push_glyph(GlyphDef::space(adv));
            p.map.insert(cp, g);
        }
        self.push_provider(font, p)
    }

    /// Appends a `bitmap` provider. `grid` holds `rows * cols` code points row by row (0 skips a
    /// cell), `height` and `ascent` are the provider's integers.
    pub fn add_bitmap(
        &mut self,
        font: u32,
        png: &[u8],
        grid: &[u32],
        cols: usize,
        height: i32,
        ascent: i32,
    ) -> Result<usize, String> {
        if cols == 0 || grid.is_empty() || grid.len() % cols != 0 {
            return Err("bitmap chars rows must have the same non-zero length".into());
        }
        let rows = grid.len() / cols;
        let sheet = provider::decode_png(png)?;
        let cell_w = sheet.width / cols as u32;
        let cell_h = sheet.height / rows as u32;
        let scale = height as f32 / cell_h as f32;
        let sheet_idx = self.sheets.len() as u32;
        let mut p = Provider::default();
        for r in 0..rows {
            for c in 0..cols {
                let cp = grid[r * cols + c];
                if cp == 0 {
                    continue;
                }
                let actual = sheet.actual_glyph_width(cell_w, cell_h, c as u32, r as u32);
                let advance = glyph::bitmap_advance(actual, scale);
                let pixels = Pixels::Sheet {
                    sheet: sheet_idx,
                    x: c as u32 * cell_w,
                    y: r as u32 * cell_h,
                    w: cell_w.min(u32::from(u16::MAX)) as u16,
                    h: cell_h.min(u32::from(u16::MAX)) as u16,
                };
                let g = self.push_glyph(GlyphDef::bitmap(scale, advance, ascent, pixels, actual == 0));
                p.map.insert(cp, g);
            }
        }
        self.sheets.push(sheet);
        Ok(self.push_provider(font, p))
    }

    /// Appends a `unihex` provider from `.hex` text (all `.hex` entries of the zip, in order).
    /// `overrides` are `size_overrides` entries: `[from, to, left, right]`.
    pub fn add_unihex(&mut self, font: u32, hex: &[u8], overrides: &[[i32; 4]]) -> usize {
        let mut parsed: FxHashMap<u32, (u32, i32, i32)> = FxHashMap::default();
        let rows = &mut self.unihex_rows;
        provider::parse_hex(hex, |g| {
            let at = rows.len() as u32;
            rows.extend_from_slice(&g.rows);
            let (l, r) = g.dimensions();
            parsed.insert(g.codepoint, (at, l, r));
        });
        for o in overrides {
            let (from, to) = (o[0].max(0) as u32, o[1].max(0) as u32);
            // A range may span every code point: visit whichever is fewer, it or the glyphs.
            if (to.saturating_sub(from) as usize) < parsed.len() {
                for cp in from..=to {
                    if let Some(entry) = parsed.get_mut(&cp) {
                        entry.1 = o[2];
                        entry.2 = o[3];
                    }
                }
            } else {
                for (cp, entry) in &mut parsed {
                    if (from..=to).contains(cp) {
                        entry.1 = o[2];
                        entry.2 = o[3];
                    }
                }
            }
        }
        let mut p = Provider::default();
        p.map.reserve(parsed.len());
        for (cp, (at, l, r)) in parsed {
            let blank = provider::unihex_blank(&self.unihex_rows[at as usize..at as usize + 16], l, r);
            let g = self.push_glyph(GlyphDef::unihex(at, l, r, blank));
            p.map.insert(cp, g);
        }
        self.push_provider(font, p)
    }

    /// Appends a `ttf` provider: its code points (minus `skip`) are left to vanilla.
    pub fn add_ttf(&mut self, font: u32, ttf: &[u8], skip: &[u32]) -> Result<usize, String> {
        let skip: FxHashSet<u32> = skip.iter().copied().collect();
        let cover = provider::ttf_coverage(ttf)?;
        let mut p = Provider::default();
        for cp in cover {
            if !skip.contains(&cp) {
                p.map.insert(cp, DELEGATE);
            }
        }
        Ok(self.push_provider(font, p))
    }

    /// Appends a provider whose code points vanilla must draw (unknown provider types).
    pub fn add_delegate(&mut self, font: u32, codepoints: &[u32]) -> usize {
        let mut p = Provider::default();
        for &cp in codepoints {
            p.map.insert(cp, DELEGATE);
        }
        self.push_provider(font, p)
    }

    /// Appends every provider of font `other` to `font` (a `reference` provider).
    pub fn append_font(&mut self, font: u32, other: u32) {
        if font == 0 || font == other {
            return;
        }
        let Some(src) = self.fonts.get(other as usize).map(|f| f.providers.clone()) else {
            return;
        };
        if let Some(f) = self.fonts.get_mut(font as usize) {
            f.providers.extend(src);
        }
    }

    /// Glyph index vanilla's `FontSet.getGlyph(cp).any()` would pick, or [`DELEGATE`].
    #[inline]
    pub fn resolve(&mut self, font: u32, cp: u32) -> u32 {
        if let Some(set) = self.fonts.get(font as usize) {
            let cached = if (cp as usize) < ASCII {
                set.ascii[cp as usize]
            } else if let Some(Some(page)) = set.cache.get((cp >> 8) as usize) {
                page[(cp & 255) as usize]
            } else {
                UNRESOLVED
            };
            match cached {
                UNRESOLVED => {}
                CACHED_DELEGATE => return DELEGATE,
                hit => return hit - 2,
            }
        }
        self.resolve_slow(font, cp)
    }

    #[cold]
    fn resolve_slow(&mut self, font: u32, cp: u32) -> u32 {
        let font = if (font as usize) < self.fonts.len() { font as usize } else { 0 };
        if cp >= 0x11_0000 {
            return MISSING;
        }
        let set = &mut self.fonts[font];
        let mut found = MISSING;
        for &p in &set.providers {
            if let Some(&g) = self.providers[p as usize].map.get(&cp) {
                found = g;
                break;
            }
        }
        let cached = if found == DELEGATE { CACHED_DELEGATE } else { found + 2 };
        if (cp as usize) < ASCII {
            set.ascii[cp as usize] = cached;
        } else {
            if set.cache.is_empty() {
                set.cache.resize_with(PAGE_COUNT, || None);
            }
            let page = set.cache[(cp >> 8) as usize].get_or_insert_with(|| Box::new([UNRESOLVED; 256]));
            page[(cp & 255) as usize] = cached;
        }
        found
    }

    /// `FontSet.getGlyph(cp).nonFishy()`: the first glyph whose advance is between 0 and 32.
    fn resolve_non_fishy(&self, font: usize, cp: u32) -> u32 {
        for &p in &self.fonts[font].providers {
            if let Some(&g) = self.providers[p as usize].map.get(&cp) {
                if g == DELEGATE {
                    return DELEGATE;
                }
                if !self.glyphs[g as usize].is_fishy() {
                    return g;
                }
            }
        }
        MISSING
    }

    /// `FontSet.getRandomGlyph`: a random glyph of the same rounded-up width, for `§k`.
    fn random_glyph(&mut self, font: u32, width: i32) -> u32 {
        let font = if (font as usize) < self.fonts.len() { font as usize } else { 0 };
        if self.fonts[font].by_width.is_none() {
            self.group_by_width(font);
        }
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        let r = self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D);
        match self.fonts[font].by_width.as_ref().and_then(|m| m.get(&width)) {
            Some(list) if !list.is_empty() => list[(r >> 33) as usize % list.len()],
            _ => MISSING,
        }
    }

    /// Builds the `by_width` table of `font`. Obfuscated text is prepared again on every frame,
    /// so what a pick draws (`getGlyph(cp).nonFishy()`) is settled here once instead of with a
    /// walk over the providers per glyph per frame.
    #[cold]
    fn group_by_width(&mut self, font: usize) {
        let mut seen = FxHashSet::default();
        let mut cps = Vec::new();
        for &p in &self.fonts[font].providers {
            for &cp in self.providers[p as usize].map.keys() {
                if seen.insert(cp) {
                    cps.push(cp);
                }
            }
        }
        cps.sort_unstable();
        let mut map: FxHashMap<i32, Vec<u32>> = FxHashMap::default();
        for cp in cps {
            let g = self.resolve(font as u32, cp);
            if g == DELEGATE || g == MISSING {
                continue;
            }
            let def = self.glyphs[g as usize];
            // `g` is the first glyph any provider has for `cp`, so it is also the first one
            // without a fishy advance unless its own advance is fishy.
            let drawn = if def.is_fishy() { self.resolve_non_fishy(font, cp) } else { g };
            map.entry(mth_ceil(def.advance_for(false))).or_default().push(drawn);
        }
        self.fonts[font].by_width = Some(map);
    }

    /// The glyph's atlas page and UVs, placing it on first use. `None` when the atlas is full, or
    /// when no page could hold the glyph at all.
    #[inline]
    fn ensure_slot(&mut self, g: u32) -> Option<(u16, [f32; 4])> {
        let gi = g as usize;
        if let Some(Some(hit)) = self.slots.get(gi) {
            return Some(*hit);
        }
        self.place(gi)
    }

    #[cold]
    fn place(&mut self, gi: usize) -> Option<(u16, [f32; 4])> {
        if gi >= self.slots.len() {
            self.slots.resize(self.glyphs.len(), None);
        }
        let def = self.glyphs[gi];
        let (w, h) = def.pixel_size();
        // The pack declares this size (a size override, a sheet cell of any extent): check it
        // before it sizes a copy of pixels that no page can take.
        if !McAtlas::fits(w, h) {
            return None;
        }
        let rgba = match def.pixels {
            Pixels::Empty => return None,
            Pixels::Sheet { sheet, x, y, w, h } => {
                self.sheets[sheet as usize].cell(x, y, u32::from(w), u32::from(h))
            }
            Pixels::Unihex { rows, left, right } => provider::unihex_rgba(
                &self.unihex_rows[rows as usize..rows as usize + 16],
                left,
                right,
            ),
            Pixels::Missing => provider::missing_rgba(),
            Pixels::White => provider::white_rgba(),
        };
        let slot = self.atlas.place(w, h, rgba)?;
        let placed = (slot.page, atlas::uv(slot, w, h));
        self.slots[gi] = Some(placed);
        self.placed += 1;
        Some(placed)
    }

    /// Call once per frame before any text is prepared: clears the atlas if it filled up during
    /// the previous frame. Returns the current atlas epoch.
    pub fn begin_frame(&mut self) -> u64 {
        if self.atlas.reset_if_full() {
            self.slots.iter_mut().for_each(|s| *s = None);
            self.placed = 0;
            self.wire.forget_lines();
        }
        self.atlas.epoch()
    }

    /// Bumped whenever previously returned quads stop being valid.
    #[inline]
    pub fn epoch(&self) -> u64 {
        self.atlas.epoch()
    }

    /// Pixel copies waiting for the GPU, oldest first; the caller drains the vector.
    pub fn uploads(&mut self) -> &mut Vec<McUpload> {
        self.atlas.uploads()
    }

    /// Strings [`McText::prepare_wire`] answered with the output it kept for the same input,
    /// without preparing them again.
    pub fn repeated_lines(&self) -> u64 {
        self.wire.repeated_lines()
    }

    /// Glyph definition by index.
    pub fn glyph(&self, g: u32) -> Option<&GlyphDef> {
        self.glyphs.get(g as usize)
    }

    /// Diagnostics.
    pub fn stats(&self) -> McStats {
        McStats {
            fonts: self.fonts.len() - 1,
            providers: self.providers.len(),
            glyphs: self.glyphs.len(),
            placed: self.placed,
            pages: self.atlas.page_count(),
            prepared: self.prepared,
            delegated: self.delegated,
        }
    }

    /// Vanilla's `Font.width` of a plain sequence: the sum of `getAdvance(bold)`. `None` if a
    /// code point is drawn by vanilla.
    pub fn width(&mut self, font: u32, text: &str, bold: bool) -> Option<f32> {
        let mut w = 0.0f32;
        for ch in text.chars() {
            let g = self.resolve(font, ch as u32);
            if g == DELEGATE {
                return None;
            }
            w += self.glyphs[g as usize].advance_for(bold);
        }
        Some(w)
    }
}
