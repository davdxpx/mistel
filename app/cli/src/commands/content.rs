//! Display planning and structured content patching CLI commands.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mistel_core::agent::{call_tool, AgentContext};
use mistel_core::content_patch::{
    apply_content_recipes, ContentApplyReport, ContentListReport, ContentMergeReport, MergeOptions,
};
use mistel_core::display_plan::{DisplayPlanReport, OperationMode};
use mistel_core::kit_workflows::{
    load_screen_config_doc, preview_aspect_patch, preview_screen_config, save_aspect_patch,
    save_screen_config, AspectPatchDraft, AspectPatchReport, ScreenWorkflowReport,
};
use serde_json::{json, Value};

use crate::cli::{
    exit_code, ArgSpec, CommandSpec, FlagSpec, Group, Locality, EXIT_FAIL, EXIT_OK, EXIT_USAGE,
};
use crate::output::{
    print_blocks, print_error, print_json_value, Block, Cell, Column, OutputContext, Tone,
};

const DISPLAY_PLAN_ARGS: &[ArgSpec] = &[ArgSpec::required(
    "screen.toml",
    "Path to display/screen.toml configuration",
)];

const DISPLAY_PLAN_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "aspect",
        None,
        "ratio",
        "Target display aspect ratio (for example 16:9, 20:9, 4:3)",
    ),
    FlagSpec::option_default(
        "mode",
        None,
        "handheld|docked",
        "handheld",
        "Switch operation mode",
    ),
    FlagSpec::option(
        "insets",
        None,
        "l,t,r,b",
        "Normalized safe-area insets (left,top,right,bottom)",
    ),
    FlagSpec::option(
        "panes",
        None,
        "panes.json",
        "Path to 16:9 UI layout panes JSON file",
    ),
    FlagSpec::option(
        "blyt",
        None,
        "layout",
        "Path to .bflyt or .szs!layout.bflyt file",
    ),
    FlagSpec::flag(
        "half-aspect",
        "Halve the requested horizontal aspect ratio for half-aspect layouts",
    ),
];

const CONTENT_LIST_ARGS: &[ArgSpec] = &[ArgSpec::required(
    "file",
    "Path to .msbt, .byml, .sarc, .szs, .json, or .ini file",
)];

const CONTENT_LIST_FLAGS: &[FlagSpec] = &[FlagSpec::option(
    "inner",
    None,
    "member",
    "Archive member path inside a SARC/SZS container",
)];

const CONTENT_PREVIEW_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "target",
        None,
        "orig-file",
        "Original input file or archive to preview against",
    ),
    FlagSpec::repeatable(
        "recipe",
        None,
        "file.toml",
        "Content recipe TOML file (repeatable)",
    ),
    FlagSpec::repeatable(
        "feature",
        None,
        "name",
        "Enabled feature flag for conditional patches (repeatable)",
    ),
    FlagSpec::option_default(
        "locale",
        None,
        "lang",
        "en",
        "Locale code for recipe filters",
    ),
];

const CONTENT_APPLY_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "input",
        None,
        "orig-file",
        "Original input file or archive (never modified in place)",
    ),
    FlagSpec::option(
        "output",
        Some('o'),
        "overlay-out",
        "Separate overlay output path",
    ),
    FlagSpec::repeatable(
        "recipe",
        None,
        "file.toml",
        "Content recipe TOML file (repeatable)",
    ),
    FlagSpec::repeatable(
        "feature",
        None,
        "name",
        "Enabled feature flag for conditional patches (repeatable)",
    ),
    FlagSpec::option_default(
        "locale",
        None,
        "lang",
        "en",
        "Locale code for recipe filters",
    ),
];

const DISPLAY_PROJECT_ARGS: &[ArgSpec] = &[ArgSpec::required(
    "project-dir",
    "Path to Mistel project directory",
)];

const DISPLAY_SCREEN_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "grade",
        None,
        "full|pillarbox-ui|3d-only",
        "Set support.grade",
    ),
    FlagSpec::option("min-aspect", None, "float", "Set support.min_aspect"),
    FlagSpec::option("max-aspect", None, "float", "Set support.max_aspect"),
    FlagSpec::flag("half-aspect", "Enable support.half_aspect"),
    FlagSpec::option(
        "aspect",
        None,
        "ratio",
        "Target preview aspect ratio (default 20:9)",
    ),
    FlagSpec::flag("apply", "Write validated changes atomically"),
];

