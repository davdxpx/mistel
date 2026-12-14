//! 4-tab Studio Tool Hub: Import & Convert, Port, Release & Sign, and Verify.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use gpui::{div, prelude::*, px, AnyElement, App, Context, Div, SharedString, Stateful, Window};
use mistel_core::trust::{everyone, TrustFile};
use mistel_runtime::convert::{
    self, BackRequest, CheatRow, DumpInfo, Found, Job, JobSource, Kind, SaveRequest, SourceFile,
};
use mistel_runtime::port::{self, CheatView, Line, PlaceView, RunRequest, WriteRequest};
use mistel_runtime::release::{self, CheckRow, Draft, Outcome};
use mistel_runtime::settings;
use mistel_runtime::studio;

use crate::app::MistelApp;
use crate::components::{
    btn_icon, icon_segment, kv_row, list_row, page_head, row_line_icon, rule_box,
    section_head_icon, state_badge, table_head, tag_chip, BtnVariant, Fit,
};
use crate::icons::{icon, Icon};
use crate::motion;
use crate::setup::SegmentExt;
use crate::state::{InputId, MistelState, ToolsTab};
use crate::text_input::{render_text_field, TextField};
use crate::theme::{DensityMetrics, Palette};

const PORT_RUN_KEY: &str = "tools-port";

fn focus_input(cx: &Context<MistelApp>, id: InputId) -> impl Fn(&mut Window, &mut App) + 'static {
    let entity = cx.entity().downgrade();
    move |window, app_cx| {
        let _ = entity.update(app_cx, |this, cx| {
            let focus = this.focus_handle.clone();
            window.focus(&focus, cx);
            this.state.active_input = Some(id);
            cx.notify();
        });
    }
}

fn clean_opt(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn clean_path(raw: &str) -> Option<PathBuf> {
    clean_opt(raw).map(PathBuf::from)
}

fn path_label(path: &Option<PathBuf>, empty: &str) -> String {
    match path {
        Some(p) => p.display().to_string(),
        None => empty.to_string(),
    }
}

fn same_build_prefix(a: &str, b: &str) -> bool {
    let a_up: String = a.chars().take(16).collect::<String>().to_ascii_uppercase();
    let b_up: String = b.chars().take(16).collect::<String>().to_ascii_uppercase();
    !a_up.is_empty() && !b_up.is_empty() && (a_up.starts_with(&b_up) || b_up.starts_with(&a_up))
}

fn find_matching_dump<'a>(
    dumps: &'a [DumpInfo],
    build_id: Option<&str>,
) -> Option<(&'a DumpInfo, String)> {
    let bid = build_id?;
    for d in dumps {
        for m in &d.modules {
            if same_build_prefix(&m.build_id, bid) {
                return Some((d, m.name.clone()));
            }
        }
    }
    None
}

fn collect_convert_sources(found: &[Found]) -> Vec<SourceFile> {
    found
        .iter()
        .flat_map(|f| f.sources.iter().cloned())
        .collect()
}

fn build_convert_job(state: &MistelState) -> Result<Job, String> {
    let all_sources = collect_convert_sources(&state.tools_ui.convert_sources);
    if all_sources.is_empty() {
        return Err("Pick cheat files, a ZIP, or a folder first.".to_string());
    }

    let picked: Vec<SourceFile> = if all_sources.iter().any(|s| s.kind == Kind::Atmosphere) {
        all_sources
            .iter()
            .filter(|s| s.kind == Kind::Atmosphere)
            .cloned()
            .collect()
    } else if all_sources
        .iter()
        .any(|s| matches!(s.kind, Kind::Ips | Kind::Ips32 | Kind::Pchtxt))
    {
        all_sources
            .iter()
            .filter(|s| matches!(s.kind, Kind::Ips | Kind::Ips32 | Kind::Pchtxt))
            .cloned()
            .collect()
    } else {
        vec![all_sources[0].clone()]
    };

    let dumps = &state.tools_ui.convert_dumps;
    let mut game_id = picked.iter().find_map(|s| s.game_id.clone());
    let mut job_sources = Vec::with_capacity(picked.len());
    for file in picked {
        let matched = find_matching_dump(dumps, file.build_id.as_deref());
        if game_id.is_none() {
            game_id = matched.as_ref().and_then(|(d, _)| d.game_id.clone());
        }
        job_sources.push(JobSource {
            build_id: file.build_id.clone(),
            version: file.version.clone(),
            dump: matched.as_ref().map(|(d, _)| d.path.clone()),
            module: matched.as_ref().map(|(_, m)| m.clone()),
            file,
        });
    }

    let first = &job_sources[0].file;
    let game_id = game_id.unwrap_or_default();
    if first.kind != Kind::Mncf && game_id.trim().is_empty() {
        return Err(
            "No 16-hex Title ID detected from the picked files or scanned dumps.".to_string(),
        );
    }

    let origin = state
        .tools_ui
        .convert_sources
        .first()
        .map(|f| f.name.clone());
    let name = first.game_name.clone().or_else(|| origin.clone());

    Ok(Job {
        id: 1,
        sources: job_sources,
        game_id,
        name,
        origin,
        author: clean_opt(&state.settings.author),
        values: true,
        asm: true,
        exclude: true,
    })
}

