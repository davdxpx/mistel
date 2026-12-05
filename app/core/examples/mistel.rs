//! The commands of `tools/mistel` that this crate ports, with the same arguments, output and exit codes: check, keygen,
//! sign, verify, pack, release, port and update-check (with `--new`; fetching an address is not part of this crate).
//! `tests/parity.py` runs it beside the Python tools.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mistel_core::error::{read, write, Error, Result};
use mistel_core::{check, keys, pack, port, release, Seed};
use mncf::module::{module_from_bytes, CodeModule};

/// The arguments of one command: positionals, options (repeatable) and flags.
struct Args {
    pos: Vec<String>,
    opts: Vec<(String, String)>,
    flags: Vec<String>,
}

impl Args {
    fn parse(argv: &[String], with_value: &[&str]) -> Args {
        let mut a = Args { pos: vec![], opts: vec![], flags: vec![] };
        let mut i = 0;
        while i < argv.len() {
            let s = &argv[i];
            if let Some((k, v)) = s.split_once('=').filter(|(k, _)| k.starts_with("--")) {
                a.opts.push((k.to_string(), v.to_string()));
            } else if with_value.contains(&s.as_str()) && i + 1 < argv.len() {
                a.opts.push((s.clone(), argv[i + 1].clone()));
                i += 1;
            } else if s.starts_with('-') && s.len() > 1 {
                a.flags.push(s.clone());
            } else {
                a.pos.push(s.clone());
            }
            i += 1;
        }
        a
    }
    fn all(&self, names: &[&str]) -> Vec<String> {
        self.opts.iter().filter(|(k, _)| names.contains(&k.as_str())).map(|(_, v)| v.clone()).collect()
    }
    fn one(&self, names: &[&str]) -> Option<String> {
        self.all(names).pop()
    }
    fn paths(&self, names: &[&str]) -> Vec<PathBuf> {
        self.all(names).into_iter().map(PathBuf::from).collect()
    }
    fn flag(&self, names: &[&str]) -> bool {
        self.flags.iter().any(|f| names.contains(&f.as_str()))
    }
}

fn load_module(path: &Path) -> Result<CodeModule> {
    Ok(module_from_bytes(&read(path)?)?)
}

/// A --module argument of check: PATH, or NAME=PATH for a module other than main.
fn module_arg(text: &str) -> (String, PathBuf) {
    if let Some((name, path)) = text.split_once('=') {
        if !name.is_empty() && !Path::new(text).exists() {
            return (name.into(), path.into());
        }
    }
    ("main".into(), text.into())
}

fn trust(a: &Args) -> Result<mncf::TrustList> {
    keys::trust_list(&a.paths(&["--trust"]), &a.all(&["--revoked"]))
}

fn secrets(paths: &[PathBuf]) -> Result<Vec<(String, Seed)>> {
    paths.iter().map(|p| keys::read_secret(p)).collect()
}

fn cmd_check(a: &Args) -> Result<u8> {
    let t = trust(a)?;
    let mut mods: Vec<(String, CodeModule)> = Vec::new();
    for text in a.all(&["--module"]) {
        let (name, path) = module_arg(&text);
        let m = load_module(&path)?;
        match mods.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 = m,
            None => mods.push((name, m)),
        }
    }
    let refs: Vec<(String, &CodeModule)> = mods.iter().map(|(n, m)| (n.clone(), m)).collect();
    let (ok, lines) = check::check(Path::new(&a.pos[0]), &refs, Some(&t))?;
    println!("{}", lines.join("\n"));
    Ok(if ok { 0 } else { 1 })
}

fn cmd_keygen(a: &Args) -> Result<u8> {
    let out = a.one(&["--out"]).ok_or_else(|| Error::Value("--out is required".into()))?;
    let (secret, public) = keys::keygen(&a.pos[0], Path::new(&out), None)?;
    println!("wrote {} (secret: keep it offline, never commit it)", secret.display());
    println!("wrote {}", public.display());
    Ok(0)
}

