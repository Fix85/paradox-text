# Changelog

Versions follow [SemVer](https://semver.org). The Java classes and the native library must agree
on major and minor; a change to the `ParadoxTextHost` contract or to the byte layouts between them
bumps the minor version (major from 1.0 on).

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
