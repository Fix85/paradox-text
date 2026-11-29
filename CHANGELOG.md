# Changelog

Versions follow [SemVer](https://semver.org). The Java classes and the native library must agree
on major and minor; a change to the `ParadoxTextHost` contract or to the byte layouts between them
bumps the minor version (major from 1.0 on).

## Unreleased

- Less work per string, with the same quads and the same byte layouts.
  - A cache miss no longer asks the JVM for the address and capacity of its two buffers: Java
    keeps the addresses and calls the new `ParadoxTextNative.prepareAt`. `prepare` stays, and is
    what the Java classes fall back to with a 0.3.0 library.
  - The input and output buffers are written and read through views made once per buffer, so a
    miss allocates only the geometry it keeps.
  - A cache hit is one object: a string on a single atlas page is its own renderable. The cache
    keeps an entry's key and check fields side by side.
  - `§k` text, which is prepared again every frame, takes its random glyphs from a table settled
    once per font instead of walking the providers per glyph.
  - `wire::decode` and `wire::encode` copy whole records.

- A resource pack no longer decides how much the native side allocates or how long it loops. A
  sheet whose PNG header declares more than the game itself can load (an RGBA copy past 2 GiB) is
  refused before its buffers are allocated; a `unihex` `size_overrides` span is no longer walked
  column by column for every glyph when fonts load; a glyph no atlas page can hold goes back to
  vanilla before its pixels are copied or unpacked.

## 0.3.0 (2026-11-29)

First public release, as a standalone Fabric mod and a library.

- `paradox-text-jni`: the JNI entry points as their own crate, to link into any native library.
  New: `nativeVersion()` and `lastError()`.
- `paradox-text-native`: `libparadox_text`, for hosts without a native library of their own.
- Java: `ParadoxText.install(ParadoxTextHost)` replaces the hard-wired dependencies on the
  embedding client. A library of another version is refused and text stays vanilla.
- Font providers the native side rejects are logged with its reason.
- The Fabric mod for 26.2: natives for Windows, macOS and Linux on x86_64 and ARM64 in the jar,
  `config/paradox-text.properties` (`enabled`, `stats`).

## 0.2.0

Rewritten around vanilla's own font pipeline: `Font.prepareText` answered natively, 0 pixels of
difference from vanilla on the test pack and on a 77-font server pack (Paradox Client 1.0.304).
