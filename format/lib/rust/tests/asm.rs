//! The `asm` fields come from the caller's disassembler (Options::disasm), only with `asm` on and only for code.

use mncf::convert::{self, Options, PatchSource, Source};
use mncf::module::module_from_bytes;

/// Made-up instructions: the bytes in hex and where they are, so the test sees what reached the disassembler.
fn fake(bytes: &[u8], at: u64) -> Option<String> {
    let hex: String = bytes.iter().map(|b| format!("{:02X}", b)).collect();
    Some(format!("{} at {:X}", hex, at))
}

/// 4 KiB of bytes that do not repeat, so every place has a unique pattern.
fn image() -> Vec<u8> {
    let mut x: u32 = 0x1234_5678;
    (0..0x1000)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect()
}

fn atmosphere(options: &Options) -> String {
    let module = module_from_bytes(&image()).unwrap();
    let src = Source {
        build_id: "0123456789ABCDEF".into(),
        text: "[Nop the check]\n04000000 00000100 D503201F\n".into(),
        version: Some("1.0.0".into()),
        module: Some(module),
        build_key: None,
    };
    convert::from_atmosphere(&[src], options).unwrap().text
}

#[test]
fn atmosphere_patches_get_asm_from_the_callers_disassembler() {
    let mut options = Options::new("0100000000ABC000");
    options.disasm = Some(fake);
    let text = atmosphere(&options);
    let expect: String = image()[0x100..0x104].iter().map(|b| format!("{:02X}", b)).collect();
    let line = format!("asm = {{ expect = \"{} at 100\", bytes = \"1F2003D5 at 100\" }}", expect);
    assert!(text.contains(&line), "{}", text);
    assert!(mncf::load(text.as_bytes(), None).is_ok());

    options.asm = false;
    assert!(!atmosphere(&options).contains("asm ="));
    options.asm = true;
    options.disasm = None;
    assert!(!atmosphere(&options).contains("asm ="));
}

#[test]
fn patch_files_get_asm_too() {
    let mut options = Options::new("0100000000ABC000");
    options.disasm = Some(fake);
    let src = PatchSource {
        // offsets count from the start of the NSO file, 0x100 before the image
        data: b"@nsobid-0123456789ABCDEF\n@enabled\n00000300 1F2003D5\n@stop\n".to_vec(),
        module: Some(module_from_bytes(&image()).unwrap()),
        file_name: Some("0123456789ABCDEF.pchtxt".into()),
        set_name: Some("Made up".into()),
        module_name: "main".into(),
        build_id: None,
        version: None,
        build_key: None,
    };
    let text = convert::from_patches(&[src], &options).unwrap().text;
    assert!(text.contains("bytes = \"1F2003D5 at 200\" }"), "{}", text);
}