fn spawn_convert_inspect(app: &mut MistelApp, paths: Vec<PathBuf>, cx: &mut Context<MistelApp>) {
    if paths.is_empty() || app.state.tools_ui.convert_busy {
        return;
    }
    app.state.tools_ui.convert_busy = true;
    app.state.tools_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let found = cx
            .background_executor()
            .spawn(async move { convert::inspect(&paths) })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.tools_ui.convert_busy = false;
            let count: usize = found.iter().map(|f| f.sources.len()).sum();
            let errors: Vec<String> = found
                .iter()
                .filter_map(|f| f.error.as_ref().map(|e| format!("{}: {e}", f.name)))
                .collect();
            app.state.tools_ui.convert_sources = found;
            app.state.tools_ui.convert_result = None;
            app.state.tools_ui.convert_progress = (0, 0);

            if count > 0 {
                app.state
                    .set_toast(Fit::Ok, format!("Loaded {count} cheat source(s)."));
            } else if let Some(first_err) = errors.first() {
                app.state.tools_ui.last_error = Some(errors.join(" | "));
                app.state.set_toast(Fit::Warn, first_err.clone());
            } else {
                app.state
                    .set_toast(Fit::Warn, "No supported cheat sources found.");
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_convert_scan_dumps(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    if app.state.tools_ui.convert_busy {
        return;
    }
    let folders = app.state.settings.dump_folders.clone();
    if folders.is_empty() {
        app.state.set_toast(
            Fit::Warn,
            "No dump folders configured in Settings -> Workspace.",
        );
        return;
    }
    let convert_state = app.state.convert_state.clone();
    app.state.tools_ui.convert_busy = true;
    app.state.tools_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let dumps = cx
            .background_executor()
            .spawn(async move { convert_state.dumps(folders, true) })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.tools_ui.convert_busy = false;
            let count = dumps.len();
            app.state.tools_ui.convert_dumps = dumps;
            if count > 0 {
                app.state
                    .set_toast(Fit::Ok, format!("Found {count} game dump(s)."));
            } else {
                app.state
                    .set_toast(Fit::Warn, "No game dumps found in configured folders.");
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_convert_run(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    if app.state.tools_ui.convert_busy {
        return;
    }
    let job = match build_convert_job(&app.state) {
        Ok(j) => j,
        Err(msg) => {
            app.state.tools_ui.last_error = Some(msg.clone());
            app.state.set_toast(Fit::Warn, msg);
            cx.notify();
            return;
        }
    };

    let convert_state = app.state.convert_state.clone();
    app.state.tools_ui.convert_busy = true;
    app.state.tools_ui.convert_progress = (0, job.sources.len() + 1);
    app.state.tools_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let (tx, rx) = mpsc::channel::<(usize, usize)>();
        let handle = cx.background_executor().spawn(async move {
            convert_state.run(&job, &|done, total| {
                let _ = tx.send((done, total));
            })
        });

        let mut disconnected = false;
        loop {
            loop {
                match rx.try_recv() {
                    Ok(prog) => {
                        let _ = this.update(cx, |app, cx| {
                            app.state.tools_ui.convert_progress = prog;
                            cx.notify();
                        });
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
        }

        let res = handle.await;
        let _ = this.update(cx, |app, cx| {
            app.state.tools_ui.convert_busy = false;
            match res {
                Ok(job_res) => {
                    let total = job_res.cheats.len();
                    let builds = job_res.builds.len();
                    app.state.tools_ui.convert_result = Some(job_res);
                    app.state.tools_ui.last_error = None;
                    app.state.set_toast(
                        Fit::Ok,
                        format!("Converted {total} cheat row(s) across {builds} build(s)."),
                    );
                }
                Err(fail) => {
                    if fail.code == "stopped" {
                        app.state.set_toast(Fit::Warn, "Conversion stopped.");
                    } else {
                        app.state.tools_ui.last_error = Some(fail.message.clone());
                        app.state
                            .set_toast(Fit::Bad, format!("Convert failed: {}", fail.message));
                    }
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_convert_save_mncf(app: &mut MistelApp, folder: PathBuf, cx: &mut Context<MistelApp>) {
    let Some(res) = app.state.tools_ui.convert_result.as_ref() else {
        app.state
            .set_toast(Fit::Warn, "Run a conversion before saving .mncf.");
        return;
    };
    let name = if res.name.trim().is_empty() {
        res.game_id.clone()
    } else {
        res.name.clone()
    };
    let req = SaveRequest {
        text: res.text.clone(),
        beside: None,
        folder: Some(folder),
        name,
    };

    app.state.tools_ui.convert_busy = true;
    app.state.tools_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let out = cx
            .background_executor()
            .spawn(async move { convert::save(&req) })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.tools_ui.convert_busy = false;
            match out {
                Ok(saved) => {
                    let msg = if saved.written {
                        format!("Saved {}", saved.path.display())
                    } else {
                        format!("Unchanged file already at {}", saved.path.display())
                    };
                    app.state.set_toast(Fit::Ok, msg);
                }
                Err(fail) => {
                    app.state.tools_ui.last_error = Some(fail.message.clone());
                    app.state
                        .set_toast(Fit::Bad, format!("Save failed: {}", fail.message));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_convert_export_atm(app: &mut MistelApp, folder: PathBuf, cx: &mut Context<MistelApp>) {
    let Some(res) = app.state.tools_ui.convert_result.as_ref() else {
        app.state.set_toast(
            Fit::Warn,
            "Run a conversion before exporting to Atmosphere.",
        );
        return;
    };

    let dumps_cfg = &app.state.tools_ui.convert_dumps;
    let mut dumps = Vec::new();
    for b in &res.builds {
        if let Some((dump, _)) = find_matching_dump(dumps_cfg, b.build_id.as_deref()) {
            dumps.push((b.key.clone(), dump.path.clone()));
        }
    }
    let sources: Vec<JobSource> = collect_convert_sources(&app.state.tools_ui.convert_sources)
        .into_iter()
        .map(|file| JobSource {
            build_id: file.build_id.clone(),
            version: file.version.clone(),
            dump: None,
            module: None,
            file,
        })
        .collect();

    let req = BackRequest {
        text: res.text.clone(),
        folder,
        dumps,
        sources,
        replace: false,
    };

    app.state.tools_ui.convert_busy = true;
    app.state.tools_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let out = cx
            .background_executor()
            .spawn(async move { convert::back(&req) })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.tools_ui.convert_busy = false;
            match out {
                Ok(back) => {
                    if !back.conflicts.is_empty() {
                        let msg = format!(
                            "Existing Atmosphere files differ ({}). Choose an empty folder.",
                            back.conflicts.join(", ")
                        );
                        app.state.tools_ui.last_error = Some(msg.clone());
                        app.state.set_toast(Fit::Warn, msg);
                    } else {
                        let files_written = back.rows.iter().filter(|r| r.path.is_some()).count();
                        let cheats_written: usize = back.rows.iter().map(|r| r.written).sum();
                        let row_errors: Vec<String> = back
                            .rows
                            .iter()
                            .filter_map(|r| r.error.as_ref().map(|e| format!("{}: {e}", r.build)))
                            .collect();
                        if !row_errors.is_empty() {
                            app.state.tools_ui.last_error = Some(row_errors.join(" | "));
                        }
                        app.state.set_toast(
                            Fit::Ok,
                            format!(
                                "Exported {cheats_written} cheat(s) across {files_written} Atmosphere file(s)."
                            ),
                        );
                    }
                }
                Err(fail) => {
                    app.state.tools_ui.last_error = Some(fail.message.clone());
                    app.state
                        .set_toast(Fit::Bad, format!("Atmosphere export failed: {}", fail.message));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_port_pick_source(app: &mut MistelApp, path: PathBuf, cx: &mut Context<MistelApp>) {
    app.state.tools_ui.last_error = None;
    let src = port::Source {
        path: path.clone(),
        in_pack: None,
    };

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { port::file_facts(&src) })
            .await;

        let _ = this.update(cx, |app, cx| {
            match res {
                Ok(facts) => {
                    app.state.tools_ui.port_source = Some(path);
                    app.state.tools_ui.port_view = None;
                    app.state.tools_ui.port_takes.clear();
                    app.state.set_toast(
                        Fit::Ok,
                        format!(
                            "Loaded {} ({} cheats, {} builds).",
                            facts.file,
                            facts.cheats,
                            facts.builds.len()
                        ),
                    );
                }
                Err(e) => {
                    let msg = format!("Could not read .mncf: {e}");
                    app.state.tools_ui.last_error = Some(msg.clone());
                    app.state.set_toast(Fit::Bad, msg);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_port_pick_main(
    app: &mut MistelApp,
    path: PathBuf,
    is_new: bool,
    cx: &mut Context<MistelApp>,
) {
    app.state.tools_ui.last_error = None;
    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { port::main_facts(&path).map(|f| (path, f)) })
            .await;

        let _ = this.update(cx, |app, cx| {
            match res {
                Ok((picked, facts)) => {
                    if is_new {
                        app.state.tools_ui.port_new_main = Some(picked);
                    } else {
                        app.state.tools_ui.port_old_main = Some(picked);
                    }
                    let label = if is_new { "New" } else { "Old" };
                    let bid = facts.build_id.unwrap_or_else(|| "no build ID".to_string());
                    app.state
                        .set_toast(Fit::Ok, format!("{label} main ready ({bid})."));
                }
                Err(e) => {
                    let msg = format!("Main check failed: {e}");
                    app.state.tools_ui.last_error = Some(msg.clone());
                    app.state.set_toast(Fit::Bad, msg);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_port_run(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    if app.state.tools_ui.port_busy {
        return;
    }
    let Some(src_path) = app.state.tools_ui.port_source.clone() else {
        app.state.set_toast(Fit::Warn, "Pick a source .mncf first.");
        return;
    };
    let Some(old_path) = app.state.tools_ui.port_old_main.clone() else {
        app.state
            .set_toast(Fit::Warn, "Pick the old main or dump folder first.");
        return;
    };
    let Some(new_path) = app.state.tools_ui.port_new_main.clone() else {
        app.state
            .set_toast(Fit::Warn, "Pick the new main or dump folder first.");
        return;
    };

    let req = RunRequest {
        run: PORT_RUN_KEY.to_string(),
        source: port::Source {
            path: src_path,
            in_pack: None,
        },
        old: old_path,
        new: new_path,
        from: None,
        version: clean_opt(&app.state.tools_ui.port_build.value),
        attempt: 1,
    };

    let port_state = app.state.port_state.clone();
    app.state.tools_ui.port_busy = true;
    app.state.tools_ui.port_stage = Some("Starting...".to_string());
    app.state.tools_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let (tx, rx) = mpsc::channel::<String>();
        let handle = cx.background_executor().spawn(async move {
            port_state.run(&req, &|stage, done, total| {
                let _ = tx.send(format!("{stage} ({done}/{total})"));
            })
        });

        let mut disconnected = false;
        loop {
            loop {
                match rx.try_recv() {
                    Ok(stage) => {
                        let _ = this.update(cx, |app, cx| {
                            app.state.tools_ui.port_stage = Some(stage);
                            cx.notify();
                        });
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
        }

        let res = handle.await;
        let _ = this.update(cx, |app, cx| {
            app.state.tools_ui.port_busy = false;
            app.state.tools_ui.port_stage = None;
            match res {
                Ok(view) => {
                    let fit = view.fit;
                    let total = view.total;
                    app.state.tools_ui.port_takes = view.cheats.iter().map(|c| c.good).collect();
                    app.state.tools_ui.port_view = Some(view);
                    app.state.tools_ui.last_error = None;
                    app.state.set_toast(
                        Fit::Ok,
                        format!("Port finished: {fit}/{total} cheats fit target build."),
                    );
                }
                Err(mistel_core::Error::Cancelled) => {
                    app.state.set_toast(Fit::Warn, "Port stopped.");
                }
                Err(e) => {
                    let msg = format!("Port failed: {e}");
                    app.state.tools_ui.last_error = Some(msg.clone());
                    app.state.set_toast(Fit::Bad, msg);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_port_write(app: &mut MistelApp, dest: PathBuf, cx: &mut Context<MistelApp>) {
    if app.state.tools_ui.port_busy {
        return;
    }
    let port_state = app.state.port_state.clone();
    let take = app.state.tools_ui.port_takes.clone();
    let req = WriteRequest {
        run: PORT_RUN_KEY.to_string(),
        take,
        to: dest,
        replace: true,
    };

    app.state.tools_ui.port_busy = true;
    app.state.tools_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { port_state.write(&req) })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.tools_ui.port_busy = false;
            match res {
                Ok(written) => {
                    app.state.set_toast(
                        Fit::Ok,
                        format!(
                            "Wrote {} ({}/{} fit, {} ported).",
                            written.path.display(),
                            written.fit,
                            written.total,
                            written.taken
                        ),
                    );
                }
                Err(e) => {
                    let msg = format!("Write ported .mncf failed: {e}");
                    app.state.tools_ui.last_error = Some(msg.clone());
                    app.state.set_toast(Fit::Bad, msg);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn release_history_dir(state: &MistelState) -> PathBuf {
    state.paths.data_dir.join("release-history")
}

fn build_release_draft(state: &MistelState) -> Result<Draft, String> {
    let Some(opened) = state.tools_ui.release_opened.as_ref() else {
        return Err("Open a .mncf or .mncp file first.".to_string());
    };
    let keys = match state.tools_ui.release_key_id.clone() {
        Some(k) if !k.trim().is_empty() => vec![k],
        _ => Vec::new(),
    };
    let files = if opened.pack {
        opened
            .files
            .iter()
            .filter(|f| f.status == "ok")
            .map(|f| release::PackItem {
                path: f.path.clone(),
                from: release::Source {
                    path: opened.path.clone(),
                    in_pack: Some(f.path.clone()),
                },
            })
            .collect()
    } else {
        Vec::new()
    };

    Ok(Draft {
        path: Some(opened.path.clone()),
        pack: opened.pack,
        previous: opened.history.first().map(|c| c.source.clone()),
        text: state.tools_ui.release_changelog.value.clone(),
        renamed: Vec::new(),
        fixed: Vec::new(),
        id: None,
        url: opened.url.clone(),
        keys,
        name: opened.name.clone(),
        authors: opened.authors.clone(),
        about: opened.about.clone().unwrap_or_default(),
        files,
        packs: Vec::new(),
    })
}

fn spawn_release_open(app: &mut MistelApp, path: PathBuf, cx: &mut Context<MistelApp>) {
    if app.state.tools_ui.release_busy {
        return;
    }
    let config_dir = app.state.paths.config_dir.clone();
    let history = release_history_dir(&app.state);
    app.state.tools_ui.release_busy = true;
    app.state.tools_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let keys = settings::app_keys(&config_dir);
                let trust = everyone(&keys, &TrustFile::new(&config_dir)).ok();
                release::open(&path, trust.as_ref(), &history).map(|opened| (path, opened))
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.tools_ui.release_busy = false;
            match res {
                Ok((picked, opened)) => {
                    let suggested = mistel_core::release::next_version(opened.version.as_deref());
                    app.state.tools_ui.release_version.set_value(suggested);
                    app.state.tools_ui.release_source = Some(picked);
                    app.state.tools_ui.release_preview = None;
                    if app.state.tools_ui.release_key_id.is_none() {
                        app.state.tools_ui.release_key_id = app
                            .state
                            .settings_ui
                            .key_rows
                            .iter()
                            .find(|k| k.keychain && k.info.state == "active")
                            .or_else(|| {
                                app.state
                                    .settings_ui
                                    .key_rows
                                    .iter()
                                    .find(|k| k.info.state == "active")
                            })
                            .map(|k| k.info.key_id.clone());
                    }
                    let title = opened.name.clone();
                    app.state.tools_ui.release_opened = Some(opened);
                    app.state
                        .set_toast(Fit::Ok, format!("Opened {title} for release."));
                }
                Err(e) => {
                    let msg = format!("Open release file failed: {e}");
                    app.state.tools_ui.last_error = Some(msg.clone());
                    app.state.set_toast(Fit::Bad, msg);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_release_preview(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    if app.state.tools_ui.release_busy {
        return;
    }
    let draft = match build_release_draft(&app.state) {
        Ok(d) => d,
        Err(msg) => {
            app.state.set_toast(Fit::Warn, msg);
            return;
        }
    };
    let config_dir = app.state.paths.config_dir.clone();
    let dump_folders = app.state.settings.dump_folders.clone();
    app.state.tools_ui.release_busy = true;
    app.state.tools_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let keys = settings::app_keys(&config_dir);
                let key_infos = keys.list().unwrap_or_default();
                let trust = everyone(&keys, &TrustFile::new(&config_dir)).ok();
                let rel_state = release::ReleaseState::default();
                let rcx = release::Context {
                    keys: &key_infos,
                    trust: trust.as_ref(),
                    dump_folders: &dump_folders,
                    state: &rel_state,
                };
                release::preview(&draft, &rcx)
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.tools_ui.release_busy = false;
            match res {
                Ok(prev) => {
                    let problems = prev.problems;
                    let version = prev.version.clone();
                    app.state.tools_ui.release_version.set_value(&version);
                    app.state.tools_ui.release_preview = Some(prev);
                    if problems == 0 {
                        app.state.set_toast(
                            Fit::Ok,
                            format!("Preview v{version} ready with 0 blocking problems."),
                        );
                    } else {
                        app.state.set_toast(
                            Fit::Warn,
                            format!("Preview v{version} has {problems} blocking problem(s)."),
                        );
                    }
                }
                Err(e) => {
                    let msg = format!("Preview failed: {e}");
                    app.state.tools_ui.last_error = Some(msg.clone());
                    app.state.set_toast(Fit::Bad, msg);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_release_write(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    if app.state.tools_ui.release_busy {
        return;
    }
    let draft = match build_release_draft(&app.state) {
        Ok(d) => d,
        Err(msg) => {
            app.state.set_toast(Fit::Warn, msg);
            return;
        }
    };
    if let Some(kid) = draft.keys.first() {
        let key_row = app
            .state
            .settings_ui
            .key_rows
            .iter()
            .find(|k| &k.info.key_id == kid);
        if key_row.is_some_and(|k| !k.keychain) || !app.state.keychain.ok {
            let msg = app.state.keychain.message.clone().unwrap_or_else(|| {
                "Keychain is locked or unavailable; unlock your signing key in Settings."
                    .to_string()
            });
            app.state.tools_ui.last_error = Some(msg.clone());
            app.state.set_toast(Fit::Bad, msg);
            cx.notify();
            return;
        }
    }

    let config_dir = app.state.paths.config_dir.clone();
    let history = release_history_dir(&app.state);
    let dump_folders = app.state.settings.dump_folders.clone();
    let out_dir = app.state.tools_ui.release_out_dir.clone();

    app.state.tools_ui.release_busy = true;
    app.state.tools_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let keys = settings::app_keys(&config_dir);
                let key_infos = keys.list()?;
                let trust = everyone(&keys, &TrustFile::new(&config_dir)).ok();
                let rel_state = release::ReleaseState::default();
                let rcx = release::Context {
                    keys: &key_infos,
                    trust: trust.as_ref(),
                    dump_folders: &dump_folders,
                    state: &rel_state,
                };
                release::write(&draft, &rcx, &keys, &history, out_dir.as_deref(), false)
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.tools_ui.release_busy = false;
            match res {
                Ok(Outcome::Written(w)) => {
                    let ver = w.version.clone();
                    let path_str = w.path.display().to_string();
                    let signed_info = if w.signed_by.is_empty() {
                        "unsigned".to_string()
                    } else {
                        format!("signed by {}", w.signed_by.join(", "))
                    };
                    if let Some(err) = w.copy_error {
                        app.state.tools_ui.last_error = Some(format!("Copy error: {err}"));
                    }
                    app.state.tools_ui.release_version.set_value(&ver);
                    app.state.tools_ui.release_preview = None;
                    app.state.set_toast(
                        Fit::Ok,
                        format!("Released v{ver} ({signed_info}) to {path_str}"),
                    );
                }
                Ok(Outcome::Exists { path, version }) => {
                    let vtxt = version.unwrap_or_else(|| "unknown".to_string());
                    let msg = format!(
                        "Copy target {} already exists (version {vtxt}). Choose an empty output folder.",
                        path.display()
                    );
                    app.state.tools_ui.last_error = Some(msg.clone());
                    app.state.set_toast(Fit::Warn, msg);
                }
                Err(e) => {
                    let msg = format!("Release failed: {e}");
                    app.state.tools_ui.last_error = Some(msg.clone());
                    app.state.set_toast(Fit::Bad, msg);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_verify_artifact(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    let Some(path) = clean_path(&app.state.tools_ui.verify_path.value) else {
        app.state
            .set_toast(Fit::Warn, "Enter or browse an artifact path first.");
        return;
    };
    let config_dir = app.state.paths.config_dir.clone();
    app.state.tools_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                studio::verify_artifact_with_config(&path, None, None, Some(&config_dir))
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            match res {
                Ok(rep) => {
                    let ok = rep.ok;
                    let kind = rep.artifact_kind.clone();
                    let tier = rep.trust_tier.clone();
                    app.state.tools_ui.verify_report = Some(rep);
                    app.state.tools_ui.last_error = None;
                    app.state.set_toast(
                        if ok { Fit::Ok } else { Fit::Bad },
                        if ok {
                            format!("Verified {kind} artifact ({tier}).")
                        } else {
                            format!("Verification reported errors for {kind} artifact.")
                        },
                    );
                }
                Err(e) => {
                    let msg = format!("Verify failed: {e}");
                    app.state.tools_ui.last_error = Some(msg.clone());
                    app.state.set_toast(Fit::Bad, msg);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_diff_pnk(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    let Some(old_path) = clean_path(&app.state.tools_ui.verify_path.value) else {
        app.state.set_toast(
            Fit::Warn,
            "Pick or enter the base .pnk artifact path first.",
        );
        return;
    };
    let Some(new_path) = clean_path(&app.state.tools_ui.diff_new_path.value) else {
        app.state
            .set_toast(Fit::Warn, "Pick or enter the new .pnk path to compare.");
        return;
    };
    app.state.tools_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { studio::diff_pnk_artifacts(&old_path, &new_path) })
            .await;

        let _ = this.update(cx, |app, cx| {
            match res {
                Ok(diff) => {
                    let impact = diff.impact.clone();
                    let n_changes = diff.changes.len();
                    app.state.tools_ui.diff_report = Some(diff);
                    app.state.tools_ui.last_error = None;
                    app.state.set_toast(
                        Fit::Ok,
                        format!("Diff complete: impact={impact}, {n_changes} change(s)."),
                    );
                }
                Err(e) => {
                    let msg = format!("Diff failed: {e}");
                    app.state.tools_ui.last_error = Some(msg.clone());
                    app.state.set_toast(Fit::Bad, msg);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn convert_outcome_fit(outcome: &str) -> (Fit, String) {
    match outcome {
        "pattern" => (Fit::Ok, "Pattern".to_string()),
        "build" => (Fit::Ok, "Build".to_string()),
        "raw" => (Fit::Warn, "Raw".to_string()),
        "restore" => (Fit::Warn, "Restore".to_string()),
        "unreadable" => (Fit::Bad, "Unreadable".to_string()),
        other => (Fit::Off, other.to_string()),
    }
}

fn port_cheat_fit(c: &CheatView) -> (Fit, String) {
    if c.good {
        (Fit::Ok, c.words.clone())
    } else if c.raw {
        (Fit::Warn, c.words.clone())
    } else {
        (Fit::Bad, c.words.clone())
    }
}

fn check_state_fit(state: &str) -> (Fit, &'static str) {
    match state {
        "ok" => (Fit::Ok, "OK"),
        "warn" => (Fit::Warn, "Warning"),
        "bad" => (Fit::Bad, "Blocked"),
        _ => (Fit::Off, "Info"),
    }
}

fn render_error_bar(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &Context<MistelApp>,
) -> Option<Div> {
    let err = app.state.tools_ui.last_error.as_ref()?;
    Some(
        div()
            .w_full()
            .px_6()
            .py_2()
            .border_b_1()
            .border_color(p.bad_line)
            .bg(p.bad_bg)
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(state_badge(Fit::Bad, "Error", p))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.bad)
                            .child(err.clone()),
                    ),
            )
            .child(btn_icon(
                "tools-clear-err",
                None,
                "Dismiss",
                BtnVariant::Ghost,
                None,
                false,
                p,
                dm,
                mono,
                cx.listener(|this, _, _, cx| {
                    this.state.tools_ui.last_error = None;
                    cx.notify();
                }),
            )),
    )
}

#[allow(clippy::too_many_arguments)]
fn labeled_field(
    field_id: &'static str,
    label: &str,
    input_id: InputId,
    field: &TextField,
    active_input: Option<InputId>,
    mono: &SharedString,
    p: &Palette,
    cx: &Context<MistelApp>,
    trailing: Option<AnyElement>,
) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(p.ink2)
                .child(label.to_string()),
        )
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(render_text_field(
                    field_id,
                    field,
                    active_input == Some(input_id),
                    Some(mono),
                    None,
                    p,
                    focus_input(cx, input_id),
                )))
                .when_some(trailing, |d, el| d.child(el)),
        )
}

fn render_convert_tab(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &Context<MistelApp>,
) -> Div {
    let ui = &app.state.tools_ui;
    let busy = ui.convert_busy;
    let sources = collect_convert_sources(&ui.convert_sources);
    let has_sources = !sources.is_empty();
    let has_result = ui.convert_result.is_some();

    let action_bar = div()
        .w_full()
        .px_6()
        .py_3()
        .border_b_1()
        .border_color(p.rule)
        .bg(p.paper)
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(btn_icon(
                    "tools-conv-pick-files",
                    Some(Icon::File),
                    "Pick Cheats / ZIP...",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        if let Some(paths) = rfd::FileDialog::new()
                            .set_title("Pick cheat files, ZIPs, or packs")
                            .add_filter(
                                "Cheat sources",
                                &["txt", "ips", "ips32", "pchtxt", "mncf", "zip", "mncp"],
                            )
                            .pick_files()
                        {
                            spawn_convert_inspect(this, paths, cx);
                        }
                    }),
                ))
                .child(btn_icon(
                    "tools-conv-pick-folder",
                    Some(Icon::Folder),
                    "Pick Folder...",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_title("Pick folder with cheat files")
                            .pick_folder()
                        {
                            spawn_convert_inspect(this, vec![folder], cx);
                        }
                    }),
                ))
                .child(btn_icon(
                    "tools-conv-scan-dumps",
                    Some(Icon::Refresh),
                    "Scan Dumps",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        spawn_convert_scan_dumps(this, cx);
                    }),
                ))
                .child(btn_icon(
                    "tools-conv-run",
                    Some(Icon::Play),
                    if busy { "Converting..." } else { "Convert" },
                    BtnVariant::Primary,
                    None,
                    busy || !has_sources,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        spawn_convert_run(this, cx);
                    }),
                ))
                .when(busy, |d| {
                    d.child(btn_icon(
                        "tools-conv-stop",
                        Some(Icon::Stop),
                        "Stop",
                        BtnVariant::Danger,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            let stopped = this.state.convert_state.stop();
                            if stopped {
                                this.state.set_toast(Fit::Warn, "Stopping conversion...");
                            }
                            cx.notify();
                        }),
                    ))
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(tag_chip(format!("{} source(s)", sources.len()), mono, p))
                .child(tag_chip(
                    format!("{} dump(s)", ui.convert_dumps.len()),
                    mono,
                    p,
                ))
                .when(busy && ui.convert_progress.1 > 0, |d| {
                    d.child(tag_chip(
                        format!("{}/{}", ui.convert_progress.0, ui.convert_progress.1),
                        mono,
                        p,
                    ))
                }),
        );

    let mut scroll = div()
        .id("tools-convert-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .flex()
        .flex_col();

    if !ui.convert_sources.is_empty() {
        let mut src_box = rule_box(p);
        for (idx, sf) in sources.iter().enumerate() {
            let kind_tag = match sf.kind {
                Kind::Atmosphere => "atm",
                Kind::Ips => "ips",
                Kind::Ips32 => "ips32",
                Kind::Pchtxt => "pchtxt",
                Kind::Mncf => "mncf",
            };
            let matched = find_matching_dump(&ui.convert_dumps, sf.build_id.as_deref());
            let mut sub_parts = Vec::new();
            if let Some(gid) = &sf.game_id {
                sub_parts.push(gid.clone());
            }
            if let Some(bid) = &sf.build_id {
                sub_parts.push(format!("build {bid}"));
            }
            if let Some(ver) = &sf.version {
                sub_parts.push(format!("v{ver}"));
            }
            sub_parts.push(format!("{} item(s)", sf.count));
            if let Some((_, mod_name)) = &matched {
                sub_parts.push(format!("dump:{mod_name}"));
            }

            let badge = if matched.is_some() || sf.kind == Kind::Mncf {
                state_badge(Fit::Ok, "Checked", p)
            } else {
                state_badge(Fit::Off, "Raw", p)
            };

            src_box = src_box.child(
                div()
                    .id(("tools-conv-src", idx))
                    .w_full()
                    .px_3p5()
                    .py_2()
                    .border_b_1()
                    .border_color(p.rule)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(tag_chip(kind_tag, mono, p))
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_xs()
                                            .text_color(p.ink)
                                            .truncate()
                                            .child(sf.name.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .text_color(p.ink3)
                                    .truncate()
                                    .child(sub_parts.join(" | ")),
                            ),
                    )
                    .child(badge),
            );
        }

        scroll = scroll.child(
            div()
                .px_6()
                .py_4()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::File),
                    format!("Detected Sources ({})", sources.len()),
                    None,
                    p,
                ))
                .child(src_box),
        );
    } else if ui.convert_result.is_none() {
        scroll = scroll.child(
            div()
                .px_6()
                .py_6()
                .child(rule_box(p).child(row_line_icon(
                    Some(Icon::Sparkles),
                    "Import & Convert",
                    "Pick Atmosphere .txt, IPS/IPS32/pchtxt patches, ZIP archives, or folders, then scan dumps and convert to .mncf.",
                    tag_chip("ready", mono, p).into_any_element(),
                    p,
                    dm,
                ))),
        );
    }

    if let Some(res) = &ui.convert_result {
        let query = ui.convert_search.value.trim().to_ascii_lowercase();
        let filtered: Vec<&CheatRow> = res
            .cheats
            .iter()
            .filter(|c| {
                if query.is_empty() {
                    return true;
                }
                c.name.to_ascii_lowercase().contains(&query)
                    || c.id.to_ascii_lowercase().contains(&query)
                    || c.build.to_ascii_lowercase().contains(&query)
                    || c.outcome.to_ascii_lowercase().contains(&query)
                    || c.why.to_ascii_lowercase().contains(&query)
            })
            .collect();

        let export_actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(btn_icon(
                "tools-conv-save-mncf",
                Some(Icon::Save),
                "Save .mncf",
                BtnVariant::Primary,
                None,
                busy || !has_result,
                p,
                dm,
                mono,
                cx.listener(|this, _, _, cx| {
                    if let Some(folder) = rfd::FileDialog::new()
                        .set_title("Choose folder to save .mncf")
                        .pick_folder()
                    {
                        spawn_convert_save_mncf(this, folder, cx);
                    }
                }),
            ))
            .child(btn_icon(
                "tools-conv-export-atm",
                Some(Icon::Copy),
                "Export to Atmosphere",
                BtnVariant::Secondary,
                None,
                busy || !has_result,
                p,
                dm,
                mono,
                cx.listener(|this, _, _, cx| {
                    if let Some(folder) = rfd::FileDialog::new()
                        .set_title("Choose Atmosphere cheats folder")
                        .pick_folder()
                    {
                        spawn_convert_export_atm(this, folder, cx);
                    }
                }),
            ));

        let result_header = div()
            .w_full()
            .px_6()
            .py_3()
            .border_t_1()
            .border_b_1()
            .border_color(p.rule)
            .bg(p.wash)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(280.0)).min_w(px(180.0)).child(render_text_field(
                        "tools-conv-search",
                        &ui.convert_search,
                        app.state.active_input == Some(InputId::ToolsConvertSearch),
                        Some(mono),
                        None,
                        p,
                        focus_input(cx, InputId::ToolsConvertSearch),
                    )))
                    .child(tag_chip(res.game_id.clone(), mono, p))
                    .child(tag_chip(
                        format!("{}/{} rows", filtered.len(), res.cheats.len()),
                        mono,
                        p,
                    )),
            )
            .child(export_actions);

        scroll = scroll.child(result_header);

        if !res.warnings.is_empty() {
            let mut warn_box = rule_box(p).p_3().gap_1();
            for w in &res.warnings {
                warn_box = warn_box.child(
                    div()
                        .text_xs()
                        .text_color(p.warn)
                        .child(format!("Warning: {w}")),
                );
            }
            scroll = scroll.child(div().px_6().pt_3().child(warn_box));
        }

        scroll = scroll.child(table_head(
            &[
                ("Cheat", Some(220.0), false),
                ("Build", Some(120.0), false),
                ("Detail", None, false),
                ("Outcome", Some(120.0), true),
            ],
            p,
        ));

        if filtered.is_empty() {
            scroll = scroll.child(
                div()
                    .px_6()
                    .py_6()
                    .text_sm()
                    .text_color(p.ink3)
                    .child("No converted cheat rows match the current filter."),
            );
        } else {
            for (idx, row) in filtered.iter().enumerate() {
                let (fit, label) = convert_outcome_fit(&row.outcome);
                let title = if row.name.is_empty() {
                    row.id.clone()
                } else {
                    row.name.clone()
                };
                let build_txt = if row.build.is_empty() {
                    "all".to_string()
                } else {
                    row.build.clone()
                };
                let why_txt = if row.notes.is_empty() {
                    row.why.clone()
                } else {
                    format!("{} ({})", row.why, row.notes.join("; "))
                };

                scroll = scroll.child(
                    list_row(("tools-conv-row", idx), false, p, dm, |_, _, _| {})
                        .child(
                            div()
                                .w(px(220.0))
                                .flex_none()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(p.ink)
                                        .truncate()
                                        .child(title),
                                )
                                .when(!row.id.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_xs()
                                            .text_color(p.ink3)
                                            .truncate()
                                            .child(row.id.clone()),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .w(px(120.0))
                                .flex_none()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink2)
                                .truncate()
                                .child(build_txt),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(p.ink2)
                                .child(why_txt),
                        )
                        .child(
                            div()
                                .w(px(120.0))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .child(state_badge(fit, label, p)),
                        ),
                );
            }
        }
    }

    div()
        .size_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .child(action_bar)
        .child(scroll)
}

fn render_disasm_lines(label: &str, lines: &[Line], mono: &SharedString, p: &Palette) -> Div {
    let mut box_el = div()
        .flex_1()
        .min_w_0()
        .p_2p5()
        .rounded(px(4.0))
        .border_1()
        .border_color(p.rule)
        .bg(p.wash)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(p.ink3)
                .child(label.to_string()),
        );

    for line in lines {
        let fg = if line.mark { p.ink } else { p.ink2 };
        let bg = if line.mark {
            p.sel
        } else {
            gpui::transparent_black()
        };
        let row_txt = if line.addr.is_empty() {
            line.text.clone()
        } else {
            format!("0x{}  {:11}  {}", line.addr, line.bytes, line.text)
        };
        box_el = box_el.child(
            div()
                .px_1()
                .rounded(px(2.0))
                .bg(bg)
                .font_family(mono.clone())
                .text_xs()
                .text_color(fg)
                .child(row_txt),
        );
    }
    box_el
}

fn render_place_detail(pl: &PlaceView, mono: &SharedString, p: &Palette) -> Div {
    let old_s = pl.old.as_deref().unwrap_or("-");
    let new_s = pl.new.as_deref().unwrap_or("-");
    let how_s = match pl.how.alike {
        Some(a) => format!("{} ({a}%)", pl.how.by),
        None => pl.how.by.clone(),
    };
    let header = format!(
        "[{}] {} | {} -> {} | {} | {}",
        pl.op,
        pl.outcome,
        old_s,
        new_s,
        how_s,
        pl.section.as_deref().unwrap_or("-")
    );

    let mut el = div().w_full().pt_1p5().flex().flex_col().gap_1p5().child(
        div()
            .font_family(mono.clone())
            .text_xs()
            .text_color(p.ink3)
            .child(header),
    );

    if !pl.old_listing.is_empty() || !pl.new_listing.is_empty() {
        let mut cols = div().w_full().flex().flex_wrap().gap_2();
        if !pl.old_listing.is_empty() {
            cols = cols.child(render_disasm_lines("Old Build", &pl.old_listing, mono, p));
        }
        if !pl.new_listing.is_empty() {
            cols = cols.child(render_disasm_lines("New Build", &pl.new_listing, mono, p));
        }
        el = el.child(cols);
    }
    el
}

fn render_port_tab(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &Context<MistelApp>,
) -> Stateful<Div> {
    let ui = &app.state.tools_ui;
    let busy = ui.port_busy;
    let can_run =
        ui.port_source.is_some() && ui.port_old_main.is_some() && ui.port_new_main.is_some();

    let setup_box = rule_box(p)
        .child(row_line_icon(
            Some(Icon::File),
            "Source .mncf",
            path_label(&ui.port_source, "Pick cheat file to port"),
            btn_icon(
                "tools-port-pick-src",
                Some(Icon::Folder),
                "Pick .mncf...",
                BtnVariant::Secondary,
                None,
                busy,
                p,
                dm,
                mono,
                cx.listener(|this, _, _, cx| {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_title("Pick source .mncf file")
                        .add_filter("Mistel cheat", &["mncf"])
                        .pick_file()
                    {
                        spawn_port_pick_source(this, path, cx);
                    }
                }),
            )
            .into_any_element(),
            p,
            dm,
        ))
        .child(row_line_icon(
            Some(Icon::Engine),
            "Old Main / Dump",
            path_label(&ui.port_old_main, "Pick old main NSO or dump folder"),
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(btn_icon(
                    "tools-port-old-file",
                    Some(Icon::File),
                    "Main...",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_title("Pick old main NSO file")
                            .pick_file()
                        {
                            spawn_port_pick_main(this, path, false, cx);
                        }
                    }),
                ))
                .child(btn_icon(
                    "tools-port-old-dir",
                    Some(Icon::Folder),
                    "Dump...",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_title("Pick old dump folder")
                            .pick_folder()
                        {
                            spawn_port_pick_main(this, folder, false, cx);
                        }
                    }),
                ))
                .into_any_element(),
            p,
            dm,
        ))
        .child(row_line_icon(
            Some(Icon::Engine),
            "New Main / Dump",
            path_label(&ui.port_new_main, "Pick target main NSO or dump folder"),
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(btn_icon(
                    "tools-port-new-file",
                    Some(Icon::File),
                    "Main...",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_title("Pick new main NSO file")
                            .pick_file()
                        {
                            spawn_port_pick_main(this, path, true, cx);
                        }
                    }),
                ))
                .child(btn_icon(
                    "tools-port-new-dir",
                    Some(Icon::Folder),
                    "Dump...",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_title("Pick new dump folder")
                            .pick_folder()
                        {
                            spawn_port_pick_main(this, folder, true, cx);
                        }
                    }),
                ))
                .into_any_element(),
            p,
            dm,
        ))
        .child(
            div()
                .w_full()
                .p_3p5()
                .flex()
                .flex_wrap()
                .items_end()
                .justify_between()
                .gap_3()
                .child(div().w(px(280.0)).min_w(px(180.0)).child(labeled_field(
                    "tools-port-build",
                    "Target Version (optional)",
                    InputId::ToolsPortBuild,
                    &ui.port_build,
                    app.state.active_input,
                    mono,
                    p,
                    cx,
                    None,
                )))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when_some(ui.port_stage.clone(), |d, stage| {
                            d.child(tag_chip(stage, mono, p))
                        })
                        .child(btn_icon(
                            "tools-port-run",
                            Some(Icon::Port),
                            if busy { "Porting..." } else { "Run Port" },
                            BtnVariant::Primary,
                            None,
                            busy || !can_run,
                            p,
                            dm,
                            mono,
                            cx.listener(|this, _, _, cx| {
                                spawn_port_run(this, cx);
                            }),
                        ))
                        .when(busy, |d| {
                            d.child(btn_icon(
                                "tools-port-stop",
                                Some(Icon::Stop),
                                "Stop",
                                BtnVariant::Danger,
                                None,
                                false,
                                p,
                                dm,
                                mono,
                                cx.listener(|this, _, _, cx| {
                                    if this.state.port_state.stop(PORT_RUN_KEY) {
                                        this.state.set_toast(Fit::Warn, "Stopping port...");
                                    }
                                    cx.notify();
                                }),
                            ))
                        }),
                ),
        );

    let mut scroll = div()
        .id("tools-port-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .child(div().px_6().py_4().child(setup_box));

    if let Some(view) = &ui.port_view {
        let taken_count = ui.port_takes.iter().filter(|&&t| t).count();
        let suggested_name = ui
            .port_source
            .as_ref()
            .and_then(|s| s.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("ported.mncf")
            .to_string();

        let summary_bar = div()
            .w_full()
            .px_6()
            .py_3()
            .border_t_1()
            .border_b_1()
            .border_color(p.rule)
            .bg(p.wash)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(tag_chip(
                        format!("{} -> {}", view.old.version, view.new.version),
                        mono,
                        p,
                    ))
                    .child(tag_chip(
                        format!("{}/{} fit", view.fit, view.total),
                        mono,
                        p,
                    ))
                    .child(tag_chip(format!("{taken_count} accepted"), mono, p)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(btn_icon(
                        "tools-port-accept-good",
                        Some(Icon::Check),
                        "Accept Good",
                        BtnVariant::Secondary,
                        None,
                        busy,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            if let Some(v) = &this.state.tools_ui.port_view {
                                this.state.tools_ui.port_takes =
                                    v.cheats.iter().map(|c| c.good).collect();
                            }
                            cx.notify();
                        }),
                    ))
                    .child(btn_icon(
                        "tools-port-write",
                        Some(Icon::Save),
                        "Write Ported .mncf",
                        BtnVariant::Primary,
                        None,
                        busy,
                        p,
                        dm,
                        mono,
                        cx.listener(move |this, _, _, cx| {
                            let default_dir = this
                                .state
                                .port_state
                                .target(PORT_RUN_KEY)
                                .ok()
                                .and_then(|t| {
                                    t.path
                                        .parent()
                                        .filter(|p| !p.as_os_str().is_empty())
                                        .map(Path::to_path_buf)
                                });
                            let mut dlg = rfd::FileDialog::new()
                                .set_title("Write ported .mncf")
                                .add_filter("Mistel cheat", &["mncf"])
                                .set_file_name(suggested_name.clone());
                            if let Some(dir) = default_dir {
                                dlg = dlg.set_directory(dir);
                            }
                            if let Some(dest) = dlg.save_file() {
                                spawn_port_write(this, dest, cx);
                            }
                        }),
                    )),
            );

        scroll = scroll.child(summary_bar).child(table_head(
            &[
                ("Take", Some(88.0), false),
                ("Cheat / Disassembly", None, false),
                ("Status", Some(150.0), true),
            ],
            p,
        ));

        for (idx, c) in view.cheats.iter().enumerate() {
            let taken = ui.port_takes.get(idx).copied().unwrap_or(false);
            let (fit, label) = port_cheat_fit(c);
            let check_bg = if taken { p.ink } else { p.paper };
            let check_border = if taken { p.ink } else { p.rule2 };

            let mut detail_col = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .child(c.name.clone()),
                        )
                        .child(tag_chip(c.id.clone(), mono, p))
                        .when(!c.reason.is_empty(), |d| {
                            d.child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .text_color(p.bad)
                                    .child(c.reason.clone()),
                            )
                        }),
                );

            for pl in &c.places {
                detail_col = detail_col.child(render_place_detail(pl, mono, p));
            }

            scroll = scroll.child(
                div()
                    .id(("tools-port-row", idx))
                    .w_full()
                    .px_6()
                    .py_3()
                    .border_b_1()
                    .border_color(p.rule)
                    .bg(if taken { p.paper } else { p.wash })
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .id(("tools-port-take", idx))
                            .w(px(88.0))
                            .flex_none()
                            .pt_0p5()
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(slot) = this.state.tools_ui.port_takes.get_mut(idx) {
                                    *slot = !*slot;
                                }
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .size(px(16.0))
                                    .flex_none()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(check_border)
                                    .bg(check_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(taken, |d| d.child(icon(Icon::Check, 11.0, p.pri_text))),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(if taken { p.ink } else { p.ink3 })
                                    .child(if taken { "Accept" } else { "Skip" }),
                            ),
                    )
                    .child(detail_col)
                    .child(
                        div()
                            .w(px(150.0))
                            .flex_none()
                            .pt_0p5()
                            .flex()
                            .justify_end()
                            .child(state_badge(fit, label, p)),
                    ),
            );
        }
    }

    scroll
}

fn render_release_check_row(chk: &CheckRow, mono: &SharedString, p: &Palette) -> Div {
    let (fit, label) = check_state_fit(chk.state);
    div()
        .w_full()
        .px_3p5()
        .py_2()
        .border_b_1()
        .border_color(p.rule)
        .flex()
        .items_start()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .child(chk.label.clone()),
                )
                .when(!chk.detail.is_empty(), |d| {
                    d.child(
                        div()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.ink3)
                            .child(chk.detail.join(" | ")),
                    )
                }),
        )
        .child(state_badge(fit, label, p))
}

fn render_release_tab(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &Context<MistelApp>,
) -> Stateful<Div> {
    let ui = &app.state.tools_ui;
    let busy = ui.release_busy;
    let opened = ui.release_opened.as_ref();
    let key_rows = &app.state.settings_ui.key_rows;

    let file_box = rule_box(p)
        .child(row_line_icon(
            Some(Icon::Release),
            "Release Source (.mncf / .mncp)",
            path_label(&ui.release_source, "Open a cheat file or pack to release"),
            btn_icon(
                "tools-rel-open",
                Some(Icon::Folder),
                "Open File...",
                BtnVariant::Secondary,
                None,
                busy,
                p,
                dm,
                mono,
                cx.listener(|this, _, _, cx| {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_title("Open .mncf or .mncp for release")
                        .add_filter("Mistel files", &["mncf", "mncp"])
                        .pick_file()
                    {
                        spawn_release_open(this, path, cx);
                    }
                }),
            )
            .into_any_element(),
            p,
            dm,
        ))
        .child(row_line_icon(
            Some(Icon::Folder),
            "Copy Output Folder (optional)",
            path_label(
                &ui.release_out_dir,
                "Release updates the source file; optionally copy to a folder",
            ),
            div()
                .flex()
                .items_center()
                .gap_2()
                .when(ui.release_out_dir.is_some(), |d| {
                    d.child(btn_icon(
                        "tools-rel-clear-out",
                        None,
                        "Clear",
                        BtnVariant::Ghost,
                        None,
                        busy,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            this.state.tools_ui.release_out_dir = None;
                            cx.notify();
                        }),
                    ))
                })
                .child(btn_icon(
                    "tools-rel-pick-out",
                    Some(Icon::Folder),
                    "Pick Folder...",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_title("Pick release output folder")
                            .pick_folder()
                        {
                            this.state.tools_ui.release_out_dir = Some(folder);
                            cx.notify();
                        }
                    }),
                ))
                .into_any_element(),
            p,
            dm,
        ));

    let mut key_box = rule_box(p);
    let unsigned_selected = ui.release_key_id.is_none();
    key_box = key_box.child(
        list_row(
            "tools-rel-key-none",
            unsigned_selected,
            p,
            dm,
            cx.listener(|this, _, _, cx| {
                this.state.tools_ui.release_key_id = None;
                this.state.tools_ui.release_preview = None;
                cx.notify();
            }),
        )
        .child(
            div()
                .flex_1()
                .text_sm()
                .text_color(p.ink)
                .child("Unsigned (no signing key)"),
        )
        .child(state_badge(Fit::Off, "Unsigned", p)),
    );

    for (idx, kr) in key_rows.iter().enumerate() {
        let kid = kr.info.key_id.clone();
        let selected = ui.release_key_id.as_deref() == Some(kid.as_str());
        let usable = kr.keychain && (kr.info.state == "active" || kr.info.state == "handing-over");
        let (fit, status_txt) = if !kr.keychain {
            (Fit::Warn, "Locked")
        } else if kr.info.state == "revoked" {
            (Fit::Bad, "Revoked")
        } else if usable {
            (Fit::Ok, "Ready")
        } else {
            (Fit::Off, kr.info.state.as_str())
        };
        let kid_click = kid.clone();
        key_box = key_box.child(
            list_row(
                ("tools-rel-key", idx),
                selected,
                p,
                dm,
                cx.listener(move |this, _, _, cx| {
                    this.state.tools_ui.release_key_id = Some(kid_click.clone());
                    this.state.tools_ui.release_preview = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon(Icon::Key, 14.0, p.ink2))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .child(kr.info.name.clone()),
                    )
                    .child(tag_chip(kid, mono, p))
                    .child(tag_chip(kr.info.state.clone(), mono, p)),
            )
            .child(state_badge(fit, status_txt, p)),
        );
    }

    let form_box = rule_box(p)
        .p_4()
        .gap_3()
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(div().w(px(220.0)).child(labeled_field(
                    "tools-rel-version",
                    "Version",
                    InputId::ToolsReleaseVersion,
                    &ui.release_version,
                    app.state.active_input,
                    mono,
                    p,
                    cx,
                    None,
                )))
                .child(div().flex_1().min_w(px(240.0)).child(labeled_field(
                    "tools-rel-changelog",
                    "Changelog / Release Notes",
                    InputId::ToolsReleaseChangelog,
                    &ui.release_changelog,
                    app.state.active_input,
                    mono,
                    p,
                    cx,
                    None,
                ))),
        )
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .text_xs()
                        .text_color(p.ink3)
                        .child(if app.state.keychain.ok {
                            "Keychain connected."
                        } else {
                            "Keychain unavailable: check Settings -> Signing & Trust."
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(btn_icon(
                            "tools-rel-preview",
                            Some(Icon::Eye),
                            if busy { "Working..." } else { "Preview" },
                            BtnVariant::Secondary,
                            None,
                            busy || opened.is_none(),
                            p,
                            dm,
                            mono,
                            cx.listener(|this, _, _, cx| {
                                spawn_release_preview(this, cx);
                            }),
                        ))
                        .child(btn_icon(
                            "tools-rel-write",
                            Some(Icon::Release),
                            "Release & Sign",
                            BtnVariant::Primary,
                            None,
                            busy || opened.is_none(),
                            p,
                            dm,
                            mono,
                            cx.listener(|this, _, _, cx| {
                                spawn_release_write(this, cx);
                            }),
                        )),
                ),
        );

    let mut scroll = div()
        .id("tools-release-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .px_6()
        .py_4()
        .flex()
        .flex_col()
        .gap_4()
        .child(file_box)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Key),
                    format!("Signing Key ({} configured)", key_rows.len()),
                    None,
                    p,
                ))
                .child(key_box),
        )
        .child(form_box);

    if let Some(op) = opened {
        let mut info_box = rule_box(p)
            .p_4()
            .gap_1()
            .child(section_head_icon(
                Some(Icon::Info),
                "Loaded Artifact",
                Some(tag_chip(if op.pack { "pack" } else { "cheat" }, mono, p).into_any_element()),
                p,
            ))
            .child(kv_row("Name", op.name.clone(), mono, p))
            .child(kv_row(
                "Current Version",
                op.version.clone().unwrap_or_else(|| "none".to_string()),
                mono,
                p,
            ))
            .child(kv_row(
                "ID",
                op.id.clone().unwrap_or_else(|| "none".to_string()),
                mono,
                p,
            ))
            .child(kv_row("Signature", op.signature.clone(), mono, p));

        if let Some(gid) = &op.game_id {
            info_box = info_box.child(kv_row("Title ID", gid.clone(), mono, p));
        }
        scroll = scroll.child(info_box);
    }

    if let Some(prev) = &ui.release_preview {
        let mut checks_box = rule_box(p);
        for chk in &prev.checks {
            checks_box = checks_box.child(render_release_check_row(chk, mono, p));
        }

        let (kn_fit, kn_label) = check_state_fit(prev.key_note.state);
        let mut prev_sec = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(section_head_icon(
                Some(Icon::Check),
                format!("Release Preview (v{})", prev.version),
                Some(
                    state_badge(
                        if prev.problems == 0 {
                            Fit::Ok
                        } else {
                            Fit::Bad
                        },
                        if prev.problems == 0 {
                            "Ready".to_string()
                        } else {
                            format!("{} problem(s)", prev.problems)
                        },
                        p,
                    )
                    .into_any_element(),
                ),
                p,
            ))
            .child(rule_box(p).child(row_line_icon(
                Some(Icon::Key),
                "Signing Policy",
                prev.key_note.text.clone(),
                state_badge(kn_fit, kn_label, p).into_any_element(),
                p,
                dm,
            )))
            .child(checks_box);

        if !prev.changes.is_empty() {
            let mut ch_box = rule_box(p).p_3().gap_1();
            for ch in &prev.changes {
                let line = match &ch.was {
                    Some(w) => format!("[{}] {} (was {})", ch.kind, ch.name, w),
                    None => format!("[{}] {}", ch.kind, ch.name),
                };
                ch_box = ch_box.child(
                    div()
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.ink2)
                        .child(line),
                );
            }
            prev_sec = prev_sec.child(ch_box);
        }

        if !prev.notes.is_empty() {
            let mut notes_box = rule_box(p).p_3().gap_1();
            for n in &prev.notes {
                notes_box = notes_box.child(div().text_xs().text_color(p.ink3).child(n.clone()));
            }
            prev_sec = prev_sec.child(notes_box);
        }

        scroll = scroll.child(prev_sec);
    }

    scroll
}

fn render_verify_tab(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &Context<MistelApp>,
) -> Stateful<Div> {
    let ui = &app.state.tools_ui;

    let verify_box = rule_box(p)
        .p_4()
        .gap_3()
        .child(section_head_icon(
            Some(Icon::Shield),
            "Verify Artifact (.pnk, .mnmf, .mncf)",
            None,
            p,
        ))
        .child(labeled_field(
            "tools-verify-path",
            "Artifact Path",
            InputId::ToolsVerifyPath,
            &ui.verify_path,
            app.state.active_input,
            mono,
            p,
            cx,
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(btn_icon(
                        "tools-verify-browse",
                        Some(Icon::Folder),
                        "Browse...",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_title("Select .pnk, .mnmf, or .mncf artifact")
                                .add_filter("Mistel artifacts", &["pnk", "mnmf", "mncf"])
                                .pick_file()
                            {
                                this.state
                                    .tools_ui
                                    .verify_path
                                    .set_value(path.display().to_string());
                                cx.notify();
                            }
                        }),
                    ))
                    .child(btn_icon(
                        "tools-verify-run",
                        Some(Icon::Shield),
                        "Verify Artifact",
                        BtnVariant::Primary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            spawn_verify_artifact(this, cx);
                        }),
                    ))
                    .into_any_element(),
            ),
        ))
        .child(labeled_field(
            "tools-diff-new",
            "Optional New .pnk Path (Diff against Artifact Path above)",
            InputId::ToolsDiffNew,
            &ui.diff_new_path,
            app.state.active_input,
            mono,
            p,
            cx,
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(btn_icon(
                        "tools-diff-browse",
                        Some(Icon::Folder),
                        "Browse...",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_title("Select new .pnk archive to diff")
                                .add_filter("Peanuts Native Kit", &["pnk"])
                                .pick_file()
                            {
                                this.state
                                    .tools_ui
                                    .diff_new_path
                                    .set_value(path.display().to_string());
                                cx.notify();
                            }
                        }),
                    ))
                    .child(btn_icon(
                        "tools-diff-run",
                        Some(Icon::Filter),
                        "Diff .pnk",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            spawn_diff_pnk(this, cx);
                        }),
                    ))
                    .into_any_element(),
            ),
        ));

    let mut scroll = div()
        .id("tools-verify-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .px_6()
        .py_4()
        .flex()
        .flex_col()
        .gap_4()
        .child(verify_box);

    if let Some(rep) = &ui.verify_report {
        let mut rep_box = rule_box(p)
            .p_4()
            .gap_1()
            .child(section_head_icon(
                Some(Icon::Shield),
                format!("Verification Report ({})", rep.artifact_kind),
                Some(
                    state_badge(
                        if rep.ok { Fit::Ok } else { Fit::Bad },
                        if rep.ok { "Passed" } else { "Failed" },
                        p,
                    )
                    .into_any_element(),
                ),
                p,
            ))
            .child(kv_row("Target", rep.target_id.clone(), mono, p))
            .child(kv_row(
                "Format",
                rep.identity
                    .format
                    .clone()
                    .unwrap_or_else(|| rep.artifact_kind.clone()),
                mono,
                p,
            ))
            .child(kv_row("Trust Tier", rep.trust_tier.clone(), mono, p))
            .child(kv_row(
                "ID",
                rep.identity.id.clone().unwrap_or_else(|| "-".to_string()),
                mono,
                p,
            ))
            .child(kv_row(
                "Title ID",
                rep.identity
                    .title_id
                    .clone()
                    .unwrap_or_else(|| "-".to_string()),
                mono,
                p,
            ))
            .child(kv_row(
                "Name / Version",
                format!(
                    "{} ({})",
                    rep.identity.name.as_deref().unwrap_or("-"),
                    rep.identity.version.as_deref().unwrap_or("-")
                ),
                mono,
                p,
            ));

        if !rep.identity.authors.is_empty() {
            rep_box = rep_box.child(kv_row("Authors", rep.identity.authors.join(", "), mono, p));
        }

        if let Some(sig) = rep.details.get("signature") {
            let status = sig
                .get("status")
                .or_else(|| sig.get("result"))
                .and_then(|v| v.as_str())
                .unwrap_or("-");
            let signers = sig
                .get("signers")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "-".to_string());
            rep_box = rep_box.child(kv_row(
                "Signature",
                format!("{status} | signers: {signers}"),
                mono,
                p,
            ));
            if let Some(root) = sig.get("delegatedByRoot").and_then(|v| v.as_str()) {
                let role = sig
                    .get("delegationRole")
                    .and_then(|v| v.as_str())
                    .unwrap_or("-");
                rep_box = rep_box.child(kv_row("Delegation", format!("{root} ({role})"), mono, p));
            }
        }

        if let Some(cont) = rep.details.get("container") {
            let bytes = cont
                .get("archiveBytes")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let entries = cont.get("entryCount").and_then(|v| v.as_u64()).unwrap_or(0);
            let stored = cont
                .get("kitTomlStored")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            rep_box = rep_box.child(kv_row(
                "Container Integrity",
                format!("{bytes} bytes | {entries} entries | kit.toml stored={stored}"),
                mono,
                p,
            ));
        }

        if let Some(mods) = rep.details.get("modules").and_then(|v| v.as_array()) {
            for m in mods {
                let name = m.get("name").and_then(|v| v.as_str()).unwrap_or("module");
                let status = m.get("status").and_then(|v| v.as_str()).unwrap_or("-");
                let files = m.get("fileCount").and_then(|v| v.as_u64()).unwrap_or(0);
                let sha = m
                    .get("computedSha256")
                    .and_then(|v| v.as_str())
                    .map(|s| s.chars().take(16).collect::<String>())
                    .unwrap_or_else(|| "-".to_string());
                rep_box = rep_box.child(kv_row(
                    format!("Module {name}"),
                    format!("{status} | {files} file(s) | sha256:{sha}"),
                    mono,
                    p,
                ));
            }
        }

        if !rep.capabilities.is_empty() {
            let caps: Vec<String> = rep
                .capabilities
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            rep_box = rep_box.child(kv_row("Capabilities", caps.join(", "), mono, p));
        }

        for w in &rep.warnings {
            rep_box = rep_box.child(
                div()
                    .pt_1()
                    .text_xs()
                    .text_color(p.warn)
                    .child(format!("Warning: {w}")),
            );
        }
        for e in &rep.errors {
            rep_box = rep_box.child(
                div()
                    .pt_1()
                    .text_xs()
                    .text_color(p.bad)
                    .child(format!("Error: {e}")),
            );
        }

        scroll = scroll.child(rep_box);
    }

    if let Some(diff) = &ui.diff_report {
        let mut diff_box = rule_box(p)
            .p_4()
            .gap_1()
            .child(section_head_icon(
                Some(Icon::Filter),
                "PNK Structural Diff",
                Some(tag_chip(format!("impact: {}", diff.impact), mono, p).into_any_element()),
                p,
            ))
            .child(kv_row(
                "Kit",
                format!("{} -> {}", diff.old_id, diff.new_id),
                mono,
                p,
            ))
            .child(kv_row(
                "Version",
                format!(
                    "{} -> {} (changed={})",
                    diff.old_version, diff.new_version, diff.version_changed
                ),
                mono,
                p,
            ))
            .child(kv_row(
                "Title ID",
                format!(
                    "{} -> {} (same_game={})",
                    diff.old_title_id, diff.new_title_id, diff.same_game
                ),
                mono,
                p,
            ))
            .child(kv_row(
                "Metadata Changed",
                diff.metadata_changed.to_string(),
                mono,
                p,
            ));

        if !diff.added_modules.is_empty() {
            diff_box = diff_box.child(kv_row(
                "Added Modules",
                diff.added_modules.join(", "),
                mono,
                p,
            ));
        }
        if !diff.removed_modules.is_empty() {
            diff_box = diff_box.child(kv_row(
                "Removed Modules",
                diff.removed_modules.join(", "),
                mono,
                p,
            ));
        }
        if !diff.modified_modules.is_empty() {
            diff_box = diff_box.child(kv_row(
                "Modified Modules",
                diff.modified_modules.join(", "),
                mono,
                p,
            ));
        }

        for ch in &diff.changes {
            let fit = match ch.kind.as_str() {
                "added" => Fit::Ok,
                "removed" => Fit::Bad,
                "modified" => Fit::Warn,
                _ => Fit::Off,
            };
            diff_box = diff_box.child(
                div()
                    .w_full()
                    .py_1p5()
                    .border_b_1()
                    .border_color(p.rule)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(state_badge(fit, ch.kind.clone(), p))
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .text_color(p.ink)
                                    .child(ch.module.clone()),
                            ),
                    )
                    .child(tag_chip(ch.impact.clone(), mono, p)),
            );
        }

        scroll = scroll.child(diff_box);
    }

    scroll
}

