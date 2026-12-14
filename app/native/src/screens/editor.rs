//! Cheat Editor screen: multi-tab `.mncf` form and source editing with live dump
//! verification and ARM64 instruction disassembly.

use gpui::{div, prelude::*, px, App, Context, Div, SharedString, Window};
use mistel_runtime::editor::{self, Check, CheckRequest, Edit, Parsed, PlaceRow, Val};

use crate::app::MistelApp;
use crate::components::{
    btn_icon, inspector_shell, kv_row, list_row, page_head, resize_handle_v, rule_box,
    section_head_icon, segment, state_badge, table_head, tag_chip, BtnVariant, Fit,
};
use crate::icons::{icon, Icon};
use crate::motion;
use crate::setup::SegmentExt;
use crate::state::{EditorTab, InputId, ResizeDrag};
use crate::text_input::render_text_field;
use crate::theme::{DensityMetrics, Palette};

/// Saves the currently active editor tab to disk, prompting with a file dialog if untitled.
pub fn save_active_tab(app: &mut MistelApp) {
    let idx = app.state.editor_ui.active_tab;
    let Some((existing_path, text)) = app
        .state
        .editor_ui
        .tabs
        .get(idx)
        .map(|t| (t.path.clone(), t.source.value.clone()))
    else {
        app.state.set_toast(Fit::Warn, "No open tab to save.");
        return;
    };

    let path = match existing_path {
        Some(p) => p,
        None => {
            let Some(picked) = rfd::FileDialog::new()
                .add_filter("Mistel cheat", &["mncf"])
                .save_file()
            else {
                return;
            };
            if let Some(tab) = app.state.editor_ui.tabs.get_mut(idx) {
                tab.path = Some(picked.clone());
            }
            picked
        }
    };

    match editor::save(&path, &text) {
        Ok(()) => {
            let title = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("cheat.mncf")
                .to_string();
            if let Some(tab) = app.state.editor_ui.tabs.get_mut(idx) {
                tab.dirty = false;
                tab.title = title.clone();
            }
            app.state.editor_ui.last_error = None;
            app.state.set_toast(Fit::Ok, format!("Saved {title}."));
        }
        Err(err) => {
            app.state.editor_ui.last_error = Some(err.clone());
            app.state.set_toast(Fit::Bad, format!("Save failed: {err}"));
        }
    }
}

fn focus_input(cx: &Context<MistelApp>, id: InputId) -> impl Fn(&mut Window, &mut App) + 'static {
    let entity = cx.entity().downgrade();
    move |_, app_cx| {
        let _ = entity.update(app_cx, |this, cx| {
            this.state.active_input = Some(id);
            cx.notify();
        });
    }
}

fn sync_form_name(app: &mut MistelApp) {
    let idx = app.state.editor_ui.active_tab;
    let name = app
        .state
        .editor_ui
        .tabs
        .get(idx)
        .and_then(|tab| {
            let model = tab.parsed.as_ref()?.model.as_ref()?;
            let cheat_idx = tab.selected_cheat.min(model.cheats.len().saturating_sub(1));
            let cheat = model.cheats.get(cheat_idx)?;
            Some(cheat.name.clone())
        })
        .unwrap_or_default();
    app.state.editor_ui.form_name.set_value(name);
}

fn refresh_inline_check(app: &mut MistelApp, tab_idx: usize) {
    let Some(req) = app
        .state
        .editor_ui
        .tabs
        .get(tab_idx)
        .map(|tab| CheckRequest {
            text: tab.source.value.clone(),
            cheat: Some(tab.selected_cheat),
            build: None,
            dumps: Vec::new(),
        })
    else {
        return;
    };
    let res = editor::check(&app.state.editor_state, &req);
    if let Some(tab) = app.state.editor_ui.tabs.get_mut(tab_idx) {
        tab.check = Some(res);
    }
}

fn trigger_dump_check(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    if app.state.editor_ui.checking {
        return;
    }
    let tab_idx = app.state.editor_ui.active_tab;
    let Some(tab) = app.state.editor_ui.tabs.get(tab_idx) else {
        app.state.set_toast(Fit::Warn, "No open tab to check.");
        return;
    };

    let req = CheckRequest {
        text: tab.source.value.clone(),
        cheat: Some(tab.selected_cheat),
        build: None,
        dumps: app.state.settings.dump_folders.clone(),
    };
    let editor_state = app.state.editor_state.clone();

    app.state.editor_ui.checking = true;
    app.state.editor_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { editor::check(&editor_state, &req) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.editor_ui.checking = false;
            let errs = res.errors;
            let warns = res.warnings;
            if let Some(tab) = app.state.editor_ui.tabs.get_mut(tab_idx) {
                tab.check = Some(res);
            }
            if errs > 0 {
                app.state.set_toast(
                    Fit::Bad,
                    format!("Check found {errs} error(s) and {warns} warning(s)."),
                );
            } else if warns > 0 {
                app.state
                    .set_toast(Fit::Warn, format!("Check passed with {warns} warning(s)."));
            } else {
                app.state.set_toast(Fit::Ok, "Dump check passed.");
            }
            cx.notify();
        });
    })
    .detach();
}

