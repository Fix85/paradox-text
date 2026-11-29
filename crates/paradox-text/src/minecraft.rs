//! Fast parser for Minecraft legacy formatting codes (`§0`..`§f`, `§l`, `§o`, `§n`, `§m`, `§r`)
//! and modern RGB hex extensions (`&#RRGGBB` and BungeeCord `§x§R§R§G§G§B§B`).

use crate::style::{Color, FontSlant, FontWeight, RichText, TextDecoration, TextShadow, TextStyle};

/// Standard Minecraft 16-color palette (index `0..=15`).
pub const MC_PALETTE: [Color; 16] = [
    Color::rgb(0x00, 0x00, 0x00), // 0 black
    Color::rgb(0x00, 0x00, 0xAA), // 1 dark_blue
    Color::rgb(0x00, 0xAA, 0x00), // 2 dark_green
    Color::rgb(0x00, 0xAA, 0xAA), // 3 dark_aqua
    Color::rgb(0xAA, 0x00, 0x00), // 4 dark_red
    Color::rgb(0xAA, 0x00, 0xAA), // 5 dark_purple
    Color::rgb(0xFF, 0xAA, 0x00), // 6 gold
    Color::rgb(0xAA, 0xAA, 0xAA), // 7 gray
    Color::rgb(0x55, 0x55, 0x55), // 8 dark_gray
    Color::rgb(0x55, 0x55, 0xFF), // 9 blue
    Color::rgb(0x55, 0xFF, 0x55), // a green
    Color::rgb(0x55, 0xFF, 0xFF), // b aqua
    Color::rgb(0xFF, 0x55, 0x55), // c red
    Color::rgb(0xFF, 0x55, 0xFF), // d light_purple
    Color::rgb(0xFF, 0xFF, 0x55), // e yellow
    Color::rgb(0xFF, 0xFF, 0xFF), // f white
];

/// Computes Minecraft's darkened drop-shadow color (RGB channels divided by 4).
#[inline]
pub const fn mc_shadow_color(fg: Color) -> Color {
    Color::rgba(fg.r >> 2, fg.g >> 2, fg.b >> 2, fg.a)
}

