//! The link between a kit project and the player's own dump. A dump path is personal and machine-specific, so it is
//! never written into `mistel.toml` or a kit: the app keeps it in its own settings, keyed by the project id, and this
//! module checks on every use that the folder still holds the same game (Title ID) in a version the kit lists (main
//! Build ID).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::dump::{inspect_dump, DumpReport};
use crate::error::Error;
use crate::problem::{problem_for, Problem};
use crate::project::MistelProject;

/// Where a project stands with its dump.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DumpLinkState {
    /// No dump was linked yet on this computer.
    Unlinked,
    /// The linked folder holds this game in a version the kit lists.
    Linked,
    /// The linked folder is gone (moved, renamed, or on a drive that is not connected).
    Missing,
    /// The folder holds this game, in a version the kit does not list.
    OtherBuild,
    /// The folder holds another game.
    OtherTitle,
}

/// The checked link, as the app shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DumpLink {
    pub state: DumpLinkState,
    pub path: Option<String>,
    pub title_id: Option<String>,
    pub main_build: Option<String>,
    /// The `[builds]` version the dump's main Build ID matches, when it matches one.
    pub matched_version: Option<String>,
    /// The problem to show for a state other than `linked` or `unlinked`.
    pub problem: Option<Problem>,
}

fn same_build(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim().to_ascii_uppercase(), b.trim().to_ascii_uppercase());
    !a.is_empty() && !b.is_empty() && (a == b || a.starts_with(&b) || b.starts_with(&a))
}

/// The dump's main Build ID in its longest form.
pub fn main_build_of(report: &DumpReport) -> Option<String> {
    report
        .main_build_id_32
        .clone()
        .or_else(|| report.main_build_id_16.clone())
        .or_else(|| report.main_build_id_short.clone())
}

/// Compares an inspected dump with the project: same Title ID, and a main Build ID the kit lists.
pub fn link_from_report(project: &MistelProject, report: &DumpReport) -> DumpLink {
    let title_id = report.title_id.clone();
    let main_build = main_build_of(report);
    let matched_version = main_build
        .as_deref()
        .and_then(|mb| project.builds.iter().find(|(_, b)| same_build(&b.main, mb)).map(|(v, _)| v.clone()));
    let title_ok = title_id.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(&project.title_id));
    let (state, code) = if !title_ok {
        (DumpLinkState::OtherTitle, Some("dump.other_title"))
    } else if matched_version.is_none() {
        (DumpLinkState::OtherBuild, Some("dump.other_build"))
    } else {
        (DumpLinkState::Linked, None)
    };
    let problem = code.map(|c| {
        let detail = match state {
            DumpLinkState::OtherTitle => format!(
                "dump Title ID {} is not the kit's {}",
                title_id.as_deref().unwrap_or("(none)"),
                project.title_id
            ),
            _ => format!(
                "dump main build {} is not in [builds] ({})",
                main_build.as_deref().unwrap_or("(none)"),
                project.builds.keys().cloned().collect::<Vec<_>>().join(", ")
            ),
        };
        problem_for(&Error::coded(c, detail))
    });
    DumpLink { state, path: Some(report.path.display().to_string()), title_id, main_build, matched_version, problem }
}

/// Checks a linked folder: `missing` when it cannot be read, otherwise as [`link_from_report`].
pub fn check_dump_link(project: &MistelProject, dump_dir: Option<&Path>) -> DumpLink {
    let Some(dir) = dump_dir else {
        return DumpLink {
            state: DumpLinkState::Unlinked,
            path: None,
            title_id: None,
            main_build: None,
            matched_version: None,
            problem: None,
        };
    };
    match inspect_dump(dir) {
        Ok(report) if report.exefs_present || report.romfs.present => link_from_report(project, &report),
        _ => DumpLink {
            state: DumpLinkState::Missing,
            path: Some(dir.display().to_string()),
            title_id: None,
            main_build: None,
            matched_version: None,
            problem: Some(problem_for(&Error::coded(
                "dump.missing",
                format!("dump link: {} cannot be read", dir.display()),
            ))),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dump::RomfsSummary;
    use crate::project::load_project;

    fn project(dir: &Path) -> MistelProject {
        std::fs::create_dir_all(dir.join("profile")).unwrap();
        std::fs::write(
            dir.join("mistel.toml"),
            "format = \"mistel-project/1\"\nid = \"mistel/0100000000abc000\"\ntitle_id = \"0100000000ABC000\"\nname = \"Demo\"\nversion = \"0.1.0\"\n\n[game]\nplatform = \"switch\"\nengine = \"ue4\"\n\n[builds.\"1.0.2\"]\nmain = \"A1B2C3D4E5F6071899AABBCCDDEEFF00\"\nstatus = \"experimental\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("profile/game.tsv"), "title\t0100000000ABC000\n").unwrap();
        load_project(dir).unwrap()
    }

    fn report(title: &str, build: &str) -> DumpReport {
        DumpReport {
            path: "dumps/x".into(),
            title_id: Some(title.into()),
            main_build_id_short: None,
            main_build_id_16: Some(build.into()),
            main_build_id_32: None,
            exefs_present: true,
            modules: Vec::new(),
            romfs: RomfsSummary::default(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn link_states_follow_title_and_build() {
        let dir = std::env::temp_dir().join(format!("mistel-dump-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = project(&dir);

        let ok = link_from_report(&p, &report("0100000000abc000", "a1b2c3d4e5f6071899aabbccddeeff00"));
        assert_eq!(ok.state, DumpLinkState::Linked);
        assert_eq!(ok.matched_version.as_deref(), Some("1.0.2"));
        assert!(ok.problem.is_none());

        let other = link_from_report(&p, &report("0100000000ABC000", "99887766554433221100FFEEDDCCBBAA"));
        assert_eq!(other.state, DumpLinkState::OtherBuild);
        assert_eq!(other.problem.as_ref().unwrap().code, "dump.other_build");

        let game = link_from_report(&p, &report("0100000000DEF000", "A1B2C3D4E5F6071899AABBCCDDEEFF00"));
        assert_eq!(game.state, DumpLinkState::OtherTitle);

        let gone = check_dump_link(&p, Some(&dir.join("not-there")));
        assert_eq!(gone.state, DumpLinkState::Missing);
        assert_eq!(gone.problem.as_ref().unwrap().code, "dump.missing");

        assert_eq!(check_dump_link(&p, None).state, DumpLinkState::Unlinked);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
