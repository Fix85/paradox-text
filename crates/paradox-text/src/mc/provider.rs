//! Decoding of resource-pack provider data: `bitmap` sprite sheets, `unihex` files and the code
//! point coverage of `ttf` fonts, with vanilla's rules for each.

use rustc_hash::FxHashMap;

use super::glyph::unihex_width;

/// Bytes of RGBA8 in the largest sheet the game itself can hold: stb_image and `NativeImage`,
/// which read sheets for vanilla, count in `int` and refuse a larger image as too large. A sheet
/// within this limit also keeps every byte offset into it within `u32`.
const MAX_SHEET_BYTES: usize = i32::MAX as usize;

/// One provider of a font, after loading: code point to glyph index (or [`super::DELEGATE`]).
#[derive(Clone, Debug, Default)]
pub struct Provider {
    /// Code point to glyph index. Later entries of the same provider overwrite earlier ones,
    /// as vanilla's `CodepointMap.put` does.
    pub map: FxHashMap<u32, u32>,
}

/// A decoded sprite sheet in RGBA8, the format `NativeImage.read(Format.RGBA, ...)` produces.
#[derive(Clone, Debug)]
pub struct Sheet {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, straight (not premultiplied) alpha.
    pub rgba: Box<[u8]>,
}

impl Sheet {
    #[inline]
    fn alpha(&self, x: u32, y: u32) -> u8 {
        self.rgba[((y * self.width + x) * 4 + 3) as usize]
    }

    /// `BitmapProvider.Definition.getActualGlyphWidth`: one past the last column of the cell that
    /// has a pixel with non-zero alpha, or 0 for an empty cell.
    pub fn actual_glyph_width(&self, cell_w: u32, cell_h: u32, col: u32, row: u32) -> i32 {
        for i in (0..cell_w).rev() {
            let x = col * cell_w + i;
            for j in 0..cell_h {
                let y = row * cell_h + j;
                if x < self.width && y < self.height && self.alpha(x, y) != 0 {
                    return i as i32 + 1;
                }
            }
        }
        0
    }

    /// Copies the `w * h` cell at (`x`, `y`) out of the sheet (RGBA8 rows).
    pub fn cell(&self, x: u32, y: u32, w: u32, h: u32) -> Vec<u8> {
        let mut out = vec![0u8; (w * h * 4) as usize];
        for row in 0..h {
            let sy = y + row;
            if sy >= self.height {
                break;
            }
            let x_end = (x + w).min(self.width);
            if x >= x_end {
                continue;
            }
            let src = ((sy * self.width + x) * 4) as usize;
            let len = ((x_end - x) * 4) as usize;
            let dst = (row * w * 4) as usize;
            out[dst..dst + len].copy_from_slice(&self.rgba[src..src + len]);
        }
        out
    }
}

