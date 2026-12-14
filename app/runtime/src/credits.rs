//! Mistel authorship, licensing, and open-source notices.
//!
//! Only direct Mistel creator/contributor credits belong here. External target projects or
//! runtimes are never listed as Mistel contributors.

use serde::Serialize;

/// A person credited for building Mistel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contributor {
    pub name: &'static str,
    pub handle: &'static str,
    pub role: &'static str,
}

/// An open-source component bundled or used by Mistel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThirdPartyNotice {
    pub name: &'static str,
    pub license: &'static str,
    pub note: &'static str,
}

/// Mistel author and contributor roster.
pub const CONTRIBUTORS: &[Contributor] = &[Contributor {
    name: "David",
    handle: "@davdxpx",
    role: "Creator and maintainer",
}];

/// Repository and issue tracker links.
pub const SOURCE_URL: &str = "https://github.com/davdxpx/mistel";
pub const LICENSE_SUMMARY: &str =
    "GPL-3.0-only for app, tools, and target adapters; MIT for format/ (.mncf readers and specs).";

/// Key open-source dependencies and fonts used by the native Mistel app.
pub const THIRD_PARTY_NOTICES: &[ThirdPartyNotice] = &[
    ThirdPartyNotice {
        name: "Familjen Grotesk",
        license: "SIL Open Font License 1.1",
        note: "UI typeface",
    },
    ThirdPartyNotice {
        name: "IBM Plex Mono",
        license: "SIL Open Font License 1.1",
        note: "Code, offset, and key-chip monospace typeface",
    },
    ThirdPartyNotice {
        name: "GPUI",
        license: "Apache-2.0",
        note: "Native GPU-accelerated desktop UI framework",
    },
    ThirdPartyNotice {
        name: "Rust Ecosystem (serde, reqwest, rustls, minisign-verify, keyring, rfd, yaxpeax-arm)",
        license: "MIT / Apache-2.0",
        note: "Core serialization, TLS networking, signature verification, OS keychain, dialogs, and ARM64 decoding",
    },
];

/// Formats a clean diagnostic block suitable for copying into a bug report.
pub fn format_system_info(app_version: &str, core_version: &str, os: &str, arch: &str) -> String {
    format!(
        "Mistel: {app_version}\nCore: {core_version}\nFormat: mncf/1, pnk/1\nPlatform: {os} ({arch})\nSource: {SOURCE_URL}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credits_only_name_mistel_authors() {
        assert_eq!(CONTRIBUTORS.len(), 1);
        assert_eq!(CONTRIBUTORS[0].handle, "@davdxpx");
        let joined = CONTRIBUTORS
            .iter()
            .map(|c| format!("{} {} {}", c.name, c.handle, c.role))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(!joined.to_ascii_lowercase().contains("igawa6"));
        assert!(!joined.to_ascii_lowercase().contains("seedds"));
        assert!(!joined.to_ascii_lowercase().contains("nxnative"));
    }

    #[test]
    fn system_info_contains_versions_and_platform() {
        let info = format_system_info("0.2.0", "0.2.0", "windows", "x86_64");
        assert!(info.contains("Mistel: 0.2.0"));
        assert!(info.contains("windows (x86_64)"));
        assert!(info.contains(SOURCE_URL));
    }
}
