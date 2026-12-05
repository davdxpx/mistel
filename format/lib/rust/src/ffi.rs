//! The C interface: the reading part of `mncf.h` (the C library's header) with the same names, structures and
//! meaning, and the parts the C library does not have: writing, converting, and the names of a file's cheats.
//!
//! `include/mncf.h` is generated from this file with cbindgen. This is the only module with `unsafe` code: every
//! function checks its pointers for NULL, reads what the caller passes only as far as the sizes it gives, and copies
//! it before it is used. What a function returns stays valid as the C library's header says: until the object it
//! came from is freed, and the changes of a pass until the next pass. Strings this library makes end with a NUL
//! byte; a string of a file that holds a NUL byte itself ends there. The allocator arguments of `mncf.h` are taken
//! for compatibility and not used: this library allocates with Rust's allocator.

#![allow(non_camel_case_types, clippy::missing_safety_doc)]

use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::ptr;
use std::slice;
use std::sync::Arc;

use crate::convert::{self, Options, PatchSource, Source};
use crate::engine::{Change, Engine};
use crate::evaluate::{evaluate, Choices, Module, ResolvedOp, Runtime, CAPABILITIES, FEATURES};
use crate::model::{MncfError, MncfFile};
use crate::module::module_from_bytes;
use crate::signature::{self, TrustList};
use crate::value::{Num, Table, Value};

// ---- errors

/// What went wrong: `MNCF_OK` or one of the `MNCF_ERR_*` values.
pub type mncf_status = c_int;
pub const MNCF_OK: mncf_status = 0;
pub const MNCF_ERR_SIZE: mncf_status = 1;
pub const MNCF_ERR_ENCODING: mncf_status = 2;
pub const MNCF_ERR_TOML: mncf_status = 3;
pub const MNCF_ERR_FORMAT: mncf_status = 4;
pub const MNCF_ERR_PLATFORM: mncf_status = 5;
pub const MNCF_ERR_SCHEMA: mncf_status = 6;
pub const MNCF_ERR_DUPLICATE_ID: mncf_status = 7;
pub const MNCF_ERR_ZIP: mncf_status = 8;
pub const MNCF_ERR_MANIFEST: mncf_status = 9;
pub const MNCF_ERR_PATH: mncf_status = 10;
pub const MNCF_ERR_MEMORY: mncf_status = 11;
pub const MNCF_ERR_ARGUMENT: mncf_status = 12;
pub const MNCF_ERR_STATE: mncf_status = 13;
/// A converter's error: `atmosphere`, `patch` or `source` (spec, Appendix D). Not in the C library.
pub const MNCF_ERR_CONVERT: mncf_status = 14;

/// An error as a code and a message. `code` is the full code ("schema:game.id"); a code longer than the buffer is
/// cut at a character boundary.
#[repr(C)]
pub struct mncf_error {
    pub status: mncf_status,
    pub code: [c_char; 256],
    pub message: [c_char; 256],
}

/// One function for all memory, as in the C library. This library does not call it.
/// cbindgen:field-names=[fn, ctx]
#[repr(C)]
pub struct mncf_allocator {
    pub alloc: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, usize, usize) -> *mut c_void>,
    pub ctx: *mut c_void,
}

fn put_text(buf: &mut [c_char; 256], text: &str) {
    let mut end = text.len().min(255);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    for (i, b) in text.as_bytes()[..end].iter().enumerate() {
        buf[i] = *b as c_char;
    }
    buf[end] = 0;
}

fn status_of(code: &str) -> mncf_status {
    match code.split(':').next().unwrap_or("") {
        "size" => MNCF_ERR_SIZE,
        "encoding" => MNCF_ERR_ENCODING,
        "toml" => MNCF_ERR_TOML,
        "format" => MNCF_ERR_FORMAT,
        "platform" => MNCF_ERR_PLATFORM,
        "schema" => MNCF_ERR_SCHEMA,
        "duplicate-id" => MNCF_ERR_DUPLICATE_ID,
        "zip" => MNCF_ERR_ZIP,
        "manifest" => MNCF_ERR_MANIFEST,
        "path" => MNCF_ERR_PATH,
        "atmosphere" | "patch" | "source" => MNCF_ERR_CONVERT,
        "state" => MNCF_ERR_STATE,
        _ => MNCF_ERR_ARGUMENT,
    }
}

unsafe fn set_error(err: *mut mncf_error, code: &str, message: &str) -> mncf_status {
    let status = status_of(code);
    if let Some(e) = err.as_mut() {
        e.status = status;
        put_text(&mut e.code, code);
        put_text(&mut e.message, message);
    }
    status
}

unsafe fn clear_error(err: *mut mncf_error) {
    if let Some(e) = err.as_mut() {
        e.status = MNCF_OK;
        e.code[0] = 0;
        e.message[0] = 0;
    }
}

unsafe fn fail_with(err: *mut mncf_error, e: &MncfError) {
    set_error(err, &e.code, &e.message);
}

// ---- strings and arrays from C

/// A C string as Rust text; None for NULL or text that is not UTF-8.
unsafe fn text<'a>(s: *const c_char) -> Option<&'a str> {
    if s.is_null() {
        return None;
    }
    CStr::from_ptr(s).to_str().ok()
}

unsafe fn items<'a, T>(p: *const T, n: usize) -> &'a [T] {
    if p.is_null() || n == 0 {
        &[]
    } else {
        slice::from_raw_parts(p, n)
    }
}

unsafe fn texts(p: *const *const c_char, n: usize) -> Vec<String> {
    items(p, n).iter().filter_map(|s| text(*s).map(str::to_string)).collect()
}

unsafe fn bytes<'a>(p: *const c_void, n: usize) -> &'a [u8] {
    items(p as *const u8, n)
}

/// The start of an array for C: NULL for an empty one.
fn start<T>(v: &[T]) -> *const T {
    if v.is_empty() {
        ptr::null()
    } else {
        v.as_ptr()
    }
}

/// A string for C: up to its first NUL byte.
fn cstring(s: &str) -> CString {
    let end = s.find('\0').unwrap_or(s.len());
    CString::new(&s[..end]).expect("no NUL byte")
}

/// A string the caller frees with mncf_string_free.
fn owned(s: &str) -> *mut c_char {
    cstring(s).into_raw()
}

struct Statics([*const c_char; 3]);
// The pointers point at string literals, which never change.
unsafe impl Sync for Statics {}

static EXTENSIONS: Statics = Statics([c"raw/1".as_ptr(), c"arm64-imm/1".as_ptr(), ptr::null()]);
static RAW_SYNTAXES: Statics = Statics([c"atmosphere".as_ptr(), ptr::null(), ptr::null()]);

