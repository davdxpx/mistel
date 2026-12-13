//! Problems: what the app shows for an error. Every coded error has a title in plain words, what to do about it, the
//! buttons that do it, where it belongs and how heavy it is. The error's own text stays as the detail for a bug report.

use serde::Serialize;

use crate::error::Error;

/// How heavy a problem is: `warn` lets the work go on, `blocker` stops the step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Warn,
    Blocker,
}

/// One button of a problem: a stable id the app wires to an action, and its label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProblemAction {
    pub id: &'static str,
    pub label: &'static str,
}

/// An error as the app shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub code: String,
    pub title: String,
    pub fix: String,
    pub actions: Vec<ProblemAction>,
    pub severity: Severity,
    /// The Kit Studio step the problem belongs to, if any: init, content, display, lab or export.
    pub step: Option<&'static str>,
    /// The error's own text, for a bug report.
    pub detail: String,
}

struct Entry {
    code: &'static str,
    step: Option<&'static str>,
    severity: Severity,
    title: &'static str,
    fix: &'static str,
    actions: &'static [(&'static str, &'static str)],
}

const CATALOGUE: &[Entry] = &[
    Entry {
        code: "dump.no_exefs",
        step: Some("init"),
        severity: Severity::Blocker,
        title: "No exefs/ or romfs/ in this folder",
        fix: "Pick the title folder itself, named after the Title ID (for example 0100000000ABC000). Mistel never asks for keys.",
        actions: &[("browse_dump", "Browse")],
    },
    Entry {
        code: "dump.missing",
        step: Some("init"),
        severity: Severity::Warn,
        title: "The linked dump is not where it was",
        fix: "Point Mistel to the folder again. It checks the Title ID and the main Build ID before it links it.",
        actions: &[("find_dump", "Find the dump"), ("unlink_dump", "Continue without it")],
    },
    Entry {
        code: "dump.other_build",
        step: Some("init"),
        severity: Severity::Warn,
        title: "This dump is a game version the kit does not list",
        fix: "Link a dump of a listed version, or add this version to the kit as another build.",
        actions: &[("add_build", "Add this build"), ("find_dump", "Pick another dump")],
    },
    Entry {
        code: "dump.other_title",
        step: Some("init"),
        severity: Severity::Blocker,
        title: "This dump is a different game",
        fix: "Its Title ID does not match the kit. Pick the dump of the game this kit is for.",
        actions: &[("find_dump", "Pick another dump")],
    },
    Entry {
        code: "lab.adb_missing",
        step: Some("lab"),
        severity: Severity::Blocker,
        title: "Mistel cannot find adb",
        fix: "Install it here. Mistel keeps its own copy and never changes the system one.",
        actions: &[("install_adb", "Install adb"), ("choose_adb", "Choose adb")],
    },
    Entry {
        code: "lab.unauthorized",
        step: Some("lab"),
        severity: Severity::Warn,
        title: "The handheld has not allowed this computer",
        fix: "Unlock the handheld and accept the USB debugging prompt, then look again.",
        actions: &[("look_again", "Look again")],
    },
    Entry {
        code: "lab.release_refused",
        step: Some("lab"),
        severity: Severity::Blocker,
        title: "The release build is never a target",
        fix: "Players install that one. Kits go to the test or developer build; install the test build to try them.",
        actions: &[("use_test_build", "Use the test build")],
    },
    Entry {
        code: "lab.not_allowlisted",
        step: Some("lab"),
        severity: Severity::Blocker,
        title: "This app is not a Peanuts Native test or developer build",
        fix: "Mistel only sends kits to the test and developer builds, and only plays on a copy of the save.",
        actions: &[("use_test_build", "Use the test build")],
    },
    Entry {
        code: "recipe.unknown_layer",
        step: Some("content"),
        severity: Severity::Blocker,
        title: "A recipe has an unknown layer",
        fix: "Use kit_content or display. The detail names the file and the layer it found.",
        actions: &[("open_recipe", "Open the recipe")],
    },
    Entry {
        code: "export.output_inside",
        step: Some("export"),
        severity: Severity::Blocker,
        title: "The output is inside the project folder",
        fix: "Choose a folder next to the project. Mistel never packs its own output.",
        actions: &[("choose_output", "Choose another folder")],
    },
    Entry {
        code: "sign.no_key",
        step: Some("export"),
        severity: Severity::Blocker,
        title: "No signing key is chosen",
        fix: "Pick one of your keys, or export unsigned for your own tests.",
        actions: &[("manage_keys", "Manage keys")],
    },
    Entry {
        code: "sign.key_locked",
        step: Some("export"),
        severity: Severity::Blocker,
        title: "The signing key could not be opened",
        fix: "Unlock it in the system prompt, then sign again. The private key stays in the system keychain.",
        actions: &[("try_again", "Try again"), ("manage_keys", "Manage keys")],
    },
    Entry {
        code: "compat.invalid",
        step: Some("lab"),
        severity: Severity::Blocker,
        title: "compat.toml would no longer be valid",
        fix: "The report was not added. Check the values, then add it again.",
        actions: &[],
    },
    Entry {
        code: "recomp.engine_missing",
        step: Some("recomp"),
        severity: Severity::Blocker,
        title: "Target engine is not connected yet",
        fix: "Connect the official Peanuts Native repository or link a local folder so Mistel can prepare and build games.",
        actions: &[("install_toolchain", "Set up automatically"), ("open_engines", "Open Engines settings")],
    },
    Entry {
        code: "recomp.toolchain_missing",
        step: Some("recomp"),
        severity: Severity::Blocker,
        title: "Build tools are not installed yet",
        fix: "Mistel installs its own isolated Python, Git, CMake, compiler, and game importer automatically without changing your system.",
        actions: &[("install_toolchain", "Install build tools"), ("open_engines", "Open Engines settings")],
    },
    Entry {
        code: "recomp.importer_missing",
        step: Some("recomp"),
        severity: Severity::Blocker,
        title: "Game importer is not ready yet",
        fix: "Install or repair the managed build tools so Mistel can read .nsp and .xci files.",
        actions: &[("install_toolchain", "Set up build tools"), ("open_engines", "Open Engines settings")],
    },
    Entry {
        code: "recomp.keys_missing",
        step: Some("recomp"),
        severity: Severity::Blocker,
        title: "Your prod.keys file is needed",
        fix: "Choose your own prod.keys once. It stays only on this PC and is never exported or shared.",
        actions: &[("pick_keys", "Choose prod.keys"), ("open_engines", "Open Engines settings")],
    },
    Entry {
        code: "recomp.python_missing",
        step: Some("recomp"),
        severity: Severity::Blocker,
        title: "Python runtime is not installed yet",
        fix: "Install Mistel's managed build tools to get a ready-to-use Python environment automatically.",
        actions: &[("install_toolchain", "Install build tools"), ("open_engines", "Open Engines settings")],
    },
];