/// Decodes PNG bytes to RGBA8 the way stb_image does for `NativeImage.read(RGBA)`: grey becomes
/// three equal channels, missing alpha becomes 255, palettes and `tRNS` expand, 16-bit channels
/// keep their high byte, and gamma chunks are ignored. An image whose RGBA copy would pass 2 GiB
/// is refused, as it is there.
pub fn decode_png(bytes: &[u8]) -> Result<Sheet, String> {
    const TOO_LARGE: &str = "png is larger than the game can load";
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    // Both buffers below are sized by the header alone, and a file of a hundred bytes may declare
    // any dimensions: the sizes are checked before they are asked of the allocator, whose failure
    // would end the process instead of this call.
    let size = reader
        .output_buffer_size()
        .filter(|&size| size <= MAX_SHEET_BYTES)
        .ok_or_else(|| TOO_LARGE.to_string())?;
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let raw = &buf[..info.buffer_size()];
    let (w, h) = (info.width, info.height);
    let len = (w as usize)
        .checked_mul(h as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .filter(|&len| len <= MAX_SHEET_BYTES)
        .ok_or_else(|| TOO_LARGE.to_string())?;
    let mut rgba = vec![0u8; len];
    match info.color_type {
        png::ColorType::Rgba => rgba.copy_from_slice(raw),
        png::ColorType::Rgb => {
            for (d, s) in rgba.chunks_exact_mut(4).zip(raw.chunks_exact(3)) {
                d[..3].copy_from_slice(s);
                d[3] = 255;
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for (d, s) in rgba.chunks_exact_mut(4).zip(raw.chunks_exact(2)) {
                d[0] = s[0];
                d[1] = s[0];
                d[2] = s[0];
                d[3] = s[1];
            }
        }
        png::ColorType::Grayscale => {
            for (d, &v) in rgba.chunks_exact_mut(4).zip(raw.iter()) {
                d[0] = v;
                d[1] = v;
                d[2] = v;
                d[3] = 255;
            }
        }
        other => return Err(format!("unsupported png colour type {other:?}")),
    }
    Ok(Sheet {
        width: w,
        height: h,
        rgba: rgba.into_boxed_slice(),
    })
}

/// One parsed `.hex` line: sixteen rows, left-aligned in 32 bits, and the glyph's bit width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HexGlyph {
    /// Code point.
    pub codepoint: u32,
    /// Rows, column 0 in the most significant bit (`UnihexProvider.LineData.line`).
    pub rows: [u32; 16],
    /// 8, 16, 24 or 32.
    pub bit_width: i32,
}

impl HexGlyph {
    /// `LineData.calculateWidth` unpacked: `(left, right)` of the set columns, or `(0, bitWidth)`
    /// for a glyph without pixels.
    pub fn dimensions(&self) -> (i32, i32) {
        let mask = self.rows.iter().fold(0u32, |m, r| m | r);
        if mask == 0 {
            (0, self.bit_width)
        } else {
            (
                mask.leading_zeros() as i32,
                32 - mask.trailing_zeros() as i32 - 1,
            )
        }
    }
}

/// Parses GNU Unifont `.hex` text (`CODEPOINT:HEXDATA` per line). Lines with a data length other
/// than 32, 64, 96 or 128 nibbles, or with bad digits, are skipped.
pub fn parse_hex(text: &[u8], mut out: impl FnMut(HexGlyph)) {
    for line in text.split(|&b| b == b'\n') {
        let line = trim_ascii(line);
        if line.is_empty() {
            continue;
        }
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            continue;
        };
        let Some(codepoint) = parse_hex_u32(&line[..colon]) else {
            continue;
        };
        let data = &line[colon + 1..];
        let (bytes_per_row, shift) = match data.len() {
            32 => (1usize, 24u32),
            64 => (2, 16),
            96 => (3, 8),
            128 => (4, 0),
            _ => continue,
        };
        let digits = bytes_per_row * 2;
        let mut rows = [0u32; 16];
        let mut ok = true;
        for (i, row) in rows.iter_mut().enumerate() {
            match parse_hex_u32(&data[i * digits..(i + 1) * digits]) {
                Some(v) => *row = v << shift,
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            out(HexGlyph {
                codepoint,
                rows,
                bit_width: (bytes_per_row * 8) as i32,
            });
        }
    }
}

/// Renders the columns `left..=right` of sixteen unihex rows to RGBA8 (`unpackBitsToBytes`):
/// opaque white for a set bit, transparent black otherwise. The image is as wide as the span, so
/// a caller that takes the span from a pack checks it first.
pub fn unihex_rgba(rows: &[u32], left: i32, right: i32) -> Vec<u8> {
    let width = unihex_width(left, right).max(0) as usize;
    let mut out = vec![0u8; width * 16 * 4];
    // A row has 32 columns. A size override may span any range of integers, and whatever lies
    // outside the row stays transparent without being visited.
    for (y, &line) in rows.iter().take(16).enumerate() {
        for col in left.max(0)..=right.min(31) {
            let i = (i64::from(col) - i64::from(left)) as usize;
            if i < width && (line >> (31 - col)) & 1 != 0 {
                let o = (y * width + i) * 4;
                out[o..o + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
    }
    out
}

/// True if no column in `left..=right` of the rows has a set bit.
pub fn unihex_blank(rows: &[u32], left: i32, right: i32) -> bool {
    let mask = column_mask(left, right);
    rows.iter().all(|r| r & mask == 0)
}

/// The bits of columns `left..=right` in a row, column 0 in the most significant bit. Only the
/// 32 columns a row has count, so the cost does not depend on the range a size override declares.
fn column_mask(left: i32, right: i32) -> u32 {
    let (first, last) = (left.max(0), right.min(31));
    if first > last {
        return 0;
    }
    let count = (last - first + 1) as u32;
    (u32::MAX >> (32 - count)) << (31 - last)
}

/// Code points a TrueType/OpenType font maps to a real glyph, as FreeType's
/// `FT_Get_First_Char` / `FT_Get_Next_Char` walk reports them (glyph 0 excluded).
pub fn ttf_coverage(bytes: &[u8]) -> Result<Vec<u32>, String> {
    use skrifa::MetadataProvider;
    let font = skrifa::FontRef::from_index(bytes, 0).map_err(|e| e.to_string())?;
    Ok(font
        .charmap()
        .mappings()
        .filter(|(_, gid)| gid.to_u32() != 0)
        .map(|(cp, _)| cp)
        .collect())
}

/// The vanilla missing glyph: a 5x8 white outline.
pub fn missing_rgba() -> Vec<u8> {
    let mut out = vec![0u8; 5 * 8 * 4];
    for y in 0..8 {
        for x in 0..5 {
            if x == 0 || x + 1 == 5 || y == 0 || y + 1 == 8 {
                let o = (y * 5 + x) * 4;
                out[o..o + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
    }
    out
}

/// The vanilla white glyph: 5x8 opaque white.
pub fn white_rgba() -> Vec<u8> {
    vec![255u8; 5 * 8 * 4]
}

fn trim_ascii(mut s: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = s {
        if first.is_ascii_whitespace() {
            s = rest;
        } else {
            break;
        }
    }
    while let [rest @ .., last] = s {
        if last.is_ascii_whitespace() {
            s = rest;
        } else {
            break;
        }
    }
    s
}

fn parse_hex_u32(s: &[u8]) -> Option<u32> {
    if s.is_empty() || s.len() > 8 {
        return None;
    }
    let mut v = 0u32;
    for &b in s {
        let d = (b as char).to_digit(16)?;
        v = (v << 4) | d;
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_dimensions_follow_vanilla() {
        let mut got = Vec::new();
        // 'A' from unifont, 8 columns wide.
        parse_hex(
            b"0041:0000000018242442427E424242420000\n0020:00000000000000000000000000000000\n",
            |g| got.push(g),
        );
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].dimensions(), (1, 6));
        // A blank 8-wide glyph spans 0..=8, nine columns: vanilla's advance for it is 5.5.
        assert_eq!(got[1].dimensions(), (0, 8));
    }

    #[test]
    fn hex_pixels_unpack_columns() {
        let rows = [0x8000_0000u32; 16];
        let px = unihex_rgba(&rows, 0, 1);
        assert_eq!(px.len(), 2 * 16 * 4);
        assert_eq!(&px[0..4], &[255, 255, 255, 255]);
        assert_eq!(&px[4..8], &[0, 0, 0, 0]);
        assert!(!unihex_blank(&rows, 0, 1));
        assert!(unihex_blank(&rows, 1, 3));
    }

    #[test]
    fn missing_glyph_is_an_outline() {
        let px = missing_rgba();
        assert_eq!(px[3], 255);
        let centre = (3 * 5 + 2) * 4;
        assert_eq!(px[centre + 3], 0);
    }
}
