# Java library for `.pnk`

A zero-dependency, MIT-licensed Java 8 and Android API 33 reader and verifier for Peanuts Native Kit archives (`pnk/1`), matching the specification in [`../../spec/pnk-1.md`](../../spec/pnk-1.md) and the Rust implementation in [`../pnk-rust/`](../pnk-rust/).

What it checks and exposes:

- **Strict container reader (`PnkArchive`):** reads untrusted `.pnk` ZIP bytes in memory, requires uncompressed `kit.toml` at offset `0` and uncompressed `kit.sig` second when present, accepts Store (`0`) and Deflate (`8`) only, rejects encrypted entries, multi-disk archives, overlapping ranges, duplicate names, path traversal, forbidden game or key extensions, and enforces the 64 MiB archive, 256 MiB unpacked, 16 MiB manifest/TSV, and 4096 entry limits.
- **Manifest and compatibility parsers (`KitManifest`, `CompatReport`):** validates `kit.toml` (`pnk/1`), `compat.toml` (`pnk-compat/1`), `profile/anchors.toml` (`pnk-anchors/1`), `display/screen.toml` (`pnk-display/1`), and `content/*.toml` (`mistel-content-patch/1`).
- **Typed patch operations (`PatchSet`, `PatchOp`, `RawCut`):** validates all 11 `patch-ops/1` operations and gated `[[raw_cut]]` entries, rejecting any payload that exceeds declared `[capabilities]`.
- **Three-tier trust and signatures (`TrustEvaluator`, `TrustList`, `TrustPolicy`):** verifies Ed25519 signature lines in `kit.sig` over `SHA-256(kit.toml)` in plain Java (RFC 8032 with strict canonical checks), classifies kits into `OFFICIAL`, `TRUSTED_CREATOR`, or `LOCAL_UNSIGNED`, and rejects invalid or revoked signatures.
- **Canonical module digests (`PnkArchive.moduleDigests`):** computes per-module SHA-256 digests in UTF-8 byte path order and rejects tampered, missing, or unlisted module files.
- **Multi-version build resolution (`BuildResolver`):** resolves `base`, `base+<dir>`, `standalone:<dir>`, and unlisted build fallback for a dumped `main` build ID.
- **Granular update diff (`UpdateDiff`):** computes the minimal `UpdateImpact` (`NONE < META < PLAY < CONTENT < SHADERS < CODE`) and changed modules between two manifests.

## Build and test

```sh
sh build.sh
```

`build.sh` requires JDK 9 or newer (from `JAVA_HOME` or `PATH`). It compiles the library for Java 8, compiles the tests, and runs the test suite without Gradle or external test jars.

To verify Android API 33 compatibility and dexing:

```sh
ANDROID_JAR=<sdk>/platforms/android-33/android.jar D8=<sdk>/build-tools/<version>/d8 sh build.sh
```

Gradle (`settings.gradle` and `build.gradle`, no wrapper) is also supported via `gradle check`.

## Using it in an Android app

The library targets Java 8 and Android API 26+, and is verified against Android API 33 (`android.jar` and `d8 --min-api 33`). Include this folder in the app's `settings.gradle`:

```groovy
includeBuild('../mistel/format/lib/pnk-java')
```

and depend on it in the app module:

```groovy
dependencies {
    implementation 'io.github.davdxpx.mistel:pnk'
}
```

Alternatively, copy `src/main/java/io/github/davdxpx/mistel/pnk/` directly into the app source tree; the package is self-contained and has no external dependencies or class collisions with `io.github.davdxpx.mistel.mncf`.

## Quick example

```java
TrustList official = TrustList.fromToml(officialKeysToml);
TrustList trusted = TrustList.fromToml(userKeysToml);
TrustPolicy policy = TrustPolicy.of(official, trusted);

PnkKit kit = PnkKit.load(pnkBytes, policy); // throws PnkException with code()
TrustTier tier = kit.verification().tier();
BuildResolver.ResolvedBuild build = kit.resolveBuild(dumpedMainBuildId);
UpdateImpact impact = UpdateDiff.diffImpact(oldManifest, kit.manifest());
```

All public result types are immutable. The library performs signature verification only; kits are signed offline.
