//! The NSO reader and its LZ4 decoder on any bytes, and a pattern for a place in what they give.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = mncf::lz4::decompress(data, data.len().saturating_mul(4).min(1 << 20));
    let mut nso = b"NSO0".to_vec();
    nso.extend_from_slice(data);
    for bytes in [data, &nso[..]] {
        if let Ok(m) = mncf::module::module_from_bytes(bytes) {
            if !m.image.is_empty() && m.image.len() < 1 << 16 {
                let _ = mncf::pattern::make_pattern(&m, m.image.len() / 2, 4, 64, 1000);
            }
        }
    }
});
