# paradox-text

Text engines in pure Rust (`#![forbid(unsafe_code)]`), in two layers that share nothing at run time:

- **`mc`**: Minecraft text exactly like the game draws it. A formula-for-formula port of the
  vanilla 26.2 font pipeline: `FontManager` stacks and filters, bitmap, unihex and space providers,
  `PreparedTextBuilder` with shadow, bold, italic, underline, strikethrough and backgrounds. It
  loads resource packs, resolves glyphs, packs them into RGBA atlas pages and returns quads in
  vanilla's own terms. Paradox Text, the Minecraft mod in this repository, is built on it.
- **`TextEngine`**: browser-grade UI text. HarfBuzz shaping (`harfrust`), UAX #9 BiDi, UAX #14
  wrapping, Fontations hinting, subpixel LCD, colour emoji, a dual-format atlas with incremental
  uploads.

```rust
use paradox_text::mc::{McText, PackSet};

let mut mc = McText::new(16);
mc.load_packs(&PackSet::new(["/path/to/extracted/vanilla-fonts"]), false, false);
let font = mc.font_id("minecraft:default");
assert_eq!(mc.width(font, "Hello", false), Some(24.0));
```

How the port is done and checked: [docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md). Using it from
Java: [docs/INTEGRATION.md](../../docs/INTEGRATION.md).

## Tests

```bash
cargo test --release -p paradox-text
```

`tests/mc.rs` checks every vanilla rule on generated packs. Two suites need data that cannot live
in the repository and pass without doing anything when it is missing:

```bash
python3 tools/vanilla-font-pack.py /tmp/vanilla-fonts
```

```bash
PARADOX_TEST_VANILLA=/tmp/vanilla-fonts PARADOX_TEST_RP=<extracted server pack> cargo test --release -p paradox-text --test mc_packs -- --nocapture
```

The `TextEngine` suites (`integration`, `stress`) and `text_bench` are written against the
Paradox Sans UI font: point `PARADOX_TEST_FONTS` at a directory with `paradox-sans-*.ttf`.

## Benchmarks

```bash
PARADOX_TEST_VANILLA=/tmp/vanilla-fonts cargo bench -p paradox-text --bench mc_bench
```

| | |
|---|---|
| 74-glyph chat line with shadow, prepare | 1.19 us |
| same through the byte formats (decode, prepare, encode) | 1.56 us |
| 80 tab-list names with a pack badge | 25.8 us |
| load vanilla's fonts (128 000 glyphs incl. unifont) | 38 ms |

## License

MIT OR Apache-2.0.
