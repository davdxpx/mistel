//! Read-only inspector for local Switch dump folders.
//!
//! Scans `exefs/` code modules (NSO0 headers and Build IDs at offset `0x40`) and summarizes `romfs/` file counts
//! and engine markers without modifying files or reading/requesting console keys.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{io_error, Error, Result};

const NSO_HEADER_LEN: usize = 0x100;
const MAX_MODULES: usize = 64;
const MAX_ROMFS_DEPTH: usize = 12;
const MAX_ROMFS_FILES: usize = 200_000;
const MAX_ROMFS_ENTRIES: usize = 2_000_000;
const MAX_SAMPLE_FILES: usize = 20;

const KNOWN_MODULE_ORDER: [&str; 12] = [
    "rtld", "main", "subsdk0", "subsdk1", "subsdk2", "subsdk3", "subsdk4", "subsdk5", "subsdk6", "subsdk7", "subsdk8",
    "sdk",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DumpModuleInfo {
    pub name: String,
    pub size: u64,
    pub is_nso: bool,
    pub header_valid: bool,
    pub uncompressed: bool,
    pub flags: Option<u32>,
    /// First 8 bytes (16 uppercase hex digits) of the NSO0 Build ID, as used in `.mncf` files.
    pub build_id_short: Option<String>,
    /// First 16 bytes (32 uppercase hex digits) of the NSO0 Build ID, as used in `.pnk` build tables.
    pub build_id_16: Option<String>,
    /// Full 32-byte (64 uppercase hex digits) NSO0 Build ID field at offset `0x40..0x60`.
    pub build_id_32: Option<String>,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RomfsSummary {
    pub present: bool,
    pub file_count: usize,
    pub dir_count: usize,
    pub total_bytes: u64,
    pub truncated: bool,
    pub engine_hint: Option<String>,
    pub markers: Vec<String>,
    pub sample_files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DumpReport {
    pub path: PathBuf,
    pub title_id: Option<String>,
    pub main_build_id_short: Option<String>,
    pub main_build_id_16: Option<String>,
    pub main_build_id_32: Option<String>,
    pub exefs_present: bool,
    pub modules: Vec<DumpModuleInfo>,
    pub romfs: RomfsSummary,
    pub warnings: Vec<String>,
}

fn is_title_id(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()) && s.starts_with("01")
}

fn detect_title_id(dir: &Path) -> Option<String> {
    for ancestor in dir.ancestors() {
        let Some(name) = ancestor.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_title_id(name) {
            return Some(name.to_uppercase());
        }
        for part in name.split(|c: char| !c.is_ascii_alphanumeric()) {
            if is_title_id(part) {
                return Some(part.to_uppercase());
            }
        }
    }
    None
}

fn u32_le(buf: &[u8], off: usize) -> u64 {
    u32::from_le_bytes(buf[off..off + 4].try_into().expect("4 bytes")) as u64
}

fn hex_upper(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02X}", b)).collect()
}

fn inspect_module(name: String, path: &Path, size: u64) -> DumpModuleInfo {
    let mut info = DumpModuleInfo {
        name,
        size,
        is_nso: false,
        header_valid: false,
        uncompressed: false,
        flags: None,
        build_id_short: None,
        build_id_16: None,
        build_id_32: None,
        issues: Vec::new(),
    };

    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) => {
            info.issues.push(format!("cannot open module: {e}"));
            return info;
        }
    };

    if size < NSO_HEADER_LEN as u64 {
        info.issues.push(format!("file is smaller than 0x{NSO_HEADER_LEN:X}-byte NSO0 header"));
        return info;
    }

    let mut head = [0u8; NSO_HEADER_LEN];
    if let Err(e) = file.read_exact(&mut head) {
        info.issues.push(format!("failed to read NSO0 header: {e}"));
        return info;
    }

    if &head[..4] != b"NSO0" {
        info.issues.push("missing NSO0 magic".to_string());
        return info;
    }
    info.is_nso = true;

    let flags = u32_le(&head, 0x0C) as u32;
    info.flags = Some(flags);
    info.uncompressed = (flags & 0b111) == 0;

    let mut header_ok = true;
    let mut mem_offsets = [0u64; 3];
    for (i, seg_off) in [0x10usize, 0x20, 0x30].into_iter().enumerate() {
        let file_off = u32_le(&head, seg_off);
        let mem_off = u32_le(&head, seg_off + 4);
        let seg_size = u32_le(&head, seg_off + 8);
        let packed = u32_le(&head, 0x60 + 4 * i);
        let compressed = (flags & (1 << i)) != 0;
        let stored = if compressed { packed } else { seg_size };
        mem_offsets[i] = mem_off;

        if seg_size > mncf::module::MAX_IMAGE as u64 {
            info.issues.push(format!("segment {i} exceeds maximum image size"));
            header_ok = false;
        }
        if file_off.saturating_add(stored) > size {
            info.issues.push(format!("segment {i} extends past end of file"));
            header_ok = false;
        }
    }

    if !(mem_offsets[0] <= mem_offsets[1] && mem_offsets[1] <= mem_offsets[2]) {
        info.issues.push("segment memory offsets are not ordered (text <= rodata <= data)".to_string());
        header_ok = false;
    }

    let build_raw = &head[0x40..0x60];
    if build_raw.iter().any(|&b| b != 0) {
        info.build_id_short = Some(hex_upper(&build_raw[..8]));
        info.build_id_16 = Some(hex_upper(&build_raw[..16]));
        info.build_id_32 = Some(hex_upper(build_raw));
    } else {
        info.issues.push("NSO0 build ID at offset 0x40 is all zeros".to_string());
    }

    info.header_valid = header_ok;
    info
}

