//! The converters on any text and bytes: Atmosphère cheat files and patch files to .mncf, whose text must load,
//! and the file back to Atmosphère.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mncf::convert::{self, Options, PatchSource, Source};

fuzz_target!(|data: &[u8]| {
    let options = Options::new("0100000000ABC000");
    if let Ok(text) = std::str::from_utf8(data) {
        let src = Source {
            build_id: "0123456789ABCDEF".into(),
            text: text.into(),
            version: None,
            module: None,
            build_key: None,
        };
        if let Ok(conv) = convert::from_atmosphere(&[src], &options) {
            let f = mncf::load(conv.text.as_bytes(), None).expect("the converted text loads");
            let _ =
                convert::to_atmosphere(&f, "0123456789ABCDEF", None, "core", None, None, &convert::ATMOSPHERE_LIMITS);
        }
    }
    let module = mncf::module::module_from_bytes(&[0u8; 0x400]).unwrap();
    let src = PatchSource {
        data: data.to_vec(),
        module: Some(module),
        file_name: Some("0123456789ABCDEF.ips".into()),
        set_name: None,
        module_name: "main".into(),
        build_id: None,
        version: None,
        build_key: None,
    };
    if let Ok(conv) = convert::from_patches(&[src], &options) {
        mncf::load(conv.text.as_bytes(), None).expect("the converted text loads");
    }
});