const DISPLAY_ASPECT_PATCH_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "site",
        None,
        "hex",
        "ARM64 4-byte aligned offset (for example 0x1040)",
    ),
    FlagSpec::option(
        "formula",
        None,
        "ratio|inv_ratio|width_px|height_px",
        "Aspect float formula",
    ),
    FlagSpec::repeatable(
        "build",
        None,
        "id",
        "Target Build ID or version key (repeatable)",
    ),
    FlagSpec::option("expect", None, "hex", "Expected original 4-byte hex word"),
    FlagSpec::option("id", None, "name", "Operation id for round-trip upsert"),
    FlagSpec::option("module", None, "name", "Target ExeFS module (default main)"),
    FlagSpec::option("dump", None, "dir", "Optional local Switch dump directory"),
    FlagSpec::flag("apply", "Write validated patch atomically"),
];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            path: &["display", "plan"],
            aliases: &[],
            group: Group::Content,
            summary: "Plan Native Screen Fill resolution, camera, and UI pane anchoring",
            description: "Evaluates a pnk-display/1 screen.toml configuration against a target aspect ratio, operation mode, safe insets, and optional panes or bflyt layout.",
            locality: Locality::Offline,
            args: DISPLAY_PLAN_ARGS,
            flags: DISPLAY_PLAN_FLAGS,
            examples: &[
                "mistel display plan ./display/screen.toml --aspect 20:9",
                "mistel display plan ./display/screen.toml --aspect 20:9 --half-aspect --json",
            ],
        },
        CommandSpec {
            path: &["display", "screen"],
            aliases: &[],
            group: Group::Content,
            summary: "Inspect, preview, or update display/screen.toml round-trip-safely",
            description: "Reads display/screen.toml (pnk-display/1), validates and previews edits via toml_edit, and writes atomically when --apply is set.",
            locality: Locality::Offline,
            args: DISPLAY_PROJECT_ARGS,
            flags: DISPLAY_SCREEN_FLAGS,
            examples: &[
                "mistel display screen ./my-kit --half-aspect --apply",
            ],
        },
        CommandSpec {
            path: &["display", "aspect-patch"],
            aliases: &[],
            group: Group::Content,
            summary: "Validate and upsert a Build-ID-bound aspect_float patch entry",
            description: "Checks Build-ID binding, ARM64 4-byte alignment, original 4-byte word against an optional dump, and overlap conflicts before updating profile/patches.toml.",
            locality: Locality::Offline,
            args: DISPLAY_PROJECT_ARGS,
            flags: DISPLAY_ASPECT_PATCH_FLAGS,
            examples: &[
                "mistel display aspect-patch ./my-kit --id aspect-main --site 0x1040 --formula ratio --build A1B2C3D4E5F6071899AABBCCDDEEFF00 --expect \"00 10 2E 1E\"",
            ],
        },
        CommandSpec {
            path: &["content", "list"],
            aliases: &[],
            group: Group::Content,
            summary: "Inspect entries or members inside MSBT, BYML, SARC/SZS, JSON, or INI files",
            description: "Reads a supported game content file or archive member without modifying it and reports detected format, hashes, and keys.",
            locality: Locality::Offline,
            args: CONTENT_LIST_ARGS,
            flags: CONTENT_LIST_FLAGS,
            examples: &[
                "mistel content list ./romfs/UI/Common.szs",
                "mistel content list ./romfs/UI/Common.szs --inner Common.msbt --json",
            ],
        },
        CommandSpec {
            path: &["content", "preview"],
            aliases: &[],
            group: Group::Content,
            summary: "Dry-run merge content recipes against a target file without writing",
            description: "Applies one or more mistel-content-patch/1 TOML recipes in memory and reports diffs, conflicts, applied recipes, and skipped recipes.",
            locality: Locality::Offline,
            args: &[],
            flags: CONTENT_PREVIEW_FLAGS,
            examples: &[
                "mistel content preview --target ./Common.szs --recipe ./r1.toml --recipe ./r2.toml --feature peanuts_online",
            ],
        },
        CommandSpec {
            path: &["content", "apply"],
            aliases: &[],
            group: Group::Content,
            summary: "Apply content recipes and write a separate overlay file atomically",
            description: "Merges one or more content recipes onto an original file and writes the result to a distinct --output overlay path (refuses in-place overwrites).",
            locality: Locality::Offline,
            args: &[],
            flags: CONTENT_APPLY_FLAGS,
            examples: &[
                "mistel content apply --input ./Common.szs --output ./overlay/Common.szs --recipe ./r1.toml --locale en",
            ],
        },
    ]
}

pub fn dispatch(
    path: &[&str],
    args: &[&str],
    ctx: &AgentContext,
    out: &OutputContext,
) -> Option<ExitCode> {
    match path {
        ["display", "plan"] => Some(run_display_plan(args, ctx, out)),
        ["display", "screen"] => Some(run_display_screen(args, out)),
        ["display", "aspect-patch"] => Some(run_display_aspect_patch(args, out)),
        ["content", "list"] => Some(run_content_list(args, ctx, out)),
        ["content", "preview"] => Some(run_content_preview(args, ctx, out)),
        ["content", "apply"] => Some(run_content_apply(args, out)),
        _ => None,
    }
}

