//! The ZIP and pack reader on any bytes, and the update check of one pack against another.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(pack) = mncf::pack::read_pack(data, None) {
        let check = mncf::update::check_pack(&pack, data, None);
        if let Some(new) = &check.file {
            let _ = mncf::update::pairs(&pack, new, None);
        }
    }
});
