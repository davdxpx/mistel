//! Keyboard-editable single-line inputs and line-numbered code editor for GPUI.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    div, prelude::*, px, App, ClipboardItem, Div, ElementId, KeyDownEvent, MouseButton,
    MouseDownEvent, ScrollHandle, SharedString, Stateful, Window,
};

use crate::theme::Palette;

const MAX_RENDERED_LINES: usize = 1500;
const PAGE_JUMP_LINES: usize = 16;

static CARET_BLINK_VISIBLE: AtomicBool = AtomicBool::new(true);

pub fn set_caret_blink_visible(visible: bool) {
    CARET_BLINK_VISIBLE.store(visible, Ordering::Relaxed);
}

pub fn caret_blink_visible() -> bool {
    CARET_BLINK_VISIBLE.load(Ordering::Relaxed)
}

/// Zero-width caret anchor so blinking never shifts text or opens a 2px gap between glyphs.
pub fn render_caret(visible: bool, height_px: f32, p: &Palette) -> Div {
    div()
        .w(px(0.0))
        .h(px(height_px))
        .flex_none()
        .relative()
        .child(
            div()
                .absolute()
                .top_0()
                .left(px(-0.5))
                .w(px(2.0))
                .h(px(height_px))
                .bg(if visible {
                    p.leaf
                } else {
                    gpui::transparent_black()
                }),
        )
}

pub fn expand_tabs(s: &str) -> String {
    if !s.contains('\t') {
        s.to_string()
    } else {
        s.replace('\t', "    ")
    }
}