fn module_sort_key(name: &str) -> (usize, String) {
    let idx = KNOWN_MODULE_ORDER.iter().position(|&known| known == name).unwrap_or(KNOWN_MODULE_ORDER.len());
    (idx, name.to_string())
}

fn scan_exefs(dir: &Path, warnings: &mut Vec<String>) -> (bool, Vec<DumpModuleInfo>) {
    let exefs_dir = if dir.join("exefs").is_dir() {
        dir.join("exefs")
    } else if dir.join("main").is_file() {
        dir.to_path_buf()
    } else {
        return (false, Vec::new());
    };

    let rd = match std::fs::read_dir(&exefs_dir) {
        Ok(r) => r,
        Err(e) => {
            warnings.push(format!("cannot read exefs directory {}: {e}", exefs_dir.display()));
            return (true, Vec::new());
        }
    };

    let mut files = Vec::new();
    for entry in rd.filter_map(|e| e.ok()) {
        let p = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Some(name) = p.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
            continue;
        };
        // Never touch key files if any happen to sit in an adjacent directory.
        if name.ends_with(".keys") || name.ends_with(".key") || name == "main.npdm" {
            continue;
        }
        files.push((name, p, meta.len()));
    }

    files.sort_by_key(|a| module_sort_key(&a.0));
    if files.len() > MAX_MODULES {
        warnings.push(format!("more than {MAX_MODULES} files in exefs; extra entries skipped"));
        files.truncate(MAX_MODULES);
    }

    let modules = files.into_iter().map(|(name, p, size)| inspect_module(name, &p, size)).collect();
    (true, modules)
}

fn record_romfs_marker(rel: &str, markers: &mut BTreeSet<String>) {
    let lower = rel.to_ascii_lowercase();
    if lower.ends_with(".pak") || lower.contains("/content/paks/") {
        markers.insert("ue-pak".to_string());
    }
    if lower.ends_with("globalgamemanagers") || lower.contains("/managed/") {
        markers.insert("unity-data".to_string());
    }
    if lower.ends_with(".msbt") || lower.ends_with(".byml") || lower.ends_with(".bfsar") {
        markers.insert("nintendo-assets".to_string());
    }
    if lower.ends_with(".szs") || lower.ends_with(".zs") {
        markers.insert("compressed-archive".to_string());
    }
    if lower.ends_with(".bflyt") || lower.contains("/layout/") {
        markers.insert("nintendo-blyt".to_string());
    }
}

fn scan_romfs(dir: &Path, warnings: &mut Vec<String>) -> RomfsSummary {
    let romfs_dir = dir.join("romfs");
    if !romfs_dir.is_dir() {
        return RomfsSummary::default();
    }

    let mut summary = RomfsSummary { present: true, ..RomfsSummary::default() };
    let mut marker_set = BTreeSet::new();
    let mut entries = 0usize;
    let mut stack = vec![(romfs_dir.clone(), 0usize)];

    while let Some((cur, depth)) = stack.pop() {
        let rd = match std::fs::read_dir(&cur) {
            Ok(r) => r,
            Err(e) => {
                warnings.push(format!("cannot read romfs folder {}: {e}", cur.display()));
                continue;
            }
        };
        let mut items: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        items.sort_by_key(|e| e.file_name());
        for entry in items {
            entries += 1;
            if entries > MAX_ROMFS_ENTRIES {
                summary.truncated = true;
                warnings.push(format!("romfs scan reached {MAX_ROMFS_ENTRIES} entries limit"));
                break;
            }
            let p = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.is_dir() {
                summary.dir_count += 1;
                if depth + 1 < MAX_ROMFS_DEPTH {
                    stack.push((p, depth + 1));
                }
            } else if meta.is_file() {
                if summary.file_count >= MAX_ROMFS_FILES {
                    summary.truncated = true;
                    warnings.push(format!("romfs scan reached {MAX_ROMFS_FILES} files limit"));
                    break;
                }
                summary.file_count += 1;
                summary.total_bytes = summary.total_bytes.saturating_add(meta.len());
                if let Ok(rel) = p.strip_prefix(&romfs_dir) {
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    record_romfs_marker(&rel_str, &mut marker_set);
                    if summary.sample_files.len() < MAX_SAMPLE_FILES {
                        summary.sample_files.push(rel_str);
                    }
                }
            }
        }
        if summary.truncated {
            break;
        }
    }

    summary.engine_hint = if marker_set.contains("ue-pak") {
        Some("ue4".to_string())
    } else if marker_set.contains("unity-data") {
        Some("unity".to_string())
    } else if marker_set.contains("nintendo-assets") || marker_set.contains("nintendo-blyt") {
        Some("nintendo".to_string())
    } else {
        None
    };
    summary.markers = marker_set.into_iter().collect();
    summary
}

