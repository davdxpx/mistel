//! Build script for embedding Mistel's Windows multi-resolution icon and version resource.

fn main() {
    #[cfg(target_os = "windows")]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        windows::embed_icon_and_version();
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use std::path::PathBuf;

    const SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];

    pub fn embed_icon_and_version() {
        let svg_path = PathBuf::from("../packaging/icons/mistel-icon.svg");
        println!("cargo:rerun-if-changed={}", svg_path.display());
        println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");

        let svg_bytes = std::fs::read(&svg_path).expect("read mistel-icon.svg");
        let tree = resvg::usvg::Tree::from_data(&svg_bytes, &resvg::usvg::Options::default())
            .expect("parse mistel-icon.svg");

        let mut png_frames: Vec<(u32, Vec<u8>)> = Vec::with_capacity(SIZES.len());
        let src = tree.size();
        for &sz in SIZES {
            let mut pixmap = resvg::tiny_skia::Pixmap::new(sz, sz).expect("allocate icon pixmap");
            let tx = resvg::tiny_skia::Transform::from_scale(
                sz as f32 / src.width(),
                sz as f32 / src.height(),
            );
            resvg::render(&tree, tx, &mut pixmap.as_mut());
            let png = pixmap.encode_png().expect("encode icon PNG frame");
            png_frames.push((sz, png));
        }

        let ico_bytes = build_ico(&png_frames);
        let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR set"));
        let ico_path = out_dir.join("mistel.ico");
        std::fs::write(&ico_path, ico_bytes).expect("write mistel.ico");

        let ver = env!("CARGO_PKG_VERSION");
        let ver_quad = version_quad(ver);
        let rc = format!(
            "1 ICON \"mistel.ico\"\n\
             1 VERSIONINFO\n\
             FILEVERSION {ver_quad}\n\
             PRODUCTVERSION {ver_quad}\n\
             FILEOS 0x40004\n\
             FILETYPE 0x1\n\
             BEGIN\n\
               BLOCK \"StringFileInfo\"\n\
               BEGIN\n\
                 BLOCK \"040904B0\"\n\
                 BEGIN\n\
                   VALUE \"CompanyName\", \"David (davdxpx)\"\n\
                   VALUE \"FileDescription\", \"Mistel Native Workbench\"\n\
                   VALUE \"FileVersion\", \"{ver}\"\n\
                   VALUE \"InternalName\", \"mistel-app\"\n\
                   VALUE \"OriginalFilename\", \"mistel-app.exe\"\n\
                   VALUE \"ProductName\", \"Mistel\"\n\
                   VALUE \"ProductVersion\", \"{ver}\"\n\
                 END\n\
               END\n\
               BLOCK \"VarFileInfo\"\n\
               BEGIN\n\
                 VALUE \"Translation\", 0x0409, 1200\n\
               END\n\
             END\n"
        );
        let rc_path = out_dir.join("mistel.rc");
        std::fs::write(&rc_path, rc).expect("write mistel.rc");

        embed_resource::compile(&rc_path, embed_resource::ParamsIncludeDirs([&out_dir]))
            .manifest_required()
            .expect("embed Windows icon and version resources");
    }

    fn version_quad(ver: &str) -> String {
        let base = ver.split('-').next().unwrap_or(ver);
        let mut nums = [0u16; 3];
        for (idx, part) in base.split('.').take(3).enumerate() {
            nums[idx] = part.parse().unwrap_or(0);
        }
        format!("{},{},{},0", nums[0], nums[1], nums[2])
    }

    fn build_ico(frames: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let count = frames.len() as u16;
        let mut out = Vec::new();
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());

        let mut offset = 6u32 + (frames.len() as u32) * 16;
        for (sz, png) in frames {
            let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
            out.push(dim);
            out.push(dim);
            out.push(0);
            out.push(0);
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&32u16.to_le_bytes());
            out.extend_from_slice(&(png.len() as u32).to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            offset += png.len() as u32;
        }
        for (_, png) in frames {
            out.extend_from_slice(png);
        }
        out
    }
}
