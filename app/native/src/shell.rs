//! Main Mistel shell: spring-collapsing icon-rail sidebar, content dispatch,
//! global resizable diagnostic drawer, StatusBar popovers, and animated modals.

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use gpui::{
    div, prelude::*, px, AnimationExt as _, AnyElement, Context, Div, MouseButton, Window,
    WindowControlArea,
};
use mistel_core::keystore::Keys;
use mistel_core::lab::SmokeOptions;
use mistel_core::project::load_project;
use mistel_core::recomp::{
    load_recomp_env, recomp_doctor, recomp_ingest, recomp_pack, recomp_survey, save_recomp_env,
    RecompIngestOptions, RecompPackOptions, RecompSurveyOptions, SystemRecompRunner,
};
use mistel_runtime::device::adb::Reach;
use mistel_runtime::device::install as adb_install;
use mistel_runtime::settings::AppMode;
use mistel_runtime::studio;

use crate::app::{update_restart_label, MistelApp};
use crate::components::{
    btn_icon, btn_icon_spin, copy_btn, kbd_chip, modal_dialog, resize_handle_h, row_line_icon,
    rule_box, segment, state_badge, status_popover, tab_strip, tag_chip, toggle_switch, BtnVariant,
    Fit, TabItemView,
};
use crate::icons::{icon, mistel_mark, Icon};
use crate::motion;
use crate::screens;
use crate::setup::SegmentExt;
use crate::state::{
    AppDialog, DrawerTab, InputId, LastConsoleAction, LogLevelFilter, NewProjectSource,
    PaletteGroup, ProjectDialogKind, ResizeDrag, ScreenId, SettingsSection, StatusPopover,
    WorkspaceTab,
};
use crate::text_input::{caret_blink_visible, render_caret, render_text_field};
use crate::theme::{DensityMetrics, Palette};

fn focus_input(
    cx: &Context<MistelApp>,
    id: InputId,
) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
    let entity = cx.entity().downgrade();
    move |window, cx| {
        let _ = entity.update(cx, |this, cx| {
            let focus = this.focus_handle.clone();
            window.focus(&focus, cx);
            this.state.active_input = Some(id);
            this.state.reset_caret_blink();
            cx.notify();
        });
    }
}

pub fn screen_icon(screen: ScreenId) -> Icon {
    match screen {
        ScreenId::Projects => Icon::Projects,
        ScreenId::Library => Icon::Library,
        ScreenId::Packs => Icon::Packs,
        ScreenId::Editor => Icon::Editor,
        ScreenId::Tools => Icon::Tools,
        ScreenId::Devices => Icon::Devices,
        ScreenId::Settings => Icon::Settings,
    }
}

impl MistelApp {
    pub fn render_shell(
        &mut self,
        closing_drawer_t: Option<f32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette(window);
        let dm = self.density();

        let sidebar = self.render_sidebar(&p, cx);
        let titlebar = self.render_content_titlebar(&p, true, window, cx);
        let show_global_tabs = self.state.screen == ScreenId::Editor
            || self
                .state
                .editor_ui
                .tabs
                .iter()
                .any(|t| t.path.is_some() || t.dirty);
        let global_tabs = if show_global_tabs && !self.state.editor_ui.tabs.is_empty() {
            Some(self.render_global_tab_strip(&p, &dm, cx))
        } else {
            None
        };
        let screen_body = match self.state.screen {
            ScreenId::Projects => screens::projects::render(self, &p, &dm, cx),
            ScreenId::Library => screens::library::render(self, &p, &dm, cx),
            ScreenId::Packs => screens::packs::render(self, &p, &dm, cx),
            ScreenId::Editor => screens::editor::render(self, &p, &dm, cx),
            ScreenId::Tools => screens::tools::render(self, &p, &dm, cx),
            ScreenId::Devices => screens::devices::render(self, &p, &dm, cx),
            ScreenId::Settings => screens::settings::render(self, &p, &dm, cx),
        };

        let revealed = motion::reveal(
            div()
                .id(("screen-wrap", self.state.screen_anim_gen))
                .size_full()
                .flex_1()
                .min_h_0()
                .child(screen_body),
            ("screen-reveal", self.state.screen_anim_gen),
            self.state.settings.motion,
        );

        let mut right_col = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(p.paper)
            .child(titlebar)
            .when_some(global_tabs, |d, strip| d.child(strip))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(revealed),
            );