fn expand_tabs_chars(chars: &[char]) -> String {
    let mut out = String::with_capacity(chars.len());
    for &c in chars {
        if c == '\t' {
            out.push_str("    ");
        } else {
            out.push(c);
        }
    }
    out
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Outcome of handling a key event inside [`TextField`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyOutcome {
    None,
    CursorMoved,
    TextChanged,
}

/// Mutable text buffer with char-indexed cursor and optional masking.
#[derive(Debug, Clone, Default)]
pub struct TextField {
    pub value: String,
    pub cursor: usize,
    pub preferred_col: Option<usize>,
    pub select_all: bool,
    pub placeholder: String,
    pub secret: bool,
    pub multiline: bool,
}

impl TextField {
    pub fn new(placeholder: impl Into<String>) -> Self {
        Self {
            value: String::new(),
            cursor: 0,
            preferred_col: None,
            select_all: false,
            placeholder: placeholder.into(),
            secret: false,
            multiline: false,
        }
    }

    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.set_value(value);
        self
    }

    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    pub fn multiline(mut self) -> Self {
        self.multiline = true;
        self
    }

    pub fn set_value(&mut self, value: impl Into<String>) {
        self.value = value.into();
        self.cursor = self.value.chars().count();
        self.preferred_col = None;
        self.select_all = false;
    }

    fn char_len(&self) -> usize {
        self.value.chars().count()
    }

    fn byte_index(&self, char_idx: usize) -> usize {
        self.value
            .char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(self.value.len())
    }

    /// Total number of logical lines in `value` (at least 1).
    pub fn line_count(&self) -> usize {
        self.value.split('\n').count().max(1)
    }

    /// Returns 0-based `(line, col)` for the current `cursor` position.
    pub fn line_col(&self) -> (usize, usize) {
        let mut line = 0usize;
        let mut col = 0usize;
        let clamped = self.cursor.min(self.char_len());
        for ch in self.value.chars().take(clamped) {
            if ch == '\n' {
                line += 1;
                col = 0;
            } else {
                col += 1;
            }
        }
        (line, col)
    }

    /// Moves `cursor` to 0-based `(target_line, target_col)`, clamping to valid bounds.
    pub fn set_line_col(&mut self, target_line: usize, target_col: usize) {
        let lines: Vec<&str> = self.value.split('\n').collect();
        if lines.is_empty() {
            self.cursor = 0;
            self.select_all = false;
            return;
        }
        let line_idx = target_line.min(lines.len() - 1);
        let mut offset = 0usize;
        for l in &lines[..line_idx] {
            offset += l.chars().count() + 1;
        }
        let line_len = lines[line_idx].chars().count();
        self.cursor = offset + target_col.min(line_len);
        self.select_all = false;
    }

    fn line_start_end_chars(&self, target_line: usize) -> (usize, usize) {
        let lines: Vec<&str> = self.value.split('\n').collect();
        let line_idx = target_line.min(lines.len().saturating_sub(1));
        let mut start = 0usize;
        for l in &lines[..line_idx] {
            start += l.chars().count() + 1;
        }
        let end = start + lines.get(line_idx).map_or(0, |l| l.chars().count());
        (start, end)
    }

    pub fn insert_str(&mut self, text: &str) {
        if self.select_all {
            self.value.clear();
            self.cursor = 0;
            self.select_all = false;
        }
        let filtered: String = if self.multiline {
            text.replace("\r\n", "\n")
        } else {
            text.chars().filter(|c| *c != '\r' && *c != '\n').collect()
        };
        let b = self.byte_index(self.cursor);
        self.value.insert_str(b, &filtered);
        self.cursor += filtered.chars().count();
        self.preferred_col = None;
    }

    pub fn move_word_left(&mut self) {
        self.select_all = false;
        self.preferred_col = None;
        if self.cursor == 0 {
            return;
        }
        let chars: Vec<char> = self.value.chars().collect();
        let mut idx = self.cursor.min(chars.len());
        while idx > 0 && !is_word_char(chars[idx - 1]) {
            idx -= 1;
        }
        while idx > 0 && is_word_char(chars[idx - 1]) {
            idx -= 1;
        }
        self.cursor = idx;
    }

    pub fn move_word_right(&mut self) {
        self.select_all = false;
        self.preferred_col = None;
        let chars: Vec<char> = self.value.chars().collect();
        let len = chars.len();
        let mut idx = self.cursor.min(len);
        while idx < len && is_word_char(chars[idx]) {
            idx += 1;
        }
        while idx < len && !is_word_char(chars[idx]) {
            idx += 1;
        }
        self.cursor = idx;
    }

    /// Handles a key event and reports whether cursor moved or text mutated.
    pub fn handle_key_edit(&mut self, event: &KeyDownEvent, cx: &mut App) -> KeyOutcome {
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;

        if ctrl {
            if key.eq_ignore_ascii_case("a") {
                self.select_all = !self.value.is_empty();
                self.cursor = self.char_len();
                self.preferred_col = None;
                return KeyOutcome::CursorMoved;
            }
            if key.eq_ignore_ascii_case("c") {
                if !self.secret && !self.value.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.value.clone()));
                }
                return KeyOutcome::None;
            }
            if key.eq_ignore_ascii_case("x") {
                if !self.secret && !self.value.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.value.clone()));
                    self.value.clear();
                    self.cursor = 0;
                    self.preferred_col = None;
                    self.select_all = false;
                    return KeyOutcome::TextChanged;
                }
                return KeyOutcome::None;
            }
            if key.eq_ignore_ascii_case("v") {
                if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.insert_str(&clip);
                    return KeyOutcome::TextChanged;
                }
                return KeyOutcome::None;
            }
            if key == "left" {
                self.move_word_left();
                return KeyOutcome::CursorMoved;
            }
            if key == "right" {
                self.move_word_right();
                return KeyOutcome::CursorMoved;
            }
            if key == "home" {
                self.select_all = false;
                self.cursor = 0;
                self.preferred_col = None;
                return KeyOutcome::CursorMoved;
            }
            if key == "end" {
                self.select_all = false;
                self.cursor = self.char_len();
                self.preferred_col = None;
                return KeyOutcome::CursorMoved;
            }
            return KeyOutcome::None;
        }

        match key {
            "backspace" => {
                self.preferred_col = None;
                if self.select_all {
                    self.value.clear();
                    self.cursor = 0;
                    self.select_all = false;
                    return KeyOutcome::TextChanged;
                }
                if self.cursor > 0 {
                    let end = self.byte_index(self.cursor);
                    let start = self.byte_index(self.cursor - 1);
                    self.value.replace_range(start..end, "");
                    self.cursor -= 1;
                    return KeyOutcome::TextChanged;
                }
                KeyOutcome::None
            }
            "delete" => {
                self.preferred_col = None;
                if self.select_all {
                    self.value.clear();
                    self.cursor = 0;
                    self.select_all = false;
                    return KeyOutcome::TextChanged;
                }
                let len = self.char_len();
                if self.cursor < len {
                    let start = self.byte_index(self.cursor);
                    let end = self.byte_index(self.cursor + 1);
                    self.value.replace_range(start..end, "");
                    return KeyOutcome::TextChanged;
                }
                KeyOutcome::None
            }
            "left" => {
                self.select_all = false;
                self.preferred_col = None;
                if self.cursor > 0 {
                    self.cursor -= 1;
                }
                KeyOutcome::CursorMoved
            }
            "right" => {
                self.select_all = false;
                self.preferred_col = None;
                let len = self.char_len();
                if self.cursor < len {
                    self.cursor += 1;
                }
                KeyOutcome::CursorMoved
            }
            "up" if self.multiline => {
                let (line, col) = self.line_col();
                let target_col = self.preferred_col.unwrap_or(col);
                self.preferred_col = Some(target_col);
                if line > 0 {
                    self.set_line_col(line - 1, target_col);
                } else {
                    self.cursor = 0;
                    self.select_all = false;
                }
                KeyOutcome::CursorMoved
            }
            "down" if self.multiline => {
                let (line, col) = self.line_col();
                let target_col = self.preferred_col.unwrap_or(col);
                self.preferred_col = Some(target_col);
                let total = self.line_count();
                if line + 1 < total {
                    self.set_line_col(line + 1, target_col);
                } else {
                    self.cursor = self.char_len();
                    self.select_all = false;
                }
                KeyOutcome::CursorMoved
            }
            "pageup" if self.multiline => {
                let (line, col) = self.line_col();
                let target_col = self.preferred_col.unwrap_or(col);
                self.preferred_col = Some(target_col);
                self.set_line_col(line.saturating_sub(PAGE_JUMP_LINES), target_col);
                KeyOutcome::CursorMoved
            }
            "pagedown" if self.multiline => {
                let (line, col) = self.line_col();
                let target_col = self.preferred_col.unwrap_or(col);
                self.preferred_col = Some(target_col);
                self.set_line_col(
                    (line + PAGE_JUMP_LINES).min(self.line_count().saturating_sub(1)),
                    target_col,
                );
                KeyOutcome::CursorMoved
            }
            "home" => {
                self.select_all = false;
                self.preferred_col = None;
                if self.multiline {
                    let (line, _) = self.line_col();
                    let (start, _) = self.line_start_end_chars(line);
                    self.cursor = start;
                } else {
                    self.cursor = 0;
                }
                KeyOutcome::CursorMoved
            }
            "end" => {
                self.select_all = false;
                self.preferred_col = None;
                if self.multiline {
                    let (line, _) = self.line_col();
                    let (_, end) = self.line_start_end_chars(line);
                    self.cursor = end;
                } else {
                    self.cursor = self.char_len();
                }
                KeyOutcome::CursorMoved
            }
            "enter" => {
                if self.multiline {
                    self.insert_str("\n");
                    return KeyOutcome::TextChanged;
                }
                KeyOutcome::None
            }
            "tab" => {
                if self.multiline {
                    self.insert_str("  ");
                    return KeyOutcome::TextChanged;
                }
                KeyOutcome::None
            }
            _ => {
                if let Some(ch) = &event.keystroke.key_char {
                    if !ch.chars().any(char::is_control) {
                        self.insert_str(ch);
                        return KeyOutcome::TextChanged;
                    }
                }
                KeyOutcome::None
            }
        }
    }
}