fn parse_disasm_addr(raw: &str) -> usize {
    let trimmed = raw.trim().replace('_', "");
    if trimmed.is_empty() {
        return 0;
    }
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        usize::from_str_radix(hex, 16).unwrap_or(0)
    } else if trimmed.chars().all(|c| c.is_ascii_hexdigit())
        && trimmed.chars().any(|c| matches!(c, 'a'..='f' | 'A'..='F'))
    {
        usize::from_str_radix(&trimmed, 16).unwrap_or(0)
    } else {
        trimmed.parse::<usize>().unwrap_or(0)
    }
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => in_double = true,
            '\'' => in_single = true,
            '#' => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_hex_bytes_str(s: &str) -> Option<Vec<u8>> {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.contains('?') {
        return None;
    }
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.len() > 1 {
        let mut out = Vec::with_capacity(parts.len());
        for p in parts {
            if p.len() != 2 || !p.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            out.push(u8::from_str_radix(p, 16).ok()?);
        }
        return Some(out);
    }
    let compact = trimmed.replace('_', "");
    if compact.len() >= 4
        && compact.len().is_multiple_of(2)
        && compact.bytes().all(|b| b.is_ascii_hexdigit())
    {
        let mut out = Vec::with_capacity(compact.len() / 2);
        for chunk in compact.as_bytes().chunks(2) {
            let s = std::str::from_utf8(chunk).ok()?;
            out.push(u8::from_str_radix(s, 16).ok()?);
        }
        return Some(out);
    }
    None
}

fn extract_cheat_bytes(
    source: &str,
    cheat_idx: usize,
    places: &[PlaceRow],
) -> Vec<(String, Vec<u8>)> {
    let mut chunks: Vec<(String, Vec<u8>)> = Vec::new();
    let mut current_cheat: Option<usize> = None;
    let mut in_target = false;

    for raw_line in source.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line == "[[cheat]]" || line == "[[cheats]]" {
            let next = current_cheat.map_or(0, |n| n + 1);
            current_cheat = Some(next);
            in_target = next == cheat_idx;
            continue;
        }
        if in_target
            && line.starts_with('[')
            && !line.starts_with("[[cheat.")
            && !line.starts_with("[cheat.")
            && !line.starts_with("[[cheats.")
            && !line.starts_with("[cheats.")
        {
            in_target = false;
        }
        if !in_target {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        if !matches!(key, "bytes" | "expect" | "value") {
            continue;
        }
        if let Some(inner) = val
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| val.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        {
            if let Some(bytes) = parse_hex_bytes_str(inner) {
                chunks.push((key.to_string(), bytes));
            }
        } else if let Some(hex) = val.strip_prefix("0x").or_else(|| val.strip_prefix("0X")) {
            let clean = hex.replace('_', "");
            if let Ok(word) = u32::from_str_radix(&clean, 16) {
                chunks.push((key.to_string(), word.to_le_bytes().to_vec()));
            }
        }
    }

    for row in places {
        if let Some(b) = parse_hex_bytes_str(&row.expect) {
            let entry = ("expect".to_string(), b);
            if !chunks.contains(&entry) {
                chunks.push(entry);
            }
        }
        if let Some(b) = parse_hex_bytes_str(&row.writes) {
            let entry = ("write".to_string(), b);
            if !chunks.contains(&entry) {
                chunks.push(entry);
            }
        }
    }

    chunks
}

fn run_disassembly(app: &mut MistelApp) {
    let tab_idx = app.state.editor_ui.active_tab;
    let Some(tab) = app.state.editor_ui.tabs.get(tab_idx) else {
        app.state
            .set_toast(Fit::Warn, "Open a cheat file before disassembling.");
        return;
    };

    let addr = parse_disasm_addr(&app.state.editor_ui.disasm_addr.value);
    let places = tab
        .check
        .as_ref()
        .map(|c| c.places.as_slice())
        .unwrap_or(&[]);
    let chunks = extract_cheat_bytes(&tab.source.value, tab.selected_cheat, places);
    let mut lines = Vec::new();

    for (label, bytes) in chunks {
        let decoded = editor::disasm(&bytes, addr);
        for (i, insn) in decoded.into_iter().enumerate() {
            lines.push(format!("[{label}] 0x{:06X}  {insn}", addr + i * 4));
        }
    }

    if lines.is_empty() {
        if let Some(chk) = &tab.check {
            for op in &chk.detail {
                for asm in &op.listing {
                    let tag = asm.mark.unwrap_or("ctx");
                    lines.push(format!("[{tag}] 0x{}  {}", asm.addr, asm.text));
                }
            }
        }
    }

    if lines.is_empty() {
        app.state.editor_ui.disasm_lines.clear();
        app.state.set_toast(
            Fit::Warn,
            "Selected cheat has no raw hex bytes to disassemble.",
        );
    } else {
        app.state.editor_ui.disasm_lines = lines;
    }
}

