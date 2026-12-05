//! Code modules for the converter: a Switch NSO (with LZ4 segments or without), or a plain image of bytes.

use std::sync::Arc;

use crate::evaluate::Module;
use crate::lz4;
use crate::signature::sha256_hex;

pub const PAGE: usize = 0x1000;

fn align(n: usize) -> usize {
    (n + PAGE - 1) & !(PAGE - 1)
}

/// A module that cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleError(pub String);

/// A module's image as loaded, its sections as (start, end) offsets, and its identity.
///
/// `exclude` lists (offset, length) runs whose bytes are not the module's own, such as code a runtime rewrote: the
/// converter takes no original bytes and no pattern from them.
#[derive(Debug, Clone)]
pub struct CodeModule {
    pub image: Arc<Vec<u8>>,
    pub sections: Vec<(String, (usize, usize))>,
    /// The Switch build ID in hexadecimal.
    pub build_id: Option<String>,
    /// Where the code itself ends, before the zero bytes up to the next page.
    pub text_size: Option<usize>,
    pub exclude: Vec<(usize, usize)>,
}

impl CodeModule {
    /// The build ID as cheat files name it: its first 8 bytes, 16 upper-case hexadecimal digits.
    pub fn short_id(&self) -> Option<String> {
        self.build_id.as_ref().filter(|b| !b.is_empty()).map(|b| b.chars().take(16).collect::<String>().to_uppercase())
    }

    pub fn section(&self, name: &str) -> Option<(usize, usize)> {
        self.sections.iter().find(|(n, _)| n == name).map(|(_, r)| *r)
    }

    pub fn section_of(&self, offset: usize) -> Option<&str> {
        self.sections.iter().find(|(_, (s, e))| *s <= offset && offset < *e).map(|(n, _)| n.as_str())
    }

    pub fn excluded(&self, offset: usize, length: usize) -> bool {
        self.exclude.iter().any(|&(o, n)| o < offset.saturating_add(length) && offset < o.saturating_add(n))
    }

    /// The bytes of the image at [start, start + n), shorter where the image ends.
    pub fn bytes(&self, start: usize, n: usize) -> &[u8] {
        let s = start.min(self.image.len());
        &self.image[s..(s + n).min(self.image.len())]
    }

    pub fn reader_module(&self, base: u64) -> Module {
        let ident = self.short_id().unwrap_or_else(|| format!("sha256:{}", sha256_hex(&self.image)));
        Module::new(Some(&ident), base, Some(self.image.clone()), Some(self.image.len()), Some(self.sections.clone()))
    }
}

fn u32_at(data: &[u8], at: usize) -> usize {
    u32::from_le_bytes(data[at..at + 4].try_into().expect("4 bytes")) as usize
}

/// The largest image a module may have: what an NSO's sizes may claim before anything is allocated.
pub const MAX_IMAGE: usize = 1 << 30;

/// The module an NSO file holds.
pub fn parse_nso(data: &[u8]) -> Result<CodeModule, ModuleError> {
    let fail = |m: String| Err(ModuleError(m));
    if data.len() < 0x100 || &data[..4] != b"NSO0" {
        return fail("not an NSO file".into());
    }
    let flags = u32_at(data, 0x0C);
    let mut segments = Vec::new();
    for (i, header) in [0x10usize, 0x20, 0x30].into_iter().enumerate() {
        let (file_off, mem_off, size) = (u32_at(data, header), u32_at(data, header + 4), u32_at(data, header + 8));
        let packed = u32_at(data, 0x60 + 4 * i);
        let compressed = flags & (1 << i) != 0;
        let stored = if compressed { packed } else { size };
        if file_off + stored > data.len() {
            return fail(format!("segment {} lies past the end of the file", i));
        }
        if size > MAX_IMAGE {
            return fail(format!("segment {} claims more than {} bytes", i, MAX_IMAGE));
        }
        let raw = &data[file_off..file_off + stored];
        let seg = if compressed { lz4::decompress(raw, size).map_err(|e| ModuleError(e.0))? } else { raw.to_vec() };
        segments.push((mem_off, seg));
    }
    let bss = u32_at(data, 0x3C);
    let (text_mem, ro_mem, data_mem) = (segments[0].0, segments[1].0, segments[2].0);
    if !(text_mem <= ro_mem && ro_mem <= data_mem) {
        return fail("the segments are not in the order code, read-only data, data".into());
    }
    let total = data_mem + segments[2].1.len() + bss;
    if total > MAX_IMAGE {
        return fail(format!("the image claims more than {} bytes", MAX_IMAGE));
    }
    let mut image = vec![0u8; total];
    for (mem, seg) in &segments {
        let end = (mem + seg.len()).min(total);
        image[*mem..end].copy_from_slice(&seg[..end - mem]);
    }
    let text_len = segments[0].1.len();
    let ro_len = segments[1].1.len();
    let sections = vec![
        ("code".to_string(), (text_mem, align(text_mem + text_len).min(ro_mem))),
        ("rodata".to_string(), (ro_mem, align(ro_mem + ro_len).min(data_mem))),
        ("data".to_string(), (data_mem, image.len())),
    ];
    let build_id: String = data[0x40..0x60].iter().map(|b| format!("{:02X}", b)).collect();
    Ok(CodeModule {
        image: Arc::new(image),
        sections,
        build_id: Some(build_id),
        text_size: Some(text_mem + text_len),
        exclude: Vec::new(),
    })
}

/// A module from the bytes of a file: an NSO, or else a plain image that is all code.
pub fn module_from_bytes(data: &[u8]) -> Result<CodeModule, ModuleError> {
    if data.starts_with(b"NSO0") {
        return parse_nso(data);
    }
    Ok(CodeModule {
        image: Arc::new(data.to_vec()),
        sections: vec![("code".into(), (0, data.len()))],
        build_id: None,
        text_size: None,
        exclude: Vec::new(),
    })
}

/// (offset, length) runs from lines of two hexadecimal numbers separated by a tab, such as a list of the places a
/// runtime rewrote; lines starting with # are skipped.
pub fn read_runs(text: &str) -> Result<Vec<(usize, usize)>, ModuleError> {
    let hex = |p: &str| -> Option<usize> {
        let p = p.trim();
        let d = p.strip_prefix("0x").unwrap_or(p);
        if d.is_empty() || d.len() > 16 || !d.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        usize::from_str_radix(d, 16).ok()
    };
    let mut runs = Vec::new();
    for (n, line) in crate::atmosphere::py_splitlines(text).iter().enumerate() {
        let line = crate::schema::py_strip(line);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        match (parts.len() >= 2).then(|| (hex(parts[0]), hex(parts[1]))) {
            Some((Some(o), Some(l))) => runs.push((o, l)),
            _ => return Err(ModuleError(format!("line {} is not an offset and a length", n + 1))),
        }
    }
    Ok(runs)
}
