# Changelog

Versions follow [SemVer](https://semver.org). The Java classes and the native library must agree
on major and minor; a change to the `ParadoxTextHost` contract or to the byte layouts between them
bumps the minor version (major from 1.0 on).

## Unreleased

- Text that repeats from frame to frame, the debug screen and the tab list above all, costs next
  to nothing to measure and prepare. Java only: the native library and the byte layouts are the
  same, and so is every quad.
  - `Font.width(String)` finds the string by `hashCode` and `equals` instead of walking its
    characters. The debug screen asks twice per line and frame.
  - New mixin `ClientLanguageVisualOrderMixin`: text that was put in visual order the frame before
    gets the same sequence again instead of another bidi pass. That sequence, and every line
    `Font.split` returns, remembers its width and the text prepared from it, so `Font.width` and
    `Font.prepareText` of a repeated line read a field: no walk, no lookup, no JNI call. Drawn at
    the same place in the same colour, it allocates nothing. Hosts that list the mixins themselves
    add this one.
  - A string enters the prepared-string cache the second frame it is drawn. Lines that change
    every frame (coordinates, counters) used to stay there for 600 frames each; the width cache,
    which they filled until it was emptied whole, now drops them first.
  - Negative widths (negative `space` providers) are cached like any other.
- A string that does reach the native side (a line of the debug screen whose number just
  changed, a name new to the tab list) is prepared with less work there. Same quads, same byte
  layouts, same JNI entry points: a library built from this works with the 0.3.0 classes.
  - New `McText::prepare_wire`: the string is read from the input bytes in place and its quads
    are written once, into the two blocks of the output. It replaces a decoded list on the way
    in and a list of quads taken apart field by field on the way out; `prepare`, `wire::decode`
    and `wire::encode` stay, and produce the same bytes.
  - A line asked for a second time has its output kept, and is answered with a copy from the
    third time on (`McText::repeated_lines` counts them). Kept lines go with the atlas epoch and
    the fonts; obfuscated text is never kept.
  - Code points below 128 resolve through a table in the font itself.
- Fixed: the `Font.split` cache was keyed on what a text looks like, so it could return the
  lines of another text that looked the same but had other click or hover events. Cached lines
  are now handed out only to a text with equal styles.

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