// ---- the library

/// The version of the library that runs.
#[no_mangle]
pub extern "C" fn mncf_version() -> *const c_char {
    c"1.1.0".as_ptr()
}

/// Frees a string this library made for the caller. NULL does nothing.
#[no_mangle]
pub unsafe extern "C" fn mncf_string_free(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}

// ---- numbers

pub type mncf_number_kind = c_int;
pub const MNCF_NUMBER_NONE: mncf_number_kind = 0;
pub const MNCF_NUMBER_INT: mncf_number_kind = 1;
pub const MNCF_NUMBER_FLOAT: mncf_number_kind = 2;
pub const MNCF_NUMBER_BOOL: mncf_number_kind = 3;

/// A number of the format: a whole number from -(2^64 - 1) to 2^64 - 1, a float, or a boolean.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct mncf_number {
    pub kind: mncf_number_kind,
    /// INT: the value is -magnitude.
    pub negative: c_int,
    /// INT: the absolute value; BOOL: 0 or 1.
    pub magnitude: u64,
    /// FLOAT.
    pub real: f64,
    /// INT: the bits above the lowest 64 of the magnitude.
    pub huge: c_int,
}

const NO_NUMBER: mncf_number = mncf_number { kind: MNCF_NUMBER_NONE, negative: 0, magnitude: 0, real: 0.0, huge: 0 };

fn to_c(n: Num) -> mncf_number {
    match n {
        Num::Int(i) => {
            let m = i.unsigned_abs();
            mncf_number {
                kind: MNCF_NUMBER_INT,
                negative: c_int::from(i < 0),
                magnitude: m as u64,
                real: 0.0,
                huge: (m >> 64) as c_int,
            }
        }
        Num::Float(f) => mncf_number { kind: MNCF_NUMBER_FLOAT, real: f, ..NO_NUMBER },
        Num::Bool(b) => mncf_number { kind: MNCF_NUMBER_BOOL, magnitude: u64::from(b), ..NO_NUMBER },
    }
}

/// A number from C as a value of the document; one of no kind is no number, which no value takes.
fn from_c(n: &mncf_number) -> Value {
    match n.kind {
        MNCF_NUMBER_INT => {
            let m = ((n.huge as u32 as u128) << 64 | n.magnitude as u128) as i128;
            Value::Int(if n.negative != 0 { -m } else { m })
        }
        MNCF_NUMBER_FLOAT => Value::Float(n.real),
        MNCF_NUMBER_BOOL => Value::Bool(n.magnitude != 0),
        _ => Value::Str(String::new()),
    }
}

fn value_to_c(v: &Value) -> mncf_number {
    v.num().map_or(NO_NUMBER, to_c)
}

#[no_mangle]
pub extern "C" fn mncf_number_int(v: i64) -> mncf_number {
    to_c(Num::Int(v as i128))
}

#[no_mangle]
pub extern "C" fn mncf_number_uint(v: u64) -> mncf_number {
    to_c(Num::Int(v as i128))
}

#[no_mangle]
pub extern "C" fn mncf_number_float(v: f64) -> mncf_number {
    to_c(Num::Float(v))
}

#[no_mangle]
pub extern "C" fn mncf_number_bool(v: c_int) -> mncf_number {
    to_c(Num::Bool(v != 0))
}

/// The number as a signed 64-bit value; 0 where it is no whole number that fits.
#[no_mangle]
pub unsafe extern "C" fn mncf_number_to_int64(n: mncf_number, out: *mut i64) -> c_int {
    let v = match from_c(&n) {
        Value::Int(i) => i,
        Value::Bool(b) => i128::from(b),
        _ => return 0,
    };
    match (i64::try_from(v), out.as_mut()) {
        (Ok(x), Some(o)) => {
            *o = x;
            1
        }
        _ => 0,
    }
}

// ---- trust and hashes

/// The keys a reader trusts.
pub struct mncf_trust(TrustList);

#[no_mangle]
pub extern "C" fn mncf_trust_new(alloc: *const mncf_allocator) -> *mut mncf_trust {
    let _ = alloc;
    Box::into_raw(Box::new(mncf_trust(TrustList::new())))
}