type LineFocusCb = Rc<dyn Fn(usize, usize, &mut Window, &mut App)>;
type ScrollNotifyCb = Rc<dyn Fn(&mut App)>;
type StartScrollDragCb = Rc<dyn Fn(f32, f32, f32, f32, &mut Window, &mut App)>;

/// Computes `(thumb_offset, thumb_len, travel)` along one axis, or `None` if no overflow.
pub fn scrollbar_thumb_metrics(
    view_len: f32,
    max_offset: f32,
    scroll_pos: f32,
    track_pad: f32,
    min_thumb: f32,
) -> Option<(f32, f32, f32)> {
    if max_offset <= 0.5 || view_len <= 1.0 {
        return None;
    }
    let content_len = view_len + max_offset;
    let track_len = (view_len - track_pad * 2.0).max(min_thumb);
    let thumb_len = ((view_len / content_len) * track_len).clamp(min_thumb, track_len);
    let travel = (track_len - thumb_len).max(0.0);
    let clamped_pos = scroll_pos.clamp(0.0, max_offset);
    let thumb_offset = if max_offset > 0.0 {
        (clamped_pos / max_offset) * travel
    } else {
        0.0
    };
    Some((thumb_offset, thumb_len, travel))
}

/// Scrolls `vscroll` vertically just enough to keep `line` visible inside the viewport.
pub fn ensure_line_visible(vscroll: &ScrollHandle, line: usize, row_height: f32) {
    let view_h = f32::from(vscroll.bounds().size.height);
    let max_y = f32::from(vscroll.max_offset().y).max(0.0);
    if view_h <= row_height || max_y <= 0.5 {
        return;
    }
    let line_top = (line as f32) * row_height;
    let line_bot = line_top + row_height;
    let cur = vscroll.offset();
    let scroll_y = (-f32::from(cur.y)).clamp(0.0, max_y);
    if line_top < scroll_y {
        vscroll.set_offset(gpui::point(cur.x, px(-line_top.clamp(0.0, max_y))));
    } else if line_bot > scroll_y + view_h {
        vscroll.set_offset(gpui::point(
            cur.x,
            px(-(line_bot - view_h).clamp(0.0, max_y)),
        ));
    }
}

