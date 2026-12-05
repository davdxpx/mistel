//! The TOML reader on any text: it parses or refuses, and never nests deeper than the spec allows.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = mncf::toml::parse(text);
        let _ = mncf::parse_toml(text);
    }
});
