//! Single-source-of-truth declarative command specifications driving help, lookup, and completion.

/// Logical command group used for root help layout and group-level help views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Project,
    Kit,
    Recomp,
    Lab,
    Content,
    Cheats,
    Keys,
    System,
}

impl Group {
    /// Display order for root help output.
    pub const ALL: &'static [Group] = &[
        Group::Project,
        Group::Kit,
        Group::Recomp,
        Group::Lab,
        Group::Content,
        Group::Cheats,
        Group::Keys,
        Group::System,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Group::Project => "project",
            Group::Kit => "kit",
            Group::Recomp => "recomp",
            Group::Lab => "lab",
            Group::Content => "content",
            Group::Cheats => "cheats",
            Group::Keys => "keys",
            Group::System => "system",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Group::Project => "Project & Profile",
            Group::Kit => "Kits, Signing & Verification",
            Group::Recomp => "Recompilation & Toolchain",
            Group::Lab => "Dumps, Devices & Test Lab",
            Group::Content => "Display & Content Patching",
            Group::Cheats => "Library & Cheat Packs",
            Group::Keys => "Keys & Trust Policy",
            Group::System => "System, MCP & Diagnostics",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Group::Project => "Initialize, inspect, validate, and configure Mistel game projects.",
            Group::Kit => {
                "Export, verify, diff, and manage `.pnk`, `.mnmf`, `.mncf`, and kit certs."
            }
            Group::Recomp => {
                "Manage engines, toolchain environment, ingestion, survey, and compilation."
            }
            Group::Lab => "Inspect legal game dumps and run safe test-lab device operations.",
            Group::Content => "Plan aspect-ratio UI layouts and preview or apply content recipes.",
            Group::Cheats => {
                "Scan cheat/game folders, validate `.mncf` packs, convert, and port cheats."
            }
            Group::Keys => "Manage OS keychain signing identities and public signer trust rules.",
            Group::System => "Command catalog, shell completion, version metadata, and MCP server.",
        }
    }

    pub fn from_slug(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "project" | "profile" | "patches" => Some(Group::Project),
            "kit" | "targets" => Some(Group::Kit),
            "recomp" | "toolchain" | "engines" => Some(Group::Recomp),
            "lab" | "dump" | "devices" => Some(Group::Lab),
            "content" | "display" => Some(Group::Content),
            "cheats" | "library" => Some(Group::Cheats),
            "keys" | "trust" => Some(Group::Keys),
            "system" => Some(Group::System),
            _ => None,
        }
    }
}

/// Execution environment footprint of a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locality {
    /// Pure local files/metadata with zero external processes or network.
    Offline,
    /// Invokes local build tools, compilers, git, or Python helpers.
    LocalTool,
    /// Interacts with local test sandboxes or attached ADB devices.
    DeviceLab,
    /// Performs network downloads or remote git clone/fetch operations.
    Network,
}

impl Locality {
    pub fn label(self) -> &'static str {
        match self {
            Locality::Offline => "offline",
            Locality::LocalTool => "local-tool",
            Locality::DeviceLab => "device-lab",
            Locality::Network => "network",
        }
    }
}

/// Positional argument specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArgSpec {
    pub name: &'static str,
    pub required: bool,
    pub variadic: bool,
    pub description: &'static str,
}

impl ArgSpec {
    pub const fn required(name: &'static str, description: &'static str) -> Self {
        Self {
            name,
            required: true,
            variadic: false,
            description,
        }
    }

    pub const fn optional(name: &'static str, description: &'static str) -> Self {
        Self {
            name,
            required: false,
            variadic: false,
            description,
        }
    }

    pub const fn variadic_required(name: &'static str, description: &'static str) -> Self {
        Self {
            name,
            required: true,
            variadic: true,
            description,
        }
    }

    pub const fn variadic_optional(name: &'static str, description: &'static str) -> Self {
        Self {
            name,
            required: false,
            variadic: true,
            description,
        }
    }
}

/// Flag value arity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagKind {
    Bool,
    String(&'static str),
    Repeatable(&'static str),
}

/// Option/flag specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlagSpec {
    pub long: &'static str,
    pub short: Option<char>,
    pub kind: FlagKind,
    pub default: Option<&'static str>,
    pub description: &'static str,
}

impl FlagSpec {
    pub const fn flag(long: &'static str, description: &'static str) -> Self {
        Self {
            long,
            short: None,
            kind: FlagKind::Bool,
            default: None,
            description,
        }
    }

    pub const fn option(
        long: &'static str,
        short: Option<char>,
        placeholder: &'static str,
        description: &'static str,
    ) -> Self {
        Self {
            long,
            short,
            kind: FlagKind::String(placeholder),
            default: None,
            description,
        }
    }

    pub const fn option_default(
        long: &'static str,
        short: Option<char>,
        placeholder: &'static str,
        default: &'static str,
        description: &'static str,
    ) -> Self {
        Self {
            long,
            short,
            kind: FlagKind::String(placeholder),
            default: Some(default),
            description,
        }
    }

    pub const fn repeatable(
        long: &'static str,
        short: Option<char>,
        placeholder: &'static str,
        description: &'static str,
    ) -> Self {
        Self {
            long,
            short,
            kind: FlagKind::Repeatable(placeholder),
            default: None,
            description,
        }
    }
}

/// Complete declarative specification for one CLI command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandSpec {
    pub path: &'static [&'static str],
    pub aliases: &'static [&'static [&'static str]],
    pub group: Group,
    pub summary: &'static str,
    pub description: &'static str,
    pub locality: Locality,
    pub args: &'static [ArgSpec],
    pub flags: &'static [FlagSpec],
    pub examples: &'static [&'static str],
}

impl CommandSpec {
    pub fn primary_name(&self) -> String {
        self.path.join(" ")
    }
}