pub fn render(
    app: &mut MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let mono = app.state.fonts.mono.clone();
    let motion_mode = app.state.settings.motion;
    let tab = app.state.tools_ui.tab;
    let tab_idx: usize = match tab {
        ToolsTab::Convert => 0,
        ToolsTab::Port => 1,
        ToolsTab::Release => 2,
        ToolsTab::Verify => 3,
    };

    let tab_switch = icon_segment(
        "tools-tab-seg",
        &[
            (ToolsTab::Convert, "Convert", Some(Icon::Sparkles)),
            (ToolsTab::Port, "Port", Some(Icon::Port)),
            (ToolsTab::Release, "Release", Some(Icon::Release)),
            (ToolsTab::Verify, "Verify", Some(Icon::Shield)),
        ],
        tab,
        p,
        motion_mode,
        cx.listener_val(|this, val: ToolsTab, _, cx| {
            this.state.tools_ui.tab = val;
            this.state.active_input = None;
            cx.notify();
        }),
    );

    let tab_body = match tab {
        ToolsTab::Convert => render_convert_tab(app, p, dm, &mono, cx).into_any_element(),
        ToolsTab::Port => render_port_tab(app, p, dm, &mono, cx).into_any_element(),
        ToolsTab::Release => render_release_tab(app, p, dm, &mono, cx).into_any_element(),
        ToolsTab::Verify => render_verify_tab(app, p, dm, &mono, cx).into_any_element(),
    };

    let revealed = motion::reveal(
        div()
            .id(("tools-tab-wrap", tab_idx))
            .size_full()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(tab_body),
        ("tools-tab-reveal", tab_idx),
        motion_mode,
    );

    let error_bar = render_error_bar(app, p, dm, &mono, cx);

    div()
        .size_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .child(page_head(
            "Tools",
            "Import & Convert, Port, Release & Sign, and Verify.",
            Some(tab_switch.into_any_element()),
            p,
        ))
        .when_some(error_bar, |d, bar| d.child(bar))
        .child(revealed)
}
