<p align="center">
  <img src="docs/assets/icon.png" width="96" alt="Paradox Text">
</p>

<h1 align="center">Paradox Text</h1>

<p align="center">
  Minecraft text, pixel for pixel like vanilla, prepared by a Rust port of the game's own font pipeline.
</p>

<p align="center">
  <a href="https://github.com/Fix85/paradox-text/actions/workflows/build.yml"><img src="https://github.com/Fix85/paradox-text/actions/workflows/build.yml/badge.svg" alt="build"></a>
  <a href="https://github.com/Fix85/paradox-text/releases/latest"><img src="https://img.shields.io/github/v/release/Fix85/paradox-text?label=release" alt="release"></a>
  <img src="https://img.shields.io/badge/minecraft-26.2-62b47a" alt="Minecraft 26.2">
  <img src="https://img.shields.io/badge/loader-fabric-dbd0b4" alt="Fabric">
  <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue" alt="license">
</p>

---

Every frame, Minecraft prepares every string on screen again: a walk over the text components, a
font lookup per character, one object per glyph and one more per glyph to build its vertices. The
tab list, the scoreboard, chat and name tags repeat the same strings frame after frame.

Paradox Text answers `Font.prepareText` itself. Strings seen before come straight from a cache;
new ones are prepared in native code by a formula-for-formula port of vanilla 26.2, and the
result goes back to vanilla's own renderers as one render state per atlas page instead of one per
glyph. What reaches the screen is identical to vanilla, down to the pixel, including server
resource packs that build whole HUDs out of font glyphs.

<p align="center">
  <img src="docs/assets/vanilla-vs-paradox-text.png" alt="Vanilla on the left, Paradox Text on the right: 0 pixels differ">
  <br>
  <sub>Vanilla (left) and Paradox Text (right) on the 26.2 title screen. 0 pixels differ.</sub>
</p>

## Numbers

Measured on 26.2, Linux x86_64, both renderers in one game session, with a server HUD pack loaded:

| | vanilla | Paradox Text |
|---|---|---|
| Screenshot, test pack (icons, negative space, 64 px cells, bold, italic, underline, CJK, Greek) | reference | **0 of 921 600 pixels differ** |
| Screenshot, a large server HUD pack (77 fonts) | reference | **0 of 921 600 pixels differ** |
| 300-name tab list, prepare + render states + vertices, per string | 1.54 us | **1.06 us (1.45x)** |
| same with the server pack's fonts | 1.80 us | **1.16 us (1.54x)** |
| Render-state objects for 300 names | 4 960 | **300** |
| Vertices | 39 680 | 39 680 (identical) |
| A string never seen before, whole pipeline | 3.77 us | 3.85 us |

Text that repeats between frames, which is almost all of it, gets about 1.5x cheaper end to end.
A string seen for the first time costs about what it costs vanilla. Measure it on your own machine
with `stats=true` (see [Configuration](#configuration)).

## Install

1. Install [Fabric Loader](https://fabricmc.net/use/) for Minecraft **26.2**.
2. Download `paradox-text-<version>.jar` from [Releases](https://github.com/Fix85/paradox-text/releases/latest).
3. Put it in `.minecraft/mods`.

No Fabric API needed. The jar carries the native library for Windows, macOS and Linux on x86_64
and ARM64. If it cannot load on your machine, the game simply draws text the vanilla way and says
so in the log.

## Configuration

`config/paradox-text.properties` is created on first launch:

| Key | Default | |
|---|---|---|
| `enabled` | `true` | `false` hands all text back to vanilla (restart to apply). |
| `stats` | `false` | Logs a line of counters every ten seconds: strings prepared, cache hits, time per string. With `enabled=false` the same line times vanilla, so two runs compare directly. |

## What it does not touch

- Fonts of other mods, and the sign font that filters "fishy" characters: vanilla draws them.
- `ttf` glyphs (FreeType hinted): handed back to vanilla string by string.
- Hit tests for clickable chat (`includeEmpty`): they need vanilla's per-glyph areas.
- Text widths, line wrapping and bidi reordering: vanilla works them out, so layout never shifts.
  Its results for text that repeats are cached.

## For developers

Paradox Text is three layers, each usable on its own:

| | | |
|---|---|---|
| [`crates/paradox-text`](crates/paradox-text) | Rust | The engine: vanilla's font pipeline (`mc`) and a browser-grade UI text engine. Pure Rust, no `unsafe`. |
| [`crates/paradox-text-jni`](crates/paradox-text-jni) | Rust | JNI entry points as an `rlib`: link them into your own native library, or load [`paradox-text-native`](crates/paradox-text-native). |
| [`java/`](java) | Java | The game side: font mirroring, caches, mixins, and a two-method `ParadoxTextHost` interface. |
| [`mod/`](mod) | Java | The Fabric mod: a host that loads the bundled native library. |

Embedding it in your own client or mod, and keeping it up to date, is described in
**[docs/INTEGRATION.md](docs/INTEGRATION.md)**. How the port works and where the time goes is in
**[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)**.

### Build

Rust 1.85+, JDK 25.

```bash
cargo test --release --workspace
```

```bash
./gradlew build
```

The jar lands in `build/libs/` with the native library for your platform. `./gradlew runClient`
starts the game with the mod, loading the library straight from `target/release`, so a Rust change
needs only `cargo build --release -p paradox-text-native` and a restart.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT)
at your option. Contributions are accepted under the same terms.

Paradox Text is part of [Paradox Client](https://paradoxclient.com), where it draws every string of
the game. Not affiliated with Mojang or Microsoft.
