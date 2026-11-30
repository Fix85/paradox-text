//! The `Java_com_paradox_text_ParadoxTextNative_*` functions: the Minecraft text layer of
//! `paradox-text` ([`paradox_text::mc`]) as seen from Java.
//!
//! The game calls in on the render thread only. Fonts arrive provider by provider during a
//! resource reload; strings arrive as a packed code point and style buffer and leave as a packed
//! quad buffer (layouts in [`paradox_text::mc::prepare::wire`]); glyph pixels leave through
//! [`takeUploads`](Java_com_paradox_text_ParadoxTextNative_takeUploads).

use jni_sys::{JNIEnv, jboolean, jbyteArray, jclass, jfloatArray, jint, jintArray, jlong, jobject, jsize};
use paradox_text::mc::{McText, WireAnswer};

use crate::{Env, fail, flag, guard};

/// Atlas pages of 1024 x 1024 RGBA the session may allocate (64 MiB at most, allocated lazily).
const MAX_PAGES: usize = 16;

struct TextSession {
    mc: McText,
}

impl TextSession {
    fn new() -> Self {
        Self { mc: McText::new(MAX_PAGES) }
    }

    /// The answer of both `prepare` entry points. The string is prepared from and into the two
    /// buffers ([`McText::prepare_wire`]): its glyph records are read where the host wrote them,
    /// and its quads leave as the two blocks the host reads, with no list decoded on the way in
    /// or taken apart on the way out.
    fn prepare(&mut self, input: &[u8], out: &mut [u8]) -> jint {
        answer(self.mc.prepare_wire(input, out))
    }
}

/// A [`WireAnswer`] as the number Java gets: the bytes written, `-n` when the output needs `n`
/// bytes, `-1` for a malformed input, `-2` when vanilla must draw the string.
fn answer(answer: WireAnswer) -> jint {
    match answer {
        // Never more than the output holds, and Java gives its capacity as an `int`.
        WireAnswer::Written(n) => n.min(i32::MAX as usize) as jint,
        // The header alone is 40 bytes, so this never collides with -1 or -2.
        WireAnswer::Grow(need) => -(need.min(i32::MAX as usize) as jint),
        WireAnswer::Malformed => -1,
        WireAnswer::Vanilla => -2,
    }
}

unsafe fn session<'a>(handle: jlong) -> Option<&'a mut TextSession> {
    unsafe { (handle as *mut TextSession).as_mut() }
}

unsafe fn ints(env: &Env, a: jintArray) -> Vec<i32> {
    if a.is_null() {
        return Vec::new();
    }
    unsafe {
        let f = &**env.0;
        let len = f.GetArrayLength.unwrap()(env.0, a) as usize;
        let mut out = vec![0i32; len];
        f.GetIntArrayRegion.unwrap()(env.0, a, 0, len as jsize, out.as_mut_ptr());
        out
    }
}

unsafe fn floats(env: &Env, a: jfloatArray) -> Vec<f32> {
    if a.is_null() {
        return Vec::new();
    }
    unsafe {
        let f = &**env.0;
        let len = f.GetArrayLength.unwrap()(env.0, a) as usize;
        let mut out = vec![0f32; len];
        f.GetFloatArrayRegion.unwrap()(env.0, a, 0, len as jsize, out.as_mut_ptr());
        out
    }
}