        if self.state.drawer_open || closing_drawer_t.is_some() {
            right_col = right_col.child(self.render_bottom_drawer(closing_drawer_t, &p, &dm, cx));
        }

        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .child(sidebar)
            .child(right_col)
    }

    fn render_global_tab_strip(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let active_idx = self.state.editor_ui.active_tab;
        let is_editor = self.state.screen == ScreenId::Editor;
        let motion_mode = self.state.settings.motion;
        let mono = self.state.fonts.mono.clone();

        let views: Vec<TabItemView> = self
            .state
            .editor_ui
            .tabs
            .iter()
            .enumerate()
            .map(|(i, tab)| TabItemView {
                tab_id: tab.id,
                title: tab.title.clone().into(),
                tab_icon: if tab.path.is_some() {
                    Icon::Editor
                } else {
                    Icon::File
                },
                dirty: tab.dirty,
                active: is_editor && i == active_idx,
            })
            .collect();

        let aside = div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(btn_icon(
                "global-tab-new",
                Some(Icon::Plus),
                "New Tab",
                BtnVariant::Ghost,
                None,
                false,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    this.state
                        .editor_ui
                        .tabs
                        .push(crate::state::EditorTab::new_untitled());
                    this.state.editor_ui.active_tab = this.state.editor_ui.tabs.len() - 1;
                    this.state.editor_ui.last_error = None;
                    this.state.editor_ui.disasm_lines.clear();
                    this.state.set_mode(AppMode::Studio);
                    this.state.go_screen(ScreenId::Editor);
                    crate::screens::editor::sync_form_name(this);
                    cx.notify();
                }),
            ))
            .into_any_element();

        let entity_sel = cx.entity().downgrade();
        let entity_cls = cx.entity().downgrade();
        let entity_reord = cx.entity().downgrade();
        let entity_end = cx.entity().downgrade();

        tab_strip(
            "global-shell-tabs",
            &views,
            Some(aside),
            p,
            motion_mode,
            move |idx, _, cx| {
                let _ = entity_sel.update(cx, |this, cx| {
                    if idx < this.state.editor_ui.tabs.len() {
                        this.state.editor_ui.active_tab = idx;
                        this.state.editor_ui.disasm_lines.clear();
                        if matches!(
                            this.state.active_input,
                            Some(InputId::EditorSource | InputId::EditorFormName)
                        ) {
                            this.state.active_input = None;
                        }
                        this.state.set_mode(AppMode::Studio);
                        this.state.go_screen(ScreenId::Editor);
                        crate::screens::editor::sync_form_name(this);
                        this.state.sync_open_tabs_session();
                        cx.notify();
                    }
                });
            },
            move |idx, _, cx| {
                let _ = entity_cls.update(cx, |this, cx| {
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
                        crate::screens::editor::sync_form_name(this);
                        this.state.sync_open_tabs_session();
                        cx.notify();
                    }
                });
            },
            move |drag_id, target_idx, after_mid, _, cx| {
                let _ = entity_reord.update(cx, |this, cx| {
                    if this
                        .state
                        .reorder_editor_tab(drag_id, target_idx, after_mid)
                    {
                        cx.notify();
                    }
                });
            },
            move |drag_id, _, cx| {
                let _ = entity_end.update(cx, |this, cx| {
                    if this.state.move_editor_tab_to_end(drag_id) {
                        cx.notify();
                    }
                });
            },
        )
    }

    /// Continuous spring-animated mistletoe sidebar (216px full <-> 56px icon rail).
    /// Hovering top-left brand shows Collapse; when collapsed, Mistel mark swaps on hover to Expand.
    fn render_sidebar(&mut self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let mode = self.state.settings.app_mode;
        let items = ScreenId::for_mode(mode);
        let active = self.state.screen;
        let active_idx = items.iter().position(|&s| s == active);
        let motion_mode = self.state.settings.motion;
        let collapsed = self.state.sidebar_collapsed;
        let hovered = self.state.sidebar_brand_hovered;

        const ROW_STRIDE: f32 = 38.0;
        let marker_left = if collapsed { px(8.0) } else { px(12.0) };
        let mut nav_stack = div().relative().w_full().flex().flex_col();

        if let Some(idx) = active_idx {
            nav_stack = nav_stack.child(
                div()
                    .id("sidebar-active-marker")
                    .absolute()
                    .left(marker_left)
                    .right_0()
                    .h(px(36.0))
                    .rounded_l(px(5.0))
                    .bg(p.paper)
                    .with_spring(
                        "sidebar-marker-spring",
                        motion::spring_to(idx as f32 * ROW_STRIDE, motion_mode),
                        |el, y| el.top(px(y)),
                    ),
            );
        }

        for (i, &screen) in items.iter().enumerate() {
            let is_active = screen == active;
            let fg = if is_active { p.ink } else { p.leaf_ink };
            let hover_bg = if is_active {
                gpui::transparent_black()
            } else {
                p.leaf_hover
            };
            let mut row = div()
                .id(("nav-item", i))
                .relative()
                .h(px(ROW_STRIDE))
                .ml(marker_left)
                .rounded_l(px(5.0))
                .flex()
                .items_center()
                .text_sm()
                .font_weight(if is_active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(fg)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.go_screen(screen);
                    cx.notify();
                }));

            if collapsed {
                row = row
                    .justify_center()
                    .pr_2()
                    .child(icon(screen_icon(screen), 16.0, fg));
            } else {
                row = row
                    .pl_3()
                    .pr_3()
                    .gap_2p5()
                    .child(icon(screen_icon(screen), 15.0, fg))
                    .child(screen.label());
            }
            nav_stack = nav_stack.child(row);
        }

        let settings_on = active == ScreenId::Settings;
        let settings_fg = if settings_on { p.ink } else { p.leaf_ink };
        let settings_bg = if settings_on {
            p.paper
        } else {
            gpui::transparent_black()
        };

        let mut settings_row = div()
            .id("nav-settings")
            .h(px(36.0))
            .ml(marker_left)
            .rounded_l(px(5.0))
            .bg(settings_bg)
            .text_color(settings_fg)
            .flex()
            .items_center()
            .text_sm()
            .font_weight(if settings_on {
                gpui::FontWeight::SEMIBOLD
            } else {
                gpui::FontWeight::MEDIUM
            })
            .cursor_pointer()
            .hover(move |s| if settings_on { s } else { s.bg(p.leaf_hover) })
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.go_screen(ScreenId::Settings);
                cx.notify();
            }));

        if collapsed {
            settings_row =
                settings_row
                    .justify_center()
                    .pr_2()
                    .child(icon(Icon::Settings, 16.0, settings_fg));
        } else {
            settings_row = settings_row
                .pl_3()
                .pr_3()
                .gap_2p5()
                .child(icon(Icon::Settings, 15.0, settings_fg))
                .child("Settings");
        }

        let brand_row = if collapsed {
            let visual = if hovered {
                motion::fade_swap(
                    div()
                        .id("brand-expand-icon")
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(Icon::SidebarExpand, 18.0, p.leaf_ink)),
                    "brand-expand-fade",
                    motion_mode,
                )
            } else {
                motion::fade_swap(
                    div()
                        .id("brand-mark-only")
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(mistel_mark(20.0, p)),
                    "brand-mark-fade",
                    motion_mode,
                )
            };
            div()
                .id("sidebar-brand-row")
                .h(px(38.0))
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_hover(cx.listener(|this, &over, _, cx| {
                    this.state.sidebar_brand_hovered = over;
                    cx.notify();
                }))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.sidebar_collapsed = false;
                    this.state.sidebar_brand_hovered = false;
                    cx.notify();
                }))
                .child(
                    div()
                        .size(px(30.0))
                        .rounded(px(5.0))
                        .when(hovered, |d| d.bg(p.leaf_hover))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(visual),
                )
        } else {
            div()
                .id("sidebar-brand-row")
                .h(px(38.0))
                .w_full()
                .px_3p5()
                .flex()
                .items_center()
                .justify_between()
                .on_hover(cx.listener(|this, &over, _, cx| {
                    this.state.sidebar_brand_hovered = over;
                    cx.notify();
                }))
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap_2p5()
                        .window_control_area(WindowControlArea::Drag)
                        .child(mistel_mark(20.0, p))
                        .child(
                            div()
                                .text_base()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(p.leaf_ink)
                                .child("Mistel"),
                        ),
                )
                .when(hovered, |d| {
                    d.child(motion::fade_swap(
                        div()
                            .id("sidebar-collapse-btn")
                            .size(px(26.0))
                            .rounded(px(5.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(p.leaf_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.sidebar_collapsed = true;
                                this.state.sidebar_brand_hovered = false;
                                cx.notify();
                            }))
                            .child(icon(Icon::SidebarCollapse, 16.0, p.leaf_ink)),
                        "collapse-btn-fade",
                        motion_mode,
                    ))
                })
        };

        let target_w = if collapsed { 56.0 } else { 216.0 };

        div()
            .id("mistel-sidebar")
            .h_full()
            .min_h_0()
            .flex_none()
            .overflow_hidden()
            .bg(p.leaf)
            .flex()
            .flex_col()
            .justify_between()
            .with_spring(
                "sidebar-width-spring",
                motion::spring_to(target_w, motion_mode),
                |el, w| el.w(px(w)),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(brand_row)
                    .child(div().pt_2().child(nav_stack)),
            )
            .child(div().pb_3().w_full().child(settings_row))
            .into_any_element()
    }

    /// Resizable global diagnostic & live file-watcher console (`Ctrl+J`).
    fn render_bottom_drawer(
        &mut self,
        closing_drawer_t: Option<f32>,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let mono = self.state.fonts.mono.clone();
        let motion_mode = self.state.settings.motion;
        let h = self.state.drawer_height;
        let effective_h = match closing_drawer_t {
            Some(ct) => (h * (1.0 - ct)).max(0.0),
            None => h,
        };
        let dragging = matches!(self.state.active_drag, Some(ResizeDrag::Drawer { .. }));
        let tab = self.state.drawer_tab;
        let filter = self.state.drawer_filter;

        let handle = resize_handle_h(
            "drawer-resize-handle",
            dragging,
            p,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                this.state.active_drag = Some(ResizeDrag::Drawer {
                    start_y: f32::from(ev.position.y),
                    start_h: this.state.drawer_height,
                });
                cx.notify();
            }),
        );

        let tabs = segment(
            "drawer-tabs-seg",
            &[
                (DrawerTab::Output, "Output"),
                (DrawerTab::Changes, "Live Changes"),
                (DrawerTab::Device, "Device"),
                (DrawerTab::Problems, "Problems"),
            ],
            tab,
            p,
            motion_mode,
            cx.listener_val(|this, val: DrawerTab, _, cx| {
                this.state.drawer_tab = val;
                cx.notify();
            }),
        );

        let filter_seg = segment(
            "drawer-filter-seg",
            &[
                (LogLevelFilter::All, "All"),
                (LogLevelFilter::Warn, "Warn"),
                (LogLevelFilter::Error, "Error"),
            ],
            filter,
            p,
            motion_mode,
            cx.listener_val(|this, val: LogLevelFilter, _, cx| {
                this.state.drawer_filter = val;
                cx.notify();
            }),
        );

        let search_q = self.state.drawer_search.value.trim().to_ascii_lowercase();

        let mut list = div()
            .id("drawer-scroll-body")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .font_family(mono.clone())
            .text_xs();

        match tab {
            DrawerTab::Changes => {
                let filtered_changes: Vec<_> = self
                    .state
                    .live_changes
                    .iter()
                    .rev()
                    .filter(|ev| {
                        search_q.is_empty()
                            || ev.rel_path.to_ascii_lowercase().contains(&search_q)
                            || ev.kind.to_ascii_lowercase().contains(&search_q)
                    })
                    .collect();
                if filtered_changes.is_empty() {
                    list = list.child(
                        div()
                            .px_4()
                            .py_3()
                            .text_color(p.ink3)
                            .child(if self.state.live_changes.is_empty() {
                                "No external or local file changes detected yet. Open a project to watch edits live."
                            } else {
                                "No file changes matching search filter."
                            }),
                    );
                } else {
                    for (idx, ev) in filtered_changes.into_iter().enumerate() {
                        let fit = if ev.kind == "deleted" {
                            Fit::Warn
                        } else {
                            Fit::Ok
                        };
                        list = list.child(
                            div()
                                .id(("chg-row", idx))
                                .w_full()
                                .px_4()
                                .py_1()
                                .border_b_1()
                                .border_color(p.rule)
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(div().text_color(p.ink3).child(ev.at.clone()))
                                .child(state_badge(fit, ev.kind, p))
                                .child(div().text_color(p.ink).child(ev.rel_path.clone())),
                        );
                    }
                }
            }
            _ => {
                let items: Vec<_> = self
                    .state
                    .activity_log
                    .iter()
                    .rev()
                    .filter(|entry| {
                        let tab_ok = match tab {
                            DrawerTab::Output => true,
                            DrawerTab::Device => entry.source == "device",
                            DrawerTab::Problems => matches!(entry.level, Fit::Warn | Fit::Bad),
                            DrawerTab::Changes => false,
                        };
                        let lvl_ok = match filter {
                            LogLevelFilter::All => true,
                            LogLevelFilter::Warn => matches!(entry.level, Fit::Warn | Fit::Bad),
                            LogLevelFilter::Error => entry.level == Fit::Bad,
                        };
                        let search_ok = search_q.is_empty()
                            || entry.source.to_ascii_lowercase().contains(&search_q)
                            || entry.message.to_ascii_lowercase().contains(&search_q);
                        tab_ok && lvl_ok && search_ok
                    })
                    .collect();

                if items.is_empty() {
                    list = list.child(
                        div()
                            .px_4()
                            .py_3()
                            .text_color(p.ink3)
                            .child("No entries matching current drawer filter."),
                    );
                } else {
                    for (idx, entry) in items.into_iter().enumerate() {
                        list = list.child(
                            div()
                                .id(("log-row", idx))
                                .w_full()
                                .px_4()
                                .py_1()
                                .border_b_1()
                                .border_color(p.rule)
                                .flex()
                                .items_center()
                                .gap_2p5()
                                .child(div().flex_none().text_color(p.ink3).child(entry.at.clone()))
                                .child(
                                    div()
                                        .size(px(7.0))
                                        .flex_none()
                                        .bg(entry.level.square_color(p)),
                                )
                                .child(tag_chip(entry.source.clone(), &mono, p))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(p.ink)
                                        .child(entry.message.clone()),
                                ),
                        );
                    }
                }
            }
        }

        let running_label = self.state.console_running_label.clone();
        let can_rerun = running_label.is_none()
            && self.state.last_console_action.is_some()
            && self.state.projects_ui.project.is_some();
        let last_act = self.state.last_console_action;
        let has_cancel = self.state.console_cancel.is_some();

        let mut actions_row = div().flex().flex_wrap().items_center().gap_1p5();

        if let Some(label) = running_label {
            actions_row = actions_row
                .child(btn_icon_spin(
                    "drawer-running-ind",
                    Icon::Refresh,
                    true,
                    label,
                    BtnVariant::Ghost,
                    true,
                    p,
                    dm,
                    motion_mode,
                    |_, _, _| {},
                ))
                .when(has_cancel, |d| {
                    d.child(btn_icon(
                        "drawer-cancel",
                        Some(Icon::Stop),
                        "Cancel",
                        BtnVariant::Danger,
                        None,
                        false,
                        p,
                        dm,
                        &mono,
                        cx.listener(|this, _, _, cx| {
                            if let Some(flag) = &this.state.console_cancel {
                                flag.store(true, Ordering::Relaxed);
                            }
                            cx.notify();
                        }),
                    ))
                });
        } else if can_rerun {
            if let Some(act) = last_act {
                actions_row = actions_row.child(btn_icon(
                    "drawer-rerun",
                    Some(Icon::Play),
                    "Re-run",
                    BtnVariant::Secondary,
                    None,
                    self.state.projects_ui.busy,
                    p,
                    dm,
                    &mono,
                    cx.listener(move |this, _, _, cx| {
                        match act {
                            LastConsoleAction::Survey => {
                                this.run_project_action(ProjectDialogKind::SurveyIngest, cx)
                            }
                            LastConsoleAction::BuildPack => {
                                this.run_project_action(ProjectDialogKind::BuildPack, cx)
                            }
                            LastConsoleAction::SmokeTest => {
                                this.run_project_action(ProjectDialogKind::SmokeTest, cx)
                            }
                            LastConsoleAction::Diagnose => {
                                screens::projects_lab::run_diagnose(this, cx)
                            }
                        }
                        cx.notify();
                    }),
                ));
            }
        }

        actions_row = actions_row
            .child(div().w(px(150.0)).child(render_text_field(
                "drawer-search-fld",
                &self.state.drawer_search,
                self.state.active_input == Some(InputId::DrawerSearch),
                Some(&mono),
                None,
                p,
                focus_input(cx, InputId::DrawerSearch),
            )))
            .child(copy_btn(
                "drawer-copy",
                "drawer-log",
                self.state.copied_tag.as_deref(),
                "Copy",
                p,
                dm,
                motion_mode,
                cx.listener(|this, _, _, cx| {
                    let q = this.state.drawer_search.value.trim().to_ascii_lowercase();
                    let text = this
                        .state
                        .activity_log
                        .iter()
                        .filter(|e| {
                            q.is_empty()
                                || e.source.to_ascii_lowercase().contains(&q)
                                || e.message.to_ascii_lowercase().contains(&q)
                        })
                        .map(|e| format!("[{}] [{}] {}", e.at, e.source, e.message))
                        .collect::<Vec<_>>()
                        .join("\n");
                    this.trigger_copy_feedback("drawer-log", text, cx);
                }),
            ))
            .child(btn_icon(
                "drawer-export",
                Some(Icon::Save),
                "Export Log",
                BtnVariant::Ghost,
                None,
                false,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    let q = this.state.drawer_search.value.trim().to_ascii_lowercase();
                    let text = this
                        .state
                        .activity_log
                        .iter()
                        .filter(|e| {
                            q.is_empty()
                                || e.source.to_ascii_lowercase().contains(&q)
                                || e.message.to_ascii_lowercase().contains(&q)
                        })
                        .map(|e| format!("[{}] [{}] {}", e.at, e.source, e.message))
                        .collect::<Vec<_>>()
                        .join("\n");
                    this.spawn_save_file(
                        "Export Console Log",
                        "mistel-console.log".to_string(),
                        "Log files",
                        &["log", "txt"],
                        cx,
                        move |app, picked, _cx| {
                            let mut body = text.replace("\r\n", "\n");
                            if !body.ends_with('\n') {
                                body.push('\n');
                            }
                            match mistel_core::error::write_atomic(&picked, body.as_bytes()) {
                                Ok(()) => app.state.set_toast(
                                    Fit::Ok,
                                    format!("Saved log to {}", picked.display()),
                                ),
                                Err(e) => {
                                    app.state.set_toast(Fit::Bad, format!("Export failed: {e}"))
                                }
                            }
                        },
                    );
                }),
            ))
            .child(btn_icon(
                "drawer-clear",
                Some(Icon::Trash),
                "Clear",
                BtnVariant::Ghost,
                None,
                false,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    if this.state.drawer_tab == DrawerTab::Changes {
                        this.state.live_changes.clear();
                    } else {
                        this.state.activity_log.clear();
                    }
                    cx.notify();
                }),
            ))
            .child(btn_icon(
                "drawer-close",
                Some(Icon::WinClose),
                "Hide",
                BtnVariant::Ghost,
                Some("Ctrl J"),
                false,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    this.state.toggle_drawer();
                    cx.notify();
                }),
            ));

        let mut drawer = div()
            .id("bottom-diagnostic-drawer")
            .w_full()
            .h(px(effective_h))
            .flex_none()
            .overflow_hidden()
            .bg(p.paper)
            .flex()
            .flex_col()
            .child(handle)
            .child(
                div()
                    .w_full()
                    .px_4()
                    .py_1p5()
                    .border_b_1()
                    .border_color(p.rule)
                    .bg(p.wash)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(tabs)
                            .child(filter_seg),
                    )
                    .child(actions_row),
            )
            .child(list);

        if let Some(ct) = closing_drawer_t {
            drawer = drawer.opacity((1.0 - ct).clamp(0.0, 1.0));
            drawer.into_any_element()
        } else {
            motion::expand_panel(drawer, "drawer-open-anim", motion_mode)
        }
    }

    /// Renders interactive StatusBar popovers (Devices, Signing Key selector, Dumps/Watcher, Version).
    pub fn render_status_popover(
        &mut self,
        p: &Palette,
        closing_t: Option<f32>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let (pop, ct) = match self.state.status_popover {
            Some(p_active) => (p_active, None),
            None => match (&self.state.closing_popover, closing_t) {
                (Some((p_closing, _)), Some(t)) => (*p_closing, Some(t)),
                _ => return div().into_any_element(),
            },
        };
        let dm = self.density();
        let mono = self.state.fonts.mono.clone();
        let motion_mode = self.state.settings.motion;
        let gen = self.state.popover_seq;

        match pop {
            StatusPopover::Devices => {
                let devices = self
                    .state
                    .devices_ui
                    .discovery
                    .as_ref()
                    .map(|d| d.devices.clone())
                    .unwrap_or_default();
                let selected = self.state.devices_ui.selected_serial.clone();

                let mut body = div().flex().flex_col().gap_1();
                if devices.is_empty() {
                    body = body.child(div().text_xs().text_color(p.ink3).py_2().child(
                        "No ADB devices detected. Connect USB or open Devices to pair over Wi-Fi.",
                    ));
                } else {
                    for (i, d) in devices.into_iter().enumerate() {
                        let is_sel = selected.as_ref() == Some(&d.serial);
                        let serial = d.serial.clone();
                        let label = d.model.unwrap_or_else(|| d.serial.clone());
                        let fit = if d.reach == Reach::Ready {
                            Fit::Ok
                        } else {
                            Fit::Warn
                        };
                        body = body.child(
                            div()
                                .id(("pop-dev", i))
                                .px_2p5()
                                .py_1p5()
                                .rounded(px(4.0))
                                .bg(if is_sel { p.sel } else { p.paper })
                                .border_1()
                                .border_color(if is_sel { p.ink } else { p.rule })
                                .flex()
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(|s| s.bg(p.wash))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.state.devices_ui.selected_serial = Some(serial.clone());
                                    this.state.close_popover();
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(state_badge(fit, label, p)),
                                )
                                .child(tag_chip(d.serial, &mono, p)),
                        );
                    }
                }
                body = body.child(
                    div()
                        .pt_2()
                        .flex()
                        .justify_between()
                        .gap_2()
                        .child(btn_icon(
                            "pop-dev-open",
                            Some(Icon::Devices),
                            "Open Devices",
                            BtnVariant::Secondary,
                            None,
                            false,
                            p,
                            &dm,
                            &mono,
                            cx.listener(|this, _, _, cx| {
                                this.state.close_popover();
                                this.state.go_screen(ScreenId::Devices);
                                cx.notify();
                            }),
                        )),
                );

                status_popover(
                    "pop-devices",
                    gen,
                    "Connected Devices",
                    Some(8.0),
                    None,
                    320.0,
                    body.into_any_element(),
                    ct,
                    p,
                    motion_mode,
                    cx.listener(|this, _, _, cx| {
                        this.state.close_popover();
                        cx.notify();
                    }),
                )
            }
            StatusPopover::SigningKey => {
                let keys = self.state.settings_ui.key_rows.clone();
                let active_kid = self.state.active_signing_key.clone();
                let mut body = div().flex().flex_col().gap_1p5();

                for (i, k) in keys.into_iter().enumerate() {
                    let is_active = active_kid.as_ref() == Some(&k.info.key_id);
                    let revoked = k.info.state == "revoked";
                    let kid = k.info.key_id.clone();
                    let name = k.info.name.clone();
                    body = body.child(
                        div()
                            .id(("pop-key", i))
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(if is_active { p.ink } else { p.rule })
                            .bg(if is_active { p.sel } else { p.paper })
                            .opacity(if revoked { 0.45 } else { 1.0 })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .when(!revoked, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.bg(p.wash))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.state.active_signing_key = Some(kid.clone());
                                        this.state.tools_ui.release_key_id = Some(kid.clone());
                                        this.state.set_toast(
                                            Fit::Ok,
                                            format!("Active signing key: {name}"),
                                        );
                                        this.state.close_popover();
                                        cx.notify();
                                    }))
                            })
                            .child(div().flex().items_center().gap_2().child(state_badge(
                                if revoked {
                                    Fit::Bad
                                } else if is_active {
                                    Fit::Ok
                                } else {
                                    Fit::Off
                                },
                                k.info.name,
                                p,
                            )))
                            .child(tag_chip(k.info.key_id, &mono, p)),
                    );
                }

                body = body.child(
                    div()
                        .id("pop-key-unsigned")
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(if active_kid.is_none() { p.ink } else { p.rule })
                        .bg(if active_kid.is_none() { p.sel } else { p.paper })
                        .flex()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .hover(|s| s.bg(p.wash))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.active_signing_key = None;
                            this.state.tools_ui.release_key_id = None;
                            this.state.close_popover();
                            cx.notify();
                        }))
                        .child(state_badge(Fit::Off, "Unsigned (no active key)", p)),
                );

                body = body.child(
                    div()
                        .pt_2()
                        .flex()
                        .justify_between()
                        .gap_2()
                        .child(btn_icon(
                            "pop-key-new",
                            Some(Icon::Plus),
                            "New Key",
                            BtnVariant::Primary,
                            None,
                            false,
                            p,
                            &dm,
                            &mono,
                            cx.listener(|this, _, _, cx| {
                                this.state.settings_ui.key_name.set_value("");
                                this.state.open_dialog(AppDialog::QuickKeyCreate);
                                this.state.active_input = Some(InputId::SettingsKeyName);
                                cx.notify();
                            }),
                        ))
                        .child(btn_icon(
                            "pop-key-manage",
                            Some(Icon::Settings),
                            "Manage All",
                            BtnVariant::Secondary,
                            None,
                            false,
                            p,
                            &dm,
                            &mono,
                            cx.listener(|this, _, _, cx| {
                                this.state.close_popover();
                                this.state.settings_section = SettingsSection::Signing;
                                this.state.go_screen(ScreenId::Settings);
                                cx.notify();
                            }),
                        )),
                );

                status_popover(
                    "pop-signing-key",
                    gen,
                    "Active Signing Key",
                    Some(120.0),
                    None,
                    330.0,
                    body.into_any_element(),
                    ct,
                    p,
                    motion_mode,
                    cx.listener(|this, _, _, cx| {
                        this.state.close_popover();
                        cx.notify();
                    }),
                )
            }
            StatusPopover::Dumps => {
                let dumps = self.state.settings.dump_folders.clone();
                let watching = self.state.watcher_active;
                let mut body = div().flex().flex_col().gap_2();
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(state_badge(
                            if watching { Fit::Ok } else { Fit::Off },
                            if watching {
                                "Live project file watcher active"
                            } else {
                                "Live watcher paused"
                            },
                            p,
                        ))
                        .child(btn_icon(
                            "pop-toggle-watch",
                            None,
                            if watching { "Pause" } else { "Resume" },
                            BtnVariant::Secondary,
                            None,
                            false,
                            p,
                            &dm,
                            &mono,
                            cx.listener(|this, _, _, cx| {
                                this.state.watcher_active = !this.state.watcher_active;
                                cx.notify();
                            }),
                        )),
                );
                if dumps.is_empty() {
                    body = body.child(
                        div()
                            .text_xs()
                            .text_color(p.ink3)
                            .child("No dump folders configured."),
                    );
                } else {
                    for folder in dumps {
                        body = body.child(
                            div()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink2)
                                .child(folder.display().to_string()),
                        );
                    }
                }
                body = body.child(div().pt_1().child(btn_icon(
                    "pop-add-dump",
                    Some(Icon::Plus),
                    "Add Dump Folder",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    &dm,
                    &mono,
                    cx.listener(|this, _, _, cx| {
                        this.spawn_pick_folder("Add dump folder", cx, |app, folder, cx| {
                            if !app.state.settings.dump_folders.contains(&folder) {
                                app.state.settings.dump_folders.push(folder);
                                app.state.persist_settings();
                                app.trigger_library_scan(cx);
                            }
                        });
                    }),
                )));

                status_popover(
                    "pop-dumps",
                    gen,
                    "Dumps & Live Watcher",
                    Some(240.0),
                    None,
                    340.0,
                    body.into_any_element(),
                    ct,
                    p,
                    motion_mode,
                    cx.listener(|this, _, _, cx| {
                        this.state.close_popover();
                        cx.notify();
                    }),
                )
            }
            StatusPopover::Version => {
                let status = self.update_status_text();
                let checking = self.state.update_checking;
                let update_ready = self.state.settings_ui.downloaded_update_path.is_some();
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_xs().text_color(p.ink).child(status))
                    .when(update_ready, |d| {
                        d.child(btn_icon(
                            "pop-upd-restart",
                            Some(Icon::Update),
                            update_restart_label(),
                            BtnVariant::Primary,
                            None,
                            false,
                            p,
                            &dm,
                            &mono,
                            cx.listener(|this, _, _, cx| {
                                this.state.close_popover();
                                this.launch_downloaded_update(cx);
                            }),
                        ))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(btn_icon_spin(
                                "pop-upd-check",
                                Icon::Refresh,
                                checking,
                                if checking { "Checking..." } else { "Check Now" },
                                BtnVariant::Secondary,
                                checking,
                                p,
                                &dm,
                                motion_mode,
                                cx.listener(|this, _, _, cx| {
                                    this.trigger_update_check(cx);
                                }),
                            ))
                            .child(btn_icon(
                                "pop-upd-about",
                                Some(Icon::Info),
                                "About & Credits",
                                BtnVariant::Ghost,
                                None,
                                false,
                                p,
                                &dm,
                                &mono,
                                cx.listener(|this, _, _, cx| {
                                    this.state.close_popover();
                                    this.state.settings_section = SettingsSection::About;
                                    this.state.go_screen(ScreenId::Settings);
                                    cx.notify();
                                }),
                            )),
                    );

                status_popover(
                    "pop-version",
                    gen,
                    format!("Mistel v{}", env!("CARGO_PKG_VERSION")),
                    None,
                    Some(8.0),
                    280.0,
                    body.into_any_element(),
                    ct,
                    p,
                    motion_mode,
                    cx.listener(|this, _, _, cx| {
                        this.state.close_popover();
                        cx.notify();
                    }),
                )
            }
        }
    }

    /// Global animated dialogs: Auto Device Connected, New Project Setup, Quick Key, Project Actions.
    pub fn render_active_dialog(
        &mut self,
        p: &Palette,
        closing_t: Option<f32>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let (dlg, ct) = match self.state.active_dialog.clone() {
            Some(d) => (d, None),
            None => match (&self.state.closing_dialog, closing_t) {
                (Some((d_closing, _)), Some(t)) => (d_closing.clone(), Some(t)),
                _ => return div().into_any_element(),
            },
        };
        let dm = self.density();
        let mono = self.state.fonts.mono.clone();
        let motion_mode = self.state.settings.motion;
        let gen = self.state.dialog_seq;

        match dlg {
            AppDialog::DeviceConnected {
                serial,
                model,
                is_wifi,
            } => {
                let serial_use = serial.clone();
                let model_use = model.clone();
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(state_badge(
                        Fit::Ok,
                        if is_wifi { "Wireless ADB ready" } else { "USB ADB ready" },
                        p,
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.ink2)
                            .child("A new Android target is ready for quick testing, cheat push, or smoke runs."),
                    )
                    .child(rule_box(p).p_3().child(
                        div()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.ink)
                            .child(format!("{model}  ({serial})")),
                    ));

                let footer = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(btn_icon(
                        "dlg-dev-dismiss",
                        None,
                        "Dismiss",
                        BtnVariant::Ghost,
                        Some("Esc"),
                        false,
                        p,
                        &dm,
                        &mono,
                        cx.listener(|this, _, _, cx| {
                            this.state.close_dialog();
                            cx.notify();
                        }),
                    ))
                    .child(btn_icon(
                        "dlg-dev-open",
                        Some(Icon::Devices),
                        "Open Devices",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        &dm,
                        &mono,
                        cx.listener(move |this, _, _, cx| {
                            this.state.devices_ui.selected_serial = Some(serial.clone());
                            this.state.close_dialog();
                            this.state.go_screen(ScreenId::Devices);
                            cx.notify();
                        }),
                    ))
                    .child(btn_icon(
                        "dlg-dev-use",
                        Some(Icon::Check),
                        "Use as Active Device",
                        BtnVariant::Primary,
                        None,
                        false,
                        p,
                        &dm,
                        &mono,
                        cx.listener(move |this, _, _, cx| {
                            this.state.devices_ui.selected_serial = Some(serial_use.clone());
                            this.state
                                .set_toast(Fit::Ok, format!("Active device: {model_use}"));
                            this.state.close_dialog();
                            cx.notify();
                        }),
                    ));

                modal_dialog(
                    "dlg-device-connected",
                    gen,
                    format!("Device connected: {model}"),
                    Some("Detected automatically by ADB monitor".into()),
                    480.0,
                    body.into_any_element(),
                    Some(footer.into_any_element()),
                    ct,
                    p,
                    motion_mode,
                    cx.listener(|this, _, _, cx| {
                        this.state.close_dialog();
                        cx.notify();
                    }),
                )
            }
            AppDialog::QuickKeyCreate => {
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.ink2)
                            .child("Generates a new Ed25519 signing key stored strictly inside your OS keychain and sets it active."),
                    )
                    .child(render_text_field(
                        "dlg-quick-key-name",
                        &self.state.settings_ui.key_name,
                        self.state.active_input == Some(InputId::SettingsKeyName),
                        None,
                        None,
                        p,
                        focus_input(cx, InputId::SettingsKeyName),
                    ));

                let footer = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(btn_icon(
                        "dlg-key-cancel",
                        None,
                        "Cancel",
                        BtnVariant::Ghost,
                        None,
                        false,
                        p,
                        &dm,
                        &mono,
                        cx.listener(|this, _, _, cx| {
                            this.state.close_dialog();
                            cx.notify();
                        }),
                    ))
                    .child(btn_icon(
                        "dlg-key-create",
                        Some(Icon::Key),
                        "Create & Activate",
                        BtnVariant::Primary,
                        None,
                        false,
                        p,
                        &dm,
                        &mono,
                        cx.listener(|this, _, _, cx| {
                            let name = this.state.settings_ui.key_name.value.trim().to_string();
                            if name.is_empty() {
                                this.state
                                    .set_toast(Fit::Warn, "Enter an author label first.");
                                cx.notify();
                                return;
                            }
                            let keys = Keys::new(
                                &this.state.paths.config_dir,
                                Box::new(mistel_core::keystore::Keychain::new()),
                            );
                            match keys.create(&name) {
                                Ok(info) => {
                                    this.state.newly_added_key_id = Some(info.key_id.clone());
                                    this.state.refresh_environment();
                                    this.state.active_signing_key = Some(info.key_id.clone());
                                    this.state.tools_ui.release_key_id = Some(info.key_id);
                                    this.state.push_activity(
                                        Fit::Ok,
                                        "signing",
                                        format!("Created signing key '{name}'."),
                                    );
                                    this.state
                                        .set_toast(Fit::Ok, format!("Signing key '{name}' ready."));
                                    this.state.close_dialog();
                                }
                                Err(e) => {
                                    this.state
                                        .set_toast(Fit::Bad, format!("Key create failed: {e}"));
                                }
                            }
                            cx.notify();
                        }),
                    ));

                modal_dialog(
                    "dlg-quick-key",
                    gen,
                    "Create Signing Key",
                    Some("Mistel Ed25519 Author Key".into()),
                    440.0,
                    body.into_any_element(),
                    Some(footer.into_any_element()),
                    ct,
                    p,
                    motion_mode,
                    cx.listener(|this, _, _, cx| {
                        this.state.close_dialog();
                        cx.notify();
                    }),
                )
            }
            AppDialog::NewProject => self.render_new_project_dialog(gen, ct, p, &dm, cx),
            AppDialog::ProjectAction(kind) => {
                self.render_project_action_dialog(gen, kind, ct, p, &dm, cx)
            }
        }
    }

    fn render_new_project_dialog(
        &mut self,
        gen: u64,
        closing_t: Option<f32>,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let mono = self.state.fonts.mono.clone();
        let motion_mode = self.state.settings.motion;
        let step = self.state.projects_ui.new_proj_step;
        let selected_eng = self.state.projects_ui.new_proj_engine.clone();

        let body = if step == 0 {
            let peanuts_on = selected_eng == "peanuts";
            let disabled_card = |id: &'static str, name: &'static str, sub: &'static str| {
                div()
                    .id(id)
                    .w_full()
                    .px_3p5()
                    .py_2p5()
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(p.rule)
                    .bg(p.wash)
                    .opacity(0.45)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(icon(Icon::Engine, 24.0, p.ink3))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(p.ink2)
                                            .child(name),
                                    )
                                    .child(div().text_xs().text_color(p.ink3).child(sub)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(icon(Icon::Lock, 12.0, p.ink3))
                            .child(tag_chip("Coming soon", &mono, p)),
                    )
            };

            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_xs()
                        .text_color(p.ink2)
                        .child("Choose the target recompilation runtime for this project. Unimplemented targets remain locked until ready."),
                )
                .child(
                    div()
                        .id("new-proj-eng-peanuts")
                        .w_full()
                        .px_4()
                        .py_3()
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(if peanuts_on { p.ink } else { p.rule2 })
                        .bg(if peanuts_on { p.sel } else { p.paper })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .cursor_pointer()
                        .hover(|s| s.border_color(p.ink2))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.projects_ui.new_proj_engine = "peanuts".to_string();
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(icon(Icon::EnginePeanuts, 28.0, p.ink))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(p.ink)
                                                .child("Peanuts Native (.pnk)"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.ink2)
                                                .child("Switch -> Android native kit runtime, shaders, profiles, and Device Lab"),
                                        ),
                                ),
                        )
                        .child(state_badge(Fit::Ok, "Ready", p)),
                )
                .child(disabled_card("eng-lock-n64", "N64Recomp", "Nintendo 64 -> Static C/C++ PC Recomp"))
                .child(disabled_card("eng-lock-xenon", "XenonRecomp", "Xbox 360 PowerPC -> x86/ARM64 PC Recomp"))
                .child(disabled_card("eng-lock-custom", "Custom Local Engine", "Attach a custom recompilation adapter"))
                .into_any_element()
        } else {
            let src_mode = self.state.projects_ui.new_proj_source;
            let src_idx = match src_mode {
                NewProjectSource::GameFiles => 0usize,
                NewProjectSource::Blank => 1usize,
                NewProjectSource::DecryptedDump => 2usize,
            };
            let inputs = self.state.projects_ui.new_proj_inputs.clone();
            let single_nup = inputs.len() == 1
                && inputs[0]
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("nup"));
            let keys_ok = self.state.toolchain.keys_configured;
            let importer_ok = self.state.toolchain.importer_path.is_some();

            let mode_seg = segment(
                "dlg-np-source-seg",
                &[
                    (NewProjectSource::GameFiles, "Game Files (.nsp/.xci)"),
                    (NewProjectSource::Blank, "Empty Project"),
                    (NewProjectSource::DecryptedDump, "Decrypted Dump"),
                ],
                src_mode,
                p,
                motion_mode,
                cx.listener_val(|this, val: NewProjectSource, _, cx| {
                    this.state.projects_ui.new_proj_source = val;
                    this.state.active_input = None;
                    cx.notify();
                }),
            );

            let mode_body = match src_mode {
                NewProjectSource::GameFiles => {
                    let mut files_box = rule_box(p);
                    if inputs.is_empty() {
                        files_box = files_box.child(
                            div()
                                .px_3p5()
                                .py_2p5()
                                .text_xs()
                                .text_color(p.ink3)
                                .child("No .nsp, .xci, or .nup files selected yet."),
                        );
                    } else {
                        for (idx, path) in inputs.iter().enumerate() {
                            let label = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("file")
                                .to_string();
                            let full = path.display().to_string();
                            files_box = files_box.child(
                                div()
                                    .id(("np-inp-row", idx))
                                    .px_3p5()
                                    .py_2()
                                    .border_b_1()
                                    .border_color(p.rule)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(p.ink)
                                                    .truncate()
                                                    .child(label),
                                            )
                                            .child(
                                                div()
                                                    .font_family(mono.clone())
                                                    .text_xs()
                                                    .text_color(p.ink3)
                                                    .truncate()
                                                    .child(full),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(("np-inp-rm", idx))
                                            .size(px(22.0))
                                            .rounded(px(4.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(p.wash))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if idx < this.state.projects_ui.new_proj_inputs.len()
                                                {
                                                    this.state
                                                        .projects_ui
                                                        .new_proj_inputs
                                                        .remove(idx);
                                                    cx.notify();
                                                }
                                            }))
                                            .child(icon(Icon::WinClose, 10.0, p.ink2)),
                                    ),
                            );
                        }
                    }

                    let mut panel = div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(btn_icon(
                                            "dlg-np-pick-files",
                                            Some(Icon::Plus),
                                            "Pick .nsp / .xci / .nup...",
                                            BtnVariant::Secondary,
                                            None,
                                            false,
                                            p,
                                            dm,
                                            &mono,
                                            cx.listener(|this, _, _, cx| {
                                                this.spawn_pick_files(
                                                    "Pick game .nsp, .xci, or .nup files",
                                                    "Switch Game Files",
                                                    &["nsp", "xci", "nup"],
                                                    cx,
                                                    |app, paths, _cx| {
                                                        for path in paths {
                                                            if !app
                                                                .state
                                                                .projects_ui
                                                                .new_proj_inputs
                                                                .contains(&path)
                                                            {
                                                                app.state
                                                                    .projects_ui
                                                                    .new_proj_inputs
                                                                    .push(path);
                                                            }
                                                        }
                                                    },
                                                );
                                            }),
                                        ))
                                        .when(!inputs.is_empty(), |d| {
                                            d.child(btn_icon(
                                                "dlg-np-clear-files",
                                                None,
                                                "Clear",
                                                BtnVariant::Ghost,
                                                None,
                                                false,
                                                p,
                                                dm,
                                                &mono,
                                                cx.listener(|this, _, _, cx| {
                                                    this.state.projects_ui.new_proj_inputs.clear();
                                                    cx.notify();
                                                }),
                                            ))
                                        }),
                                )
                                .when(!single_nup, |d| {
                                    d.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(state_badge(
                                                if keys_ok { Fit::Ok } else { Fit::Warn },
                                                if keys_ok {
                                                    "prod.keys ready"
                                                } else {
                                                    "prod.keys required"
                                                },
                                                p,
                                            ))
                                            .child(btn_icon(
                                                "dlg-np-pick-keys",
                                                Some(Icon::Key),
                                                if keys_ok { "Change" } else { "Select prod.keys" },
                                                BtnVariant::Secondary,
                                                None,
                                                false,
                                                p,
                                                dm,
                                                &mono,
                                                cx.listener(|this, _, _, cx| {
                                                    this.spawn_pick_file(
                                                        "Select Switch prod.keys",
                                                        "Keys",
                                                        &["keys"],
                                                        cx,
                                                        |app, file, _cx| {
                                                            match load_recomp_env(
                                                                &app.state.paths.config_dir,
                                                            ) {
                                                                Ok(mut env) => {
                                                                    env.prod_keys = Some(
                                                                        file.display().to_string(),
                                                                    );
                                                                    if let Err(e) = save_recomp_env(
                                                                        &app.state.paths.config_dir,
                                                                        &env,
                                                                    ) {
                                                                        app.state.set_toast(
                                                                            Fit::Bad,
                                                                            format!(
                                                                                "Save keys failed: {e}"
                                                                            ),
                                                                        );
                                                                    } else {
                                                                        app.state
                                                                            .refresh_environment();
                                                                        app.state.set_toast(
                                                                            Fit::Ok,
                                                                            "Saved prod.keys path.",
                                                                        );
                                                                    }
                                                                }
                                                                Err(e) => app.state.set_toast(
                                                                    Fit::Bad,
                                                                    format!(
                                                                        "Load env failed: {e}"
                                                                    ),
                                                                ),
                                                            }
                                                        },
                                                    );
                                                }),
                                            )),
                                    )
                                }),
                        )
                        .child(files_box);

                    if !importer_ok {
                        panel = panel.child(
                            div()
                                .px_3()
                                .py_2()
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(p.warn_line)
                                .bg(p.warn_bg)
                                .text_xs()
                                .text_color(p.warn)
                                .child("Managed toolchain (nximport_cli) is not ready yet. Install it under Settings -> Engines & Toolchain, or switch to Empty Project."),
                        );
                    }
                    panel.into_any_element()
                }
                NewProjectSource::Blank => rule_box(p)
                    .child(
                        div()
                            .p_3p5()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .child(icon(Icon::Projects, 15.0, p.ink2))
                            .child(
                                div()
                                    .flex_1()
                                    .text_xs()
                                    .text_color(p.ink2)
                                    .child("Creates a clean mistel.toml project scaffold immediately without any game files. You can link a dump or ingest .nsp/.xci files later inside the workbench."),
                            ),
                    )
                    .into_any_element(),
                NewProjectSource::DecryptedDump => div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.ink3)
                            .child("Decrypted Dump Folder (ExeFS + RomFS)"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(render_text_field(
                                "dlg-np-dump",
                                &self.state.projects_ui.dump_dir,
                                self.state.active_input == Some(InputId::ProjectsDumpDir),
                                Some(&mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsDumpDir),
                            ))
                            .child(btn_icon(
                                "dlg-np-dump-pick",
                                Some(Icon::Folder),
                                "Browse",
                                BtnVariant::Secondary,
                                None,
                                false,
                                p,
                                dm,
                                &mono,
                                cx.listener(|this, _, _, cx| {
                                    this.spawn_pick_folder(
                                        "Choose decrypted dump folder",
                                        cx,
                                        |app, folder, _cx| {
                                            app.state
                                                .projects_ui
                                                .dump_dir
                                                .set_value(folder.display().to_string());
                                            if let Ok(rep) = studio::inspect_dump_dir(&folder) {
                                                if let Some(tid) = rep.title_id.clone() {
                                                    app.state
                                                        .projects_ui
                                                        .title_id
                                                        .set_value(tid);
                                                }
                                                app.state.projects_ui.dump_report = Some(rep);
                                            }
                                        },
                                    );
                                }),
                            )),
                    )
                    .into_any_element(),
            };

            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div().flex().items_center().justify_between().gap_2().child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(Icon::EnginePeanuts, 18.0, p.ink))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child("Peanuts Native Project"),
                            ),
                    ),
                )
                .child(mode_seg)
                .child(motion::expand_panel(
                    div()
                        .id(("dlg-np-src-wrap", src_idx))
                        .w_full()
                        .child(mode_body),
                    ("dlg-np-src-anim", src_idx),
                    motion_mode,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.ink3)
                                .child("Project Output Folder"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(render_text_field(
                                    "dlg-np-out",
                                    &self.state.projects_ui.out_dir,
                                    self.state.active_input == Some(InputId::ProjectsOutDir),
                                    Some(&mono),
                                    None,
                                    p,
                                    focus_input(cx, InputId::ProjectsOutDir),
                                ))
                                .child(btn_icon(
                                    "dlg-np-out-pick",
                                    Some(Icon::Folder),
                                    "Browse",
                                    BtnVariant::Secondary,
                                    None,
                                    false,
                                    p,
                                    dm,
                                    &mono,
                                    cx.listener(|this, _, _, cx| {
                                        this.spawn_pick_folder(
                                            "Choose project destination folder",
                                            cx,
                                            |app, folder, _cx| {
                                                app.state
                                                    .projects_ui
                                                    .out_dir
                                                    .set_value(folder.display().to_string());
                                            },
                                        );
                                    }),
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.ink3)
                                        .child("Title ID (optional)"),
                                )
                                .child(render_text_field(
                                    "dlg-np-tid",
                                    &self.state.projects_ui.title_id,
                                    self.state.active_input == Some(InputId::ProjectsTitleId),
                                    Some(&mono),
                                    None,
                                    p,
                                    focus_input(cx, InputId::ProjectsTitleId),
                                )),
                        )
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_xs().text_color(p.ink3).child("Game Name"))
                                .child(render_text_field(
                                    "dlg-np-name",
                                    &self.state.projects_ui.game_name,
                                    self.state.active_input == Some(InputId::ProjectsGameName),
                                    None,
                                    None,
                                    p,
                                    focus_input(cx, InputId::ProjectsGameName),
                                )),
                        ),
                )
                .into_any_element()
        };

        let footer = if step == 0 {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(btn_icon(
                    "dlg-np-cancel",
                    None,
                    "Cancel",
                    BtnVariant::Ghost,
                    None,
                    false,
                    p,
                    dm,
                    &mono,
                    cx.listener(|this, _, _, cx| {
                        this.state.close_dialog();
                        cx.notify();
                    }),
                ))
                .child(btn_icon(
                    "dlg-np-next",
                    Some(Icon::ArrowRight),
                    "Continue",
                    BtnVariant::Primary,
                    None,
                    false,
                    p,
                    dm,
                    &mono,
                    cx.listener(|this, _, _, cx| {
                        this.state.projects_ui.new_proj_step = 1;
                        cx.notify();
                    }),
                ))
                .into_any_element()
        } else {
            let busy = self.state.projects_ui.busy;
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(btn_icon(
                    "dlg-np-back",
                    Some(Icon::ArrowLeft),
                    "Back",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    &mono,
                    cx.listener(|this, _, _, cx| {
                        this.state.projects_ui.new_proj_step = 0;
                        cx.notify();
                    }),
                ))
                .child(btn_icon(
                    "dlg-np-create",
                    Some(Icon::Check),
                    if busy {
                        "Creating..."
                    } else {
                        "Create Project"
                    },
                    BtnVariant::Primary,
                    None,
                    busy,
                    p,
                    dm,
                    &mono,
                    cx.listener(|this, _, _, cx| {
                        let out = PathBuf::from(this.state.projects_ui.out_dir.value.trim());
                        if out.as_os_str().is_empty() {
                            this.state
                                .set_toast(Fit::Warn, "Choose a project output folder.");
                            cx.notify();
                            return;
                        }
                        let src_mode = this.state.projects_ui.new_proj_source;
                        let dump = PathBuf::from(this.state.projects_ui.dump_dir.value.trim());
                        let inputs = this.state.projects_ui.new_proj_inputs.clone();

                        match src_mode {
                            NewProjectSource::DecryptedDump if dump.as_os_str().is_empty() => {
                                this.state
                                    .set_toast(Fit::Warn, "Choose a decrypted dump folder.");
                                cx.notify();
                                return;
                            }
                            NewProjectSource::GameFiles if inputs.is_empty() => {
                                this.state.set_toast(
                                    Fit::Warn,
                                    "Pick at least one .nsp, .xci, or .nup file.",
                                );
                                cx.notify();
                                return;
                            }
                            _ => {}
                        }

                        let tid_raw = this.state.projects_ui.title_id.value.trim().to_string();
                        let gname_raw = this.state.projects_ui.game_name.value.trim().to_string();
                        let opt_tid = (!tid_raw.is_empty()).then_some(tid_raw);
                        let opt_name = (!gname_raw.is_empty()).then_some(gname_raw.clone());
                        let cfg_dir = this.state.paths.config_dir.clone();
                        let data_dir = this.state.paths.data_dir.clone();
                        this.state.projects_ui.busy = true;
                        if src_mode == NewProjectSource::GameFiles {
                            this.state.push_activity(
                                Fit::Ok,
                                "project",
                                "Ingesting game files into local work directory...",
                            );
                        }
                        cx.notify();

                        cx.spawn(async move |entity, cx| {
                            let res: Result<(studio::StudioProjectInfo, Option<PathBuf>), String> =
                                cx.background_executor()
                                    .spawn(async move {
                                        match src_mode {
                                            NewProjectSource::Blank => {
                                                let _rep = studio::init_blank_project(
                                                    &out,
                                                    opt_name,
                                                    opt_tid,
                                                    vec!["peanuts".to_string()],
                                                    None,
                                                    false,
                                                )
                                                .map_err(|e| e.to_string())?;
                                                let info =
                                                    studio::open_project_with_links(&out, &cfg_dir)
                                                        .map_err(|e| e.to_string())?;
                                                Ok((info, None))
                                            }
                                            NewProjectSource::DecryptedDump => {
                                                let _rep =
                                                    studio::init_project_from_dump_with_title(
                                                        &dump,
                                                        &out,
                                                        opt_name,
                                                        opt_tid,
                                                        vec!["peanuts".to_string()],
                                                        None,
                                                        false,
                                                    )
                                                    .map_err(|e| e.to_string())?;
                                                if let Ok(proj) = load_project(&out) {
                                                    let _ = studio::write_dump_link(
                                                        &cfg_dir,
                                                        &proj.id,
                                                        Some(&dump),
                                                    );
                                                }
                                                let info =
                                                    studio::open_project_with_links(&out, &cfg_dir)
                                                        .map_err(|e| e.to_string())?;
                                                Ok((info, None))
                                            }
                                            NewProjectSource::GameFiles => {
                                                let raw_slug = opt_name
                                                    .as_deref()
                                                    .or_else(|| {
                                                        out.file_name().and_then(|n| n.to_str())
                                                    })
                                                    .unwrap_or("project");
                                                let mut slug: String = raw_slug
                                                    .chars()
                                                    .map(|c| {
                                                        if c.is_ascii_alphanumeric()
                                                            || c == '-'
                                                            || c == '_'
                                                        {
                                                            c.to_ascii_lowercase()
                                                        } else {
                                                            '-'
                                                        }
                                                    })
                                                    .collect();
                                                slug = slug.trim_matches('-').to_string();
                                                if slug.is_empty() {
                                                    slug = "project".to_string();
                                                }
                                                let work_dir = data_dir.join("work").join(slug);
                                                let env = load_recomp_env(&cfg_dir)
                                                    .map_err(|e| e.to_string())?;
                                                let ing = recomp_ingest(
                                                    &env,
                                                    &RecompIngestOptions {
                                                        inputs,
                                                        out_dir: work_dir.clone(),
                                                        base_title_id: opt_tid.clone(),
                                                        extract_firmware_fonts: false,
                                                        dry_run: false,
                                                    },
                                                    &SystemRecompRunner,
                                                )
                                                .map_err(|e| e.to_string())?;
                                                let resolved_tid = ing.base_title_id.or(opt_tid);
                                                let _rep =
                                                    studio::init_project_from_dump_with_title(
                                                        &work_dir,
                                                        &out,
                                                        opt_name,
                                                        resolved_tid,
                                                        vec!["peanuts".to_string()],
                                                        None,
                                                        false,
                                                    )
                                                    .map_err(|e| e.to_string())?;
                                                if let Ok(proj) = load_project(&out) {
                                                    let _ = studio::write_dump_link(
                                                        &cfg_dir,
                                                        &proj.id,
                                                        Some(&work_dir),
                                                    );
                                                }
                                                let info =
                                                    studio::open_project_with_links(&out, &cfg_dir)
                                                        .map_err(|e| e.to_string())?;
                                                Ok((info, Some(work_dir)))
                                            }
                                        }
                                    })
                                    .await;
                            let _ = entity.update(cx, |app, cx| {
                                app.state.projects_ui.busy = false;
                                match res {
                                    Ok((info, maybe_work)) => {
                                        let pdir = PathBuf::from(&info.project_dir);
                                        app.state.record_recent_project(pdir);
                                        if let Some(wdir) = maybe_work {
                                            app.state
                                                .projects_ui
                                                .work_dir
                                                .set_value(wdir.display().to_string());
                                        }
                                        if app.state.engines.iter().any(|e| e.id == info.engine) {
                                            app.state.select_engine(&info.engine);
                                        }
                                        app.state.push_activity(
                                            Fit::Ok,
                                            "project",
                                            format!("Created & opened {}", info.name),
                                        );
                                        app.state.set_toast(
                                            Fit::Ok,
                                            format!("Project ready: {}", info.name),
                                        );
                                        app.state.projects_ui.project = Some(info);
                                        app.state.projects_ui.new_proj_inputs.clear();
                                        app.state.projects_ui.file_snapshot.clear();
                                        app.state.reload_project_tree_now();
                                        crate::screens::projects::sync_after_project_loaded(app);
                                        app.state.close_dialog();
                                        app.state.set_mode(AppMode::Studio);
                                        app.state.go_screen(ScreenId::Projects);
                                    }
                                    Err(e) => {
                                        app.state.push_activity(
                                            Fit::Bad,
                                            "project",
                                            format!("Create failed: {e}"),
                                        );
                                        app.state
                                            .set_toast(Fit::Bad, format!("Create failed: {e}"));
                                    }
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                    }),
                ))
                .into_any_element()
        };

        modal_dialog(
            "dlg-new-project",
            gen,
            if step == 0 {
                "New Project - Choose Engine"
            } else {
                "New Project - Source & Location"
            },
            Some(format!("Step {} of 2", step + 1).into()),
            600.0,
            body,
            Some(footer),
            closing_t,
            p,
            motion_mode,
            cx.listener(|this, _, _, cx| {
                this.state.close_dialog();
                cx.notify();
            }),
        )
    }

    fn render_project_action_dialog(
        &mut self,
        gen: u64,
        kind: ProjectDialogKind,
        closing_t: Option<f32>,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let mono = self.state.fonts.mono.clone();
        let motion_mode = self.state.settings.motion;
        let busy = self.state.projects_ui.busy;
        let proj_snap = self.state.projects_ui.project.clone();
        let proj_dir = proj_snap
            .as_ref()
            .map(|pr| pr.project_dir.clone())
            .unwrap_or_default();
        let linked_dump = proj_snap
            .as_ref()
            .and_then(|pr| pr.dump.path.clone())
            .filter(|s| !s.trim().is_empty());
        let proj_slug = proj_snap
            .as_ref()
            .map(|pr| pr.id.replace('/', "-"))
            .unwrap_or_else(|| "project".to_string());
        let work_val = self.state.projects_ui.work_dir.value.trim().to_string();
        let pack_inputs = self.state.projects_ui.new_proj_inputs.clone();
        let pack_updates = self.state.projects_ui.pack_update_inputs.clone();
        let pack_any_ver = self.state.projects_ui.pack_any_version;
        let code_only = self.state.projects_ui.pack_code_only;
        let pack_dry = self.state.projects_ui.pack_dry_run;
        let smoke_dry = self.state.projects_ui.smoke_dry_run;

        let (title, desc, btn_label) = match kind {
            ProjectDialogKind::SurveyIngest => (
                "Survey & Doctor",
                "Check engine tools and run NSO instruction/symbol survey against your ExeFS or work directory.",
                "Run Survey",
            ),
            ProjectDialogKind::BuildPack => (
                "Build & Pack",
                "Run Peanuts Native packing into your local work directory (never into the shared project folder).",
                "Run Pack",
            ),
            ProjectDialogKind::SmokeTest => (
                "Device Smoke Run",
                "Launch a controlled timed smoke test on an active ADB or desktop lab target.",
                "Start Smoke Run",
            ),
        };

        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_xs().text_color(p.ink2).child(desc));

        match kind {
            ProjectDialogKind::SurveyIngest => {
                let resolved_src = if !work_val.is_empty() {
                    work_val.clone()
                } else {
                    linked_dump
                        .clone()
                        .unwrap_or_else(|| "No workdir or linked dump yet".to_string())
                };
                let doc = load_recomp_env(&self.state.paths.config_dir)
                    .ok()
                    .map(|env| recomp_doctor(&env));
                let ready = doc.as_ref().is_some_and(|d| d.ready_for_survey);

                body = body
                    .child(
                        rule_box(p)
                            .child(row_line_icon(
                                Some(Icon::Tools),
                                "Environment checks",
                                if ready {
                                    "Engine and survey tools ready."
                                } else {
                                    "Check Settings -> Engines & Toolchain if tools are missing."
                                },
                                state_badge(
                                    if ready { Fit::Ok } else { Fit::Warn },
                                    if ready { "Ready" } else { "Incomplete" },
                                    p,
                                )
                                .into_any_element(),
                                p,
                                dm,
                            ))
                            .child(row_line_icon(
                                Some(Icon::Folder),
                                "Resolved ExeFS / Workdir",
                                resolved_src,
                                tag_chip(
                                    if linked_dump.is_some() || !work_val.is_empty() {
                                        "Set"
                                    } else {
                                        "Missing"
                                    },
                                    &mono,
                                    p,
                                )
                                .into_any_element(),
                                p,
                                dm,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(render_text_field(
                                "dlg-pa-workdir",
                                &self.state.projects_ui.work_dir,
                                self.state.active_input == Some(InputId::ProjectsWorkDir),
                                Some(&mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsWorkDir),
                            ))
                            .child(btn_icon(
                                "dlg-pa-workdir-pick",
                                Some(Icon::Folder),
                                "Browse",
                                BtnVariant::Secondary,
                                None,
                                false,
                                p,
                                dm,
                                &mono,
                                cx.listener(|this, _, _, cx| {
                                    this.spawn_pick_folder(
                                        "Choose workdir or decrypted dump folder",
                                        cx,
                                        |app, folder, _cx| {
                                            app.state
                                                .projects_ui
                                                .work_dir
                                                .set_value(folder.display().to_string());
                                        },
                                    );
                                }),
                            )),
                    );
            }
            ProjectDialogKind::BuildPack => {
                let source_summary = if !pack_inputs.is_empty() {
                    format!("{} base input file(s) selected", pack_inputs.len())
                } else if !work_val.is_empty() {
                    work_val.clone()
                } else if let Some(ref d) = linked_dump {
                    d.clone()
                } else {
                    "Pick base .nsp/.xci/.nup file or a decrypted dump below".to_string()
                };
                let updates_summary = if pack_updates.is_empty() {
                    "No update .nsp/.xci files added (add update NSP/XCI for multi-version compatibility).".to_string()
                } else {
                    format!(
                        "{} update file(s) will be packed alongside base",
                        pack_updates.len()
                    )
                };
                let work_out = self.state.paths.data_dir.join("work").join(&proj_slug);

                let mut box_card = rule_box(p)
                    .child(row_line_icon(
                        Some(Icon::Folder),
                        "Base Game Source",
                        source_summary,
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(btn_icon(
                                "dlg-pa-pick-files",
                                Some(Icon::Plus),
                                "Pick Base (.nsp/.xci)...",
                                BtnVariant::Secondary,
                                None,
                                false,
                                p,
                                dm,
                                &mono,
                                cx.listener(|this, _, _, cx| {
                                    this.spawn_pick_files(
                                        "Pick base .nsp, .xci, or .nup inputs",
                                        "Switch Game Files",
                                        &["nsp", "xci", "nup"],
                                        cx,
                                        |app, paths, _cx| {
                                            app.state.projects_ui.new_proj_inputs = paths;
                                        },
                                    );
                                }),
                            ))
                            .child(btn_icon(
                                "dlg-pa-pick-dump",
                                Some(Icon::Folder),
                                "Dump...",
                                BtnVariant::Secondary,
                                None,
                                false,
                                p,
                                dm,
                                &mono,
                                cx.listener(|this, _, _, cx| {
                                    this.spawn_pick_folder(
                                        "Choose dump or work folder",
                                        cx,
                                        |app, folder, _cx| {
                                            app.state.projects_ui.new_proj_inputs.clear();
                                            app.state
                                                .projects_ui
                                                .work_dir
                                                .set_value(folder.display().to_string());
                                        },
                                    );
                                }),
                            ))
                            .into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        Some(Icon::Update),
                        "Game Update File(s) (.nsp / .xci)",
                        updates_summary,
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .when(!pack_updates.is_empty(), |d| {
                                d.child(btn_icon(
                                    "dlg-pa-clear-updates",
                                    None,
                                    "Clear",
                                    BtnVariant::Ghost,
                                    None,
                                    false,
                                    p,
                                    dm,
                                    &mono,
                                    cx.listener(|this, _, _, cx| {
                                        this.state.projects_ui.pack_update_inputs.clear();
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(btn_icon(
                                "dlg-pa-add-updates",
                                Some(Icon::Plus),
                                "Add Update...",
                                BtnVariant::Secondary,
                                None,
                                false,
                                p,
                                dm,
                                &mono,
                                cx.listener(|this, _, _, cx| {
                                    this.spawn_pick_files(
                                        "Add Switch game update .nsp or .xci files",
                                        "Switch Update Files",
                                        &["nsp", "xci"],
                                        cx,
                                        |app, paths, _cx| {
                                            for path in paths {
                                                if !app
                                                    .state
                                                    .projects_ui
                                                    .pack_update_inputs
                                                    .contains(&path)
                                                {
                                                    app.state
                                                        .projects_ui
                                                        .pack_update_inputs
                                                        .push(path);
                                                }
                                            }
                                        },
                                    );
                                }),
                            ))
                            .into_any_element(),
                        p,
                        dm,
                    ));

                for (u_idx, up_path) in pack_updates.iter().enumerate() {
                    let up_name = up_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("update.nsp")
                        .to_string();
                    let up_full = up_path.display().to_string();
                    box_card = box_card.child(row_line_icon(
                        Some(Icon::File),
                        up_name,
                        up_full,
                        btn_icon(
                            ("dlg-pa-rm-upd", u_idx),
                            Some(Icon::WinClose),
                            "",
                            BtnVariant::Ghost,
                            None,
                            false,
                            p,
                            dm,
                            &mono,
                            cx.listener(move |this, _, _, cx| {
                                if u_idx < this.state.projects_ui.pack_update_inputs.len() {
                                    this.state.projects_ui.pack_update_inputs.remove(u_idx);
                                }
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    ));
                }

                box_card = box_card
                    .child(row_line_icon(
                        Some(Icon::Shield),
                        "Allow any 64-bit game version (--any-version)",
                        "Pack without locking strictly to v0 so multi-version builds stay compatible.",
                        toggle_switch(
                            "dlg-pa-any-ver",
                            pack_any_ver,
                            p,
                            motion_mode,
                            cx.listener(|this, _, _, cx| {
                                this.state.projects_ui.pack_any_version =
                                    !this.state.projects_ui.pack_any_version;
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        Some(Icon::Filter),
                        "Target Update Version (--update, optional)",
                        "Leave blank to auto-detect update version from added files.",
                        div()
                            .w(px(210.0))
                            .child(render_text_field(
                                "dlg-pa-upd-ver",
                                &self.state.projects_ui.pack_update_version,
                                self.state.active_input
                                    == Some(InputId::ProjectsPackUpdateVersion),
                                Some(&mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsPackUpdateVersion),
                            ))
                            .into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        Some(Icon::Shield),
                        "Work & Cache Directory",
                        work_out.display().to_string(),
                        tag_chip("Local only", &mono, p).into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        Some(Icon::Tools),
                        "Code-only rewrite (--code-only)",
                        "Skip full shader translation during quick code iteration.",
                        toggle_switch(
                            "dlg-pa-code-only",
                            code_only,
                            p,
                            motion_mode,
                            cx.listener(|this, _, _, cx| {
                                this.state.projects_ui.pack_code_only =
                                    !this.state.projects_ui.pack_code_only;
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        Some(Icon::Eye),
                        "Dry run (plan commands only)",
                        "Validate toolchain invocation and print planned command in Console.",
                        toggle_switch(
                            "dlg-pa-pack-dry",
                            pack_dry,
                            p,
                            motion_mode,
                            cx.listener(|this, _, _, cx| {
                                this.state.projects_ui.pack_dry_run =
                                    !this.state.projects_ui.pack_dry_run;
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    ));

                body = body.child(box_card);
            }
            ProjectDialogKind::SmokeTest => {
                let sel_id = self.state.projects_ui.selected_target_id.clone();
                let targets = self.state.projects_ui.lab_targets.clone();
                let tgt_label = sel_id
                    .as_ref()
                    .and_then(|id| targets.iter().find(|t| &t.id == id))
                    .map(|t| format!("{} ({})", t.label, t.target))
                    .unwrap_or_else(|| {
                        if targets.is_empty() {
                            "Auto-detect connected device or desktop target".to_string()
                        } else {
                            format!("{} target(s) discovered", targets.len())
                        }
                    });

                body = body
                    .child(
                        rule_box(p)
                            .child(row_line_icon(
                                Some(Icon::Devices),
                                "Lab Target",
                                tgt_label,
                                btn_icon(
                                    "dlg-pa-refresh-targets",
                                    Some(Icon::Refresh),
                                    "Refresh",
                                    BtnVariant::Secondary,
                                    None,
                                    false,
                                    p,
                                    dm,
                                    &mono,
                                    cx.listener(|this, _, _, cx| {
                                        let managed =
                                            adb_install::managed_dir(&this.state.paths.data_dir);
                                        let adb = this.state.settings.adb_path.as_deref();
                                        let disc =
                                            studio::discover_lab_with_adb(adb, Some(&managed));
                                        if this.state.projects_ui.selected_target_id.is_none() {
                                            this.state.projects_ui.selected_target_id = disc
                                                .targets
                                                .iter()
                                                .find(|t| t.usable)
                                                .or_else(|| disc.targets.first())
                                                .map(|t| t.id.clone());
                                        }
                                        this.state.projects_ui.lab_targets = disc.targets;
                                        cx.notify();
                                    }),
                                )
                                .into_any_element(),
                                p,
                                dm,
                            ))
                            .child(row_line_icon(
                                Some(Icon::Eye),
                                "Dry run",
                                "Check allowlist and launch command without running on hardware.",
                                toggle_switch(
                                    "dlg-pa-smoke-dry",
                                    smoke_dry,
                                    p,
                                    motion_mode,
                                    cx.listener(|this, _, _, cx| {
                                        this.state.projects_ui.smoke_dry_run =
                                            !this.state.projects_ui.smoke_dry_run;
                                        cx.notify();
                                    }),
                                )
                                .into_any_element(),
                                p,
                                dm,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.ink3)
                                            .child("Duration (seconds)"),
                                    )
                                    .child(render_text_field(
                                        "dlg-pa-smoke-secs",
                                        &self.state.projects_ui.smoke_args,
                                        self.state.active_input == Some(InputId::ProjectsSmokeArgs),
                                        Some(&mono),
                                        None,
                                        p,
                                        focus_input(cx, InputId::ProjectsSmokeArgs),
                                    )),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_xs().text_color(p.ink3).child("Aspect"))
                                    .child(render_text_field(
                                        "dlg-pa-smoke-aspect",
                                        &self.state.projects_ui.display_aspect,
                                        self.state.active_input
                                            == Some(InputId::ProjectsDisplayAspect),
                                        Some(&mono),
                                        None,
                                        p,
                                        focus_input(cx, InputId::ProjectsDisplayAspect),
                                    )),
                            ),
                    );
            }
        }

        let footer = div()
            .flex()
            .items_center()
            .gap_2()
            .child(btn_icon(
                "dlg-pa-cancel",
                None,
                "Cancel",
                BtnVariant::Ghost,
                None,
                busy,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    this.state.close_dialog();
                    cx.notify();
                }),
            ))
            .child(btn_icon(
                "dlg-pa-run",
                Some(Icon::Play),
                if busy { "Running..." } else { btn_label },
                BtnVariant::Primary,
                None,
                busy || proj_dir.is_empty(),
                p,
                dm,
                &mono,
                cx.listener(move |this, _, _, cx| {
                    this.state.close_dialog();
                    this.run_project_action(kind, cx);
                    cx.notify();
                }),
            ));

        modal_dialog(
            "dlg-project-action",
            gen,
            title,
            Some("Closes automatically on run and streams output to Console".into()),
            560.0,
            body.into_any_element(),
            Some(footer.into_any_element()),
            closing_t,
            p,
            motion_mode,
            cx.listener(|this, _, _, cx| {
                this.state.close_dialog();
                cx.notify();
            }),
        )
    }

    pub fn run_project_action(&mut self, kind: ProjectDialogKind, cx: &mut Context<Self>) {
        if self.state.projects_ui.busy {
            return;
        }
        let Some(proj_snap) = self.state.projects_ui.project.clone() else {
            self.state.set_toast(Fit::Warn, "Open a project first.");
            return;
        };

        let cfg_dir = self.state.paths.config_dir.clone();
        let data_dir = self.state.paths.data_dir.clone();
        let wdir = self.state.projects_ui.work_dir.value.trim().to_string();
        let dump = self.state.projects_ui.dump_dir.value.trim().to_string();
        let linked = proj_snap.dump.path.clone().filter(|s| !s.trim().is_empty());
        let picked_inputs = self.state.projects_ui.new_proj_inputs.clone();
        let pack_updates = self.state.projects_ui.pack_update_inputs.clone();
        let pack_update_ver_raw = self
            .state
            .projects_ui
            .pack_update_version
            .value
            .trim()
            .to_string();
        let pack_any_version = self.state.projects_ui.pack_any_version;
        let code_only = self.state.projects_ui.pack_code_only;
        let pack_dry_run = self.state.projects_ui.pack_dry_run;
        let smoke_dry_run = self.state.projects_ui.smoke_dry_run;
        let smoke_secs = self
            .state
            .projects_ui
            .smoke_args
            .value
            .trim()
            .parse::<u32>()
            .unwrap_or(20)
            .clamp(5, 300);
        let aspect = {
            let a = self.state.projects_ui.display_aspect.value.trim();
            if a.is_empty() {
                "16:9".to_string()
            } else {
                a.to_string()
            }
        };
        let sel_target_id = self.state.projects_ui.selected_target_id.clone();
        let chosen_adb = self.state.settings.adb_path.clone();
        let slug = proj_snap.id.replace('/', "-");
        let tid = proj_snap.title_id.clone();

        let (label, source, last_action) = match kind {
            ProjectDialogKind::SurveyIngest => {
                ("Survey & Doctor", "survey", LastConsoleAction::Survey)
            }
            ProjectDialogKind::BuildPack => ("Build & Pack", "pack", LastConsoleAction::BuildPack),
            ProjectDialogKind::SmokeTest => {
                ("Device Smoke Run", "smoke", LastConsoleAction::SmokeTest)
            }
        };

        let runner = self.begin_console_stream(label, source, Some(last_action));
        self.state.projects_ui.busy = true;
        self.state
            .push_activity(Fit::Ok, "project", format!("Started {label}..."));
        cx.notify();

        cx.spawn(async move |entity, cx| {
            enum ActionResult {
                Survey(mistel_core::recomp::RecompSurveyReport, Vec<String>),
                Pack {
                    msg: String,
                    pack_path: Option<PathBuf>,
                    cmds: Vec<String>,
                },
                Smoke {
                    targets: Vec<mistel_core::lab::LabTarget>,
                    report: mistel_core::lab::SmokeReport,
                    msg: String,
                },
            }

            let out: Result<ActionResult, String> = cx
                .background_executor()
                .spawn(async move {
                    match kind {
                        ProjectDialogKind::SurveyIngest => {
                            let env = load_recomp_env(&cfg_dir).map_err(|e| e.to_string())?;
                            let doc = recomp_doctor(&env);
                            let mut notes = Vec::new();
                            for item in &doc.items {
                                notes.push(format!(
                                    "[doctor] {}: {} ({})",
                                    item.id,
                                    if item.ok { "ok" } else { "missing" },
                                    item.detail
                                ));
                            }
                            if !doc.ready_for_survey {
                                let missing: Vec<String> = doc
                                    .items
                                    .iter()
                                    .filter(|i| !i.ok)
                                    .map(|i| i.id.clone())
                                    .collect();
                                return Err(format!(
                                    "Survey prerequisites missing ({}). Configure them in Settings -> Engines & Toolchain.",
                                    missing.join(", ")
                                ));
                            }
                            let src = [
                                (!wdir.is_empty()).then(|| PathBuf::from(&wdir)),
                                linked.map(PathBuf::from),
                                (!dump.is_empty()).then(|| PathBuf::from(&dump)),
                            ]
                            .into_iter()
                            .flatten()
                            .find(|p| p.exists())
                            .ok_or_else(|| {
                                "No dump or work directory linked yet. Link a dump folder or enter a workdir with exefs/main.".to_string()
                            })?;

                            let rep = recomp_survey(
                                &env,
                                &RecompSurveyOptions {
                                    work_or_exefs_dir: src,
                                    reference_exefs_dir: None,
                                    dry_run: false,
                                },
                                &runner,
                            )
                            .map_err(|e| e.to_string())?;
                            Ok(ActionResult::Survey(rep, notes))
                        }
                        ProjectDialogKind::BuildPack => {
                            let env = load_recomp_env(&cfg_dir).map_err(|e| e.to_string())?;
                            let update_version = if pack_update_ver_raw.is_empty() {
                                None
                            } else {
                                Some(
                                    pack_update_ver_raw
                                        .parse::<u32>()
                                        .map_err(|_| format!("Invalid update version integer: {pack_update_ver_raw:?}"))?,
                                )
                            };
                            let mut pack_in: Vec<PathBuf> = if !picked_inputs.is_empty() {
                                picked_inputs
                            } else {
                                let candidate = [
                                    (!wdir.is_empty()).then(|| PathBuf::from(&wdir)),
                                    linked.map(PathBuf::from),
                                    (!dump.is_empty()).then(|| PathBuf::from(&dump)),
                                ]
                                .into_iter()
                                .flatten()
                                .find(|p| p.exists())
                                .ok_or_else(|| {
                                    "No .nsp/.xci/.nup files or dump folder selected. Open Build and pick base game inputs first.".to_string()
                                })?;
                                vec![candidate]
                            };
                            for up in pack_updates {
                                if !pack_in.contains(&up) {
                                    pack_in.push(up);
                                }
                            }
                            let work_out = data_dir.join("work").join(&slug);
                            std::fs::create_dir_all(&work_out).map_err(|e| e.to_string())?;
                            let nup_dest = work_out.join("pack.nup");
                            let rep = recomp_pack(
                                &env,
                                &RecompPackOptions {
                                    inputs: pack_in,
                                    nup_out: Some(nup_dest.clone()),
                                    update_version,
                                    any_version: pack_any_version,
                                    code_only,
                                    dry_run: pack_dry_run,
                                },
                                &runner,
                            )
                            .map_err(|e| e.to_string())?;
                            if !rep.ok {
                                let detail = rep
                                    .red_lines
                                    .first()
                                    .or_else(|| rep.log_tail.last())
                                    .cloned()
                                    .unwrap_or_else(|| format!("exit code {}", rep.exit_code));
                                return Err(format!("Pack failed: {detail}"));
                            }
                            let produced = if !rep.dry_run {
                                rep.pack_path.as_ref().map(PathBuf::from).or(Some(nup_dest))
                            } else {
                                None
                            };
                            let msg = if rep.dry_run {
                                format!(
                                    "Pack dry run planned {} command(s).",
                                    rep.planned_commands.len()
                                )
                            } else {
                                format!(
                                    "Pack ready: {}",
                                    rep.pack_path.as_deref().unwrap_or("completed")
                                )
                            };
                            Ok(ActionResult::Pack {
                                msg,
                                pack_path: produced,
                                cmds: rep.planned_commands,
                            })
                        }
                        ProjectDialogKind::SmokeTest => {
                            let managed_dir = adb_install::managed_dir(&data_dir);
                            let disc = studio::discover_lab_with_adb(
                                chosen_adb.as_deref(),
                                Some(&managed_dir),
                            );
                            let target = sel_target_id
                                .as_ref()
                                .and_then(|id| disc.targets.iter().find(|t| &t.id == id && t.usable))
                                .or_else(|| disc.targets.iter().find(|t| t.usable))
                                .cloned()
                                .ok_or_else(|| {
                                    "No usable lab target connected (connect Android test app via ADB or check Devices).".to_string()
                                })?;
                            let out_dir = data_dir.join("smoke").join(&slug);
                            let rep = studio::run_lab_smoke_with_adb(
                                chosen_adb.as_deref(),
                                Some(&managed_dir),
                                &target.id,
                                &SmokeOptions {
                                    title_id: tid,
                                    aspects: vec![aspect],
                                    seconds: smoke_secs,
                                    out_dir: Some(out_dir),
                                    dry_run: smoke_dry_run,
                                },
                            )
                            .map_err(|e| e.to_string())?;
                            let msg = format!(
                                "Smoke test {}: {} run(s)",
                                if rep.ok { "passed" } else { "finished" },
                                rep.runs.len()
                            );
                            Ok(ActionResult::Smoke {
                                targets: disc.targets,
                                report: rep,
                                msg,
                            })
                        }
                    }
                })
                .await;

            let _ = entity.update(cx, |app, cx| {
                app.state.projects_ui.busy = false;
                app.end_console_stream();
                match out {
                    Ok(ActionResult::Survey(rep, notes)) => {
                        for line in notes {
                            app.state.push_activity(Fit::Ok, "survey", line);
                        }
                        let msg = format!(
                            "Survey done: {} ({} command(s), summary: {})",
                            rep.exefs_dir,
                            rep.planned_commands.len(),
                            rep.summary_json_path.as_deref().unwrap_or("ready")
                        );
                        app.state.projects_ui.survey_report = Some(rep);
                        app.state.push_activity(Fit::Ok, "survey", msg.clone());
                        app.state.set_toast(Fit::Ok, msg);
                        app.state.reload_project_tree_now();
                    }
                    Ok(ActionResult::Pack {
                        msg,
                        pack_path,
                        cmds,
                    }) => {
                        for c in cmds {
                            app.state.push_activity(Fit::Ok, "pack", c);
                        }
                        if let Some(p) = pack_path {
                            app.state.projects_ui.last_built_artifact = Some(p);
                        }
                        app.state.push_activity(Fit::Ok, "pack", msg.clone());
                        app.state.set_toast(Fit::Ok, msg);
                        app.state.reload_project_tree_now();
                    }
                    Ok(ActionResult::Smoke {
                        targets,
                        report,
                        msg,
                    }) => {
                        for r in &report.runs {
                            app.state.push_activity(
                                if r.started { Fit::Ok } else { Fit::Warn },
                                "smoke",
                                format!(
                                    "{}: {}s, fps_avg={:?}",
                                    r.aspect, r.duration_secs, r.fps_avg
                                ),
                            );
                        }
                        app.state.projects_ui.lab_targets = targets;
                        app.state.projects_ui.smoke_report = Some(report);
                        app.state.projects_ui.workspace_tab = WorkspaceTab::Lab;
                        app.state.projects_ui.release_studio_open = false;
                        app.state.push_activity(Fit::Ok, "smoke", msg.clone());
                        app.state.set_toast(Fit::Ok, msg);
                    }
                    Err(e) => {
                        app.state.push_activity(Fit::Bad, "project", e.clone());
                        app.state.set_toast(Fit::Bad, e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn render_command_palette(
        &mut self,
        p: &Palette,
        closing_t: Option<f32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entries = self.state.palette_entries();
        let selected = self
            .state
            .palette_selected
            .min(entries.len().saturating_sub(1));
        let mono = self.state.fonts.mono.clone();
        let motion_mode = self.state.settings.motion;
        let caret_on = caret_blink_visible();

        let mut list = div().flex().flex_col();
        let mut last_group: Option<PaletteGroup> = None;

        for (idx, entry) in entries.into_iter().enumerate() {
            if last_group != Some(entry.group) {
                last_group = Some(entry.group);
                list = list.child(
                    div()
                        .px_3p5()
                        .pt_2p5()
                        .pb_1()
                        .text_xs()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.ink3)
                        .child(entry.group.label()),
                );
            }

            let is_sel = idx == selected;
            let target = entry.target.clone();
            let hover_bg = if is_sel { p.sel } else { p.wash };
            let label_el = render_highlighted_label(&entry.label, &entry.match_indices, p);

            let mut row = div()
                .id(("pal-item", idx))
                .w_full()
                .h(px(36.0))
                .px_3p5()
                .bg(if is_sel {
                    p.sel
                } else {
                    gpui::transparent_black()
                })
                .flex()
                .items_center()
                .gap_2p5()
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.run_palette_target(target.clone(), cx);
                }))
                .child(icon(entry.icon, 14.0, if is_sel { p.ink } else { p.ink2 }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(label_el)
                        .when_some(entry.subtitle, |d, sub| {
                            d.child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .text_color(p.ink3)
                                    .whitespace_nowrap()
                                    .child(sub),
                            )
                        }),
                );

            if let Some(sc) = entry.shortcut {
                row = row.child(kbd_chip(sc, &mono, p));
            }
            list = list.child(row);
        }

        if last_group.is_none() {
            list = list.child(
                div()
                    .px_4()
                    .py_5()
                    .text_xs()
                    .text_color(p.ink3)
                    .child(format!(
                        "Nothing found for \"{}\"",
                        self.state.palette_query
                    )),
            );
        }

        let query_empty = self.state.palette_query.is_empty();
        let query_el = if query_empty {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .text_sm()
                .text_color(p.ink3)
                .whitespace_nowrap()
                .child(render_caret(caret_on, 16.0, p))
                .child("Search games, files, cheats or run a command")
        } else {
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .text_sm()
                .text_color(p.ink)
                .whitespace_nowrap()
                .child(self.state.palette_query.clone())
                .child(render_caret(caret_on, 16.0, p))
        };

        let card = motion::dialog_card_frame(
            div()
                .id("palette-modal-card")
                .occlude()
                .w(px(600.0))
                .max_h(px(500.0))
                .overflow_hidden()
                .rounded(px(5.0))
                .border_1()
                .border_color(p.rule2)
                .bg(p.paper)
                .flex()
                .flex_col()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .h(px(46.0))
                        .px_3p5()
                        .flex_none()
                        .border_b_1()
                        .border_color(p.rule)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2p5()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2p5()
                                .child(icon(Icon::Search, 15.0, p.ink3))
                                .child(query_el),
                        )
                        .child(
                            div()
                                .id("pal-close")
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.state.close_palette();
                                    cx.notify();
                                }))
                                .child(kbd_chip("Esc", &mono, p)),
                        ),
                )
                .child(
                    div()
                        .id("pal-scroll")
                        .max_h(px(420.0))
                        .overflow_y_scroll()
                        .py_1()
                        .child(list),
                ),
            "palette-reveal",
            closing_t,
            motion_mode,
        );

        let scrim = if p.is_dark {
            gpui::hsla(0.0, 0.0, 0.03, 0.45)
        } else {
            gpui::hsla(0.24, 0.18, 0.09, 0.18)
        };

        motion::dialog_backdrop_frame(
            div()
                .id("palette-backdrop")
                .occlude()
                .absolute()
                .inset_0()
                .bg(scrim)
                .flex()
                .items_start()
                .justify_center()
                .pt(px(64.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.state.close_palette();
                    cx.notify();
                }))
                .child(card),
            "palette-backdrop-fade",
            closing_t,
            motion_mode,
        )
    }
}

fn render_highlighted_label(label: &str, match_indices: &[usize], p: &Palette) -> Div {
    let mut row = div()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .items_center()
        .whitespace_nowrap()
        .text_sm();

    if match_indices.is_empty() {
        return row.text_color(p.ink).child(label.to_string());
    }

    let mut run = String::new();
    let mut cur_hit = false;
    for (idx, ch) in label.chars().enumerate() {
        let is_hit = match_indices.contains(&idx);
        if idx == 0 {
            cur_hit = is_hit;
        } else if is_hit != cur_hit && !run.is_empty() {
            let chunk = std::mem::take(&mut run);
            row = row.child(if cur_hit {
                div()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(p.leaf)
                    .child(chunk)
            } else {
                div().text_color(p.ink).child(chunk)
            });
            cur_hit = is_hit;
        }
        run.push(ch);
    }
    if !run.is_empty() {
        row = row.child(if cur_hit {
            div()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(p.leaf)
                .child(run)
        } else {
            div().text_color(p.ink).child(run)
        });
    }
    row
}
