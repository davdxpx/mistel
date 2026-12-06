# mncf: the Rust library

Reads, writes and converts `.mncf` files as [the spec](../../spec/mncf-1.md) says, with the same results as the [Python library](../python/), case for case:

- **Read:** parse and check a file, identify the build that runs, resolve every location, and give each cheat its state, its reason and the bytes a runtime writes. Signatures, trust lists and `.mncp` packs too.
- **Run:** the pass engine (spec, section 11.5): what the player does and the guest memory of each pass in, the patches, restores, hooks and writes of the pass out.
- **Update:** whether a file or pack is a new version of the one a runtime holds, the change entries to show, and what the player set, moved over (section 17).
- **Write:** any file in the fixed layout of the Python writer.
- **Convert:** Atmosphère cheat files and IPS, IPS32 and IPSwitch patch files to `.mncf`, and `.mncf` back to Atmosphère for one build or several files at once (section 15).
- **C interface:** a static or shared library with a header, [`include/mncf.h`](include/mncf.h), for emulators, recompilations and the Mistel Builder.

Every reader takes untrusted bytes and is written for it: no `unsafe` outside the C interface ([`src/ffi.rs`](src/ffi.rs)), the limits of the spec (16 MiB a file or pack entry, 4,096 entries and 256 MiB a pack, 128 levels of nesting) checked before anything large is allocated, and fuzz targets for the TOML, ZIP and NSO/LZ4 readers, the file reader and the converters. Under the MIT License, like everything in [`format/`](../../).

Rust 1.85 or later. TOML 1.0, ZIP, LZ4, base64 and the patch formats are read by the library itself, as the Python and C libraries read them; four crates do the rest: `sha2` and `ed25519-dalek` for SHA-256 and Ed25519, `miniz_oxide` for deflated pack entries, `regex` for the converter's patterns.

## Read and run

```rust
use std::sync::Arc;

let f = mncf::load(&data, Some(&trust))?;              // MncfError { code, message } for Appendix D
let mut rt = mncf::Runtime::new("switch");
rt.modules.push(("main".into(), mncf::Module::new(Some("A1B2C3D4E5F60718"), base, Some(Arc::new(image)), None,
                                                  Some(vec![("code".into(), (0, text_end))]))));
rt.regions.push(("heap".into(), (heap_base, heap_size)));
rt.memory = Some(Box::new(read_guest_memory));          // (address, size) -> Option<Vec<u8>>
let ev = mncf::evaluate(&f, &rt, &mncf::Choices::default());
for c in &ev.cheats {
    println!("{} {} {}", c.id, c.state, c.reason);
}

let mut eng = mncf::Engine::new(Arc::new(f), rt, &mncf::Choices::default(), 60.0)?;
eng.switch("money", true)?;
let pass = eng.tick(None, None);                         // pass.changes: code changes first, then writes
let restore = eng.stop();
```

The parts are the Python library's, under the same names: `mncf::pack::read_pack`, `mncf::update::{check, check_pack, since, marks, carry, pairs}`, `mncf::write::write_file`, `mncf::signature::{read_trust_list, sign_line}`.

## Convert

```rust
use mncf::convert::{from_atmosphere, to_atmosphere, Options, Source, ATMOSPHERE_LIMITS};

let module = mncf::module::module_from_bytes(&nso)?;    // an NSO file (LZ4 segments or not), or a plain image
let conv = from_atmosphere(&[Source { build_id, text, version: Some("1.0.2".into()), module: Some(module),
                                      build_key: None }], &Options::new("0100000000ABC000"))?;
std::fs::write("cheats.mncf", &conv.text)?;              // conv.report says what became of each cheat
let (name, text, report) = to_atmosphere(&file, "1.0.2", None, "raw", None, None, &ATMOSPHERE_LIMITS)?;
```

`from_patches` takes `PatchSource`s of IPS, IPS32 and IPSwitch files with their modules, `to_atmosphere_merged` writes several files into one Atmosphère file for each build. The Python converter fills the `asm` fields of patches where Capstone is installed; this one fills them with the caller's disassembler where `Options::disasm` gives one, and leaves them out otherwise, as the Python one does without Capstone. Without it, its text is the Python converter's with `asm=False`.

## The C interface

```sh
cargo build --release                                    # target/release/libmncf.a, libmncf.so (mncf.lib, mncf.dll)
```

[`include/mncf.h`](include/mncf.h) is generated from `src/ffi.rs` with cbindgen (`cbindgen --config cbindgen.toml --output include/mncf.h`). Its reading part has the names, structures and meaning of the [C library's](../c/) `mncf.h`, so a host can link either library: `mncf_load`, `mncf_trust_*`, `mncf_runtime_init`, `mncf_evaluate`, the `mncf_engine_*` functions and the numbers, errors and name functions that go with them. File details (`mncf_file_info_of`), packs and updates are only in the C library so far. Functions the C library does not have:

| Function | What |
|---|---|
| `mncf_file_cheat_count`, `mncf_file_cheat_id`, `mncf_file_cheat_name` | The cheats of a loaded file |
| `mncf_write` | A loaded file as text, in the writer's layout |
| `mncf_convert_atmosphere`, `mncf_convert_patches` | Atmosphère cheat files or patch files, with their modules' bytes, to `.mncf` text |
| `mncf_to_atmosphere` | One build of a loaded file as an Atmosphère cheat file |
| `mncf_sign_line` | The signature line for a file's bytes and a secret key, for signing offline |

Strings the library returns to the caller are freed with `mncf_string_free`. A runtime's modules, regions and lists are copied when an evaluation or an engine is made; its reader is called until the engine is freed. [`tests/c_abi.c`](tests/c_abi.c) uses the interface as a C host does.

## Tests

```sh
cargo test                                               # unit tests, and broken inputs through every reader
cargo build --example conformance
python tests/compare_dump.py target/debug/examples/conformance
```

`compare_dump.py` runs the [conformance suite](../../tests/) through the Python library and through this one's runner (`examples/conformance.rs`) and compares their `--dump` output byte for byte, every case included: files, packs, conversions, passes and updates. As the Python runner checks each result against the case's `[expect]` table, the same dump means the same results.

The fuzz targets in [`fuzz/`](fuzz/) run with cargo-fuzz on nightly Rust:

```sh
cargo +nightly fuzz run toml      # also zip, nso, load and convert
```

| Target | What it reads |
|---|---|
| `toml` | Any text, as TOML 1.0 |
| `zip` | Any bytes, as a pack, and as a new version of it |
| `nso` | Any bytes, as an LZ4 block and as an NSO file, and a pattern for a place in the image it gives |
| `load` | Any bytes, as an `.mncf` file: evaluated in a runtime, run for a few passes, written, and the written text loaded again |
| `convert` | Any bytes, as an Atmosphère cheat file and as a patch file, converted, loaded, and written back to Atmosphère |

An NSO file whose segments claim more than 1 GiB is refused before anything is allocated; the Python library has no such bound.
