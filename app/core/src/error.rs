//! The one error type of the crate. Its text is the text the Python tools print after `mistel <command>: `.

use std::fmt;

use serde::Serialize;

/// What went wrong, by kind, with the message a person reads. `code` is the reason code of the spec (Appendix D) where
/// the `.mncf` library gave one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A file that cannot be used at all: the spec's code and message.
    Mncf(mncf::MncfError),
    /// A `.pnk` kit archive or manifest that failed format validation.
    Pnk(pnk::PnkError),
    /// A key file, a signature or a pack that cannot be made.
    Key(String),
    /// A new version that cannot be made.
    Release(String),
    /// A port that cannot be made.
    Port(String),
    /// A code module that cannot be read.
    Module(String),
    /// An argument that does not fit.
    Value(String),
    /// A file that cannot be read or written.
    Io(String),
    /// The OS keychain refused or failed.
    Keychain(String),
    /// The caller cancelled a long run.
    Cancelled,
    /// A failure with a stable code that the app explains as a problem (see `problem.rs`).
    Coded { code: &'static str, message: String },
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn kind(&self) -> &'static str {
        match self {
            Error::Mncf(_) => "mncf",
            Error::Pnk(_) => "pnk",
            Error::Key(_) => "key",
            Error::Release(_) => "release",
            Error::Port(_) => "port",
            Error::Module(_) => "module",
            Error::Value(_) => "value",
            Error::Io(_) => "io",
            Error::Keychain(_) => "keychain",
            Error::Cancelled => "cancelled",
            Error::Coded { .. } => "coded",
        }
    }

    /// An error with a stable problem code; the message stays the text a person reads.
    pub fn coded(code: &'static str, message: impl Into<String>) -> Error {
        Error::Coded { code, message: message.into() }
    }

    /// The stable code of this error, where it has one.
    pub fn code(&self) -> Option<&str> {
        match self {
            Error::Mncf(e) => Some(e.code.as_str()),
            Error::Pnk(e) => Some(e.code.as_str()),
            Error::Coded { code, .. } => Some(code),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Mncf(e) => write!(f, "{}", e),
            Error::Pnk(e) => write!(f, "{}", e),
            Error::Key(m)
            | Error::Release(m)
            | Error::Port(m)
            | Error::Module(m)
            | Error::Value(m)
            | Error::Io(m)
            | Error::Keychain(m) => f.write_str(m),
            Error::Cancelled => f.write_str("cancelled"),
            Error::Coded { message, .. } => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

impl From<mncf::MncfError> for Error {
    fn from(e: mncf::MncfError) -> Error {
        Error::Mncf(e)
    }
}

impl From<pnk::PnkError> for Error {
    fn from(e: pnk::PnkError) -> Error {
        Error::Pnk(e)
    }
}

impl From<mncf::module::ModuleError> for Error {
    fn from(e: mncf::module::ModuleError) -> Error {
        Error::Module(e.0)
    }
}

/// The text Python gives an OSError for the same failure, where it is one people meet.
pub fn io_error(path: &std::path::Path, e: &std::io::Error) -> Error {
    let text = path.to_string_lossy();
    // Python names the path as pathlib writes it, with the system's separator
    let text = if cfg!(windows) { text.replace('/', "\\") } else { text.into_owned() };
    let p = crate::text::repr(&text);
    Error::Io(match e.kind() {
        std::io::ErrorKind::NotFound => format!("[Errno 2] No such file or directory: {}", p),
        std::io::ErrorKind::PermissionDenied => format!("[Errno 13] Permission denied: {}", p),
        _ => format!("{}: {}", p, e),
    })
}

/// Reads a whole file, with Python's error text.
pub fn read(path: &std::path::Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| io_error(path, &e))
}

/// Writes a whole file, with Python's error text.
pub fn write(path: &std::path::Path, data: &[u8]) -> Result<()> {
    std::fs::write(path, data).map_err(|e| io_error(path, &e))
}

/// Writes a whole file through a staged file beside it and a rename, so that the path holds either its old bytes or
/// all of the new ones, never half of them. The staged file has a name no other file has and is gone when the write
/// or the rename fails. A symbolic link is followed, so that the file it points to gets the bytes and the link stays;
/// the file keeps its permissions.
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let linked = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
    let target = if linked { std::fs::canonicalize(path).map_err(|e| io_error(path, &e))? } else { path.to_path_buf() };
    let path = target.as_path();
    let before = std::fs::metadata(path).ok().map(|m| m.permissions());
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let part =
        path.with_file_name(format!(".{}.{}-{}.part", name, std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let staged = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)
        .and_then(|mut f| f.write_all(data).and_then(|()| f.sync_all()))
        .and_then(|()| before.map_or(Ok(()), |p| std::fs::set_permissions(&part, p)))
        .map_err(|e| io_error(&part, &e))
        .and_then(|()| std::fs::rename(&part, path).map_err(|e| io_error(path, &e)));
    if staged.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    staged
}

/// For the app: `{ "kind": ..., "code": ..., "message": ... }`.
impl Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("Error", 4)?;
        st.serialize_field("kind", self.kind())?;
        st.serialize_field("code", &self.code())?;
        st.serialize_field("message", &self.to_string())?;
        st.serialize_field("problem", &crate::problem::problem_for(self))?;
        st.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_writes_leave_nothing_behind_and_follow_links() {
        let d = std::env::temp_dir().join(format!("mistel-core-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("a b (ü).mncf");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        // a folder in the way: the write fails and no staged file is left
        std::fs::create_dir_all(d.join("dir.mncf").join("x")).unwrap();
        assert!(write_atomic(&d.join("dir.mncf"), b"x").is_err());
        let names: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&p, d.join("link.mncf")).unwrap();
            write_atomic(&d.join("link.mncf"), b"three").unwrap();
            assert!(std::fs::symlink_metadata(d.join("link.mncf")).unwrap().file_type().is_symlink());
            assert_eq!(std::fs::read(&p).unwrap(), b"three");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