fn require_next<'a>(
    cmd: &str,
    flag: &str,
    need: &str,
    rest: &'a [&'a str],
    idx: &mut usize,
    out: &OutputContext,
) -> Result<&'a str, ExitCode> {
    if *idx + 1 >= rest.len() {
        print_error(cmd, &format!("{flag} requires {need}"), None, out);
        return Err(exit_code(EXIT_USAGE));
    }
    let val = rest[*idx + 1];
    *idx += 2;
    Ok(val)
}

fn run_display_plan(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut screen_toml: Option<&str> = None;
    let mut aspect: Option<&str> = None;
    let mut mode: Option<&str> = None;
    let mut insets: Option<&str> = None;
    let mut panes: Option<&str> = None;
    let mut blyt: Option<&str> = None;
    let mut half_aspect = false;
    let mut as_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            as_json = true;
            i += 1;
        } else if arg == "--half-aspect" {
            half_aspect = true;
            i += 1;
        } else if arg == "--aspect" {
            match require_next("display plan", arg, "<ratio>", args, &mut i, out) {
                Ok(v) => aspect = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--mode" {
            match require_next("display plan", arg, "handheld|docked", args, &mut i, out) {
                Ok(v) => mode = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--insets" {
            match require_next("display plan", arg, "l,t,r,b", args, &mut i, out) {
                Ok(v) => insets = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--panes" {
            match require_next("display plan", arg, "<panes.json>", args, &mut i, out) {
                Ok(v) => panes = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--blyt" {
            match require_next(
                "display plan",
                arg,
                "<file.bflyt|file.szs!layout.bflyt>",
                args,
                &mut i,
                out,
            ) {
                Ok(v) => blyt = Some(v),
                Err(code) => return code,
            }
        } else if arg.starts_with('-') || screen_toml.is_some() {
            print_error(
                "display plan",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        } else {
            screen_toml = Some(arg);
            i += 1;
        }
    }

    let Some(screen_toml) = screen_toml else {
        print_error("display plan", "missing <screen.toml>", None, out);
        return exit_code(EXIT_USAGE);
    };
    let Some(aspect) = aspect else {
        print_error("display plan", "missing --aspect <ratio>", None, out);
        return exit_code(EXIT_USAGE);
    };

    let effective_aspect =
        if half_aspect && !aspect.starts_with("half:") && !aspect.starts_with("HALF:") {
            format!("half:{aspect}")
        } else {
            aspect.to_string()
        };

    let mut params = serde_json::Map::new();
    params.insert("screen_toml_path".to_string(), json!(screen_toml));
    params.insert("aspect".to_string(), json!(effective_aspect));
    if let Some(m) = mode {
        params.insert("mode".to_string(), json!(m));
    }
    if let Some(ins) = insets {
        params.insert("insets".to_string(), json!(ins));
    }
    if let Some(p) = panes {
        params.insert("panes_json_path".to_string(), json!(p));
    }
    if let Some(b) = blyt {
        params.insert("blyt_path".to_string(), json!(b));
    }

    match call_tool(ctx, "display.plan", Value::Object(params)) {
        Ok(val) => {
            if out.is_machine() || as_json {
                print_json_value(&val, out);
            } else if let Ok(rep) = serde_json::from_value::<DisplayPlanReport>(val) {
                render_display_plan(&rep, out);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("display plan", &e.to_string(), None, out);
            exit_code(EXIT_FAIL)
        }
    }
}

fn render_display_plan(rep: &DisplayPlanReport, out: &OutputContext) {
    let badge_tone = if rep.ok { Tone::Ok } else { Tone::Warn };
    let mut blocks = vec![
        Block::header_with_badge(
            "Display Plan",
            Some(format!("Target {}", rep.target_spec)),
            rep.grade.clone(),
            badge_tone,
        ),
        Block::section("Resolution & Camera"),
        Block::Fields(vec![
            (
                "Target".to_string(),
                Cell::plain(format!(
                    "{} -> {}x{} ({}, mode={}, align={})",
                    rep.target_spec,
                    rep.resolution.width,
                    rep.resolution.height,
                    rep.resolution.orientation,
                    rep.resolution.mode,
                    rep.resolution.align
                )),
            ),
            (
                "Aspect".to_string(),
                Cell::plain(format!(
                    "requested={:.4}, effective={:.4}, actual={:.4}, clamped={}, fallback_16_9={}",
                    rep.resolution.requested_aspect,
                    rep.resolution.effective_aspect,
                    rep.resolution.actual_aspect,
                    rep.resolution.clamped,
                    rep.resolution.fallback_to_16_9
                )),
            ),
            (
                "Camera".to_string(),
                Cell::plain(format!(
                    "fov={}, unconstrain={}, scale=({:.4}, {:.4})",
                    rep.camera.fov_mode,
                    rep.camera.unconstrain_aspect,
                    rep.camera.aspect_scale_x,
                    rep.camera.aspect_scale_y
                )),
            ),
            (
                "Movie".to_string(),
                Cell::plain(format!(
                    "{} ({} {:.1}x{:.1} @ {:.1},{:.1})",
                    rep.camera.movie.mode,
                    rep.camera.movie.fit_kind,
                    rep.camera.movie.pixels.w,
                    rep.camera.movie.pixels.h,
                    rep.camera.movie.pixels.x,
                    rep.camera.movie.pixels.y
                )),
            ),
        ]),
    ];

    if let Some(ui) = &rep.ui {
        blocks.push(Block::section("UI Layout"));
        blocks.push(Block::Fields(vec![
            ("UI Mode".to_string(), Cell::plain(ui.ui_mode.clone())),
            (
                "Frame".to_string(),
                Cell::plain(format!(
                    "design={:.0}x{:.0}, live={:.1}x{:.1}",
                    ui.design_width, ui.design_height, ui.live_width, ui.live_height
                )),
            ),
            (
                "Safe Rect".to_string(),
                Cell::plain(format!(
                    "({:.1},{:.1} {:.1}x{:.1})",
                    ui.safe_rect.x, ui.safe_rect.y, ui.safe_rect.w, ui.safe_rect.h
                )),
            ),
        ]));

        let rows: Vec<Vec<Cell>> = ui
            .panes
            .iter()
            .map(|p| {
                let clamped = if p.safe_area_clamped {
                    Cell::warn("yes")
                } else {
                    Cell::muted("no")
                };
                vec![
                    Cell::accent(p.id.clone()),
                    Cell::plain(p.role.clone()),
                    Cell::info(p.anchor.clone()),
                    Cell::plain(format!(
                        "({:.1},{:.1} {:.1}x{:.1})",
                        p.placed.x, p.placed.y, p.placed.w, p.placed.h
                    )),
                    Cell::plain(format!("({:+.1},{:+.1})", p.delta_x, p.delta_y)),
                    clamped,
                ]
            })
            .collect();

        blocks.push(Block::Table {
            columns: vec![
                Column::new("Pane"),
                Column::new("Role").priority(2),
                Column::new("Anchor").priority(1),
                Column::new("Placed").priority(1),
                Column::new("Delta").right().priority(1),
                Column::new("Clamped").priority(2),
            ],
            rows,
            empty_message: Some("No UI panes.".to_string()),
        });

        if !ui.warnings.is_empty() {
            let items = ui
                .warnings
                .iter()
                .map(|w| Cell::warn(format!("[{}] {}: {}", w.pane_id, w.code, w.message)))
                .collect();
            blocks.push(Block::List {
                title: Some("UI Warnings".to_string()),
                items,
            });
        }
    }

    if !rep.warnings.is_empty() {
        blocks.push(Block::List {
            title: Some("Warnings".to_string()),
            items: rep.warnings.iter().map(|w| Cell::warn(w.clone())).collect(),
        });
    }

    print_blocks(&blocks, out);
}

fn run_content_list(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut file: Option<&str> = None;
    let mut inner: Option<&str> = None;
    let mut as_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            as_json = true;
            i += 1;
        } else if arg == "--inner" {
            match require_next("content list", arg, "<member>", args, &mut i, out) {
                Ok(v) => inner = Some(v),
                Err(code) => return code,
            }
        } else if arg.starts_with('-') || file.is_some() {
            print_error(
                "content list",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        } else {
            file = Some(arg);
            i += 1;
        }
    }

    let Some(file) = file else {
        print_error("content list", "missing <file>", None, out);
        return exit_code(EXIT_USAGE);
    };

    let mut params = serde_json::Map::new();
    params.insert("path".to_string(), json!(file));
    if let Some(m) = inner {
        params.insert("inner".to_string(), json!(m));
    }

    match call_tool(ctx, "content.list", Value::Object(params)) {
        Ok(val) => {
            if out.is_machine() || as_json {
                print_json_value(&val, out);
            } else if let Ok(rep) = serde_json::from_value::<ContentListReport>(val) {
                render_content_list(&rep, out);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("content list", &e.to_string(), None, out);
            exit_code(EXIT_FAIL)
        }
    }
}

fn render_content_list(rep: &ContentListReport, out: &OutputContext) {
    let mut fields = vec![
        ("Path".to_string(), Cell::plain(rep.path.clone())),
        ("Format".to_string(), Cell::info(rep.format.clone())),
        (
            "Yaz0".to_string(),
            Cell::plain(if rep.was_yaz0 { "yes" } else { "no" }),
        ),
        (
            "Endian".to_string(),
            Cell::plain(rep.endian.as_deref().unwrap_or("none")),
        ),
        (
            "Entries".to_string(),
            Cell::plain(rep.entry_count.to_string()),
        ),
        ("SHA-256".to_string(), Cell::muted(rep.sha256.clone())),
    ];
    if let Some(inner) = &rep.inner_path {
        fields.insert(1, ("Inner".to_string(), Cell::accent(inner.clone())));
    }

    let mut blocks = vec![
        Block::header_with_badge(
            "Content List",
            Some(rep.path.clone()),
            rep.format.clone(),
            Tone::Info,
        ),
        Block::Fields(fields),
    ];

    if !rep.archive_members.is_empty() {
        let rows = rep
            .archive_members
            .iter()
            .map(|m| {
                vec![
                    Cell::accent(m.name.clone()),
                    Cell::plain(m.size.to_string()),
                    Cell::info(m.format.clone()),
                ]
            })
            .collect();
        blocks.push(Block::section("Archive Members"));
        blocks.push(Block::Table {
            columns: vec![
                Column::new("Member"),
                Column::new("Bytes").right().priority(1),
                Column::new("Format").priority(1),
            ],
            rows,
            empty_message: None,
        });
    }

    if !rep.entries.is_empty() {
        let rows = rep
            .entries
            .iter()
            .map(|(k, v)| vec![Cell::accent(k.clone()), Cell::plain(v.clone())])
            .collect();
        blocks.push(Block::section("Entries"));
        blocks.push(Block::Table {
            columns: vec![Column::new("Key"), Column::new("Value").priority(1)],
            rows,
            empty_message: None,
        });
    }

    print_blocks(&blocks, out);
}

fn run_content_preview(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut target: Option<&str> = None;
    let mut recipes: Vec<&str> = Vec::new();
    let mut features: Vec<&str> = Vec::new();
    let mut locale: Option<&str> = None;
    let mut as_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            as_json = true;
            i += 1;
        } else if arg == "--target" {
            match require_next("content preview", arg, "<orig-file>", args, &mut i, out) {
                Ok(v) => target = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--recipe" {
            match require_next("content preview", arg, "<file.toml>", args, &mut i, out) {
                Ok(v) => recipes.push(v),
                Err(code) => return code,
            }
        } else if arg == "--feature" {
            match require_next("content preview", arg, "<name>", args, &mut i, out) {
                Ok(v) => features.push(v),
                Err(code) => return code,
            }
        } else if arg == "--locale" {
            match require_next("content preview", arg, "<lang>", args, &mut i, out) {
                Ok(v) => locale = Some(v),
                Err(code) => return code,
            }
        } else {
            print_error(
                "content preview",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let Some(target) = target else {
        print_error("content preview", "missing --target <orig-file>", None, out);
        return exit_code(EXIT_USAGE);
    };
    if recipes.is_empty() {
        print_error("content preview", "missing --recipe <r1.toml>", None, out);
        return exit_code(EXIT_USAGE);
    }

    let mut params = serde_json::Map::new();
    params.insert("target".to_string(), json!(target));
    params.insert("recipes".to_string(), json!(recipes));
    if !features.is_empty() {
        params.insert("features".to_string(), json!(features));
    }
    if let Some(loc) = locale {
        params.insert("locale".to_string(), json!(loc));
    }

    match call_tool(ctx, "content.preview", Value::Object(params)) {
        Ok(val) => {
            if out.is_machine() || as_json {
                print_json_value(&val, out);
            } else if let Ok(rep) = serde_json::from_value::<ContentMergeReport>(val) {
                let badge = if rep.ok { "ok" } else { "warnings" };
                let tone = if rep.ok { Tone::Ok } else { Tone::Warn };
                let mut blocks = vec![Block::header_with_badge(
                    "Content Preview",
                    Some(target.to_string()),
                    badge,
                    tone,
                )];
                append_merge_blocks(&mut blocks, &rep);
                print_blocks(&blocks, out);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("content preview", &e.to_string(), None, out);
            exit_code(EXIT_FAIL)
        }
    }
}

fn run_content_apply(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut input: Option<&str> = None;
    let mut output: Option<&str> = None;
    let mut recipes: Vec<PathBuf> = Vec::new();
    let mut features: Vec<String> = Vec::new();
    let mut locale: Option<&str> = None;
    let mut as_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            as_json = true;
            i += 1;
        } else if arg == "--input" {
            match require_next("content apply", arg, "<orig-file>", args, &mut i, out) {
                Ok(v) => input = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--output" || arg == "-o" {
            match require_next("content apply", arg, "<overlay-out>", args, &mut i, out) {
                Ok(v) => output = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--recipe" {
            match require_next("content apply", arg, "<file.toml>", args, &mut i, out) {
                Ok(v) => recipes.push(PathBuf::from(v)),
                Err(code) => return code,
            }
        } else if arg == "--feature" {
            match require_next("content apply", arg, "<name>", args, &mut i, out) {
                Ok(v) => features.push(v.to_string()),
                Err(code) => return code,
            }
        } else if arg == "--locale" {
            match require_next("content apply", arg, "<lang>", args, &mut i, out) {
                Ok(v) => locale = Some(v),
                Err(code) => return code,
            }
        } else {
            print_error(
                "content apply",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let Some(input) = input else {
        print_error("content apply", "missing --input <orig-file>", None, out);
        return exit_code(EXIT_USAGE);
    };
    let Some(output) = output else {
        print_error("content apply", "missing --output <overlay-out>", None, out);
        return exit_code(EXIT_USAGE);
    };
    if recipes.is_empty() {
        print_error("content apply", "missing --recipe <r1.toml>", None, out);
        return exit_code(EXIT_USAGE);
    }

    let mut opts = MergeOptions::with_features(features);
    if let Some(loc) = locale {
        opts.locale = loc.to_string();
    }

    match apply_content_recipes(Path::new(input), Path::new(output), &recipes, &opts) {
        Ok(rep) => {
            if out.is_machine() || as_json {
                if let Ok(val) = serde_json::to_value(&rep) {
                    print_json_value(&val, out);
                }
            } else {
                render_content_apply(&rep, out);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("content apply", &e.to_string(), None, out);
            exit_code(EXIT_FAIL)
        }
    }
}

fn render_content_apply(rep: &ContentApplyReport, out: &OutputContext) {
    let badge = if rep.written { "written" } else { "dry-run" };
    let tone = if rep.written { Tone::Ok } else { Tone::Info };
    let mut blocks = vec![
        Block::header_with_badge("Content Apply", Some(rep.output_path.clone()), badge, tone),
        Block::Fields(vec![
            ("Input".to_string(), Cell::plain(rep.input_path.clone())),
            ("Output".to_string(), Cell::accent(rep.output_path.clone())),
            (
                "Written".to_string(),
                Cell::plain(format!("{} ({} bytes)", rep.written, rep.output_bytes)),
            ),
        ]),
    ];
    append_merge_blocks(&mut blocks, &rep.merge);
    print_blocks(&blocks, out);
}

fn append_merge_blocks(blocks: &mut Vec<Block>, merge: &ContentMergeReport) {
    blocks.push(Block::Fields(vec![
        (
            "Format".to_string(),
            Cell::info(format!(
                "{} (yaz0={}, changed={})",
                merge.format, merge.was_yaz0, merge.changed
            )),
        ),
        (
            "Input SHA-256".to_string(),
            Cell::muted(merge.input_sha256.clone()),
        ),
        (
            "Output SHA-256".to_string(),
            Cell::muted(merge.output_sha256.clone()),
        ),
    ]));

    if !merge.applied_recipes.is_empty() {
        let rows = merge
            .applied_recipes
            .iter()
            .map(|r| {
                vec![
                    Cell::ok(r.id.clone()),
                    Cell::plain(r.layer.clone()),
                    Cell::info(r.kind.clone()),
                    Cell::plain(r.target.clone()),
                    Cell::plain(r.entry_count.to_string()),
                ]
            })
            .collect();
        blocks.push(Block::section("Applied Recipes"));
        blocks.push(Block::Table {
            columns: vec![
                Column::new("Recipe"),
                Column::new("Layer").priority(1),
                Column::new("Kind").priority(1),
                Column::new("Target").priority(2),
                Column::new("Entries").right().priority(1),
            ],
            rows,
            empty_message: None,
        });
    }

    if !merge.skipped_recipes.is_empty() {
        let rows = merge
            .skipped_recipes
            .iter()
            .map(|s| {
                vec![
                    Cell::warn(s.id.clone()),
                    Cell::plain(s.layer.clone()),
                    Cell::warn(s.reason.clone()),
                    Cell::muted(s.detail.clone()),
                ]
            })
            .collect();
        blocks.push(Block::section("Skipped Recipes"));
        blocks.push(Block::Table {
            columns: vec![
                Column::new("Recipe"),
                Column::new("Layer").priority(2),
                Column::new("Reason").priority(1),
                Column::new("Detail").priority(2),
            ],
            rows,
            empty_message: None,
        });
    }

    if !merge.diffs.is_empty() {
        let rows = merge
            .diffs
            .iter()
            .map(|d| {
                vec![
                    Cell::plain(d.target.clone()),
                    Cell::accent(d.key.clone()),
                    Cell::muted(d.recipe_id.clone()),
                    Cell::plain(d.before.as_deref().unwrap_or("<none>").to_string()),
                    Cell::ok(d.after.clone()),
                ]
            })
            .collect();
        blocks.push(Block::section("Diffs"));
        blocks.push(Block::Table {
            columns: vec![
                Column::new("Target").priority(2),
                Column::new("Key"),
                Column::new("Recipe").priority(2),
                Column::new("Before").priority(1),
                Column::new("After").priority(1),
            ],
            rows,
            empty_message: None,
        });
    }

    if !merge.conflicts.is_empty() {
        let rows = merge
            .conflicts
            .iter()
            .map(|c| {
                vec![
                    Cell::plain(c.target.clone()),
                    Cell::warn(c.key.clone()),
                    Cell::ok(c.winner_recipe_id.clone()),
                    Cell::muted(c.loser_recipe_id.clone()),
                    Cell::plain(format!("{} -> {}", c.previous_value, c.new_value)),
                ]
            })
            .collect();
        blocks.push(Block::section("Conflicts"));
        blocks.push(Block::Table {
            columns: vec![
                Column::new("Target").priority(2),
                Column::new("Key"),
                Column::new("Winner").priority(1),
                Column::new("Loser").priority(2),
                Column::new("Values").priority(1),
            ],
            rows,
            empty_message: None,
        });
    }

    if !merge.warnings.is_empty() {
        blocks.push(Block::List {
            title: Some("Warnings".to_string()),
            items: merge
                .warnings
                .iter()
                .map(|w| Cell::warn(w.clone()))
                .collect(),
        });
    }
}

fn run_display_screen(args: &[&str], out: &OutputContext) -> ExitCode {
    let cmd = "display screen";
    let mut project_dir: Option<&str> = None;
    let mut grade: Option<&str> = None;
    let mut min_aspect: Option<&str> = None;
    let mut max_aspect: Option<&str> = None;
    let mut half_aspect = false;
    let mut aspect: Option<&str> = None;
    let mut apply = false;
    let mut as_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            as_json = true;
            i += 1;
        } else if arg == "--apply" {
            apply = true;
            i += 1;
        } else if arg == "--half-aspect" {
            half_aspect = true;
            i += 1;
        } else if matches!(
            arg,
            "--grade" | "--min-aspect" | "--max-aspect" | "--aspect"
        ) {
            let val = match require_next(cmd, arg, "<value>", args, &mut i, out) {
                Ok(v) => v,
                Err(code) => return code,
            };
            match arg {
                "--grade" => grade = Some(val),
                "--min-aspect" => min_aspect = Some(val),
                "--max-aspect" => max_aspect = Some(val),
                "--aspect" => aspect = Some(val),
                _ => {}
            }
        } else if arg.starts_with('-') || project_dir.is_some() {
            print_error(cmd, &format!("unexpected argument {arg:?}"), None, out);
            return exit_code(EXIT_USAGE);
        } else {
            project_dir = Some(arg);
            i += 1;
        }
    }

    let Some(project_dir) = project_dir else {
        print_error(cmd, "missing <project-dir>", None, out);
        return exit_code(EXIT_USAGE);
    };
    let pdir = Path::new(project_dir);
    let mut doc = match load_screen_config_doc(pdir) {
        Ok(d) => d,
        Err(e) => {
            print_error(cmd, &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
    };
    if let Some(g) = grade {
        doc.grade = g.to_string();
    }
    if let Some(v) = min_aspect {
        match v.trim().parse::<f64>() {
            Ok(f) => doc.min_aspect = f,
            Err(_) => {
                print_error(
                    cmd,
                    &format!("invalid float for --min-aspect: {v:?}"),
                    None,
                    out,
                );
                return exit_code(EXIT_USAGE);
            }
        }
    }
    if let Some(v) = max_aspect {
        match v.trim().parse::<f64>() {
            Ok(f) => doc.max_aspect = f,
            Err(_) => {
                print_error(
                    cmd,
                    &format!("invalid float for --max-aspect: {v:?}"),
                    None,
                    out,
                );
                return exit_code(EXIT_USAGE);
            }
        }
    }
    if half_aspect {
        doc.half_aspect = true;
    }

    let res = if apply {
        save_screen_config(pdir, &doc, aspect, OperationMode::Handheld)
    } else {
        preview_screen_config(pdir, &doc, aspect, OperationMode::Handheld)
    };
    match res {
        Ok(rep) => {
            if out.is_machine() || as_json {
                if let Ok(val) = serde_json::to_value(&rep) {
                    print_json_value(&val, out);
                }
            } else {
                render_screen_workflow(&rep, out);
            }
            exit_code(if rep.ok { EXIT_OK } else { EXIT_FAIL })
        }
        Err(e) => {
            print_error(cmd, &e.to_string(), None, out);
            exit_code(EXIT_FAIL)
        }
    }
}

fn render_screen_workflow(rep: &ScreenWorkflowReport, out: &OutputContext) {
    let badge = if rep.ok {
        if rep.written {
            "SAVED"
        } else {
            "VALID"
        }
    } else {
        "INVALID"
    };
    let mut blocks = vec![
        Block::header_with_badge(
            "Display Screen Config",
            None,
            badge,
            if rep.ok { Tone::Ok } else { Tone::Err },
        ),
        Block::Fields(vec![
            (
                "Written".to_string(),
                Cell::plain(if rep.written { "yes" } else { "no (preview)" }),
            ),
            (
                "Manifest Updated".to_string(),
                Cell::plain(if rep.manifest_updated { "yes" } else { "no" }),
            ),
        ]),
    ];
    if !rep.errors.is_empty() {
        blocks.push(Block::List {
            title: Some("Errors".to_string()),
            items: rep.errors.iter().map(|e| Cell::err(e.as_str())).collect(),
        });
    }
    if !rep.warnings.is_empty() {
        blocks.push(Block::List {
            title: Some("Warnings".to_string()),
            items: rep
                .warnings
                .iter()
                .map(|w| Cell::warn(w.as_str()))
                .collect(),
        });
    }
    print_blocks(&blocks, out);
}

fn run_display_aspect_patch(args: &[&str], out: &OutputContext) -> ExitCode {
    let cmd = "display aspect-patch";
    let mut project_dir: Option<&str> = None;
    let mut site: Option<&str> = None;
    let mut formula = "ratio";
    let mut builds: Vec<String> = Vec::new();
    let mut expect: Option<String> = None;
    let mut id: Option<String> = None;
    let mut module = "main";
    let mut dump: Option<&str> = None;
    let mut apply = false;
    let mut as_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            as_json = true;
            i += 1;
        } else if arg == "--apply" {
            apply = true;
            i += 1;
        } else if matches!(
            arg,
            "--site" | "--formula" | "--build" | "--expect" | "--id" | "--module" | "--dump"
        ) {
            let val = match require_next(cmd, arg, "<value>", args, &mut i, out) {
                Ok(v) => v,
                Err(code) => return code,
            };
            match arg {
                "--site" => site = Some(val),
                "--formula" => formula = val,
                "--build" => builds.push(val.to_string()),
                "--expect" => expect = Some(val.to_string()),
                "--id" => id = Some(val.to_string()),
                "--module" => module = val,
                "--dump" => dump = Some(val),
                _ => {}
            }
        } else if arg.starts_with('-') || project_dir.is_some() {
            print_error(cmd, &format!("unexpected argument {arg:?}"), None, out);
            return exit_code(EXIT_USAGE);
        } else {
            project_dir = Some(arg);
            i += 1;
        }
    }

    let Some(project_dir) = project_dir else {
        print_error(cmd, "missing <project-dir>", None, out);
        return exit_code(EXIT_USAGE);
    };
    let Some(site_raw) = site else {
        print_error(cmd, "missing --site <hex>", None, out);
        return exit_code(EXIT_USAGE);
    };
    let hex = site_raw
        .trim()
        .strip_prefix("0x")
        .or_else(|| site_raw.trim().strip_prefix("0X"))
        .unwrap_or(site_raw.trim());
    let offset = match u64::from_str_radix(hex, 16) {
        Ok(o) => o,
        Err(_) => {
            print_error(cmd, &format!("invalid hex offset {site_raw:?}"), None, out);
            return exit_code(EXIT_USAGE);
        }
    };

    let draft = AspectPatchDraft {
        id,
        module: module.to_string(),
        offset,
        formula: formula.to_string(),
        builds,
        when: None,
        expect_hex: expect,
    };
    let pdir = Path::new(project_dir);
    let dump_path = dump.map(Path::new);
    let res = if apply {
        save_aspect_patch(pdir, &draft, dump_path)
    } else {
        preview_aspect_patch(pdir, &draft, dump_path)
    };
    match res {
        Ok(rep) => {
            if out.is_machine() || as_json {
                if let Ok(val) = serde_json::to_value(&rep) {
                    print_json_value(&val, out);
                }
            } else {
                render_aspect_patch(&rep, out);
            }
            exit_code(if rep.ok { EXIT_OK } else { EXIT_FAIL })
        }
        Err(e) => {
            print_error(cmd, &e.to_string(), None, out);
            exit_code(EXIT_FAIL)
        }
    }
}

fn render_aspect_patch(rep: &AspectPatchReport, out: &OutputContext) {
    let badge = if rep.ok {
        if rep.written {
            "SAVED"
        } else {
            "VALID"
        }
    } else {
        "INVALID"
    };
    let mut blocks = vec![
        Block::header_with_badge(
            "Aspect Patch",
            None,
            badge,
            if rep.ok { Tone::Ok } else { Tone::Err },
        ),
        Block::Fields(vec![(
            "Written".to_string(),
            Cell::plain(if rep.written { "yes" } else { "no (preview)" }),
        )]),
    ];
    if !rep.errors.is_empty() {
        blocks.push(Block::List {
            title: Some("Errors".to_string()),
            items: rep.errors.iter().map(|e| Cell::err(e.as_str())).collect(),
        });
    }
    if !rep.warnings.is_empty() {
        blocks.push(Block::List {
            title: Some("Warnings".to_string()),
            items: rep
                .warnings
                .iter()
                .map(|w| Cell::warn(w.as_str()))
                .collect(),
        });
    }
    print_blocks(&blocks, out);
}