pub fn render(
    app: &mut MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let active_tab = app.state.editor_ui.active_tab;
    if let Some(tab) = app.state.editor_ui.tabs.get(active_tab) {
        if tab.parsed.is_none() {
            let parsed = editor::parse(&tab.source.value);
            if let Some(tab_mut) = app.state.editor_ui.tabs.get_mut(active_tab) {
                tab_mut.parsed = Some(parsed);
            }
        }
    }

    let needs_inline_check =
        app.state.editor_ui.tabs.get(active_tab).is_some_and(|t| {
            t.check.is_none() && t.parsed.as_ref().is_some_and(|m| m.model.is_some())
        });
    if needs_inline_check {
        refresh_inline_check(app, active_tab);
        if app.state.active_input != Some(InputId::EditorFormName)
            && app.state.editor_ui.form_name.value.is_empty()
        {
            sync_form_name(app);
        }
    }

    let mono = app.state.fonts.mono.clone();
    let motion_mode = app.state.settings.motion;
    let form_mode = app.state.editor_ui.form_mode;
    let checking = app.state.editor_ui.checking;
    let has_tabs = !app.state.editor_ui.tabs.is_empty();

    let subtitle: String = app
        .state
        .editor_ui
        .tabs
        .get(active_tab)
        .map(|tab| match &tab.path {
            Some(path) => path.display().to_string(),
            None => format!("{} (unsaved buffer)", tab.title),
        })
        .unwrap_or_else(|| "Form and source editing with live ARM64 checks.".to_string());

    let head_actions = div()
        .flex()
        .items_center()
        .gap_2()
        .child(btn_icon(
            "editor-open-btn",
            Some(Icon::Folder),
            "Open .mncf...",
            BtnVariant::Secondary,
            None,
            false,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Mistel cheat", &["mncf", "toml"])
                    .pick_file()
                {
                    this.state.open_file_in_editor(path);
                    sync_form_name(this);
                    this.state.editor_ui.disasm_lines.clear();
                    cx.notify();
                }
            }),
        ))
        .child(btn_icon(
            "editor-new-tab-btn",
            Some(Icon::Plus),
            "New Tab",
            BtnVariant::Secondary,
            None,
            false,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                this.state.editor_ui.tabs.push(EditorTab::new_untitled());
                this.state.editor_ui.active_tab = this.state.editor_ui.tabs.len() - 1;
                this.state.editor_ui.last_error = None;
                this.state.editor_ui.disasm_lines.clear();
                this.state.active_input = None;
                sync_form_name(this);
                cx.notify();
            }),
        ))
        .child(btn_icon(
            "editor-save-btn",
            Some(Icon::Save),
            "Save",
            BtnVariant::Primary,
            Some("Ctrl S"),
            !has_tabs,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                save_active_tab(this);
                cx.notify();
            }),
        ))
        .child(segment(
            "editor-mode-seg",
            &[(true, "Form"), (false, "Source")],
            form_mode,
            p,
            motion_mode,
            cx.listener_val(|this, is_form: bool, _, cx| {
                this.state.editor_ui.form_mode = is_form;
                if is_form {
                    let idx = this.state.editor_ui.active_tab;
                    if let Some(tab) = this.state.editor_ui.tabs.get_mut(idx) {
                        tab.parsed = Some(editor::parse(&tab.source.value));
                    }
                    refresh_inline_check(this, idx);
                    sync_form_name(this);
                }
                if this.state.active_input == Some(InputId::EditorSource)
                    || this.state.active_input == Some(InputId::EditorFormName)
                {
                    this.state.active_input = None;
                }
                cx.notify();
            }),
        ));

    let head = page_head(
        "Cheat Editor",
        subtitle,
        Some(head_actions.into_any_element()),
        p,
    );

    let mut tab_strip = div()
        .w_full()
        .h(px(36.0))
        .flex_none()
        .px_6()
        .border_b_1()
        .border_color(p.rule)
        .bg(p.wash)
        .flex()
        .items_center()
        .gap_1p5()
        .overflow_hidden();

    if app.state.editor_ui.tabs.is_empty() {
        tab_strip = tab_strip.child(div().text_xs().text_color(p.ink3).child("No open tabs"));
    } else {
        for (idx, tab) in app.state.editor_ui.tabs.iter().enumerate() {
            let is_active = idx == active_tab;
            let bg = if is_active {
                p.paper
            } else {
                gpui::transparent_black()
            };
            let border = if is_active {
                p.rule2
            } else {
                gpui::transparent_black()
            };
            let fg = if is_active { p.ink } else { p.ink2 };
            let hover_bg = if is_active { p.paper } else { p.sel };

            tab_strip = tab_strip.child(
                div()
                    .h(px(26.0))
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .id(("editor-tab", idx))
                            .h_full()
                            .pl_2p5()
                            .pr_1p5()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(if is_active {
                                gpui::FontWeight::MEDIUM
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(fg)
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.editor_ui.active_tab = idx;
                                this.state.editor_ui.disasm_lines.clear();
                                if matches!(
                                    this.state.active_input,
                                    Some(InputId::EditorSource | InputId::EditorFormName)
                                ) {
                                    this.state.active_input = None;
                                }
                                sync_form_name(this);
                                cx.notify();
                            }))
                            .child(icon(Icon::File, 12.0, fg))
                            .child(tab.title.clone())
                            .when(tab.dirty, |d| {
                                d.child(
                                    div()
                                        .font_family(mono.clone())
                                        .text_xs()
                                        .text_color(p.warn)
                                        .child("*"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id(("editor-tab-close", idx))
                            .h_full()
                            .px_1p5()
                            .flex()
                            .items_center()
                            .justify_center()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.ink3)
                            .cursor_pointer()
                            .hover(|s| s.text_color(p.bad))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if idx < this.state.editor_ui.tabs.len() {
                                    this.state.editor_ui.tabs.remove(idx);
                                    let len = this.state.editor_ui.tabs.len();
                                    if len == 0 {
                                        this.state.editor_ui.active_tab = 0;
                                    } else if this.state.editor_ui.active_tab >= len {
                                        this.state.editor_ui.active_tab = len - 1;
                                    } else if idx < this.state.editor_ui.active_tab {
                                        this.state.editor_ui.active_tab -= 1;
                                    }
                                    this.state.editor_ui.disasm_lines.clear();
                                    if matches!(
                                        this.state.active_input,
                                        Some(InputId::EditorSource | InputId::EditorFormName)
                                    ) {
                                        this.state.active_input = None;
                                    }
                                    sync_form_name(this);
                                }
                                cx.notify();
                            }))
                            .child("x"),
                    ),
            );
        }
    }

    let main_pane = render_main_pane(app, p, dm, &mono, cx);
    let inspector = render_inspector(app, p, dm, &mono, checking, motion_mode, active_tab, cx);
    let insp_dragging = matches!(app.state.active_drag, Some(ResizeDrag::Inspector { .. }));

    div()
        .size_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .child(head)
        .child(tab_strip)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .child(main_pane)
                .child(resize_handle_v(
                    "ed-insp-resize",
                    insp_dragging,
                    p,
                    cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                        this.state.active_drag = Some(ResizeDrag::Inspector {
                            start_x: f32::from(ev.position.x),
                            start_w: this.state.inspector_width,
                        });
                        cx.notify();
                    }),
                ))
                .child(inspector),
        )
}

