//! Made-up files for the tests: a game, two builds of its main module, and a cheat file for the first.

#![allow(dead_code)]

use std::path::PathBuf;

pub const GAME_ID: &str = "0100000000ABC000";
pub const BUILD_A: &str = "0123456789ABCDEF";
pub const BUILD_B: &str = "FEDCBA9876543210";

/// The code of the made-up main: no-ops, with `str w8, [x19, #0x10]; bl` at 0x10.
pub fn code() -> Vec<u8> {
    let mut text: Vec<u8> = [0x1F, 0x20, 0x03, 0xD5].repeat(0x40);
    text[0x10..0x18].copy_from_slice(&[0x68, 0x12, 0x00, 0xB9, 0x40, 0x00, 0x00, 0x94]);
    text
}

/// An NSO file with uncompressed segments at page-aligned memory offsets.
pub fn nso(text: &[u8], build_id: &str) -> Vec<u8> {
    let page = |n: usize| (n + 0xFFF) & !0xFFF;
    let (ro, data) = (vec![1u8; 0x10], vec![2u8; 0x10]);
    let mems = [0, page(text.len()), page(text.len()) + page(ro.len())];
    let mut head = vec![0u8; 0x100];
    head[..4].copy_from_slice(b"NSO0");
    let mut pos = 0x100u32;
    for (i, (mem, seg)) in mems.iter().zip([text, &ro[..], &data[..]]).enumerate() {
        let at = 0x10 + 0x10 * i;
        head[at..at + 4].copy_from_slice(&pos.to_le_bytes());
        head[at + 4..at + 8].copy_from_slice(&(*mem as u32).to_le_bytes());
        head[at + 8..at + 12].copy_from_slice(&(seg.len() as u32).to_le_bytes());
        pos += seg.len() as u32;
    }
    for (k, b) in (0..build_id.len()).step_by(2).enumerate() {
        head[0x40 + k] = u8::from_str_radix(&build_id[b..b + 2], 16).unwrap();
    }
    [head, text.to_vec(), ro, data].concat()
}

pub fn file() -> String {
    format!(
        r#"format = "mncf/1"
name = "Library example"
extensions = {{ optional = ["raw/1"] }}

[game]
platform = "switch"
id = "{GAME_ID}"
name = "Made-up game"

[builds."1.0.0"]
modules = {{ main = "{BUILD_A}" }}

[[cheat]]
id = "money"
name = "Money"

  [[cheat.patch]]
  at = {{ module = "main", offsets = {{ "1.0.0" = 0x10 }} }}
  expect = "68 12 00 B9"
  bytes = "69 12 00 B9"

[[cheat]]
id = "by-pattern"
name = "By pattern"

  [[cheat.patch]]
  at = {{ module = "main", find = "68 12 00 B9 40 00 00 94" }}
  expect = "68 12 00 B9"
  bytes = "69 12 00 B9"

[[cheat]]
id = "raw-only"
name = "Raw only"

  [[cheat.raw]]
  syntax = "atmosphere"
  build = "1.0.0"
  code = "04000000 00000010 B9001269"
"#
    )
}

/// A new, empty folder of its own.
pub fn folder(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!(
        "mistel-core-{}-{}-{}",
        name,
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