fn cmd_sign(a: &Args) -> Result<u8> {
    let key = a.one(&["--key"]).ok_or_else(|| Error::Value("--key is required".into()))?;
    let (name, seed) = keys::read_secret(Path::new(&key))?;
    let output = a.one(&["-o", "--output"]);
    for path in &a.pos {
        let out = if a.pos.len() == 1 { output.as_deref().map(Path::new) } else { None };
        let listed = keys::sign_file(Path::new(path), &seed, out)?;
        println!("signed {} with {}", output.as_deref().unwrap_or(path), name);
        if !listed {
            println!(
                "{name} is not in the signers of {path}, which was signed already: a runtime that does not trust the \
                 key cannot check this signature. Sign new versions with mistel release --sign, which lists every key \
                 before it signs"
            );
        }
    }
    Ok(0)
}

fn cmd_verify(a: &Args) -> Result<u8> {
    let t = trust(a)?;
    let mut ok = true;
    for path in &a.pos {
        let (good, lines) = keys::verify(Path::new(path), Some(&t))?;
        ok = ok && good;
        println!("{}", lines.join("\n"));
    }
    Ok(if ok { 0 } else { 1 })
}

fn cmd_pack(a: &Args) -> Result<u8> {
    let r = pack::Request {
        output: PathBuf::from(&a.pos[0]),
        files: a.pos[1..].iter().map(PathBuf::from).collect(),
        name: a.one(&["--name"]).ok_or_else(|| Error::Value("--name is required".into()))?,
        authors: a.all(&["--author"]),
        about: a.one(&["--about"]),
        file_version: a.one(&["--file-version"]),
        keys: secrets(&a.paths(&["--sign"]))?,
        id: a.one(&["--id"]),
        url: a.one(&["--url"]),
        previous: a.one(&["--previous"]).map(PathBuf::from),
        text: a.one(&["--text"]),
        date: a.one(&["--date"]),
        renamed: a.all(&["--renamed"]),
        fixed: a.all(&["--fixed"]),
        force: a.flag(&["--force"]),
    };
    let done = pack::pack(r)?;
    println!(
        "wrote {}: {} files{}{}",
        done.path.display(),
        done.files,
        done.version.map(|v| format!(", version {}", v)).unwrap_or_default(),
        if done.signed { ", manifest signed" } else { "" }
    );
    Ok(0)
}

fn hex(n: i128) -> String {
    if n < 0 {
        format!("-0x{:X}", -n)
    } else {
        format!("0x{:X}", n)
    }
}

fn cmd_port(a: &Args) -> Result<u8> {
    let path = PathBuf::from(&a.pos[0]);
    let need = |k: &str| a.one(&[k]).ok_or_else(|| Error::Value(format!("{} is required", k)));
    let (old, new) = (load_module(Path::new(&need("--old")?))?, load_module(Path::new(&need("--new")?))?);
    let o = port::Options { old_key: a.one(&["--from"]), new_key: a.one(&["--build"]), version: a.one(&["--version"]) };
    let p = port::port(&read(&path)?, &old, &new, &o, None, None)?;
    let out = match a.one(&["-o", "--output"]) {
        Some(o) => PathBuf::from(o),
        None => path.with_file_name(format!("{}.ported.mncf", path.file_stem().unwrap_or_default().to_string_lossy())),
    };
    write(&out, p.text.as_bytes())?;
    let verbose = a.flag(&["-v", "--verbose"]);
    println!("wrote {}: build {} from build {}", out.display(), p.new_key, p.old_key);
    let (ported, fits) = (p.count("ported"), p.count("fits"));
    println!(
        "{} cheats: {} ported, {} fit as they are, {} not; {} of {} fit the new build",
        p.cheats.len(),
        ported,
        fits,
        p.cheats.len() - ported - fits,
        p.fit,
        p.total
    );
    for c in &p.cheats {
        if !matches!(c.outcome.as_str(), "ported" | "fits") || verbose {
            println!("  {}: {}", c.id, port::words(&c.outcome));
        }
        if verbose {
            for pl in &c.places {
                let mut where_ = String::new();
                if let Some(o) = pl.old {
                    where_ = format!(" {}", hex(o));
                    if let Some(n) = pl.new {
                        where_ += &format!(" -> {}", hex(n));
                    }
                }
                let mut notes = String::new();
                if pl.inside {
                    notes += ", as far into its object as before";
                }
                if pl.path {
                    notes += ", its pointer path kept as it was";
                }
                println!("      {}: {}{}{}", pl.op, pl.outcome, where_, notes);
            }
        }
        if c.raw && c.outcome != "raw" {
            println!("  {}: its raw code is for build {} only (raw code is not ported yet)", c.id, p.old_key);
        }
    }
    Ok(0)
}

