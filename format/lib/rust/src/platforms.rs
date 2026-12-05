//! The platforms of Appendix A: what a reader needs to know about each one.

/// One row of Appendix A.
#[derive(Debug, PartialEq, Eq)]
pub struct Platform {
    pub name: &'static str,
    game_id: GameId,
    /// The architectures a runtime of this platform can have; the first is the default.
    pub archs: &'static [&'static str],
    pub little_endian: bool,
    pub pointer_size: usize,
    /// Module names, or empty when any name is allowed.
    pub modules: &'static [&'static str],
    /// Whether module identities are build IDs in hexadecimal (prefix match) rather than `sha256:` hashes.
    pub hex_module_ids: bool,
    pub regions: &'static [&'static str],
    /// Whether `address` locations exist on this platform.
    pub addresses: bool,
    /// Button names, or empty when any upper-case name is allowed.
    pub buttons: &'static [&'static str],
}

#[derive(Debug, PartialEq, Eq)]
enum GameId {
    Hex16,
    Printable4,
    Pc,
}

const SWITCH_BUTTONS: &[&str] = &[
    "A",
    "B",
    "X",
    "Y",
    "L",
    "R",
    "ZL",
    "ZR",
    "PLUS",
    "MINUS",
    "LSTICK",
    "RSTICK",
    "DUP",
    "DDOWN",
    "DLEFT",
    "DRIGHT",
    "LSTICK_UP",
    "LSTICK_DOWN",
    "LSTICK_LEFT",
    "LSTICK_RIGHT",
    "RSTICK_UP",
    "RSTICK_DOWN",
    "RSTICK_LEFT",
    "RSTICK_RIGHT",
    "SL",
    "SR",
];
const SWITCH2_BUTTONS: &[&str] = &[
    "A",
    "B",
    "X",
    "Y",
    "L",
    "R",
    "ZL",
    "ZR",
    "PLUS",
    "MINUS",
    "LSTICK",
    "RSTICK",
    "DUP",
    "DDOWN",
    "DLEFT",
    "DRIGHT",
    "LSTICK_UP",
    "LSTICK_DOWN",
    "LSTICK_LEFT",
    "LSTICK_RIGHT",
    "RSTICK_UP",
    "RSTICK_DOWN",
    "RSTICK_LEFT",
    "RSTICK_RIGHT",
    "SL",
    "SR",
    "C",
];
const N64_BUTTONS: &[&str] =
    &["A", "B", "Z", "START", "L", "R", "CUP", "CDOWN", "CLEFT", "CRIGHT", "DUP", "DDOWN", "DLEFT", "DRIGHT"];
const SWITCH_MODULES: &[&str] = &[
    "main", "sdk", "subsdk0", "subsdk1", "subsdk2", "subsdk3", "subsdk4", "subsdk5", "subsdk6", "subsdk7", "subsdk8",
    "subsdk9",
];

pub static PLATFORMS: [Platform; 4] = [
    Platform {
        name: "switch",
        game_id: GameId::Hex16,
        archs: &["arm64"],
        little_endian: true,
        pointer_size: 8,
        modules: SWITCH_MODULES,
        hex_module_ids: true,
        regions: &["heap", "alias", "aslr"],
        addresses: false,
        buttons: SWITCH_BUTTONS,
    },
    Platform {
        name: "switch2",
        game_id: GameId::Hex16,
        archs: &["arm64"],
        little_endian: true,
        pointer_size: 8,
        modules: SWITCH_MODULES,
        hex_module_ids: true,
        regions: &["heap", "alias", "aslr"],
        addresses: false,
        buttons: SWITCH2_BUTTONS,
    },
    Platform {
        name: "n64",
        game_id: GameId::Printable4,
        archs: &["mips"],
        little_endian: false,
        pointer_size: 4,
        modules: &["rom"],
        hex_module_ids: false,
        regions: &[],
        addresses: true,
        buttons: N64_BUTTONS,
    },
    Platform {
        name: "pc",
        game_id: GameId::Pc,
        archs: &["x86-64", "arm64"],
        little_endian: true,
        pointer_size: 8,
        modules: &[],
        hex_module_ids: false,
        regions: &[],
        addresses: false,
        buttons: &[],
    },
];

/// The platform of that name, or None.
pub fn platform(name: &str) -> Option<&'static Platform> {
    PLATFORMS.iter().find(|p| p.name == name)
}

impl Platform {
    pub fn valid_game_id(&self, s: &str) -> bool {
        match self.game_id {
            GameId::Hex16 => s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()),
            GameId::Printable4 => s.len() == 4 && s.bytes().all(|b| (0x21..=0x7E).contains(&b)),
            // ^[a-z0-9-]+:\S+\Z
            GameId::Pc => match s.split_once(':') {
                Some((store, rest)) => {
                    !store.is_empty()
                        && store.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                        && !rest.is_empty()
                        && !rest.chars().any(is_py_space)
                }
                None => false,
            },
        }
    }

    pub fn valid_module_id(&self, s: &str) -> bool {
        if self.hex_module_ids {
            (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
        } else {
            s.strip_prefix("sha256:").is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        }
    }

    /// Whether a module identity from a file matches the identity of a module that runs (section 5).
    pub fn module_id_matches(&self, listed: &str, running: &str) -> bool {
        let a = listed.to_lowercase();
        let b = running.to_lowercase();
        if self.hex_module_ids {
            let (short, long) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
            long.starts_with(short.as_str())
        } else {
            a == b
        }
    }

    pub fn valid_button(&self, name: &str) -> bool {
        if !self.buttons.is_empty() {
            return self.buttons.contains(&name);
        }
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    }
}

/// Python's `\s` in a str pattern: Unicode white space.
pub fn is_py_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}
