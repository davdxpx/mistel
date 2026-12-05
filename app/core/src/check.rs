//! `mistel check`: a file against the spec, and with code modules its patterns and `expect` against them.
//!
//! The Python tool also compares `asm` with the bytes where Capstone is installed; this crate has no disassembler
//! and leaves that out, as the Python tool does without Capstone.

use std::path::Path;

use mncf::module::CodeModule;
use mncf::{update, Choices, MncfFile, Runtime, TrustList};

use crate::error::{read, Result};

/// The size of a region that holds every address: what a runtime that checks nothing about regions has.
pub const WHOLE: (u64, u64) = (0, u64::MAX);

/// A runtime of the file's platform with these modules and every region of the platform.
pub fn runtime(f: &MncfFile, modules: &[(String, &CodeModule)]) -> Runtime {
    let mut rt = Runtime::new(f.platform.name);
    rt.modules = modules.iter().map(|(n, m)| (n.clone(), m.reader_module(0))).collect();
    rt.regions = f.platform.regions.iter().map(|r| (r.to_string(), WHOLE)).collect();
    rt
}

/// (whether the file passed, lines of text).
pub fn check(path: &Path, modules: &[(String, &CodeModule)], trust: Option<&TrustList>) -> Result<(bool, Vec<String>)> {
    let data = read(path)?;
    Ok(check_bytes(&data, modules, trust))
}

/// The same for the bytes of a file.
pub fn check_bytes(data: &[u8], modules: &[(String, &CodeModule)], trust: Option<&TrustList>) -> (bool, Vec<String>) {
    let f = match mncf::load(data, trust) {
        Ok(f) => f,
        Err(e) => return (false, vec![format!("error {}: {}", e.code, e.message)]),
    };
    let mut lines: Vec<String> = f.warnings.iter().map(|w| format!("warning {}", w)).collect();
    let mut ok = true;
    let mut sig = format!("signature: {}", f.signature.result);
    if !f.signature.signers.is_empty() {
        sig += &format!(" by {}", f.signature.signers.join(", "));
    }
    lines.push(sig);
    lines.extend(versions(&f));
    for (i, a) in f.builds.iter().enumerate() {
        for b in &f.builds[i + 1..] {
            if overlap(&f, &a.modules, &b.modules) {
                lines.push(format!(
                    "warning builds \"{}\" and \"{}\" can match the same modules; \"{}\" wins",
                    a.key, b.key, a.key
                ));
            }
        }
    }
    for c in &f.cheats {
        if let Some(p) = &c.problem {
            ok = false;
            lines.push(format!("fail {}: {}", c.id, p));
        }
    }
    if modules.is_empty() {
        let good = f.cheats.iter().filter(|c| c.problem.is_none()).count();
        lines.push(format!("{} of {} cheats follow the spec", good, f.cheats.len()));
        return (ok, lines);
    }
    let ev = mncf::evaluate(&f, &runtime(&f, modules), &Choices::default());
    lines.push(format!("build: {}", ev.build.as_deref().unwrap_or("none of the file")));
    let mut fit = 0;
    for (c, r) in f.cheats.iter().zip(&ev.cheats) {
        if c.problem.is_some() {
            continue;
        }
        if r.state == "refused" {
            ok = false;
            lines.push(format!("fail {}: {}", c.id, r.reason));
            continue;
        }
        fit += 1;
    }
    lines.push(format!("{} of {} cheats fit the module", fit, f.cheats.len()));
    (ok, lines)
}

/// What a runtime sees of the file's versions (spec, section 17), and what an author may have missed.
fn versions(f: &MncfFile) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(id) = &f.id {
        let mut s = format!("id: {}, version {}", id, f.file_version.as_deref().unwrap_or("none"));
        if let Some(u) = &f.update {
            s += &format!(", new versions from {}", u.host);
        }
        out.push(s);
    }
    if let Some(first) = f.changes.first() {
        let newest = &first.version;
        if let Some(fv) = f.file_version.as_deref().filter(|v| update::is_version(v)) {
            if update::compare(newest, fv) != Some(0) {
                out.push(format!(
                    "warning the newest change entry is for version {}, the file is version {}",
                    newest, fv
                ));
            }
        }
        let names = first.added.iter().chain(&first.fixed).chain(first.renamed.iter().map(|(_, b)| b));
        for name in names {
            if !f.cheats.iter().any(|c| &c.id == name) {
                out.push(format!(
                    "warning the entry for version {} names {}, which the file has no cheat for",
                    newest, name
                ));
            }
        }
    }
    if f.update.is_some() && f.signature.result == "unknown-key" && f.signature.verified.is_empty() {
        out.push(
            "warning the file is signed by a key that is not in its signers, so a runtime can tell that a new \
             version comes from the same signer only if it trusts the key"
                .into(),
        );
    }
    out
}

fn overlap(f: &MncfFile, a: &[(String, String)], b: &[(String, String)]) -> bool {
    let has = |m: &[(String, String)], k: &str| m.iter().any(|(n, _)| n == k);
    let common: Vec<&str> = a.iter().map(|(n, _)| n.as_str()).filter(|n| has(b, n)).collect();
    let a_in_b = a.iter().all(|(n, _)| has(b, n));
    let b_in_a = b.iter().all(|(n, _)| has(a, n));
    if common.is_empty() || !(a_in_b || b_in_a) {
        return false;
    }
    let get =
        |m: &[(String, String)], k: &str| m.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
    common.iter().all(|m| f.platform.module_id_matches(&get(a, m), &get(b, m)))
}