fn render_main_pane(
    app: &mut MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> Div {
    let active_tab = app.state.editor_ui.active_tab;
    let Some(tab) = app.state.editor_ui.tabs.get(active_tab) else {
        return div()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .px_6()
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(p.ink)
                    .child("No cheat file open"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(p.ink3)
                    .child("Create a new .mncf buffer or open a cheat file from disk."),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(btn_icon(
                        "editor-empty-new",
                        Some(Icon::Plus),
                        "New Tab",
                        BtnVariant::Primary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            this.state.editor_ui.tabs.push(EditorTab::new_untitled());
                            this.state.editor_ui.active_tab = 0;
                            sync_form_name(this);
                            cx.notify();
                        }),
                    ))
                    .child(btn_icon(
                        "editor-empty-open",
                        Some(Icon::Folder),
                        "Open .mncf...",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("Mistel cheat", &["mncf", "toml"])
                                .pick_file()
                            {
                                this.state.open_file_in_editor(path);
                                sync_form_name(this);
                                cx.notify();
                            }
                        }),
                    )),
            );
    };

    if !app.state.editor_ui.form_mode {
        let line_count = tab.source.value.lines().count().max(1);
        let status = match tab.parsed.as_ref() {
            Some(Parsed {
                error: Some(err), ..
            }) => state_badge(
                Fit::Bad,
                format!(
                    "{line_count} lines | Parse error [{}]: {}",
                    err.code, err.message
                ),
                p,
            ),
            Some(Parsed {
                model: Some(model), ..
            }) => state_badge(
                Fit::Ok,
                format!(
                    "{line_count} lines | {} cheats | {} builds",
                    model.cheats.len(),
                    model.builds.len()
                ),
                p,
            ),
            _ => state_badge(Fit::Off, format!("{line_count} lines"), p),
        };

        let src_field = render_text_field(
            "editor-src",
            &tab.source,
            app.state.active_input == Some(InputId::EditorSource),
            Some(mono),
            Some(460.0),
            p,
            focus_input(cx, InputId::EditorSource),
        )
        .items_start()
        .overflow_y_scroll();

        return div()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("editor-main-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_6()
                    .py_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(section_head_icon(
                        Some(Icon::File),
                        format!("Source: {}", tab.title),
                        Some(
                            tag_chip(if tab.dirty { "modified" } else { "clean" }, mono, p)
                                .into_any_element(),
                        ),
                        p,
                    ))
                    .child(src_field)
                    .child(
                        rule_box(p)
                            .px_3()
                            .py_2()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(status),
                    ),
            );
    }

    // Form mode
    let mut scroll = div()
        .id("editor-main-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col();

    let Some(parsed) = tab.parsed.as_ref() else {
        return div().flex_1().min_w_0().h_full().min_h_0().child(scroll);
    };

    if let Some(err) = &parsed.error {
        scroll = scroll.child(
            div()
                .mx_6()
                .my_4()
                .px_3p5()
                .py_3()
                .rounded(px(5.0))
                .border_1()
                .border_color(p.bad_line)
                .bg(p.bad_bg)
                .flex()
                .flex_col()
                .gap_1p5()
                .child(state_badge(
                    Fit::Bad,
                    format!("Parse error [{}]", err.code),
                    p,
                ))
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.bad)
                        .child(err.message.clone()),
                ),
        );
        return div().flex_1().min_w_0().h_full().min_h_0().child(scroll);
    }

    let Some(model) = parsed.model.as_ref() else {
        return div().flex_1().min_w_0().h_full().min_h_0().child(scroll);
    };

    let selected_idx = tab.selected_cheat.min(model.cheats.len().saturating_sub(1));
    let selected_places: Vec<PlaceRow> = tab
        .check
        .as_ref()
        .map(|c| c.places.clone())
        .unwrap_or_default();

    let mut builds_row = div().flex().flex_wrap().items_center().gap_1p5();
    if model.builds.is_empty() {
        builds_row = builds_row.child(div().text_xs().text_color(p.ink3).child("No builds"));
    } else {
        for b in &model.builds {
            let label = match &b.main {
                Some(m) => format!("{} ({})", b.version, m),
                None => b.version.clone(),
            };
            builds_row = builds_row.child(tag_chip(label, mono, p));
        }
    }

    let doc_summary = div()
        .w_full()
        .px_6()
        .py_4()
        .border_b_1()
        .border_color(p.rule)
        .flex()
        .flex_col()
        .gap_3()
        .child(section_head_icon(
            Some(Icon::Editor),
            "Document",
            Some(
                btn_icon(
                    "editor-add-cheat-btn",
                    Some(Icon::Plus),
                    "Add Cheat",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let tab_idx = this.state.editor_ui.active_tab;
                        let Some(source) = this
                            .state
                            .editor_ui
                            .tabs
                            .get(tab_idx)
                            .map(|t| t.source.value.clone())
                        else {
                            return;
                        };
                        match editor::edit(&source, Edit::AddCheat { group: None }) {
                            Ok(edited) => {
                                if let Some(tab) = this.state.editor_ui.tabs.get_mut(tab_idx) {
                                    tab.source.set_value(edited.text);
                                    tab.dirty = true;
                                    tab.parsed = Some(edited.parsed);
                                    tab.selected_cheat = edited.cheat;
                                    tab.check = None;
                                }
                                refresh_inline_check(this, tab_idx);
                                sync_form_name(this);
                                this.state.set_toast(Fit::Ok, "Added cheat entry.");
                            }
                            Err(err) => {
                                this.state.editor_ui.last_error = Some(err.clone());
                                this.state
                                    .set_toast(Fit::Bad, format!("Add cheat failed: {err}"));
                            }
                        }
                        cx.notify();
                    }),
                )
                .into_any_element(),
            ),
            p,
        ))
        .child(
            rule_box(p)
                .px_3p5()
                .py_1()
                .child(kv_row("File Title", model.name.clone(), mono, p))
                .child(kv_row("Game ID", model.game_id.clone(), mono, p))
                .child(kv_row(
                    "Game Name",
                    model.game_name.as_deref().unwrap_or("-").to_string(),
                    mono,
                    p,
                ))
                .child(
                    div()
                        .w_full()
                        .py_1p5()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(div().text_xs().text_color(p.ink3).child("Builds"))
                        .child(builds_row),
                ),
        );

    scroll = scroll.child(doc_summary).child(table_head(
        &[
            ("Cheat / ID", None, false),
            ("Group", Some(110.0), false),
            ("Run", Some(84.0), false),
            ("Ops", Some(84.0), true),
            ("Flags", Some(88.0), true),
        ],
        p,
    ));

    if model.cheats.is_empty() {
        scroll = scroll.child(
            div()
                .w_full()
                .px_6()
                .py_5()
                .border_b_1()
                .border_color(p.rule)
                .text_xs()
                .text_color(p.ink3)
                .child("No cheats defined in this file yet."),
        );
    } else {
        for (idx, cheat) in model.cheats.iter().enumerate() {
            let is_sel = idx == selected_idx;
            let cheat_name = cheat.name.clone();
            let op_label = if is_sel && !selected_places.is_empty() {
                let count = selected_places.iter().map(|r| r.op + 1).max().unwrap_or(0);
                format!("{count} ops")
            } else if !cheat.values.is_empty() {
                format!("{} vals", cheat.values.len())
            } else {
                "0 ops".to_string()
            };

            let mut flag_cell = div()
                .w(px(88.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_end()
                .gap_1();
            if cheat.master {
                flag_cell = flag_cell.child(tag_chip("MASTER", mono, p));
            }
            if cheat.problem.is_some() {
                flag_cell = flag_cell.child(state_badge(Fit::Bad, "Err", p));
            } else if !cheat.master {
                flag_cell = flag_cell.child(div().text_xs().text_color(p.ink3).child("-"));
            }

            scroll = scroll.child(
                list_row(
                    ("editor-cheat-row", idx),
                    is_sel,
                    p,
                    dm,
                    cx.listener(move |this, _, _, cx| {
                        let tab_idx = this.state.editor_ui.active_tab;
                        if let Some(t) = this.state.editor_ui.tabs.get_mut(tab_idx) {
                            t.selected_cheat = idx;
                            t.check = None;
                        }
                        this.state.editor_ui.form_name.set_value(cheat_name.clone());
                        this.state.editor_ui.disasm_lines.clear();
                        refresh_inline_check(this, tab_idx);
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .child(cheat.name.clone()),
                        )
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink3)
                                .child(cheat.id.clone()),
                        ),
                )
                .child(
                    div()
                        .w(px(110.0))
                        .flex_none()
                        .text_xs()
                        .text_color(p.ink2)
                        .child(cheat.group.as_deref().unwrap_or("-").to_string()),
                )
                .child(
                    div()
                        .w(px(84.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .child(tag_chip(cheat.run.clone(), mono, p)),
                )
                .child(
                    div()
                        .w(px(84.0))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.ink2)
                        .child(op_label),
                )
                .child(flag_cell),
            );
        }
    }

    if let Some(cheat) = model.cheats.get(selected_idx) {
        let rename_index = cheat.index;
        let name_field = render_text_field(
            "editor-form-name",
            &app.state.editor_ui.form_name,
            app.state.active_input == Some(InputId::EditorFormName),
            None,
            None,
            p,
            focus_input(cx, InputId::EditorFormName),
        );

        let mut meta_box = rule_box(p)
            .px_3p5()
            .py_1()
            .child(kv_row("Cheat ID", cheat.id.clone(), mono, p))
            .child(kv_row("Run Mode", cheat.run.clone(), mono, p));

        if let Some(group) = &cheat.group {
            meta_box = meta_box.child(kv_row("Group", group.clone(), mono, p));
        }
        if let Some(hold) = &cheat.hold {
            meta_box = meta_box.child(kv_row("Hold Button", hold.clone(), mono, p));
        }
        if let Some(toggle) = &cheat.toggle {
            meta_box = meta_box.child(kv_row("Toggle Button", toggle.clone(), mono, p));
        }
        if let Some(press) = &cheat.press {
            meta_box = meta_box.child(kv_row("Press Button", press.clone(), mono, p));
        }
        if let Some(duration) = &cheat.duration {
            meta_box = meta_box.child(kv_row("Duration", duration.clone(), mono, p));
        }
        if !cheat.requires.is_empty() {
            meta_box = meta_box.child(kv_row("Requires", cheat.requires.join(", "), mono, p));
        }
        if !cheat.excludes.is_empty() {
            meta_box = meta_box.child(kv_row("Excludes", cheat.excludes.join(", "), mono, p));
        }
        if let Some(problem) = &cheat.problem {
            meta_box = meta_box.child(kv_row("Problem", problem.clone(), mono, p));
        }
        for val in &cheat.values {
            let written = if val.written.is_empty() {
                "unbound".to_string()
            } else {
                val.written.join(", ")
            };
            meta_box = meta_box.child(kv_row(
                format!("Value ${}", val.id),
                format!("{} = {} ({written})", val.typ, val.default),
                mono,
                p,
            ));
        }

        let mut ops_list = div().flex().flex_col().gap_2p5();
        if selected_places.is_empty() {
            ops_list =
                ops_list.child(rule_box(p).px_3p5().py_2p5().child(
                    div().text_xs().text_color(p.ink3).child(
                        "No patch, write, override, or condition ops parsed for this cheat.",
                    ),
                ));
        } else {
            for row in &selected_places {
                let build_label = if row.build.is_empty() {
                    "all builds".to_string()
                } else {
                    row.build.clone()
                };
                let expect_val = if row.expect.is_empty() {
                    "-".to_string()
                } else {
                    row.expect.clone()
                };
                let op_box = rule_box(p)
                    .px_3p5()
                    .py_2()
                    .child(
                        div()
                            .w_full()
                            .pb_1p5()
                            .mb_1()
                            .border_b_1()
                            .border_color(p.rule)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(p.ink)
                                            .child(format!("Op #{}", row.op + 1)),
                                    )
                                    .child(tag_chip(build_label, mono, p)),
                            )
                            .child(state_badge(
                                if row.ok { Fit::Ok } else { Fit::Warn },
                                if row.ok { "Resolved" } else { "Unresolved" },
                                p,
                            )),
                    )
                    .child(kv_row("Location", row.at.clone(), mono, p))
                    .child(kv_row("Kind", row.kind.clone(), mono, p))
                    .child(kv_row("Value", row.writes.clone(), mono, p))
                    .child(kv_row("Expect", expect_val, mono, p));
                ops_list = ops_list.child(op_box);
            }
        }

        scroll = scroll.child(
            div()
                .w_full()
                .px_6()
                .py_4()
                .flex()
                .flex_col()
                .gap_4()
                .child(section_head_icon(
                    Some(Icon::Editor),
                    format!("Cheat Details: {}", cheat.id),
                    None,
                    p,
                ))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(p.ink2)
                                .child("Cheat Name"),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().flex_1().min_w_0().child(name_field))
                                .child(btn_icon(
                                    "editor-apply-rename",
                                    Some(Icon::Check),
                                    "Apply Rename",
                                    BtnVariant::Primary,
                                    None,
                                    false,
                                    p,
                                    dm,
                                    mono,
                                    cx.listener(move |this, _, _, cx| {
                                        let tab_idx = this.state.editor_ui.active_tab;
                                        let new_name =
                                            this.state.editor_ui.form_name.value.trim().to_string();
                                        let Some(source) = this
                                            .state
                                            .editor_ui
                                            .tabs
                                            .get(tab_idx)
                                            .map(|t| t.source.value.clone())
                                        else {
                                            return;
                                        };
                                        let val = if new_name.is_empty() {
                                            None
                                        } else {
                                            Some(Val::Str(new_name))
                                        };
                                        match editor::edit(
                                            &source,
                                            Edit::Set {
                                                cheat: rename_index,
                                                key: vec!["name".to_string()],
                                                value: val,
                                            },
                                        ) {
                                            Ok(edited) => {
                                                if let Some(tab) =
                                                    this.state.editor_ui.tabs.get_mut(tab_idx)
                                                {
                                                    tab.source.set_value(edited.text);
                                                    tab.dirty = true;
                                                    tab.parsed = Some(edited.parsed);
                                                    tab.selected_cheat = edited.cheat;
                                                    tab.check = None;
                                                }
                                                refresh_inline_check(this, tab_idx);
                                                sync_form_name(this);
                                                this.state.active_input = None;
                                                this.state.set_toast(Fit::Ok, "Renamed cheat.");
                                            }
                                            Err(err) => {
                                                this.state.editor_ui.last_error = Some(err.clone());
                                                this.state.set_toast(
                                                    Fit::Bad,
                                                    format!("Rename failed: {err}"),
                                                );
                                            }
                                        }
                                        cx.notify();
                                    }),
                                )),
                        ),
                )
                .child(meta_box)
                .child(section_head_icon(
                    Some(Icon::Info),
                    "Parsed Operations",
                    None,
                    p,
                ))
                .child(ops_list),
        );
    }

    div().flex_1().min_w_0().h_full().min_h_0().child(scroll)
}