/// Renders an editorial `.fld` single-line text field with subtle leaf focus accent and caret.
#[allow(clippy::too_many_arguments)]
pub fn render_text_field(
    id: impl Into<ElementId>,
    field: &TextField,
    focused: bool,
    mono_font: Option<&SharedString>,
    height_px: Option<f32>,
    p: &Palette,
    on_focus: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let display = if field.value.is_empty() {
        String::new()
    } else if field.secret {
        "*".repeat(field.value.chars().count())
    } else {
        field.value.clone()
    };

    let border = if focused { p.leaf } else { p.rule2 };
    let bg = if field.select_all && focused {
        p.sel
    } else {
        p.paper
    };

    let mut box_div = div()
        .id(id)
        .w_full()
        .min_w_0()
        .rounded(px(5.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .px_2p5()
        .py_1p5()
        .flex()
        .items_center()
        .cursor_text()
        .on_click(move |_, window, cx| on_focus(window, cx));

    if let Some(h) = height_px {
        box_div = box_div.h(px(h));
    } else if field.multiline {
        box_div = box_div.min_h(px(96.0)).items_start();
    } else {
        box_div = box_div.h(px(30.0));
    }

    if let Some(font) = mono_font {
        box_div = box_div.font_family(font.clone());
    }

    let caret_on = focused && caret_blink_visible();

    if field.value.is_empty() {
        let mut inner = div()
            .flex()
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(p.ink3)
            .whitespace_nowrap();
        if focused {
            inner = inner.child(render_caret(caret_on, 14.0, p));
        }
        inner = inner.child(field.placeholder.clone());
        return box_div.child(inner);
    }

    if field.multiline {
        return box_div.child(div().w_full().text_xs().text_color(p.ink).child(display));
    }

    let chars: Vec<char> = display.chars().collect();
    let split = field.cursor.min(chars.len());
    let before: String = chars[..split].iter().collect();
    let after: String = chars[split..].iter().collect();

    box_div.child(
        div()
            .w_full()
            .overflow_hidden()
            .whitespace_nowrap()
            .flex()
            .items_center()
            .text_xs()
            .text_color(p.ink)
            .when(!before.is_empty(), |d| d.child(before))
            .when(focused, |d| d.child(render_caret(caret_on, 14.0, p)))
            .when(!after.is_empty(), |d| d.child(after)),
    )
}

/// Renders a clean, edge-to-edge line-numbered code editor with pinned gutter, horizontal
/// scroll for long non-wrapping lines, interactive vertical/horizontal scrollbars,
/// blinking caret, active-line highlight, and `Ln / Col` bar.
#[allow(clippy::too_many_arguments)]
pub fn render_code_editor(
    id_prefix: &'static str,
    field: &TextField,
    focused: bool,
    mono_font: &SharedString,
    lang_label: &str,
    p: &Palette,
    vscroll: &ScrollHandle,
    hscroll: &ScrollHandle,
    dragging_v: bool,
    dragging_h: bool,
    on_focus_line: impl Fn(usize, usize, &mut Window, &mut App) + 'static,
    on_scroll_notify: impl Fn(&mut App) + 'static,
    on_start_vdrag: impl Fn(f32, f32, f32, f32, &mut Window, &mut App) + 'static,
    on_start_hdrag: impl Fn(f32, f32, f32, f32, &mut Window, &mut App) + 'static,
) -> Div {
    let cb: LineFocusCb = Rc::new(on_focus_line);
    let notify_cb: ScrollNotifyCb = Rc::new(on_scroll_notify);
    let start_vdrag: StartScrollDragCb = Rc::new(on_start_vdrag);
    let start_hdrag: StartScrollDragCb = Rc::new(on_start_hdrag);
    let (cur_line, cur_col) = field.line_col();
    let raw_lines: Vec<&str> = field.value.split('\n').collect();
    let total_lines = raw_lines.len().max(1);
    let shown_lines = total_lines.min(MAX_RENDERED_LINES);
    let select_all = field.select_all && focused;
    let caret_on = focused && caret_blink_visible();
    let is_markdown = lang_label == "Markdown";

    let mut gutter_col = div()
        .w(px(50.0))
        .flex_none()
        .bg(p.wash)
        .border_r_1()
        .border_color(p.rule)
        .flex()
        .flex_col();

    let mut code_inner = div().min_w_full().flex_none().flex().flex_col().bg(p.paper);

    for (idx, line_str) in raw_lines.iter().take(shown_lines).enumerate() {
        let is_active = idx == cur_line;
        let line_chars: Vec<char> = line_str.chars().collect();
        let line_len = line_chars.len();
        let trimmed = line_str.trim_start();
        let is_md_heading = is_markdown && trimmed.starts_with('#');
        let is_comment = (!is_markdown && trimmed.starts_with('#'))
            || trimmed.starts_with("//")
            || trimmed.starts_with("<!--");
        let is_header = is_md_heading || (trimmed.starts_with('[') && trimmed.ends_with(']'));

        let text_color = if is_comment {
            p.ink3
        } else if is_header {
            p.leaf
        } else {
            p.ink
        };
        let row_bg = if select_all || (is_active && focused) {
            p.sel
        } else if is_active {
            p.wash
        } else {
            p.paper
        };
        let gutter_bg = if is_active { p.sel } else { p.wash };
        let gutter_ink = if is_active { p.ink } else { p.ink3 };

        let cb_gutter = Rc::clone(&cb);
        gutter_col = gutter_col.child(
            div()
                .id((id_prefix, 500_000usize + idx))
                .w_full()
                .h(px(22.0))
                .flex_none()
                .pr_2p5()
                .bg(gutter_bg)
                .flex()
                .items_center()
                .justify_end()
                .text_xs()
                .when(is_active, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                .text_color(gutter_ink)
                .cursor_pointer()
                .on_click(move |_, window, cx| cb_gutter(idx, line_len, window, cx))
                .child(format!("{}", idx + 1)),
        );

        let cb_line = Rc::clone(&cb);
        let mut code_row = div()
            .id((id_prefix, idx + 1))
            .w_full()
            .h(px(22.0))
            .flex_none()
            .px_3()
            .bg(row_bg)
            .flex()
            .items_center()
            .whitespace_nowrap()
            .text_xs()
            .text_color(text_color)
            .when(is_header, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
            .cursor_text()
            .on_click(move |_, window, cx| cb_line(idx, line_len, window, cx));

        if is_active {
            let split = cur_col.min(line_len);
            let before = expand_tabs_chars(&line_chars[..split]);
            let after = expand_tabs_chars(&line_chars[split..]);
            if line_str.is_empty() && total_lines == 1 && !field.placeholder.is_empty() && !focused
            {
                code_row = code_row.text_color(p.ink3).child(field.placeholder.clone());
            } else {
                if !before.is_empty() {
                    code_row = code_row.child(div().whitespace_nowrap().child(before));
                }
                if focused {
                    code_row = code_row.child(render_caret(caret_on, 15.0, p));
                }
                if !after.is_empty() {
                    code_row = code_row.child(div().whitespace_nowrap().child(after));
                }
            }
        } else {
            let display_line = if line_str.is_empty() {
                " ".to_string()
            } else {
                expand_tabs(line_str)
            };
            code_row = code_row.child(display_line);
        }

        code_inner = code_inner.child(code_row);
    }

    let tail_line = total_lines.saturating_sub(1);
    let tail_col = raw_lines.last().map_or(0, |l| l.chars().count());
    let cb_tail = Rc::clone(&cb);
    gutter_col = gutter_col.child(div().flex_1().min_h(px(36.0)).w_full().bg(p.wash));
    code_inner = code_inner.child(
        div()
            .id((id_prefix, shown_lines + 10))
            .flex_1()
            .min_h(px(36.0))
            .w_full()
            .cursor_text()
            .on_click(move |_, window, cx| cb_tail(tail_line, tail_col, window, cx)),
    );

    let notify_wheel_v = Rc::clone(&notify_cb);
    let notify_wheel_h = Rc::clone(&notify_cb);
    let rows_scroll = div()
        .id((id_prefix, 0usize))
        .flex_1()
        .min_h_0()
        .min_w_0()
        .h_full()
        .bg(p.paper)
        .overflow_y_scroll()
        .track_scroll(vscroll)
        .on_scroll(move |_, _, cx| notify_wheel_v(cx))
        .font_family(mono_font.clone())
        .child(
            div()
                .w_full()
                .min_h_full()
                .flex()
                .flex_row()
                .items_stretch()
                .child(gutter_col)
                .child(
                    div()
                        .id((id_prefix, 900_000usize))
                        .flex_1()
                        .min_w_0()
                        .overflow_x_scroll()
                        .track_scroll(hscroll)
                        .on_scroll(move |_, _, cx| notify_wheel_h(cx))
                        .flex()
                        .flex_row()
                        .child(code_inner),
                ),
        );

    let v_bounds = vscroll.bounds();
    let view_h = f32::from(v_bounds.size.height);
    let max_y = f32::from(vscroll.max_offset().y).max(0.0);
    let scroll_y = (-f32::from(vscroll.offset().y)).clamp(0.0, max_y);

    let mut v_rail = div()
        .id((id_prefix, 910_000usize))
        .w(px(12.0))
        .h_full()
        .flex_none()
        .bg(p.wash)
        .border_l_1()
        .border_color(p.rule)
        .relative();

    if let Some((thumb_top, thumb_h, travel)) =
        scrollbar_thumb_metrics(view_h, max_y, scroll_y, 3.0, 28.0)
    {
        let vs_track = vscroll.clone();
        let drag_track = Rc::clone(&start_vdrag);
        let vs_thumb = vscroll.clone();
        let drag_thumb = Rc::clone(&start_vdrag);
        let thumb_bg = if dragging_v { p.leaf } else { p.rule2 };
        let thumb_hover = if dragging_v { p.leaf } else { p.ink3 };

        v_rail = v_rail
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                let rel_y =
                    (f32::from(ev.position.y) - f32::from(v_bounds.top()) - 3.0 - thumb_h * 0.5)
                        .clamp(0.0, travel);
                let next_y = if travel > 0.0 {
                    (rel_y / travel) * max_y
                } else {
                    0.0
                };
                let cur = vs_track.offset();
                vs_track.set_offset(gpui::point(cur.x, px(-next_y)));
                drag_track(f32::from(ev.position.y), next_y, max_y, travel, window, cx);
            })
            .child(
                div()
                    .id((id_prefix, 910_001usize))
                    .absolute()
                    .left(px(3.0))
                    .top(px(3.0 + thumb_top))
                    .w(px(6.0))
                    .h(px(thumb_h))
                    .rounded(px(3.0))
                    .bg(thumb_bg)
                    .hover(move |s| s.bg(thumb_hover))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        let cur_y = (-f32::from(vs_thumb.offset().y)).clamp(0.0, max_y);
                        drag_thumb(f32::from(ev.position.y), cur_y, max_y, travel, window, cx);
                    }),
            );
    }

    let editor_body = div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_row()
        .child(rows_scroll)
        .child(v_rail);

    let h_bounds = hscroll.bounds();
    let view_w = f32::from(h_bounds.size.width);
    let max_x = f32::from(hscroll.max_offset().x).max(0.0);
    let scroll_x = (-f32::from(hscroll.offset().x)).clamp(0.0, max_x);
    let h_bar = scrollbar_thumb_metrics(view_w, max_x, scroll_x, 3.0, 32.0).map(
        |(thumb_left, thumb_w, travel)| {
            let hs_track = hscroll.clone();
            let drag_track = Rc::clone(&start_hdrag);
            let hs_thumb = hscroll.clone();
            let drag_thumb = Rc::clone(&start_hdrag);
            let thumb_bg = if dragging_h { p.leaf } else { p.rule2 };
            let thumb_hover = if dragging_h { p.leaf } else { p.ink3 };

            div()
                .w_full()
                .h(px(10.0))
                .flex_none()
                .bg(p.wash)
                .border_t_1()
                .border_color(p.rule)
                .flex()
                .flex_row()
                .child(
                    div()
                        .w(px(50.0))
                        .h_full()
                        .flex_none()
                        .bg(p.wash)
                        .border_r_1()
                        .border_color(p.rule),
                )
                .child(
                    div()
                        .id((id_prefix, 920_000usize))
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .relative()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                            let rel_x = (f32::from(ev.position.x)
                                - f32::from(h_bounds.left())
                                - 3.0
                                - thumb_w * 0.5)
                                .clamp(0.0, travel);
                            let next_x = if travel > 0.0 {
                                (rel_x / travel) * max_x
                            } else {
                                0.0
                            };
                            let cur = hs_track.offset();
                            hs_track.set_offset(gpui::point(px(-next_x), cur.y));
                            drag_track(f32::from(ev.position.x), next_x, max_x, travel, window, cx);
                        })
                        .child(
                            div()
                                .id((id_prefix, 920_001usize))
                                .absolute()
                                .top(px(2.0))
                                .left(px(3.0 + thumb_left))
                                .h(px(6.0))
                                .w(px(thumb_w))
                                .rounded(px(3.0))
                                .bg(thumb_bg)
                                .hover(move |s| s.bg(thumb_hover))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    move |ev: &MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        let cur_x =
                                            (-f32::from(hs_thumb.offset().x)).clamp(0.0, max_x);
                                        drag_thumb(
                                            f32::from(ev.position.x),
                                            cur_x,
                                            max_x,
                                            travel,
                                            window,
                                            cx,
                                        );
                                    },
                                ),
                        ),
                )
                .child(
                    div()
                        .w(px(12.0))
                        .h_full()
                        .flex_none()
                        .bg(p.wash)
                        .border_l_1()
                        .border_color(p.rule),
                )
        },
    );

    let trunc_banner = if total_lines > shown_lines {
        Some(
            div()
                .w_full()
                .flex_none()
                .px_4()
                .py_1p5()
                .bg(p.warn_bg)
                .border_t_1()
                .border_color(p.warn_line)
                .font_family(mono_font.clone())
                .text_xs()
                .text_color(p.warn)
                .child(format!(
                    "Showing first {shown_lines} of {total_lines} lines in editor view."
                )),
        )
    } else {
        None
    };

    let status_bar = div()
        .h(px(24.0))
        .w_full()
        .flex_none()
        .px_3()
        .bg(p.wash)
        .border_t_1()
        .border_color(p.rule)
        .font_family(mono_font.clone())
        .text_xs()
        .text_color(p.ink3)
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .text_color(if focused { p.ink } else { p.ink2 })
                        .child(format!("Ln {}, Col {}", cur_line + 1, cur_col + 1)),
                )
                .child(if focused {
                    "Editing"
                } else {
                    "Click line to edit"
                }),
        )
        .child(format!("{lang_label} | UTF-8 | LF"));

    div()
        .size_full()
        .min_h_0()
        .flex()
        .flex_col()
        .bg(p.paper)
        .child(editor_body)
        .when_some(h_bar, |d, hb| d.child(hb))
        .when_some(trunc_banner, |d, b| d.child(b))
        .child(status_bar)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_at_cursor_and_utf8_boundaries() {
        let mut f = TextField::new("path");
        f.insert_str("hello world");
        assert_eq!(f.value, "hello world");
        assert_eq!(f.cursor, 11);

        f.cursor = 5;
        f.insert_str(",");
        assert_eq!(f.value, "hello, world");
        assert_eq!(f.cursor, 6);

        f.set_value("a-b");
        assert_eq!(f.cursor, 3);
    }

    #[test]
    fn single_line_strips_newlines() {
        let mut f = TextField::new("single");
        f.insert_str("abc\r\ndef");
        assert_eq!(f.value, "abcdef");

        let mut ml = TextField::new("multi").multiline();
        ml.insert_str("line1\r\nline2");
        assert_eq!(ml.value, "line1\nline2");
    }

    #[test]
    fn multiline_line_col_and_set_line_col_clamp_correctly() {
        let mut ml = TextField::new("code").multiline();
        ml.set_value("alpha\nbeta\ngamma");
        assert_eq!(ml.line_count(), 3);
        assert_eq!(ml.line_col(), (2, 5));

        ml.set_line_col(1, 2);
        assert_eq!(ml.line_col(), (1, 2));
        ml.set_line_col(0, 99);
        assert_eq!(ml.line_col(), (0, 5));
        ml.set_line_col(9, 1);
        assert_eq!(ml.line_col(), (2, 1));
    }

    #[test]
    fn expand_tabs_and_word_jumps_work() {
        assert_eq!(expand_tabs("a\tb\tc"), "a    b    c");
        let mut f = TextField::new("words").with_value("alpha beta_1 gamma");
        assert_eq!(f.cursor, 18);
        f.move_word_left();
        assert_eq!(f.cursor, 13);
        f.move_word_left();
        assert_eq!(f.cursor, 6);
        f.move_word_right();
        assert_eq!(f.cursor, 13);
    }

    #[test]
    fn scrollbar_thumb_metrics_computes_bounds_and_clamps() {
        assert!(scrollbar_thumb_metrics(400.0, 0.0, 0.0, 3.0, 28.0).is_none());
        assert!(scrollbar_thumb_metrics(0.0, 200.0, 0.0, 3.0, 28.0).is_none());

        let (top0, h0, tr0) = scrollbar_thumb_metrics(400.0, 400.0, 0.0, 3.0, 28.0).unwrap();
        assert_eq!(top0, 0.0);
        assert!((h0 - 197.0).abs() < 0.01);
        assert!((tr0 - 197.0).abs() < 0.01);

        let (mid, _, _) = scrollbar_thumb_metrics(400.0, 400.0, 200.0, 3.0, 28.0).unwrap();
        assert!((mid - tr0 * 0.5).abs() < 0.01);

        let (bot, h_min, tr_min) =
            scrollbar_thumb_metrics(200.0, 10_000.0, 12_000.0, 3.0, 28.0).unwrap();
        assert_eq!(h_min, 28.0);
        assert!((bot - tr_min).abs() < 0.01);
    }
}
