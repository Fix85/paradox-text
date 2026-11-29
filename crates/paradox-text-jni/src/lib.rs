//! JNI entry points of `paradox-text` for `com.paradox.text.ParadoxTextNative`.
//!
//! The crate is an `rlib` of `#[no_mangle]` functions, so it can live in any native library:
//!
//! - **Your own library.** Add the dependency and write `extern crate paradox_text_jni as _;`
//!   once anywhere in it. The `Java_com_paradox_text_*` symbols are exported from your `cdylib`
//!   next to your own, and Java only needs your library loaded.
//! - **No library of your own.** Load `libparadox_text` from `paradox-text-native`, which is this
//!   crate and nothing else.
//!
//! Every function catches panics: a panic becomes the call's neutral answer (0, -1, `false` or
//! nothing) and its message is kept for `ParadoxTextNative.lastError()`, so a broken font never
//! takes the JVM down.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use jni_sys::{JNI_FALSE, JNI_TRUE, JNIEnv, jboolean, jbyteArray, jclass, jintArray, jobject, jsize};

mod bridge;

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn fail(message: impl Into<String>) {
    LAST_ERROR.with(|e| *e.borrow_mut() = Some(message.into()));
}

fn guard<T>(default: T, f: impl FnOnce() -> T) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(payload) => {
            let text = payload
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "panic without a message".into());
            fail(format!("paradox-text: panic: {text}"));
            default
        }
    }
}

#[inline]
fn flag(b: bool) -> jboolean {
    if b { JNI_TRUE } else { JNI_FALSE }
}

/// The calling thread's `JNIEnv`, with the few array and buffer helpers the bridge needs.
struct Env(*mut JNIEnv);

impl Env {
    unsafe fn bytes(&self, a: jbyteArray) -> Option<Vec<u8>> {
        if a.is_null() {
            return None;
        }
        unsafe {
            let f = &**self.0;
            let len = f.GetArrayLength.unwrap()(self.0, a) as usize;
            let mut out = vec![0u8; len];
            f.GetByteArrayRegion.unwrap()(self.0, a, 0, len as jsize, out.as_mut_ptr().cast());
            Some(out)
        }
    }

    unsafe fn string(&self, a: jbyteArray) -> Option<String> {
        unsafe { self.bytes(a) }.map(|b| {
            String::from_utf8(b)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
        })
    }

    unsafe fn new_bytes(&self, b: &[u8]) -> jbyteArray {
        unsafe {
            let f = &**self.0;
            let a = f.NewByteArray.unwrap()(self.0, b.len() as jsize);
            if !a.is_null() {
                f.SetByteArrayRegion.unwrap()(self.0, a, 0, b.len() as jsize, b.as_ptr().cast());
            }
            a
        }
    }

    unsafe fn set_ints(&self, a: jintArray, v: &[i32]) -> bool {
        unsafe {
            let f = &**self.0;
            if a.is_null() || (f.GetArrayLength.unwrap()(self.0, a) as usize) < v.len() {
                return false;
            }
            f.SetIntArrayRegion.unwrap()(self.0, a, 0, v.len() as jsize, v.as_ptr());
            true
        }
    }

    /// Memory of a direct `ByteBuffer`; `None` when the buffer is not direct.
    unsafe fn direct<'a>(&self, buf: jobject) -> Option<&'a mut [u8]> {
        if buf.is_null() {
            return None;
        }
        unsafe {
            let f = &**self.0;
            let at = f.GetDirectBufferAddress.unwrap()(self.0, buf) as *mut u8;
            let cap = f.GetDirectBufferCapacity.unwrap()(self.0, buf);
            if at.is_null() || cap < 0 {
                return None;
            }
            Some(std::slice::from_raw_parts_mut(at, cap as usize))
        }
    }
}

/// Version of the native side, `MAJOR << 16 | MINOR << 8 | PATCH`. Java compares it with the
/// version its classes were built for and leaves text to vanilla on a mismatch, instead of
/// calling into a library with other byte layouts.
///
/// # Safety
///
/// Called by the JVM only.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_nativeVersion(_env: *mut JNIEnv, _class: jclass) -> jni_sys::jint {
    const fn num(s: &str) -> i32 {
        let b = s.as_bytes();
        let mut i = 0;
        let mut n = 0;
        while i < b.len() {
            n = n * 10 + (b[i] - b'0') as i32;
            i += 1;
        }
        n
    }
    const V: i32 = (num(env!("CARGO_PKG_VERSION_MAJOR")) << 16)
        | (num(env!("CARGO_PKG_VERSION_MINOR")) << 8)
        | num(env!("CARGO_PKG_VERSION_PATCH"));
    V
}

/// The last error of this thread (a rejected provider, a caught panic) as UTF-8, then forgets
/// it; `null` when there is none.
///
/// # Safety
///
/// Called by the JVM only, with its own `env`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_paradox_text_ParadoxTextNative_lastError(env: *mut JNIEnv, _class: jclass) -> jbyteArray {
    let Some(text) = LAST_ERROR.with(|e| e.borrow_mut().take()) else {
        return std::ptr::null_mut();
    };
    unsafe { Env(env).new_bytes(text.as_bytes()) }
}
