//! Data model for structured CLI blocks, table layout, and terminal capabilities.

use std::io::IsTerminal;

/// Output serialization mode selected by `--format` / `--json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputFormat {
    #[default]
    Table,
    Json,
    Ndjson,
}

impl OutputFormat {
    /// Parses a format string (`table`, `json`, `ndjson`).
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "table" | "text" | "human" => Ok(Self::Table),
            "json" => Ok(Self::Json),
            "ndjson" | "jsonl" => Ok(Self::Ndjson),
            other => Err(format!(
                "invalid output format '{other}' (expected table, json, or ndjson)"
            )),
        }
    }

    pub fn is_machine(self) -> bool {
        !matches!(self, Self::Table)
    }
}

/// Color control selected by `--color` / `--no-color`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorMode {
    #[default]
    Auto,
    Always,
    Never,
}

impl ColorMode {
    /// Parses a color mode string (`auto`, `always`, `never`).
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "always" | "yes" | "true" => Ok(Self::Always),
            "never" | "no" | "false" | "none" => Ok(Self::Never),
            other => Err(format!(
                "invalid color mode '{other}' (expected auto, always, or never)"
            )),
        }
    }
}

/// Semantic tone for terminal ANSI styling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Plain,
    Accent,
    Ok,
    Warn,
    Err,
    Info,
    Muted,
}

/// Horizontal alignment for table columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Right,
}

/// Single styled text value within a field row, list, or table cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    pub tone: Tone,
}

impl Cell {
    pub fn new(text: impl Into<String>, tone: Tone) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }

    pub fn plain(text: impl Into<String>) -> Self {
        Self::new(text, Tone::Plain)
    }

    pub fn accent(text: impl Into<String>) -> Self {
        Self::new(text, Tone::Accent)
    }

    pub fn ok(text: impl Into<String>) -> Self {
        Self::new(text, Tone::Ok)
    }

    pub fn warn(text: impl Into<String>) -> Self {
        Self::new(text, Tone::Warn)
    }

    pub fn err(text: impl Into<String>) -> Self {
        Self::new(text, Tone::Err)
    }

    pub fn info(text: impl Into<String>) -> Self {
        Self::new(text, Tone::Info)
    }

    pub fn muted(text: impl Into<String>) -> Self {
        Self::new(text, Tone::Muted)
    }
}

/// Column metadata controlling adaptive width and responsive fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub header: String,
    pub align: Align,
    pub min_width: usize,
    /// Lower priority stays intact longer (`0` = essential, higher = shrinks first).
    pub priority: u8,
}

impl Column {
    pub fn new(header: impl Into<String>) -> Self {
        Self {
            header: header.into(),
            align: Align::Left,
            min_width: 4,
            priority: 0,
        }
    }

    pub fn right(mut self) -> Self {
        self.align = Align::Right;
        self
    }

    pub fn min_width(mut self, min_width: usize) -> Self {
        self.min_width = min_width.max(3);
        self
    }

    pub fn priority(mut self, priority: u8) -> Self {
        self.priority = priority;
        self
    }
}

/// Declarative output block rendered consistently by [`crate::output::render_blocks`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Header {
        title: String,
        subtitle: Option<String>,
        badge: Option<(String, Tone)>,
    },
    Section {
        title: String,
    },
    Fields(Vec<(String, Cell)>),
    Table {
        columns: Vec<Column>,
        rows: Vec<Vec<Cell>>,
        empty_message: Option<String>,
    },
    List {
        title: Option<String>,
        items: Vec<Cell>,
    },
    Badge {
        label: String,
        tone: Tone,
        detail: Option<String>,
    },
    Hint(String),
    Raw(String),
}

impl Block {
    pub fn header(title: impl Into<String>) -> Self {
        Self::Header {
            title: title.into(),
            subtitle: None,
            badge: None,
        }
    }

    pub fn header_with_badge(
        title: impl Into<String>,
        subtitle: Option<String>,
        badge: impl Into<String>,
        tone: Tone,
    ) -> Self {
        Self::Header {
            title: title.into(),
            subtitle,
            badge: Some((badge.into(), tone)),
        }
    }

    pub fn section(title: impl Into<String>) -> Self {
        Self::Section {
            title: title.into(),
        }
    }

    pub fn hint(text: impl Into<String>) -> Self {
        Self::Hint(text.into())
    }
}

/// Detected terminal capabilities without `unsafe` FFI calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terminal {
    pub stdout_tty: bool,
    pub stderr_tty: bool,
    pub no_color: bool,
    pub dumb_term: bool,
    pub width: usize,
}

impl Terminal {
    pub fn detect() -> Self {
        let stdout_tty = std::io::stdout().is_terminal();
        let stderr_tty = std::io::stderr().is_terminal();
        let no_color = std::env::var_os("NO_COLOR").is_some();
        let dumb_term = std::env::var("TERM")
            .map(|t| t.eq_ignore_ascii_case("dumb"))
            .unwrap_or(false);
        let width = std::env::var("COLUMNS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .map(|w| w.clamp(40, 240))
            .unwrap_or(100);
        Self {
            stdout_tty,
            stderr_tty,
            no_color,
            dumb_term,
            width,
        }
    }
}

/// Active rendering context passed to command handlers and help views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputContext {
    pub format: OutputFormat,
    pub color: bool,
    pub stderr_color: bool,
    pub width: usize,
    pub quiet: bool,
    pub verbose: bool,
}

impl OutputContext {
    pub fn from_opts(
        format: OutputFormat,
        color_mode: ColorMode,
        quiet: bool,
        verbose: bool,
        term: &Terminal,
    ) -> Self {
        let (color, stderr_color) = match color_mode {
            ColorMode::Always => (true, true),
            ColorMode::Never => (false, false),
            ColorMode::Auto => {
                let allowed = !term.no_color && !term.dumb_term && !format.is_machine();
                (allowed && term.stdout_tty, allowed && term.stderr_tty)
            }
        };
        Self {
            format,
            color,
            stderr_color,
            width: term.width,
            quiet,
            verbose,
        }
    }

    #[cfg(test)]
    pub fn plain() -> Self {
        Self {
            format: OutputFormat::Table,
            color: false,
            stderr_color: false,
            width: 100,
            quiet: false,
            verbose: false,
        }
    }

    pub fn is_machine(&self) -> bool {
        self.format.is_machine()
    }
}
