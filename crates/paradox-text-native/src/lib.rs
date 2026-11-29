//! `libparadox_text`: nothing but the JNI entry points of [`paradox_text_jni`].
//!
//! Hosts that already ship a native library of their own link `paradox-text-jni` into it instead
//! (see `docs/INTEGRATION.md`); this crate is for everyone else.

// `as _` links the crate without naming anything from it: its `#[no_mangle]` functions are the
// whole point, and rustc exports them from the cdylib.
extern crate paradox_text_jni as _;