/// Inspects a local Switch dump folder in read-only mode.
pub fn inspect_dump(dir: &Path) -> Result<DumpReport> {
    let meta = std::fs::metadata(dir).map_err(|e| io_error(dir, &e))?;
    if !meta.is_dir() {
        return Err(Error::Value(format!("{} is not a directory", dir.display())));
    }

    let mut warnings = Vec::new();
    let title_id = detect_title_id(dir);
    let (exefs_present, modules) = scan_exefs(dir, &mut warnings);
    let romfs = scan_romfs(dir, &mut warnings);

    if !exefs_present && !romfs.present {
        warnings.push("neither exefs nor romfs found in dump directory".to_string());
    }

    let main_mod = modules.iter().find(|m| m.name == "main");
    let main_build_id_short = main_mod.and_then(|m| m.build_id_short.clone());
    let main_build_id_16 = main_mod.and_then(|m| m.build_id_16.clone());
    let main_build_id_32 = main_mod.and_then(|m| m.build_id_32.clone());

    Ok(DumpReport {
        path: dir.to_path_buf(),
        title_id,
        main_build_id_short,
        main_build_id_16,
        main_build_id_32,
        exefs_present,
        modules,
        romfs,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_nso(build_id: &[u8; 32], flags: u32) -> Vec<u8> {
        let mut buf = vec![0u8; 0x120];
        buf[0..4].copy_from_slice(b"NSO0");
        buf[0x0C..0x10].copy_from_slice(&flags.to_le_bytes());
        // text segment: file_off=0x100, mem_off=0x0, size=0x10
        buf[0x10..0x14].copy_from_slice(&0x100u32.to_le_bytes());
        buf[0x14..0x18].copy_from_slice(&0x0u32.to_le_bytes());
        buf[0x18..0x1C].copy_from_slice(&0x10u32.to_le_bytes());
        // rodata segment: file_off=0x110, mem_off=0x1000, size=0x10
        buf[0x20..0x24].copy_from_slice(&0x110u32.to_le_bytes());
        buf[0x24..0x28].copy_from_slice(&0x1000u32.to_le_bytes());
        buf[0x28..0x2C].copy_from_slice(&0x10u32.to_le_bytes());
        // data segment: file_off=0x120, mem_off=0x2000, size=0x0
        buf[0x30..0x34].copy_from_slice(&0x120u32.to_le_bytes());
        buf[0x34..0x38].copy_from_slice(&0x2000u32.to_le_bytes());
        buf[0x38..0x3C].copy_from_slice(&0x0u32.to_le_bytes());
        // build ID at 0x40..0x60
        buf[0x40..0x60].copy_from_slice(build_id);
        buf
    }

    #[test]
    fn inspects_synthetic_nso0_and_romfs() {
        let root = std::env::temp_dir().join(format!("mistel-dump-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let game_dir = root.join("0100000000ABC000");
        let exefs = game_dir.join("exefs");
        let romfs = game_dir.join("romfs").join("Game").join("Content").join("Paks");
        std::fs::create_dir_all(&exefs).unwrap();
        std::fs::create_dir_all(&romfs).unwrap();

        let mut build_id = [0u8; 32];
        build_id[..16].copy_from_slice(&[
            0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0xF6, 0x07, 0x18, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF, 0x00,
        ]);
        std::fs::write(exefs.join("main"), synthetic_nso(&build_id, 0)).unwrap();
        std::fs::write(romfs.join("Example-Switch.pak"), b"synthetic pak").unwrap();

        let report = inspect_dump(&game_dir).unwrap();
        assert_eq!(report.title_id.as_deref(), Some("0100000000ABC000"));
        assert_eq!(report.main_build_id_short.as_deref(), Some("A1B2C3D4E5F60718"));
        assert_eq!(report.main_build_id_16.as_deref(), Some("A1B2C3D4E5F6071899AABBCCDDEEFF00"));
        assert!(report.exefs_present);
        assert_eq!(report.modules.len(), 1);
        assert!(report.modules[0].is_nso);
        assert!(report.modules[0].header_valid);
        assert!(report.modules[0].uncompressed);
        assert!(report.romfs.present);
        assert_eq!(report.romfs.file_count, 1);
        assert_eq!(report.romfs.engine_hint.as_deref(), Some("ue4"));
        assert!(report.romfs.markers.contains(&"ue-pak".to_string()));

        std::fs::remove_dir_all(&root).unwrap();
    }
}