fn codepoints(v: &[i32]) -> Vec<u32> {
    v.iter().map(|&c| c as u32).collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_create(_env: *mut JNIEnv, _class: jclass) -> jlong {
    guard(0, || Box::into_raw(Box::new(TextSession::new())) as jlong)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_destroy(_env: *mut JNIEnv, _class: jclass, handle: jlong) {
    guard((), || {
        if handle != 0 {
            unsafe { drop(Box::from_raw(handle as *mut TextSession)) };
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_beginReload(_env: *mut JNIEnv, _class: jclass, handle: jlong) {
    guard((), || {
        if let Some(s) = unsafe { session(handle) } {
            s.mc.begin_reload();
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_endReload(_env: *mut JNIEnv, _class: jclass, handle: jlong) {
    guard((), || {
        if let Some(s) = unsafe { session(handle) } {
            s.mc.end_reload();
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_defineFont(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    name: jbyteArray,
) -> jint {
    guard(0, || {
        let env = Env(env);
        let (Some(s), Some(name)) = (unsafe { session(handle) }, unsafe { env.string(name) }) else {
            return 0;
        };
        s.mc.define_font(&name) as jint
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_fontId(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    name: jbyteArray,
) -> jint {
    guard(0, || {
        let env = Env(env);
        let (Some(s), Some(name)) = (unsafe { session(handle) }, unsafe { env.string(name) }) else {
            return 0;
        };
        s.mc.font_id(&name) as jint
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_addSpace(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    font: jint,
    cps: jintArray,
    advances: jfloatArray,
) -> jint {
    guard(0, || {
        let env = Env(env);
        let Some(s) = (unsafe { session(handle) }) else {
            return 0;
        };
        let cps = unsafe { ints(&env, cps) };
        let adv = unsafe { floats(&env, advances) };
        let entries: Vec<(u32, f32)> = cps.iter().zip(adv.iter()).map(|(&c, &a)| (c as u32, a)).collect();
        s.mc.add_space(font as u32, &entries) as jint
    })
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_addBitmap(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    font: jint,
    png: jbyteArray,
    grid: jintArray,
    cols: jint,
    height: jint,
    ascent: jint,
) -> jint {
    guard(-1, || {
        let env = Env(env);
        let (Some(s), Some(png)) = (unsafe { session(handle) }, unsafe { env.bytes(png) }) else {
            return -1;
        };
        let grid = codepoints(&unsafe { ints(&env, grid) });
        match s.mc.add_bitmap(font as u32, &png, &grid, cols.max(0) as usize, height, ascent) {
            Ok(n) => n as jint,
            Err(e) => {
                fail(format!("paradox-text bitmap provider: {e}"));
                -1
            }
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_addUnihex(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    font: jint,
    hex: jbyteArray,
    overrides: jintArray,
) -> jint {
    guard(-1, || {
        let env = Env(env);
        let (Some(s), Some(hex)) = (unsafe { session(handle) }, unsafe { env.bytes(hex) }) else {
            return -1;
        };
        let flat = unsafe { ints(&env, overrides) };
        let ov: Vec<[i32; 4]> = flat.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
        s.mc.add_unihex(font as u32, &hex, &ov) as jint
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_addTtf(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    font: jint,
    ttf: jbyteArray,
    skip: jintArray,
) -> jint {
    guard(-1, || {
        let env = Env(env);
        let (Some(s), Some(ttf)) = (unsafe { session(handle) }, unsafe { env.bytes(ttf) }) else {
            return -1;
        };
        let skip = codepoints(&unsafe { ints(&env, skip) });
        match s.mc.add_ttf(font as u32, &ttf, &skip) {
            Ok(n) => n as jint,
            Err(e) => {
                fail(format!("paradox-text ttf provider: {e}"));
                -1
            }
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_addDelegate(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    font: jint,
    cps: jintArray,
) -> jint {
    guard(0, || {
        let env = Env(env);
        let Some(s) = (unsafe { session(handle) }) else {
            return 0;
        };
        let cps = codepoints(&unsafe { ints(&env, cps) });
        s.mc.add_delegate(font as u32, &cps) as jint
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_appendFont(
    _env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    font: jint,
    other: jint,
) {
    guard((), || {
        if let Some(s) = unsafe { session(handle) } {
            s.mc.append_font(font as u32, other as u32);
        }
    });
}

/// Applies a pending atlas reset and returns the atlas epoch.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_beginFrame(_env: *mut JNIEnv, _class: jclass, handle: jlong) -> jlong {
    guard(0, || match unsafe { session(handle) } {
        Some(s) => s.mc.begin_frame() as jlong,
        None => 0,
    })
}

/// Prepares one string. Returns the bytes written to `out`, `-n` when `out` needs `n` bytes,
/// `-1` on a malformed input and `-2` when vanilla must draw the string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_prepare(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    input: jobject,
    input_len: jint,
    out: jobject,
) -> jint {
    guard(-1, || {
        let env = Env(env);
        let Some(s) = (unsafe { session(handle) }) else {
            return -1;
        };
        let (Some(inb), Some(outb)) = (unsafe { env.direct(input) }, unsafe { env.direct(out) }) else {
            return -1;
        };
        let len = (input_len.max(0) as usize).min(inb.len());
        s.prepare(&inb[..len], outb)
    })
}

/// [`prepare`](Java_com_paradox_text_ParadoxTextNative_prepare) on the memory of the two direct
/// buffers: `input_len` readable bytes at `input`, `out_capacity` writable bytes at `out`. Same
/// answers. Java keeps both addresses, so the call asks the JVM nothing: looking a buffer's
/// address and capacity up costs several JNI round trips per buffer, on every string.
///
/// # Safety
///
/// Called by the JVM only, with the addresses and sizes of two live, distinct allocations.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_prepareAt(
    _env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    input: jlong,
    input_len: jint,
    out: jlong,
    out_capacity: jint,
) -> jint {
    guard(-1, || {
        let Some(s) = (unsafe { session(handle) }) else {
            return -1;
        };
        if input == 0 || out == 0 || input_len < 0 || out_capacity < 0 {
            return -1;
        }
        let inb = unsafe { std::slice::from_raw_parts(input as *const u8, input_len as usize) };
        let outb = unsafe { std::slice::from_raw_parts_mut(out as *mut u8, out_capacity as usize) };
        s.prepare(inb, outb)
    })
}

/// Drains queued glyph pixels. Header entry (12 bytes): `u16 page, u16 x, u16 y, u16 w, u16 h,
/// u16 reserved`, pixels packed one after another in `pixels`. Returns the number of entries, or
/// `-n` if a single entry needs an `n`-byte pixel buffer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_takeUploads(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    header: jobject,
    pixels: jobject,
) -> jint {
    guard(0, || {
        let env = Env(env);
        let Some(s) = (unsafe { session(handle) }) else {
            return 0;
        };
        let (Some(hdr), Some(pix)) = (unsafe { env.direct(header) }, unsafe { env.direct(pixels) }) else {
            return 0;
        };
        let queue = s.mc.uploads();
        let mut taken = 0usize;
        let (mut h, mut p) = (0usize, 0usize);
        for u in queue.iter() {
            if h + 12 > hdr.len() || p + u.rgba.len() > pix.len() {
                if taken == 0 {
                    return -(u.rgba.len().min(i32::MAX as usize) as jint);
                }
                break;
            }
            for v in [u.page, u.x, u.y, u.width, u.height, 0] {
                hdr[h..h + 2].copy_from_slice(&v.to_le_bytes());
                h += 2;
            }
            pix[p..p + u.rgba.len()].copy_from_slice(&u.rgba);
            p += u.rgba.len();
            taken += 1;
        }
        queue.drain(..taken);
        taken as jint
    })
}

/// Fills `out` with counters: fonts, providers, glyphs, placed, pages, prepared, delegated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_stats(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    out: jintArray,
) -> jboolean {
    guard(flag(false), || {
        let env = Env(env);
        let Some(s) = (unsafe { session(handle) }) else {
            return flag(false);
        };
        let st = s.mc.stats();
        let v = [
            st.fonts as i32,
            st.providers as i32,
            st.glyphs as i32,
            st.placed as i32,
            st.pages as i32,
            st.prepared.min(i32::MAX as u64) as i32,
            st.delegated.min(i32::MAX as u64) as i32,
        ];
        flag(unsafe { env.set_ints(out, &v) })
    })
}

#[cfg(test)]
mod tests {
    use paradox_text::mc::prepare::wire;
    use paradox_text::mc::{GlyphRef, StyleRef};

    use super::*;

    /// The input for `text` in font `font`, white with its shadow.
    fn line(font: u32, text: &str) -> Vec<u8> {
        let style = StyleRef { font, color: 0xFFFF_FFFF, shadow: 0xFF3F_3F3F, flags: 0 };
        let glyphs: Vec<GlyphRef> = text
            .chars()
            .enumerate()
            .map(|(i, c)| GlyphRef { codepoint: c as u32, style: 0, first: i == 0 })
            .collect();
        wire::encode_input(&[style], &glyphs, 0)
    }

    #[test]
    fn answers_are_the_numbers_java_reads() {
        assert_eq!(answer(WireAnswer::Written(0)), 0);
        assert_eq!(answer(WireAnswer::Written(wire::OUT_HEADER)), 40);
        assert_eq!(answer(WireAnswer::Grow(wire::OUT_HEADER)), -40);
        assert_eq!(answer(WireAnswer::Grow(65_536)), -65_536);
        // A size no `int` holds still says "larger", and is never mistaken for -1 or -2.
        assert_eq!(answer(WireAnswer::Grow(usize::MAX)), -i32::MAX);
        assert_eq!(answer(WireAnswer::Malformed), -1);
        assert_eq!(answer(WireAnswer::Vanilla), -2);
    }

    #[test]
    fn a_string_is_prepared_on_the_two_buffers() {
        let mut session = TextSession::new();
        // No fonts are loaded: font 0 draws vanilla's missing-glyph box for every code point.
        let input = line(0, "F3");
        let want = wire::OUT_HEADER + wire::OUT_RUN + 4 * wire::OUT_QUAD;
        let mut first = vec![0xA5u8; want + 8];
        assert_eq!(session.prepare(&input, &mut first), want as jint);
        // Two glyphs with their shadows, on one page.
        assert_eq!(first[..4], 4u32.to_le_bytes());
        assert_eq!(first[4..8], 1u32.to_le_bytes());
        assert!(first[want..].iter().all(|&b| b == 0xA5));
        // The same line again is the same bytes: prepared, then copied from what was kept.
        for _ in 0..3 {
            let mut again = vec![0xA5u8; want + 8];
            assert_eq!(session.prepare(&input, &mut again), want as jint);
            assert_eq!(again, first);
        }
        assert_eq!(session.mc.repeated_lines(), 2);
    }

    #[test]
    fn a_buffer_too_small_a_broken_input_and_a_glyph_of_the_games() {
        let mut session = TextSession::new();
        let input = line(0, "F3");
        let want = wire::OUT_HEADER + wire::OUT_RUN + 4 * wire::OUT_QUAD;
        let mut short = vec![0xA5u8; want - 1];
        assert_eq!(session.prepare(&input, &mut short), -(want as jint));
        assert!(short.iter().all(|&b| b == 0xA5));
        assert_eq!(session.prepare(&input, &mut []), -(want as jint));

        let mut out = vec![0u8; 1024];
        assert_eq!(session.prepare(&input[..input.len() - 1], &mut out), -1);
        assert_eq!(session.prepare(&[], &mut out), -1);

        let font = session.mc.define_font("t:ttf");
        session.mc.add_delegate(font, &[u32::from(b'A')]);
        assert_eq!(session.prepare(&line(font, "A"), &mut out), -2);
        assert!(session.prepare(&line(font, "B"), &mut out) > 0);
    }
}
