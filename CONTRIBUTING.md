# Contributing

Bug reports and pull requests are welcome.

## Reporting a difference from vanilla

The promise of this project is that text looks exactly like vanilla. If it does not, the most
useful report has:

- the Minecraft version and the resource pack (or server) where it shows;
- two screenshots of the same screen, one with `enabled=false` in
  `config/paradox-text.properties` and one with `enabled=true`;
- the output of `python3 tools/compare-shots.py vanilla.png paradox.png`.

## Changing the engine

Vanilla's rules live in `crates/paradox-text/src/mc/`, each next to the vanilla class it ports.
A change there needs a test in `crates/paradox-text/tests/mc.rs` that pins the vanilla behaviour
on a generated pack, and a check in the game: the same screen with `enabled=false` and `true`,
compared with `tools/compare-shots.py`.

```bash
cargo test --release --workspace
cargo clippy --release --workspace --all-targets
./gradlew build
```

Please do not run `cargo fmt` over the whole workspace in a feature change: the code is not
formatted with rustfmt's defaults, and a reformat buries the real diff.

## Changing the Java side or the native boundary

A change to `ParadoxTextHost` or to the byte layouts in `mc::prepare::wire` breaks embedders:
bump the minor version in `crates/*/Cargo.toml`, `ParadoxText.VERSION` and `gradle.properties`
together, and say what moved in `CHANGELOG.md`.

## License

By contributing you agree that your work is licensed under MIT OR Apache-2.0, like the rest of
the project.