#[no_mangle]
pub unsafe extern "C" fn mncf_trust_add(
    trust: *mut mncf_trust,
    name: *const c_char,
    public_key: *const u8,
) -> mncf_status {
    let (Some(t), Some(name)) = (trust.as_mut(), text(name)) else { return MNCF_ERR_ARGUMENT };
    if public_key.is_null() {
        return MNCF_ERR_ARGUMENT;
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(slice::from_raw_parts(public_key, 32));
    t.0.trust(name, key);
    MNCF_OK
}

#[no_mangle]
pub unsafe extern "C" fn mncf_trust_revoke(trust: *mut mncf_trust, key_id: *const c_char) -> mncf_status {
    let (Some(t), Some(kid)) = (trust.as_mut(), text(key_id)) else { return MNCF_ERR_ARGUMENT };
    t.0.revoke(kid);
    MNCF_OK
}

/// A trust list from the text of a trust list file (`format = "mncf-keys/1"`). NULL with err on failure.
#[no_mangle]
pub unsafe extern "C" fn mncf_trust_read(
    data: *const c_char,
    size: usize,
    alloc: *const mncf_allocator,
    err: *mut mncf_error,
) -> *mut mncf_trust {
    let _ = alloc;
    clear_error(err);
    let raw = bytes(data as *const c_void, size);
    let result = crate::decode(raw).and_then(|t| signature::read_trust_list(&t));
    match result {
        Ok(t) => Box::into_raw(Box::new(mncf_trust(t))),
        Err(e) => {
            fail_with(err, &e);
            ptr::null_mut()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn mncf_trust_free(trust: *mut mncf_trust) {
    if !trust.is_null() {
        drop(Box::from_raw(trust));
    }
}

/// The key id of a public key: 16 lower-case hexadecimal digits and a NUL byte.
#[no_mangle]
pub unsafe extern "C" fn mncf_key_id(public_key: *const u8, out: *mut c_char) {
    if public_key.is_null() || out.is_null() {
        return;
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(slice::from_raw_parts(public_key, 32));
    let id = signature::key_id(&key);
    let dst = slice::from_raw_parts_mut(out as *mut u8, 17);
    dst[..16].copy_from_slice(id.as_bytes());
    dst[16] = 0;
}

/// Whether the signature is a valid Ed25519 signature of the message (section 12).
#[no_mangle]
pub unsafe extern "C" fn mncf_ed25519_verify(
    public_key: *const u8,
    message: *const c_void,
    size: usize,
    sig: *const u8,
) -> c_int {
    if public_key.is_null() || sig.is_null() {
        return 0;
    }
    let key: [u8; 32] = slice::from_raw_parts(public_key, 32).try_into().expect("32 bytes");
    let s: [u8; 64] = slice::from_raw_parts(sig, 64).try_into().expect("64 bytes");
    c_int::from(signature::verify(&key, bytes(message, size), &s))
}

#[no_mangle]
pub unsafe extern "C" fn mncf_sha256(data: *const c_void, size: usize, out: *mut u8) {
    use sha2::Digest;
    if !out.is_null() {
        let digest = sha2::Sha256::digest(bytes(data, size));
        slice::from_raw_parts_mut(out, 32).copy_from_slice(&digest);
    }
}

/// The signature line, with its line end, that signs these bytes with a 32-byte secret key (section 12), for
/// signing offline on the author's own machine. The caller frees it with mncf_string_free. Not in the C library.
#[no_mangle]
pub unsafe extern "C" fn mncf_sign_line(data: *const c_void, size: usize, secret_key: *const u8) -> *mut c_char {
    if secret_key.is_null() {
        return ptr::null_mut();
    }
    let seed: [u8; 32] = slice::from_raw_parts(secret_key, 32).try_into().expect("32 bytes");
    let line = signature::sign_line(&seed, bytes(data, size));
    owned(&String::from_utf8_lossy(&line))
}

// ---- files

/// A loaded file.
pub struct mncf_file {
    file: Arc<MncfFile>,
    names: Vec<CString>,
    ids: Vec<CString>,
}

/// Reads and checks an `.mncf` file. NULL with err when the file cannot be used at all (Appendix D).
#[no_mangle]
pub unsafe extern "C" fn mncf_load(
    data: *const c_void,
    size: usize,
    trust: *const mncf_trust,
    alloc: *const mncf_allocator,
    err: *mut mncf_error,
) -> *mut mncf_file {
    let _ = alloc;
    clear_error(err);
    match crate::load(bytes(data, size), trust.as_ref().map(|t| &t.0)) {
        Ok(f) => {
            let ids = f.cheats.iter().map(|c| cstring(&c.id)).collect();
            let names = f.cheats.iter().map(|c| cstring(c.name.as_deref().unwrap_or(""))).collect();
            Box::into_raw(Box::new(mncf_file { file: Arc::new(f), names, ids }))
        }
        Err(e) => {
            fail_with(err, &e);
            ptr::null_mut()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn mncf_free(file: *mut mncf_file) {
    if !file.is_null() {
        drop(Box::from_raw(file));
    }
}

/// How many cheats the file has. Not in the C library, which gives them in mncf_file_info.
#[no_mangle]
pub unsafe extern "C" fn mncf_file_cheat_count(file: *const mncf_file) -> usize {
    file.as_ref().map_or(0, |f| f.ids.len())
}

/// The id of the cheat at that index, or NULL. Not in the C library.
#[no_mangle]
pub unsafe extern "C" fn mncf_file_cheat_id(file: *const mncf_file, index: usize) -> *const c_char {
    file.as_ref().and_then(|f| f.ids.get(index)).map_or(ptr::null(), |s| s.as_ptr())
}

/// The name of the cheat at that index ("" for a cheat refused for a missing name), or NULL. Not in the C library.
#[no_mangle]
pub unsafe extern "C" fn mncf_file_cheat_name(file: *const mncf_file, index: usize) -> *const c_char {
    file.as_ref().and_then(|f| f.names.get(index)).map_or(ptr::null(), |s| s.as_ptr())
}

/// The file as text in the writer's layout, without its signature lines. The caller frees it with
/// mncf_string_free. Not in the C library.
#[no_mangle]
pub unsafe extern "C" fn mncf_write(file: *const mncf_file) -> *mut c_char {
    file.as_ref().map_or(ptr::null_mut(), |f| owned(&crate::write::write_file(&f.file)))
}

// ---- the runtime

/// Reads size bytes of guest memory at address into out. Returns 1, or 0 where there is no guest memory.
pub type mncf_read_fn = Option<unsafe extern "C" fn(*mut c_void, u64, *mut c_void, usize) -> c_int>;

/// A code module that runs: its name and identity, where it is loaded, and its bytes as the module file gave
/// them.
#[repr(C)]
pub struct mncf_module {
    pub name: *const c_char,
    pub id: *const c_char,
    pub base: u64,
    pub data: *const u8,
    pub data_size: usize,
    pub size: u64,
    pub has_size: c_int,
    pub has_code: c_int,
    pub has_rodata: c_int,
    pub has_data: c_int,
    pub code_start: u64,
    pub code_end: u64,
    pub rodata_start: u64,
    pub rodata_end: u64,
    pub data_start: u64,
    pub data_end: u64,
}

#[repr(C)]
pub struct mncf_region {
    pub name: *const c_char,
    pub base: u64,
    pub size: u64,
}

pub const MNCF_CAP_GUEST_READ: c_uint = 1;
pub const MNCF_CAP_GUEST_WRITE: c_uint = 2;
pub const MNCF_CAP_CODE_BYTES: c_uint = 4;
pub const MNCF_CAP_CODE_HOOK: c_uint = 8;
pub const MNCF_CAP_BUTTONS: c_uint = 16;
pub const MNCF_CAP_DISPLAY: c_uint = 32;
pub const MNCF_CAP_ALL: c_uint = 63;

#[repr(C)]
pub struct mncf_rewritten {
    pub module: *const c_char,
    pub offset: u64,
    pub length: u64,
}

/// What the runtime that applies a file has and knows (section 11). mncf_runtime_init fills in the defaults.
#[repr(C)]
pub struct mncf_runtime {
    pub platform: *const c_char,
    pub game_id: *const c_char,
    pub arch: *const c_char,
    pub modules: *const mncf_module,
    pub module_count: usize,
    pub regions: *const mncf_region,
    pub region_count: usize,
    pub read: mncf_read_fn,
    pub read_ctx: *mut c_void,
    pub capabilities: c_uint,
    pub extensions: *const *const c_char,
    pub extension_count: usize,
    pub raw_syntaxes: *const *const c_char,
    pub raw_syntax_count: usize,
    pub build: *const c_char,
    pub held: *const *const c_char,
    pub held_count: usize,
    pub unsupported: *const *const c_char,
    pub unsupported_count: usize,
    pub rewritten: *const mncf_rewritten,
    pub rewritten_count: usize,
}

/// Fills in a runtime of a platform with every capability, the extensions raw/1 and arm64-imm/1, the raw syntax
/// atmosphere, and nothing else.
#[no_mangle]
pub unsafe extern "C" fn mncf_runtime_init(rt: *mut mncf_runtime, platform: *const c_char) {
    let Some(rt) = rt.as_mut() else { return };
    *rt = mncf_runtime {
        platform,
        game_id: ptr::null(),
        arch: ptr::null(),
        modules: ptr::null(),
        module_count: 0,
        regions: ptr::null(),
        region_count: 0,
        read: None,
        read_ctx: ptr::null_mut(),
        capabilities: MNCF_CAP_ALL,
        extensions: EXTENSIONS.0.as_ptr(),
        extension_count: 2,
        raw_syntaxes: RAW_SYNTAXES.0.as_ptr(),
        raw_syntax_count: 1,
        build: ptr::null(),
        held: ptr::null(),
        held_count: 0,
        unsupported: ptr::null(),
        unsupported_count: 0,
        rewritten: ptr::null(),
        rewritten_count: 0,
    };
}

fn reader(
    read: unsafe extern "C" fn(*mut c_void, u64, *mut c_void, usize) -> c_int,
    ctx: *mut c_void,
) -> impl Fn(u64, usize) -> Option<Vec<u8>> {
    move |address, size| {
        let mut buf = vec![0u8; size];
        // SAFETY: the caller's reader writes at most `size` bytes into the buffer it is given.
        let ok = unsafe { read(ctx, address, buf.as_mut_ptr() as *mut c_void, size) };
        if ok != 0 {
            Some(buf)
        } else {
            None
        }
    }
}

/// The Rust runtime of a C runtime: everything it points at is copied.
unsafe fn runtime(rt: &mncf_runtime) -> Runtime {
    let mut out = Runtime::new(text(rt.platform).unwrap_or(""));
    out.game_id = text(rt.game_id).map(str::to_string);
    out.arch = text(rt.arch).map(str::to_string);
    for m in items(rt.modules, rt.module_count) {
        let data = if m.data.is_null() { None } else { Some(Arc::new(items(m.data, m.data_size).to_vec())) };
        let mut sections = Vec::new();
        for (has, name, s, e) in [
            (m.has_code, "code", m.code_start, m.code_end),
            (m.has_rodata, "rodata", m.rodata_start, m.rodata_end),
            (m.has_data, "data", m.data_start, m.data_end),
        ] {
            if has != 0 {
                sections.push((name.to_string(), (s as usize, e as usize)));
            }
        }
        let size = if m.has_size != 0 { Some(m.size as usize) } else { None };
        let module = Module::new(text(m.id), m.base, data, size, Some(sections));
        out.modules.push((text(m.name).unwrap_or("").to_string(), module));
    }
    for r in items(rt.regions, rt.region_count) {
        out.regions.push((text(r.name).unwrap_or("").to_string(), (r.base, r.size)));
    }
    if let Some(read) = rt.read {
        out.memory = Some(Box::new(reader(read, rt.read_ctx)));
    }
    out.capabilities = CAPABILITIES
        .iter()
        .enumerate()
        .filter(|(i, _)| rt.capabilities & (1 << i) != 0)
        .map(|(_, c)| c.to_string())
        .collect();
    out.extensions = texts(rt.extensions, rt.extension_count).into_iter().collect();
    out.raw_syntaxes = texts(rt.raw_syntaxes, rt.raw_syntax_count).into_iter().collect();
    out.build = text(rt.build).map(str::to_string);
    out.held = texts(rt.held, rt.held_count).into_iter().collect();
    out.unsupported =
        texts(rt.unsupported, rt.unsupported_count).into_iter().filter(|u| FEATURES.contains(&u.as_str())).collect();
    for r in items(rt.rewritten, rt.rewritten_count) {
        out.rewritten
            .entry(text(r.module).unwrap_or("").to_string())
            .or_default()
            .push((r.offset as i128, r.length as i128));
    }
    out
}

/// A value the player chose: "cheat.value" and the number.
#[repr(C)]
pub struct mncf_choice_value {
    pub key: *const c_char,
    pub value: mncf_number,
}

/// What the player chose: cheats switched on or off against their default, and values.
#[repr(C)]
pub struct mncf_choices {
    pub on: *const *const c_char,
    pub on_count: usize,
    pub off: *const *const c_char,
    pub off_count: usize,
    pub values: *const mncf_choice_value,
    pub value_count: usize,
}

unsafe fn choices(c: *const mncf_choices) -> Choices {
    let Some(c) = c.as_ref() else { return Choices::default() };
    let mut values = Table::new();
    for v in items(c.values, c.value_count) {
        if let Some(k) = text(v.key) {
            values.insert(k, from_c(&v.value));
        }
    }
    Choices::new(texts(c.on, c.on_count), texts(c.off, c.off_count), values)
}

// ---- names

pub type mncf_state = c_int;
pub const MNCF_STATE_OFF: mncf_state = 0;
pub const MNCF_STATE_ON: mncf_state = 1;
pub const MNCF_STATE_WAITING: mncf_state = 2;
pub const MNCF_STATE_REFUSED: mncf_state = 3;

pub type mncf_type = c_int;
pub const MNCF_TYPE_NONE: mncf_type = 0;
pub const MNCF_TYPE_U8: mncf_type = 1;
pub const MNCF_TYPE_U16: mncf_type = 2;
pub const MNCF_TYPE_U32: mncf_type = 3;
pub const MNCF_TYPE_U64: mncf_type = 4;
pub const MNCF_TYPE_S8: mncf_type = 5;
pub const MNCF_TYPE_S16: mncf_type = 6;
pub const MNCF_TYPE_S32: mncf_type = 7;
pub const MNCF_TYPE_S64: mncf_type = 8;
pub const MNCF_TYPE_F32: mncf_type = 9;
pub const MNCF_TYPE_F64: mncf_type = 10;
pub const MNCF_TYPE_BOOL: mncf_type = 11;
pub const MNCF_TYPE_BYTES: mncf_type = 12;
const TYPES: [&str; 12] = ["u8", "u16", "u32", "u64", "s8", "s16", "s32", "s64", "f32", "f64", "bool", "bytes"];
pub type mncf_op_kind = c_int;
pub const MNCF_OP_PATCH: mncf_op_kind = 1;
pub const MNCF_OP_WRITE: mncf_op_kind = 2;
pub const MNCF_OP_OVERRIDE: mncf_op_kind = 3;
pub const MNCF_OP_READ: mncf_op_kind = 4;
pub const MNCF_OP_WHEN: mncf_op_kind = 5;
pub const MNCF_OP_RAW: mncf_op_kind = 6;
const OP_KINDS: [&str; 6] = ["patch", "write", "override", "read", "when", "raw"];
pub type mncf_action = c_int;
pub const MNCF_ACTION_NONE: mncf_action = 0;
pub const MNCF_ACTION_RETURN: mncf_action = 1;
pub const MNCF_ACTION_SKIP: mncf_action = 2;
pub type mncf_compare = c_int;
pub const MNCF_COMPARE_NONE: mncf_compare = 0;
pub const MNCF_COMPARE_EQ: mncf_compare = 1;
pub const MNCF_COMPARE_NE: mncf_compare = 2;
pub const MNCF_COMPARE_LT: mncf_compare = 3;
pub const MNCF_COMPARE_LE: mncf_compare = 4;
pub const MNCF_COMPARE_GT: mncf_compare = 5;
pub const MNCF_COMPARE_GE: mncf_compare = 6;
pub const MNCF_COMPARE_AND: mncf_compare = 7;
pub const MNCF_COMPARE_NAND: mncf_compare = 8;
pub const MNCF_COMPARE_BETWEEN: mncf_compare = 9;
pub const MNCF_COMPARE_CHANGED: mncf_compare = 10;
const COMPARES: [&str; 10] = ["==", "!=", "<", "<=", ">", ">=", "&", "!&", "between", "changed"];
pub type mncf_when_value = c_int;
pub const MNCF_WHEN_NONE: mncf_when_value = 0;
pub const MNCF_WHEN_NUMBER: mncf_when_value = 1;
pub const MNCF_WHEN_RANGE: mncf_when_value = 2;
pub const MNCF_WHEN_PLACE: mncf_when_value = 3;
pub type mncf_uses = c_int;
pub const MNCF_USES_NONE: mncf_uses = 0;
pub const MNCF_USES_CORE: mncf_uses = 1;
pub const MNCF_USES_RAW: mncf_uses = 2;
pub type mncf_change_kind = c_int;
pub const MNCF_CHANGE_PATCH: mncf_change_kind = 1;
pub const MNCF_CHANGE_RESTORE: mncf_change_kind = 2;
pub const MNCF_CHANGE_HOOK: mncf_change_kind = 3;
pub const MNCF_CHANGE_UNHOOK: mncf_change_kind = 4;
pub const MNCF_CHANGE_WRITE: mncf_change_kind = 5;
pub const MNCF_CHANGE_RAW: mncf_change_kind = 6;
const CHANGE_KINDS: [&str; 6] = ["patch", "restore", "hook", "unhook", "write", "raw"];

fn code_of(list: &[&str], name: &str) -> c_int {
    list.iter().position(|x| *x == name).map_or(0, |i| i as c_int + 1)
}

fn action_code(a: Option<&str>) -> mncf_action {
    match a {
        Some("return") => MNCF_ACTION_RETURN,
        Some("skip") => MNCF_ACTION_SKIP,
        _ => MNCF_ACTION_NONE,
    }
}

fn state_code(s: &str) -> mncf_state {
    match s {
        "on" => MNCF_STATE_ON,
        "waiting" => MNCF_STATE_WAITING,
        "refused" => MNCF_STATE_REFUSED,
        _ => MNCF_STATE_OFF,
    }
}

fn static_name(names: &'static [&'static CStr], i: c_int) -> *const c_char {
    usize::try_from(i).ok().and_then(|i| names.get(i)).map_or(c"".as_ptr(), |s| s.as_ptr())
}

#[no_mangle]
pub extern "C" fn mncf_state_name(state: mncf_state) -> *const c_char {
    static_name(&[c"off", c"on", c"waiting", c"refused"], state)
}

#[no_mangle]
pub extern "C" fn mncf_type_name(t: mncf_type) -> *const c_char {
    static_name(
        &[c"", c"u8", c"u16", c"u32", c"u64", c"s8", c"s16", c"s32", c"s64", c"f32", c"f64", c"bool", c"bytes"],
        t,
    )
}

#[no_mangle]
pub extern "C" fn mncf_op_name(kind: mncf_op_kind) -> *const c_char {
    static_name(&[c"", c"patch", c"write", c"override", c"read", c"when", c"raw"], kind)
}

#[no_mangle]
pub extern "C" fn mncf_compare_name(op: mncf_compare) -> *const c_char {
    static_name(&[c"", c"==", c"!=", c"<", c"<=", c">", c">=", c"&", c"!&", c"between", c"changed"], op)
}

#[no_mangle]
pub extern "C" fn mncf_change_name(kind: mncf_change_kind) -> *const c_char {
    static_name(&[c"", c"patch", c"restore", c"hook", c"unhook", c"write", c"raw"], kind)
}

// ---- evaluating

/// An operation of a cheat, resolved for the runtime (section 11.2).
#[repr(C)]
pub struct mncf_op {
    pub kind: mncf_op_kind,
    pub resolved: c_int,
    pub address: u64,
    pub module: *const c_char,
    pub offset: u64,
    pub r#type: mncf_type,
    pub expect: *const u8,
    pub expect_size: usize,
    pub bytes: *const u8,
    pub size: usize,
    pub action: mncf_action,
    pub has_value: c_int,
    pub value: mncf_number,
    pub compare: mncf_compare,
    pub value_kind: mncf_when_value,
    pub low: mncf_number,
    pub high: mncf_number,
    pub other_address: u64,
    pub other_type: mncf_type,
    pub label: *const c_char,
    pub syntax: *const c_char,
    pub build: *const c_char,
    pub code: *const c_char,
}

#[repr(C)]
pub struct mncf_cheat_result {
    pub id: *const c_char,
    pub state: mncf_state,
    pub reason: *const c_char,
    pub uses: mncf_uses,
    pub ops: *const mncf_op,
    pub op_count: usize,
}

/// The strings and bytes that the structures of a result point at.
#[derive(Default)]
struct Store {
    strings: Vec<CString>,
    blobs: Vec<Vec<u8>>,
    ops: Vec<Vec<mncf_op>>,
}

impl Store {
    fn s(&mut self, v: Option<&str>) -> *const c_char {
        match v {
            None => ptr::null(),
            Some(v) => {
                let c = cstring(v);
                let p = c.as_ptr();
                self.strings.push(c);
                p
            }
        }
    }
    fn b(&mut self, v: Option<&Vec<u8>>) -> (*const u8, usize) {
        match v {
            None => (ptr::null(), 0),
            Some(v) => {
                let c = v.clone();
                let (p, n) = (start(&c), c.len());
                self.blobs.push(c);
                (p, n)
            }
        }
    }
}

fn op_to_c(op: &ResolvedOp, store: &mut Store) -> mncf_op {
    let (expect, expect_size) = store.b(op.expect.as_ref());
    let (bytes, size) = store.b(op.bytes.as_ref());
    let mut out = mncf_op {
        kind: code_of(&OP_KINDS, &op.kind),
        resolved: c_int::from(op.address.is_some() || op.kind == "raw"),
        address: op.address.unwrap_or(0),
        module: store.s(op.module.as_deref()),
        offset: op.offset.unwrap_or(0) as u64,
        r#type: op.typ.as_deref().map_or(0, |t| code_of(&TYPES, t)),
        expect,
        expect_size,
        bytes,
        size,
        action: action_code(op.action.as_deref()),
        has_value: 0,
        value: NO_NUMBER,
        compare: op.op.as_deref().map_or(0, |o| code_of(&COMPARES, o)),
        value_kind: 0,
        low: NO_NUMBER,
        high: NO_NUMBER,
        other_address: 0,
        other_type: 0,
        label: store.s(op.label.as_deref()),
        syntax: store.s(op.syntax.as_deref()),
        build: store.s(op.build.as_deref()),
        code: store.s(op.code.as_deref()),
    };
    match &op.value {
        None => {}
        Some(Value::Array(range)) if range.len() == 2 => {
            out.value_kind = MNCF_WHEN_RANGE;
            out.low = value_to_c(&range[0]);
            out.high = value_to_c(&range[1]);
        }
        Some(Value::Table(place)) => {
            out.value_kind = MNCF_WHEN_PLACE;
            out.other_address = place.get("address").and_then(Value::as_int).unwrap_or(0) as u64;
            out.other_type = place.get("type").and_then(Value::as_str).map_or(0, |t| code_of(&TYPES, t));
        }
        Some(v) => {
            out.has_value = 1;
            out.value = value_to_c(v);
            if op.kind == "when" {
                out.value_kind = MNCF_WHEN_NUMBER;
            }
        }
    }
    out
}

/// The build that runs and every cheat's state, reason and resolved operations.
pub struct mncf_evaluation {
    build: Option<CString>,
    results: Vec<mncf_cheat_result>,
    _store: Store,
}

/// The build that runs and every cheat's state, reason and resolved operations. choices may be NULL.
#[no_mangle]
pub unsafe extern "C" fn mncf_evaluate(
    file: *const mncf_file,
    rt: *const mncf_runtime,
    choices_: *const mncf_choices,
    err: *mut mncf_error,
) -> *mut mncf_evaluation {
    clear_error(err);
    let (Some(f), Some(rt)) = (file.as_ref(), rt.as_ref()) else {
        set_error(err, "argument", "a file and a runtime are needed");
        return ptr::null_mut();
    };
    let ev = evaluate(&f.file, &runtime(rt), &choices(choices_));
    let mut store = Store::default();
    let mut results = Vec::new();
    for c in &ev.cheats {
        let ops: Vec<mncf_op> = c.ops.iter().map(|op| op_to_c(op, &mut store)).collect();
        let (p, n) = (start(&ops), ops.len());
        store.ops.push(ops);
        results.push(mncf_cheat_result {
            id: store.s(Some(&c.id)),
            state: state_code(&c.state),
            reason: store.s(Some(&c.reason)),
            uses: match c.uses.as_str() {
                "core" => MNCF_USES_CORE,
                "raw" => MNCF_USES_RAW,
                _ => MNCF_USES_NONE,
            },
            ops: p,
            op_count: n,
        });
    }
    let build = ev.build.as_deref().map(cstring);
    Box::into_raw(Box::new(mncf_evaluation { build, results, _store: store }))
}

#[no_mangle]
pub unsafe extern "C" fn mncf_evaluation_free(ev: *mut mncf_evaluation) {
    if !ev.is_null() {
        drop(Box::from_raw(ev));
    }
}

/// The key of the build that runs, or NULL.
#[no_mangle]
pub unsafe extern "C" fn mncf_evaluation_build(ev: *const mncf_evaluation) -> *const c_char {
    ev.as_ref().and_then(|e| e.build.as_ref()).map_or(ptr::null(), |b| b.as_ptr())
}

#[no_mangle]
pub unsafe extern "C" fn mncf_evaluation_count(ev: *const mncf_evaluation) -> usize {
    ev.as_ref().map_or(0, |e| e.results.len())
}

#[no_mangle]
pub unsafe extern "C" fn mncf_evaluation_cheat(ev: *const mncf_evaluation, i: usize) -> *const mncf_cheat_result {
    ev.as_ref().and_then(|e| e.results.get(i)).map_or(ptr::null(), |r| r as *const _)
}

// ---- passes

#[repr(C)]
pub struct mncf_change {
    pub kind: mncf_change_kind,
    pub address: u64,
    pub bytes: *const u8,
    pub size: usize,
    pub cheat: *const c_char,
    pub action: mncf_action,
    pub has_value: c_int,
    pub value: mncf_number,
    pub syntax: *const c_char,
    pub build: *const c_char,
    pub code: *const c_char,
}

/// A value a monitor read in a pass.
#[repr(C)]
pub struct mncf_shown {
    pub cheat: *const c_char,
    pub label: *const c_char,
    pub r#type: mncf_type,
    pub value: mncf_number,
}

/// What one pass did. Code changes come first, in address order, then writes and raw entries in file order.
#[repr(C)]
pub struct mncf_pass {
    pub number: u64,
    pub changes: *const mncf_change,
    pub change_count: usize,
    pub shown: *const mncf_shown,
    pub shown_count: usize,
}

/// The cheats of a file in one runtime, pass by pass.
pub struct mncf_engine {
    engine: Engine,
    build: Option<CString>,
    reasons: Vec<CString>,
    changes: Vec<mncf_change>,
    shown: Vec<mncf_shown>,
    store: Store,
}

/// The cheats of a file in one runtime, pass by pass. rate is the number of passes per second, above 0. The
/// runtime and what it points at are copied; its reader is called until the engine is freed.
#[no_mangle]
pub unsafe extern "C" fn mncf_engine_new(
    file: *const mncf_file,
    rt: *const mncf_runtime,
    choices_: *const mncf_choices,
    rate: f64,
    err: *mut mncf_error,
) -> *mut mncf_engine {
    clear_error(err);
    let (Some(f), Some(rt)) = (file.as_ref(), rt.as_ref()) else {
        set_error(err, "argument", "a file and a runtime are needed");
        return ptr::null_mut();
    };
    match Engine::new(f.file.clone(), runtime(rt), &choices(choices_), rate) {
        Ok(engine) => {
            let build = engine.build.as_deref().map(cstring);
            let mut e = mncf_engine {
                engine,
                build,
                reasons: Vec::new(),
                changes: Vec::new(),
                shown: Vec::new(),
                store: Store::default(),
            };
            e.refresh_reasons();
            Box::into_raw(Box::new(e))
        }
        Err(m) => {
            set_error(err, "argument", &m);
            ptr::null_mut()
        }
    }
}

impl mncf_engine {
    fn refresh_reasons(&mut self) {
        self.reasons = self.engine.states().iter().map(|s| cstring(&s.reason)).collect();
    }

    fn keep(
        &mut self,
        number: u64,
        changes: &[Change],
        shown: &[(String, Vec<crate::engine::Shown>)],
        out: *mut mncf_pass,
    ) {
        let mut store = Store::default();
        self.changes = changes
            .iter()
            .map(|ch| {
                let (b, n) = store.b(ch.bytes.as_ref());
                mncf_change {
                    kind: code_of(&CHANGE_KINDS, &ch.kind),
                    address: ch.address.unwrap_or(0),
                    bytes: b,
                    size: n,
                    cheat: store.s(ch.cheat.as_deref()),
                    action: action_code(ch.action.as_deref()),
                    has_value: c_int::from(ch.value.is_some()),
                    value: ch.value.map_or(NO_NUMBER, to_c),
                    syntax: store.s(ch.syntax.as_deref()),
                    build: store.s(ch.build.as_deref()),
                    code: store.s(ch.code.as_deref()),
                }
            })
            .collect();
        self.shown = shown
            .iter()
            .flat_map(|(id, values)| values.iter().map(move |v| (id, v)))
            .map(|(id, v)| mncf_shown {
                cheat: store.s(Some(id)),
                label: store.s(v.label.as_deref()),
                r#type: code_of(&TYPES, &v.typ),
                value: to_c(v.value),
            })
            .collect();
        self.store = store;
        self.refresh_reasons();
        // SAFETY: out was checked for NULL by the caller.
        if let Some(o) = unsafe { out.as_mut() } {
            *o = mncf_pass {
                number,
                changes: start(&self.changes),
                change_count: self.changes.len(),
                shown: start(&self.shown),
                shown_count: self.shown.len(),
            };
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn mncf_engine_free(eng: *mut mncf_engine) {
    if !eng.is_null() {
        drop(Box::from_raw(eng));
    }
}

/// Switches a cheat on or off as the player does. A master cheat and a refused cheat are not switched.
#[no_mangle]
pub unsafe extern "C" fn mncf_engine_switch(
    eng: *mut mncf_engine,
    cheat_id: *const c_char,
    on: c_int,
    is_on: *mut c_int,
) -> mncf_status {
    let (Some(e), Some(id)) = (eng.as_mut(), text(cheat_id)) else { return MNCF_ERR_ARGUMENT };
    match e.engine.switch(id, on != 0) {
        Ok(now) => {
            if let Some(o) = is_on.as_mut() {
                *o = c_int::from(now);
            }
            e.refresh_reasons();
            MNCF_OK
        }
        Err(_) => MNCF_ERR_ARGUMENT,
    }
}

/// Sets a value: "cheat.value". A value that does not fit refuses the cheat with value-out-of-range.
#[no_mangle]
pub unsafe extern "C" fn mncf_engine_set_value(
    eng: *mut mncf_engine,
    key: *const c_char,
    value: mncf_number,
) -> mncf_status {
    let (Some(e), Some(k)) = (eng.as_mut(), text(key)) else { return MNCF_ERR_ARGUMENT };
    match e.engine.set_value(k, from_c(&value)) {
        Ok(()) => {
            e.refresh_reasons();
            MNCF_OK
        }
        Err(_) => MNCF_ERR_ARGUMENT,
    }
}

/// The buttons held from now on.
#[no_mangle]
pub unsafe extern "C" fn mncf_engine_hold(
    eng: *mut mncf_engine,
    buttons: *const *const c_char,
    count: usize,
) -> mncf_status {
    let Some(e) = eng.as_mut() else { return MNCF_ERR_ARGUMENT };
    e.engine.hold(&texts(buttons, count));
    MNCF_OK
}

/// A press shorter than a pass, "ZL+R".
#[no_mangle]
pub unsafe extern "C" fn mncf_engine_press(eng: *mut mncf_engine, combination: *const c_char) -> mncf_status {
    let (Some(e), Some(c)) = (eng.as_mut(), text(combination)) else { return MNCF_ERR_ARGUMENT };
    e.engine.press(c);
    MNCF_OK
}

/// Runs one pass. read reads guest memory as it is at this pass (NULL: the runtime's reader); now is the time in
/// seconds, or NULL to count passes. The changes stay valid until the next call on the engine.
#[no_mangle]
pub unsafe extern "C" fn mncf_engine_tick(
    eng: *mut mncf_engine,
    read: mncf_read_fn,
    read_ctx: *mut c_void,
    now: *const f64,
    out: *mut mncf_pass,
) -> mncf_status {
    let Some(e) = eng.as_mut() else { return MNCF_ERR_ARGUMENT };
    if out.is_null() {
        return MNCF_ERR_ARGUMENT;
    }
    let reader_fn = read.map(|r| reader(r, read_ctx));
    let p =
        e.engine.tick(reader_fn.as_ref().map(|r| r as &dyn Fn(u64, usize) -> Option<Vec<u8>>), now.as_ref().copied());
    e.keep(p.number, &p.changes, &p.shown, out);
    MNCF_OK
}

/// Switches every cheat off; out gets the changes that put back every place the cheats changed.
#[no_mangle]
pub unsafe extern "C" fn mncf_engine_stop(eng: *mut mncf_engine, out: *mut mncf_pass) -> mncf_status {
    let Some(e) = eng.as_mut() else { return MNCF_ERR_ARGUMENT };
    if out.is_null() {
        return MNCF_ERR_ARGUMENT;
    }
    let changes = e.engine.stop();
    e.keep(0, &changes, &[], out);
    MNCF_OK
}

/// The build that runs, or NULL.
#[no_mangle]
pub unsafe extern "C" fn mncf_engine_build(eng: *const mncf_engine) -> *const c_char {
    eng.as_ref().and_then(|e| e.build.as_ref()).map_or(ptr::null(), |b| b.as_ptr())
}

/// A cheat's state now, by its index in the file; *reason gets its reason ("" for none).
#[no_mangle]
pub unsafe extern "C" fn mncf_engine_state(
    eng: *const mncf_engine,
    index: usize,
    reason: *mut *const c_char,
) -> mncf_state {
    let Some(e) = eng.as_ref() else { return MNCF_STATE_OFF };
    let states = e.engine.states();
    let Some(s) = states.get(index) else { return MNCF_STATE_OFF };
    if let Some(r) = reason.as_mut() {
        *r = e.reasons.get(index).map_or(c"".as_ptr(), |c| c.as_ptr());
    }
    state_code(&s.state)
}

// ---- converting (not in the C library)

/// One Atmosphère cheat file for one build. `module` is the bytes of the build's main module (an NSO file, or a
/// plain image of code), or NULL; with it, patches get `expect` and patterns.
#[repr(C)]
pub struct mncf_atmosphere_source {
    pub build_id: *const c_char,
    pub text: *const c_char,
    pub version: *const c_char,
    pub module: *const u8,
    pub module_size: usize,
    pub build_key: *const c_char,
}

/// One IPS, IPS32 or IPSwitch patch file and the bytes of the module it patches (an NSO file, or a plain image).
#[repr(C)]
pub struct mncf_patch_source {
    pub data: *const u8,
    pub size: usize,
    pub module: *const u8,
    pub module_size: usize,
    pub file_name: *const c_char,
    pub set_name: *const c_char,
    /// "main" where NULL.
    pub module_name: *const c_char,
    pub build_id: *const c_char,
    pub version: *const c_char,
    pub build_key: *const c_char,
}

/// What a conversion gives the converted file. NULL strings are not given; `values` turns movz and fmov patches
/// into values the player sets.
#[repr(C)]
pub struct mncf_convert_options {
    pub game_id: *const c_char,
    /// "switch" where NULL.
    pub platform: *const c_char,
    pub game_name: *const c_char,
    pub name: *const c_char,
    pub origin: *const c_char,
    pub authors: *const *const c_char,
    pub author_count: usize,
    pub values: c_int,
}

unsafe fn options(o: &mncf_convert_options) -> Options {
    let mut out = Options::new(text(o.game_id).unwrap_or(""));
    if let Some(p) = text(o.platform) {
        out.platform = p.to_string();
    }
    out.game_name = text(o.game_name).map(str::to_string);
    out.name = text(o.name).map(str::to_string);
    out.origin = text(o.origin).map(str::to_string);
    out.authors = if o.authors.is_null() { None } else { Some(texts(o.authors, o.author_count)) };
    out.asm = false;
    out.values = o.values != 0;
    out
}

unsafe fn module_arg(p: *const u8, n: usize, err: *mut mncf_error) -> Result<Option<crate::module::CodeModule>, ()> {
    if p.is_null() {
        return Ok(None);
    }
    module_from_bytes(items(p, n)).map(Some).map_err(|e| {
        set_error(err, "argument", &format!("the module: {}", e.0));
    })
}

/// The `.mncf` text of one or more Atmosphère cheat files of the same game. NULL with err (`atmosphere` or
/// `source`) when they cannot become a file. The caller frees the text with mncf_string_free.
#[no_mangle]
pub unsafe extern "C" fn mncf_convert_atmosphere(
    sources: *const mncf_atmosphere_source,
    count: usize,
    opts: *const mncf_convert_options,
    err: *mut mncf_error,
) -> *mut c_char {
    clear_error(err);
    let Some(o) = opts.as_ref().filter(|o| !o.game_id.is_null()) else {
        set_error(err, "argument", "options with a game ID are needed");
        return ptr::null_mut();
    };
    let mut list = Vec::new();
    for s in items(sources, count) {
        let (Some(build_id), Some(t)) = (text(s.build_id), text(s.text)) else {
            set_error(err, "argument", "each source needs a build ID and its text in UTF-8");
            return ptr::null_mut();
        };
        let Ok(module) = module_arg(s.module, s.module_size, err) else { return ptr::null_mut() };
        list.push(Source {
            build_id: build_id.to_string(),
            text: t.to_string(),
            version: text(s.version).map(str::to_string),
            module,
            build_key: text(s.build_key).map(str::to_string),
        });
    }
    match convert::from_atmosphere(&list, &options(o)) {
        Ok(c) => owned(&c.text),
        Err(e) => {
            set_error(err, &e.code, &e.message);
            ptr::null_mut()
        }
    }
}

/// The `.mncf` text of one or more patch files of the same game. NULL with err (`patch` or `source`) when they
/// cannot become a file. The caller frees the text with mncf_string_free.
#[no_mangle]
pub unsafe extern "C" fn mncf_convert_patches(
    sources: *const mncf_patch_source,
    count: usize,
    opts: *const mncf_convert_options,
    err: *mut mncf_error,
) -> *mut c_char {
    clear_error(err);
    let Some(o) = opts.as_ref().filter(|o| !o.game_id.is_null()) else {
        set_error(err, "argument", "options with a game ID are needed");
        return ptr::null_mut();
    };
    let mut list = Vec::new();
    for s in items(sources, count) {
        let Ok(module) = module_arg(s.module, s.module_size, err) else { return ptr::null_mut() };
        list.push(PatchSource {
            data: items(s.data, s.size).to_vec(),
            module,
            file_name: text(s.file_name).map(str::to_string),
            set_name: text(s.set_name).map(str::to_string),
            module_name: text(s.module_name).unwrap_or("main").to_string(),
            build_id: text(s.build_id).map(str::to_string),
            version: text(s.version).map(str::to_string),
            build_key: text(s.build_key).map(str::to_string),
        });
    }
    match convert::from_patches(&list, &options(o)) {
        Ok(c) => owned(&c.text),
        Err(e) => {
            set_error(err, &e.code, &e.message);
            ptr::null_mut()
        }
    }
}

/// One build of a loaded file as an Atmosphère cheat file, within Atmosphère's limits: the text, and in *name the
/// file name (`<build ID>.txt`). `module` is the main module of that build, or NULL; `prefer` is "raw" or "core"
/// (NULL: "raw"). The caller frees both with mncf_string_free. NULL with err for a build the file does not have
/// and no module names.
#[no_mangle]
pub unsafe extern "C" fn mncf_to_atmosphere(
    file: *const mncf_file,
    build: *const c_char,
    module: *const u8,
    module_size: usize,
    prefer: *const c_char,
    name: *mut *mut c_char,
    err: *mut mncf_error,
) -> *mut c_char {
    clear_error(err);
    let (Some(f), Some(b)) = (file.as_ref(), text(build)) else {
        set_error(err, "argument", "a file and a build are needed");
        return ptr::null_mut();
    };
    let Ok(m) = module_arg(module, module_size, err) else { return ptr::null_mut() };
    let r = convert::to_atmosphere(
        &f.file,
        b,
        m.as_ref(),
        text(prefer).unwrap_or("raw"),
        None,
        None,
        &convert::ATMOSPHERE_LIMITS,
    );
    match r {
        Ok((file_name, text, _)) => {
            if let Some(n) = name.as_mut() {
                *n = owned(&file_name);
            }
            owned(&text)
        }
        Err(e) => {
            set_error(err, &e.code, &e.message);
            ptr::null_mut()
        }
    }
}