/// Parses a Minecraft formatted string (using `§` or `&` prefix) into a styled [`RichText`].
///
/// Supports:
/// - `§0`..`§9`, `§a`..`§f`: standard colors (resets bold/italic/underline/strikethrough per vanilla rules)
/// - `§l`: bold, `§o`: italic, `§n`: underline, `§m`: strikethrough, `§r`: reset to `base`
/// - `§x§R§R§G§G§B§B`: BungeeCord/Spigot 24-bit hex color
/// - `&#RRGGBB` or `§#RRGGBB`: shorthand 24-bit hex color
/// - When `auto_shadow` is true, each span receives a crisp 1px darkened Minecraft drop shadow.
pub fn parse_minecraft_text(input: &str, base: &TextStyle, auto_shadow: bool) -> RichText {
    let mut out = RichText::new();
    let mut cur = base.clone();
    if auto_shadow && cur.shadow.is_none() {
        cur.shadow = Some(TextShadow::crisp(1.0, 1.0, mc_shadow_color(cur.color)));
    }

    let bytes = input.as_bytes();
    let mut i = 0;
    let mut seg_start = 0;

    while i < bytes.len() {
        // Check for UTF-8 `§` (0xC2 0xA7) or `&` followed by `#RRGGBB`.
        let is_section = i + 1 < bytes.len() && bytes[i] == 0xC2 && bytes[i + 1] == 0xA7;
        let is_amp_hex = bytes[i] == b'&' && i + 7 < bytes.len() && bytes[i + 1] == b'#';

        if !is_section && !is_amp_hex {
            i += 1;
            continue;
        }

        let prefix_len = if is_section { 2 } else { 1 };
        let code_pos = i + prefix_len;
        if code_pos >= bytes.len() {
            break;
        }

        let code = bytes[code_pos].to_ascii_lowercase();

        // Try `§#RRGGBB` or `&#RRGGBB`.
        if code == b'#' && code_pos + 7 <= bytes.len() {
            if let Some(hex_color) = parse_hex6(&bytes[code_pos + 1..code_pos + 7]) {
                if seg_start < i {
                    out.push(&input[seg_start..i], cur.clone());
                }
                reset_formatting(&mut cur, base);
                cur.color = hex_color.with_alpha(base.color.a);
                if auto_shadow {
                    cur.shadow = Some(TextShadow::crisp(1.0, 1.0, mc_shadow_color(cur.color)));
                }
                i = code_pos + 7;
                seg_start = i;
                continue;
            }
        }

        // Try BungeeCord `§x§R§R§G§G§B§B` (2 + 1 + 6 * 3 = 21 bytes).
        if is_section && code == b'x' && i + 21 <= bytes.len() {
            if let Some(hex_color) = parse_bungee_hex(&bytes[i + 3..i + 21]) {
                if seg_start < i {
                    out.push(&input[seg_start..i], cur.clone());
                }
                reset_formatting(&mut cur, base);
                cur.color = hex_color.with_alpha(base.color.a);
                if auto_shadow {
                    cur.shadow = Some(TextShadow::crisp(1.0, 1.0, mc_shadow_color(cur.color)));
                }
                i += 21;
                seg_start = i;
                continue;
            }
        }

        if is_section {
            let mut matched = true;
            match code {
                b'0'..=b'9' => {
                    if seg_start < i {
                        out.push(&input[seg_start..i], cur.clone());
                    }
                    reset_formatting(&mut cur, base);
                    cur.color = MC_PALETTE[(code - b'0') as usize].with_alpha(base.color.a);
                    if auto_shadow {
                        cur.shadow = Some(TextShadow::crisp(1.0, 1.0, mc_shadow_color(cur.color)));
                    }
                }
                b'a'..=b'f' => {
                    if seg_start < i {
                        out.push(&input[seg_start..i], cur.clone());
                    }
                    reset_formatting(&mut cur, base);
                    cur.color = MC_PALETTE[(10 + code - b'a') as usize].with_alpha(base.color.a);
                    if auto_shadow {
                        cur.shadow = Some(TextShadow::crisp(1.0, 1.0, mc_shadow_color(cur.color)));
                    }
                }
                b'l' => {
                    if seg_start < i {
                        out.push(&input[seg_start..i], cur.clone());
                    }
                    cur.weight = FontWeight::BOLD;
                }
                b'o' => {
                    if seg_start < i {
                        out.push(&input[seg_start..i], cur.clone());
                    }
                    cur.slant = FontSlant::Italic;
                }
                b'n' => {
                    if seg_start < i {
                        out.push(&input[seg_start..i], cur.clone());
                    }
                    cur.decoration.underline = true;
                }
                b'm' => {
                    if seg_start < i {
                        out.push(&input[seg_start..i], cur.clone());
                    }
                    cur.decoration.strikethrough = true;
                }
                b'r' => {
                    if seg_start < i {
                        out.push(&input[seg_start..i], cur.clone());
                    }
                    cur = base.clone();
                    if auto_shadow && cur.shadow.is_none() {
                        cur.shadow = Some(TextShadow::crisp(1.0, 1.0, mc_shadow_color(cur.color)));
                    }
                }
                b'k' => {
                    // Obfuscated marker consumed silently (can be animated by caller).
                    if seg_start < i {
                        out.push(&input[seg_start..i], cur.clone());
                    }
                }
                _ => {
                    matched = false;
                }
            }

            if matched {
                i = code_pos + 1;
                seg_start = i;
                continue;
            }
        }

        i += 1;
    }

    if seg_start < input.len() {
        out.push(&input[seg_start..], cur);
    }

    out
}

fn reset_formatting(cur: &mut TextStyle, base: &TextStyle) {
    cur.weight = base.weight;
    cur.slant = base.slant;
    cur.decoration = TextDecoration::default();
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_hex6(bytes: &[u8]) -> Option<Color> {
    if bytes.len() != 6 {
        return None;
    }
    let r = (hex_nibble(bytes[0])? << 4) | hex_nibble(bytes[1])?;
    let g = (hex_nibble(bytes[2])? << 4) | hex_nibble(bytes[3])?;
    let b = (hex_nibble(bytes[4])? << 4) | hex_nibble(bytes[5])?;
    Some(Color::rgb(r, g, b))
}

fn parse_bungee_hex(bytes: &[u8]) -> Option<Color> {
    // 6 chunks of `[0xC2, 0xA7, hex_char]`.
    if bytes.len() != 18 {
        return None;
    }
    let mut digits = [0u8; 6];
    for (idx, digit) in digits.iter_mut().enumerate() {
        let off = idx * 3;
        if bytes[off] != 0xC2 || bytes[off + 1] != 0xA7 {
            return None;
        }
        *digit = hex_nibble(bytes[off + 2])?;
    }
    Some(Color::rgb(
        (digits[0] << 4) | digits[1],
        (digits[2] << 4) | digits[3],
        (digits[4] << 4) | digits[5],
    ))
}