#[allow(clippy::too_many_arguments)]
fn render_inspector(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    checking: bool,
    motion_mode: mistel_runtime::MotionMode,
    active_tab: usize,
    cx: &mut Context<MistelApp>,
) -> gpui::AnyElement {
    let has_tab = app.state.editor_ui.tabs.get(active_tab).is_some();
    let check_opt: Option<&Check> = app
        .state
        .editor_ui
        .tabs
        .get(active_tab)
        .and_then(|t| t.check.as_ref());

    let mut check_body = div().flex().flex_col().gap_2p5();
    if let Some(chk) = check_opt {
        let summary_fit = if chk.errors > 0 {
            Fit::Bad
        } else if chk.warnings > 0 {
            Fit::Warn
        } else {
            Fit::Ok
        };
        let summary_label = if chk.errors > 0 {
            format!("{} error(s), {} warning(s)", chk.errors, chk.warnings)
        } else if chk.warnings > 0 {
            format!("{} warning(s)", chk.warnings)
        } else if let Some(b) = &chk.checked {
            format!("Checked against dump ({b})")
        } else {
            "File syntax OK".to_string()
        };
        check_body = check_body.child(state_badge(summary_fit, summary_label, p));

        if !chk.builds.is_empty() {
            let mut builds_box = rule_box(p).px_3().py_1p5();
            for b in &chk.builds {
                let has_err = chk.problems.iter().any(|pr| {
                    pr.severity == "error"
                        && (pr.builds.is_empty() || pr.builds.contains(&b.version))
                });
                let has_warn = chk.problems.iter().any(|pr| {
                    pr.severity == "warning"
                        && (pr.builds.is_empty() || pr.builds.contains(&b.version))
                });
                let (fit, status) = if has_err {
                    (Fit::Bad, "Error")
                } else if has_warn {
                    (Fit::Warn, "Warning")
                } else if b.dump {
                    (Fit::Ok, "Dump verified")
                } else {
                    (Fit::Off, "No dump")
                };
                builds_box = builds_box.child(
                    div()
                        .w_full()
                        .py_1()
                        .border_b_1()
                        .border_color(p.rule)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink)
                                .child(b.version.clone()),
                        )
                        .child(state_badge(fit, status, p)),
                );
            }
            check_body = check_body.child(builds_box);
        }

        if let Some(note) = &chk.note {
            check_body = check_body.child(div().text_xs().text_color(p.ink3).child(note.clone()));
        }

        if !chk.problems.is_empty() {
            let mut probs = rule_box(p).px_3().py_2().gap_2();
            for pr in &chk.problems {
                let fit = if pr.severity == "error" {
                    Fit::Bad
                } else {
                    Fit::Warn
                };
                let detail = pr.text.clone().unwrap_or_else(|| {
                    if pr.builds.is_empty() {
                        pr.reason.clone()
                    } else {
                        format!("{} [{}]", pr.reason, pr.builds.join(", "))
                    }
                });
                probs = probs.child(
                    div()
                        .w_full()
                        .pb_1p5()
                        .border_b_1()
                        .border_color(p.rule)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(state_badge(fit, pr.name.clone(), p))
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink2)
                                .child(detail),
                        ),
                );
            }
            check_body = check_body.child(probs);
        }

        if !chk.detail.is_empty() {
            let mut det_box = rule_box(p).px_3().py_2().gap_1p5();
            for d in &chk.detail {
                let status_fit = if d.pattern_ok && d.expect_ok {
                    Fit::Ok
                } else {
                    Fit::Bad
                };
                let label = format!(
                    "Op #{} {} {}",
                    d.op + 1,
                    d.kind,
                    d.place.as_deref().unwrap_or("")
                );
                det_box = det_box.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(state_badge(status_fit, label, p))
                        .when_some(d.pattern.clone(), |el, pat| {
                            el.child(kv_row("Pattern", pat, mono, p))
                        })
                        .when_some(d.expect.clone(), |el, exp| {
                            el.child(kv_row("Expect", exp, mono, p))
                        })
                        .when_some(d.note.clone(), |el, note| {
                            el.child(div().text_xs().text_color(p.ink3).child(note))
                        }),
                );
            }
            check_body = check_body.child(det_box);
        }
    } else {
        check_body = check_body.child(
            div()
                .text_xs()
                .text_color(p.ink3)
                .child("Run a dump check to verify build fits and patch expectations."),
        );
    }

    let addr_field = render_text_field(
        "editor-disasm-addr",
        &app.state.editor_ui.disasm_addr,
        app.state.active_input == Some(InputId::EditorDisasmAddr),
        Some(mono),
        None,
        p,
        focus_input(cx, InputId::EditorDisasmAddr),
    );

    let mut disasm_box = rule_box(p).px_3().py_2().gap_1();
    if app.state.editor_ui.disasm_lines.is_empty() {
        disasm_box = disasm_box.child(
            div()
                .text_xs()
                .text_color(p.ink3)
                .child("Click Disassemble Bytes to decode raw bytes from the selected cheat."),
        );
    } else {
        for line in &app.state.editor_ui.disasm_lines {
            disasm_box = disasm_box.child(
                div()
                    .font_family(mono.clone())
                    .text_xs()
                    .text_color(p.ink)
                    .child(line.clone()),
            );
        }
    }

    let insp = inspector_shell(app.state.inspector_width, p).child(
        div()
            .w_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(section_head_icon(
                        Some(Icon::Shield),
                        "Dump Verification",
                        None,
                        p,
                    ))
                    .child(btn_icon(
                        "editor-check-dumps",
                        Some(Icon::Refresh),
                        if checking {
                            "Checking..."
                        } else {
                            "Check against Dumps"
                        },
                        BtnVariant::Primary,
                        None,
                        checking || !has_tab,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            trigger_dump_check(this, cx);
                        }),
                    ))
                    .child(check_body),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(section_head_icon(
                        Some(Icon::Disasm),
                        "ARM64 Disassembly",
                        None,
                        p,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Base Address"))
                            .child(addr_field),
                    )
                    .child(btn_icon(
                        "editor-disasm-run",
                        Some(Icon::Disasm),
                        "Disassemble Bytes",
                        BtnVariant::Secondary,
                        None,
                        !has_tab,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            run_disassembly(this);
                            cx.notify();
                        }),
                    ))
                    .child(disasm_box),
            ),
    );

    motion::slide_in_x(insp, ("editor-insp-anim", active_tab), 12.0, motion_mode)
}
