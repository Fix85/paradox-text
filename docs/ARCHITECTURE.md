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

1. Text that repeats arrives as a sequence the caches handed out (`ParadoxSequence`, see below),
   which keeps what it was prepared to: the answer is that object again. No walk over the text,
   no lookup, no JNI call, nothing allocated.
2. Any other sequence is walked once: its code points and styles are recorded and hashed.
3. A hit in the prepared-string cache returns at once: no JNI call, one small object.
4. A miss is one JNI call: table lookups, quads in vanilla's terms, grouped by atlas page.
5. Vanilla's own renderers draw it: the GUI wraps each page run in a `GlyphRenderState`
   (`GUI_TEXT`, NEAREST), world text asks the run for vanilla's text render type. One renderable per
   page instead of one per glyph.

### Text that repeats: the debug screen and the tab list

Most of what a HUD costs is spent before `Font.prepareText`. The debug screen builds every line
as a new `String` each frame, asks `Font.width` for it twice, and draws it through
`Language.getVisualOrder`, vanilla's bidi pass, which returns a new sequence every time. The tab
list builds every name as a new component each frame, with the same three steps. So equal text
never arrives as the same object, and each step reads it character by character.

| Step | Vanilla, per frame | Here, for text seen the frame before |
|---|---|---|
| `Font.width(String)` | a glyph lookup per character | the string is found by `hashCode` and `equals` (`PlainTextTable`) |
| `Font.width(component)` | a glyph lookup per character | one unstyled piece: as above; styled: one hashing walk |
| `Language.getVisualOrder` | the bidi algorithm, a new sequence | the sequence kept for that text (`ClientLanguageVisualOrderMixin`) |
| `Font.width(line)` of a wrapped line | a glyph lookup per character | a field of the line |
| `Font.prepareText` | everything again | the object prepared last time, if colour and position are the same |

The kept sequence is a `ParadoxSequence`: vanilla's own sequence behind one stable object. It is
what turns "equal text" into "the same object", and it carries the width and the prepared text
worked out for it. Lines `Font.split` returns are such sequences too, so a tab list header, a
tooltip or a label draws from them every frame.

Visual order and wrapped lines carry the text's styles, click and hover events included, so they
are handed out only to a text with the same code points and equal styles (`TextSnapshot`), never
on a hash alone. Visual order is cached only while a frame is drawn: a chat line reordered when it
arrives stays vanilla's own.

Lines that change every frame (coordinates, counters) must not push out the ones that stay. A
string enters the prepared-string table the second frame it is drawn and waits in a small nursery
until then; the measure tables drop entries never used after the frame they were made in first.

All glyphs live in shared 1024 x 1024 RGBA pages registered in the `TextureManager`, uploaded as
one rectangle per page per frame. A full atlas is cleared at the next frame boundary, never under
quads of the frame being built.

## Where the code is

```
crates/paradox-text/src/mc/glyph.rs     GlyphDef: vanilla's GlyphInfo + GlyphBitmap + BakedSheetGlyph numbers
crates/paradox-text/src/mc/provider.rs  PNG (stb semantics), .hex parsing, ttf coverage, special glyphs
crates/paradox-text/src/mc/mod.rs       McText: fonts, providers, resolution tables, atlas slots, reload API
crates/paradox-text/src/mc/prepare.rs   PreparedTextBuilder port, quads, wire formats for the JNI bridge
crates/paradox-text/src/mc/lines.rs     Output kept for lines the host asks for again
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
| `ParadoxTextEngine` | Answers `Font.prepareText`: recognises a sequence it prepared before, else hashes it, checks the cache, calls native on a miss. |
| `PreparedTextCache` | Prepared strings by content hash, admitted the second frame they are drawn, evicted by age. |
| `TextMeasureCache` | Widths, wrapped lines and visual order by content, evicted by age. |
| `PlainTextTable` | The part of it for plain strings, found by `String.hashCode` and `equals`. |
| `ParadoxSequence` | A sequence the caches hand out: vanilla's glyphs and styles, one object while the text repeats, with its width and prepared text. |
| `TextSnapshot` | The exact content check for cached results that carry styles. |
| `ParadoxTextAtlas` | 1024 x 1024 RGBA pages registered in the `TextureManager`, one upload per page per frame. |
| `ParadoxPreparedText`, `TextGeometry` | A `Font.PreparedText` that hands vanilla one render state per atlas page. |
| `TextEncoder`, `TextHasher` | The byte format of a string on its way to native code. |
| `ObfuscatedGlyphs` | Caps the glyph pool `§k` picks from, so obfuscated text stops growing the atlas mid-frame. |

| Mixin | Target | |
|---|---|---|
| `FontPrepareTextMixin` | `Font.prepareText` | The hook itself. |
| `FontMeasureMixin` | `Font.width`, `Font.split` | Width and wrap cache. |
| `ClientLanguageVisualOrderMixin` | `ClientLanguage.getVisualOrder` | Visual order of text that repeats while a frame is drawn. |
| `FontManagerPackSyncMixin` | `FontManager.reload/apply/updateOptions` | Font mirroring on reload and on Force Unicode / Japanese variants. |
| `FontSetRandomGlyphMixin` | `FontSet.getRandomGlyph` | The `§k` cap. |
| `GameRendererTextFrameMixin` | `GameRenderer.render` | Frame boundaries: a full atlas is reset at the start, never under quads of the frame being built. |

## The native boundary

Strings cross JNI as one direct `ByteBuffer` of code points and resolved styles and come back as
one buffer of quads (layouts in `crates/paradox-text/src/mc/prepare.rs`, module `wire`). Java
keeps the addresses of both buffers and passes those (`prepareAt`), so the native side asks the
JVM nothing per string; a library without that entry point (0.3.0) is called with the buffers
themselves (`prepare`). The native side reports its version (`nativeVersion`); Java refuses a
library whose major or minor differs from its own and leaves text to vanilla instead of reading
a layout it does not know.

On the native side a string is prepared straight from and into those bytes
(`McText::prepare_wire`). The glyph records are read where Java wrote them; each quad is written
once, as it is made, into the float block and the int block of the output, and the two blocks are
copied out whole. The same code prepares the string either way (`prepare_core`, over a `QuadSink`),
so the bytes are those of `wire::decode`, `McText::prepare` and `wire::encode` one after the
other, which is what the tests compare them with.

What reaches the native side is what Java had not kept, so most of it is new: the lines of the
debug screen whose numbers just changed. Those pay for their preparation and nothing else. A line
that is asked for a second time has its output kept (`mc/lines.rs`), and from the third time on
the answer is a copy of it: forty name tags that come into view in one frame, a string Java's own
cache had no room for yet. Kept lines go with the atlas epoch and with the fonts; text that changes
every frame (`§k`) is never kept. Code points below 128, which is nearly all a HUD draws, resolve
through a table in the font itself instead of the two-level one.

Every native function catches panics and turns them into a neutral answer, with the message kept
for `ParadoxTextNative.lastError()`.

A failed allocation is not a panic: it ends the process. So the `mc` loaders bound every number a
pack declares (PNG dimensions, `size_overrides` spans, cell sizes) before it sizes a buffer or a
loop, by vanilla's own limit where there is one and by the atlas page otherwise.
