# Integration

Three ways to use Paradox Text, from least to most work:

1. [Next to your mod](#1-next-to-your-mod): players install the jar, or you bundle it.
2. [Inside your client or mod](#2-inside-your-client-or-mod): you vendor the sources and own the native library.
3. [Rust only](#3-rust-only): the engine as a crate, no Minecraft.

Whichever you pick, [Updating](#updating) is one command.

## 1. Next to your mod

The release jar is a complete Fabric mod with natives for all platforms. Recommend it in your
`fabric.mod.json`, and players who install it get faster text in your screens too:

```json
"recommends": { "paradox-text": "*" }
```

Nothing else to do: it installs its own host and loads its own library. Your code never calls it;
it works on `Font.prepareText`, which your screens already go through.

## 2. Inside your client or mod

For a client that already ships a native library, or wants Paradox Text under its own mod id.
Paradox Client works this way.

### Vendor the repository

`git subtree` keeps a plain copy in your tree (no submodule to init, builds work offline) and still
pulls upstream changes:

```bash
git remote add paradox-text https://github.com/Fix85/paradox-text.git
```

```bash
git subtree add --prefix=paradox-text paradox-text v0.3.0 --squash
```

### Java

Add the library to your source set:

```groovy
sourceSets.main {
	java.srcDir 'paradox-text/java/src/main/java'
	resources.srcDir 'paradox-text/java/src/main/resources'
}
```

Register its mixins. The simplest way is its own config, in `fabric.mod.json`:

```json
"mixins": ["your.mixins.json", "paradox-text.mixins.json"]
```

If your build only allows one mixin config, list the classes of `com.paradox.mixin.text` in yours
instead, and add a test that compares your list with `paradox-text.mixins.json`, so a mixin added
upstream is never silently missing.

Then give it a host, once, early (a mod initializer):

```java
ParadoxText.install(new ParadoxTextHost() {
	@Override
	public boolean loadNatives() {
		return MyNatives.load(); // true once the JNI symbols are callable
	}

	@Override
	public void upload(GpuTexture texture, NativeImage pixels, int x, int y, int w, int h) {
		// Copy the rectangle (x, y, w, h) of pixels into texture, the way your Minecraft version does.
		// mod/src/main/java/com/paradox/text/mod/ModHost.java has the 26.2 version.
	}
});
```

Without a host, or if `loadNatives` fails, every string stays vanilla.

### Native code

**Your own Rust library.** Link the JNI entry points into it:

```toml
[dependencies]
paradox-text-jni = { path = "../paradox-text/crates/paradox-text-jni" }
```

```rust
// anywhere in the crate, once
extern crate paradox_text_jni as _;
```

The `Java_com_paradox_text_ParadoxTextNative_*` symbols are then exported from your `cdylib` next
to your own, and `loadNatives` only needs to answer whether your library is loaded. Check with
`nm -D --defined-only lib<yours>.so | grep -c Java_com_paradox_text` (18 symbols in 0.3.0, 19 since `prepareAt`).

**No library of your own.** Build `libparadox_text` for each platform you ship and load it:

```bash
cargo build --release -p paradox-text-native
```

`mod/src/main/java/com/paradox/text/mod/ModHost.java` shows how the mod unpacks it from the jar.

### Obfuscation

JNI finds functions by class and method name. If you obfuscate, keep
`com.paradox.text.ParadoxTextNative` and its `native` methods as they are.

### Versions

`ParadoxText.VERSION` and the native library's `nativeVersion()` must agree on major and minor.
On a mismatch the game logs it and draws text the vanilla way, so a stale native library never
reads a byte layout it does not know. Update the Java and Rust sides together, which a subtree
pull does anyway.

## 3. Rust only

```toml
[dependencies]
paradox-text = { git = "https://github.com/Fix85/paradox-text", tag = "v0.3.0" }
```

See [crates/paradox-text](../crates/paradox-text/README.md).

## Updating

Pull a release (or `main`) into the vendored copy:

```bash
git subtree pull --prefix=paradox-text paradox-text v0.3.1 --squash
```

That is one squashed commit with the whole upstream diff. It merges cleanly as long as the
vendored directory is not edited by hand: keep everything specific to your game (the host, natives
loading, build wiring) outside `paradox-text/`.

A fix made in your tree that belongs upstream goes back as a branch and a pull request:

```bash
git subtree push --prefix=paradox-text paradox-text fix/short-name
```

[CHANGELOG.md](../CHANGELOG.md) says what changed between releases and whether the host contract
moved.