fn cmd_release(a: &Args) -> Result<u8> {
    let file = PathBuf::from(&a.pos[0]);
    let previous = a.one(&["--previous"]).map(PathBuf::from);
    let output = a.one(&["-o", "--output"]).map(PathBuf::from);
    let r = release::Request {
        file: &file,
        previous: previous.as_deref(),
        output: output.as_deref(),
        options: release::Options {
            version: a.one(&["--version"]),
            text: a.one(&["--text"]),
            date: a.one(&["--date"]),
            renamed: a.all(&["--renamed"]),
            fixed: a.all(&["--fixed"]),
            id: a.one(&["--id"]),
            url: a.one(&["--url"]),
            signers: vec![],
        },
        keys: secrets(&a.paths(&["--sign"]))?,
        force: a.flag(&["--force"]),
    };
    let done = release::release(r)?;
    let signed =
        if done.signed_by.is_empty() { String::new() } else { format!(", signed with {}", done.signed_by.join(", ")) };
    println!("wrote {}: version {}{}", done.path.display(), done.made.version, signed);
    let e = &done.made.entry;
    if done.made.written {
        for (k, v) in [("added", &e.added), ("fixed", &e.fixed), ("removed", &e.removed)] {
            if !v.is_empty() {
                println!("  {}: {}", k, v.join(", "));
            }
        }
        for (x, y) in &e.renamed {
            println!("  renamed: {} to {}", x, y);
        }
    }
    for n in &done.made.notes {
        println!("{}", n);
    }
    Ok(0)
}

fn cmd_update_check(a: &Args) -> Result<u8> {
    let t = trust(a)?;
    let path = PathBuf::from(&a.pos[0]);
    let Some(new_path) = a.one(&["--new"]) else {
        return Err(Error::Value("this build checks a file given with --new; it fetches no address".into()));
    };
    let (ok, lines) = release::update_check(&path, &read(Path::new(&new_path))?, &new_path, Some(&t))?;
    println!("{}", lines.join("\n"));
    Ok(if ok { 0 } else { 1 })
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = argv.first().cloned() else {
        eprintln!("usage: mistel <check|keygen|sign|verify|pack|port|release|update-check> ...");
        return ExitCode::from(2);
    };
    let values = [
        "--module",
        "--trust",
        "--revoked",
        "--out",
        "--key",
        "-o",
        "--output",
        "--name",
        "--author",
        "--about",
        "--file-version",
        "--sign",
        "--id",
        "--url",
        "--previous",
        "--text",
        "--date",
        "--renamed",
        "--fixed",
        "--old",
        "--new",
        "--from",
        "--build",
        "--version",
    ];
    let a = Args::parse(&argv[1..], &values);
    let run = match cmd.as_str() {
        "check" => cmd_check,
        "keygen" => cmd_keygen,
        "sign" => cmd_sign,
        "verify" => cmd_verify,
        "pack" => cmd_pack,
        "port" => cmd_port,
        "release" => cmd_release,
        "update-check" => cmd_update_check,
        _ => {
            eprintln!("mistel: no command {}", cmd);
            return ExitCode::from(2);
        }
    };
    if a.pos.is_empty() {
        eprintln!("mistel {}: a file is required", cmd);
        return ExitCode::from(2);
    }
    match run(&a) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("mistel {}: {}", cmd, e);
            ExitCode::from(1)
        }
    }
}