/// The problem for an error: the catalogue entry of its code, or a plain one by kind.
pub fn problem_for(err: &Error) -> Problem {
    let detail = err.to_string();
    if let Some(code) = err.code() {
        if let Some(e) = CATALOGUE.iter().find(|e| e.code == code) {
            return Problem {
                code: e.code.to_string(),
                title: e.title.to_string(),
                fix: e.fix.to_string(),
                actions: e.actions.iter().map(|&(id, label)| ProblemAction { id, label }).collect(),
                severity: e.severity,
                step: e.step,
                detail,
            };
        }
    }
    let (title, fix) = match err {
        Error::Pnk(_) => ("The kit does not pass the format check", "The detail names the file and the rule."),
        Error::Mncf(_) => ("The file does not pass the format check", "The detail names the file and the rule."),
        Error::Key(_) | Error::Keychain(_) => {
            ("The signing key could not be used", "Check the key in Settings, then try again.")
        }
        Error::Io(_) => {
            ("A file could not be read or written", "Check that the path exists and is not open elsewhere.")
        }
        Error::Cancelled => ("Stopped", "The run was cancelled before it finished."),
        _ => ("Something went wrong", "See the detail below. It names what Mistel could not do."),
    };
    Problem {
        code: err.code().map_or_else(|| format!("{}.error", err.kind()), str::to_string),
        title: title.to_string(),
        fix: fix.to_string(),
        actions: Vec::new(),
        severity: Severity::Blocker,
        step: None,
        detail,
    }
}

/// Every catalogue code, for tests and for the app's own table.
pub fn codes() -> Vec<&'static str> {
    CATALOGUE.iter().map(|e| e.code).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_is_complete_and_codes_are_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for e in CATALOGUE {
            assert!(seen.insert(e.code), "duplicate {}", e.code);
            assert!(!e.title.is_empty() && !e.fix.is_empty(), "{} incomplete", e.code);
            assert!(e.code.contains('.'), "{} has no area", e.code);
        }
    }

    #[test]
    fn coded_errors_keep_their_text_as_detail_and_unknown_ones_fall_back() {
        let p = problem_for(&Error::coded("recipe.unknown_layer", "content/x.toml: unknown layer \"mod_content\""));
        assert_eq!(p.code, "recipe.unknown_layer");
        assert_eq!(p.step, Some("content"));
        assert_eq!(p.detail, "content/x.toml: unknown layer \"mod_content\"");
        assert_eq!(p.actions[0].id, "open_recipe");

        let plain = problem_for(&Error::Value("odd".into()));
        assert_eq!(plain.code, "value.error");
        assert_eq!(plain.title, "Something went wrong");
        assert_eq!(plain.detail, "odd");
    }

    #[test]
    fn serialized_errors_carry_the_problem() {
        let v = serde_json::to_value(Error::coded("dump.missing", "gone")).unwrap();
        assert_eq!(v["code"], "dump.missing");
        assert_eq!(v["message"], "gone");
        assert_eq!(v["problem"]["severity"], "warn");
        assert_eq!(v["problem"]["title"], "The linked dump is not where it was");
    }
}
