# Architecture

## Why the engine is a port, not a renderer of its own

Resource packs, server HUD packs in particular, are pixel art that depends on vanilla's exact
arithmetic: negative `space` advances, spacer glyphs with negative heights, 256 px images placed
by `ascent`, bold drawn twice one unit apart and 0.1 unit thicker, italic sheared by a quarter of
the glyph's top and bottom, the first glyph's underline reaching one unit further left. Any
"better" renderer moves those pixels. So `mc` ports vanilla 26.2 formula for formula, read from
the game's bytecode, with the same float operations in the same order:

| Vanilla | `mc` |
|---|---|
| `FontManager` stacks: packs highest first, file order inside a file, `reference` in place, `filter` against the options, a file the codec rejects skipped whole, a font referencing a missing font dropped | `ParadoxFontSync` (game, through the `ResourceManager`) and `mc::loader` (tests, offline renders) |
| `FontSet.getGlyph`: first provider that has the code point, missing box otherwise; `getRandomGlyph` for `§k` by `ceil(advance)`, non-fishy | `McText::resolve`, a two-level code point table per font filled on first use; `random_glyph` |
| `BitmapProvider`: `scale = height / cellHeight`, `advance = (int) (0.5 + width * scale) + 1`, the whole cell drawn, later cells overwrite | `GlyphDef::bitmap`, `glyph::bitmap_advance` |
| `UnihexProvider`: zipped `.hex`, `size_overrides`, half-unit offsets, blank glyphs `bitWidth + 1` wide | `McText::add_unihex`, `provider::parse_hex` |
| `SpaceProvider`, `SpecialGlyphs.MISSING` / `WHITE` | `GlyphDef::space`, `GlyphDef::special` |
| `TrueTypeGlyphProvider` (FreeType hinting) | not rasterised: a string that needs such a glyph is handed back and vanilla draws it |
| `PreparedTextBuilder.accept` / `visit`, `BakedSheetGlyph.renderChar` / `render` / `buildEffect` | `mc::prepare`: same pass order, same shadow, bold, italic, effect and background geometry, same bounds |

`tests/mc.rs` checks each rule on generated packs; `tests/mc_packs.rs` loads vanilla's real fonts
and a real server pack.

## Where the time goes, and what changed

Vanilla prepares every string again on every frame: a walk over the components, a provider lookup
per code point, one `GlyphInstance` per glyph, then one `GlyphRenderState` and one `Matrix4f` per
glyph to build vertices. Its `GuiRenderState.addText` already prepares the text to compute
bounds, so the old paradox-text path (which redrew text after that) ran *on top of* vanilla's work.

Now `Font.prepareText` itself is answered by `paradox-text` (`FontPrepareTextMixin`):

1. One pass over the sequence writes code points and resolved styles into a direct buffer and
   hashes them.
2. A hit in the prepared-string cache returns at once: no JNI call, no lookup, one small object.
3. A miss is one JNI call: table lookups, quads in vanilla's terms, grouped by atlas page.
4. Vanilla's own renderers draw it: the GUI wraps each page run in a `GlyphRenderState`
   (`GUI_TEXT`, NEAREST), world text asks the run for vanilla's text render type. One renderable per
   page instead of one per glyph.

All glyphs live in shared 1024 x 1024 RGBA pages registered in the `TextureManager`, uploaded as
one rectangle per page per frame. A full atlas is cleared at the next frame boundary, never under
quads of the frame being built.

## Where the code is

```
crates/paradox-text/src/mc/glyph.rs     GlyphDef: vanilla's GlyphInfo + GlyphBitmap + BakedSheetGlyph numbers
crates/paradox-text/src/mc/provider.rs  PNG (stb semantics), .hex parsing, ttf coverage, special glyphs
crates/paradox-text/src/mc/mod.rs       McText: fonts, providers, resolution tables, atlas slots, reload API
crates/paradox-text/src/mc/prepare.rs   PreparedTextBuilder port, quads, wire formats for the JNI bridge
crates/paradox-text/src/mc/atlas.rs     RGBA pages, packing, upload queue, epochs
crates/paradox-text/src/mc/loader.rs    FontManager rules over pack directories (tests, tools)
crates/paradox-text/src/mc/cpu.rs       CPU stand-in for the text shader (tests, offline renders)
```

The JNI entry points are `crates/paradox-text-jni`; the Java side is `java/src/main/java/com/paradox/text/`
and its mixins `java/src/main/java/com/paradox/mixin/text/`.

## Java side

| Class | |
|---|---|
| `ParadoxText`, `ParadoxTextHost` | Entry point and the host contract: load natives, upload a texture rectangle. |
| `ParadoxFontSync` | Mirrors the game's fonts into the native session on every resource reload, with `FontManager`'s rules. |
| `ParadoxTextEngine` | Answers `Font.prepareText`: hashes the sequence, checks the cache, calls native on a miss. |
| `PreparedTextCache`, `TextMeasureCache` | Prepared strings and widths/splits, keyed by content hash, evicted by age. |
| `ParadoxTextAtlas` | 1024 x 1024 RGBA pages registered in the `TextureManager`, one upload per page per frame. |
| `ParadoxPreparedText`, `TextGeometry` | A `Font.PreparedText` that hands vanilla one render state per atlas page. |
| `TextEncoder`, `TextHasher` | The byte format of a string on its way to native code. |
| `ObfuscatedGlyphs` | Caps the glyph pool `§k` picks from, so obfuscated text stops growing the atlas mid-frame. |

| Mixin | Target | |
|---|---|---|
| `FontPrepareTextMixin` | `Font.prepareText` | The hook itself. |
| `FontMeasureMixin` | `Font.width`, `Font.split` | Width and wrap cache. |
| `FontManagerPackSyncMixin` | `FontManager.reload/apply/updateOptions` | Font mirroring on reload and on Force Unicode / Japanese variants. |
| `FontSetRandomGlyphMixin` | `FontSet.getRandomGlyph` | The `§k` cap. |
| `GameRendererTextFrameMixin` | `GameRenderer.render` | Frame boundary: a full atlas is reset here, never under quads of the frame being built. |

## The native boundary

Strings cross JNI as one direct `ByteBuffer` of code points and resolved styles and come back as
one buffer of quads (layouts in `crates/paradox-text/src/mc/prepare.rs`, module `wire`). Java
keeps the addresses of both buffers and passes those (`prepareAt`), so the native side asks the
JVM nothing per string; a library without that entry point (0.3.0) is called with the buffers
themselves (`prepare`). The native side reports its version (`nativeVersion`); Java refuses a
library whose major or minor differs from its own and leaves text to vanilla instead of reading
a layout it does not know.
Every native function catches panics and turns them into a neutral answer, with the message kept
for `ParadoxTextNative.lastError()`.

A failed allocation is not a panic: it ends the process. So the `mc` loaders bound every number a
pack declares (PNG dimensions, `size_overrides` spans, cell sizes) before it sizes a buffer or a
loop, by vanilla's own limit where there is one and by the atlas page otherwise.
