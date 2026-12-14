//! Keyboard-editable single-line inputs and line-numbered code editor for GPUI.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, App, ClipboardItem, Div, ElementId, KeyDownEvent, SharedString, Stateful,
    Window,
};

use crate::theme::Palette;

const MAX_RENDERED_LINES: usize = 1500;
const PAGE_JUMP_LINES: usize = 16;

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

    if field.value.is_empty() {
        let mut inner = div()
            .flex()
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(p.ink3);
        if focused {
            inner = inner.child(div().w(px(2.0)).h(px(14.0)).bg(p.leaf));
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
            .flex()
            .items_center()
            .text_xs()
            .text_color(p.ink)
            .child(before)
            .when(focused, |d| {
                d.child(div().w(px(2.0)).h(px(14.0)).flex_none().bg(p.leaf))
            })
            .child(after),
    )
}

/// Renders a clean, edge-to-edge line-numbered code editor with visible cursor, active-line
/// highlight, subtle syntax tinting, click-to-jump lines, and `Ln / Col` status footer.
#[allow(clippy::too_many_arguments)]
pub fn render_code_editor(
    id_prefix: &'static str,
    field: &TextField,
    focused: bool,
    mono_font: &SharedString,
    lang_label: &str,
    p: &Palette,
    on_focus_line: impl Fn(usize, usize, &mut Window, &mut App) + 'static,
) -> Div {
    let cb: LineFocusCb = Rc::new(on_focus_line);
    let (cur_line, cur_col) = field.line_col();
    let raw_lines: Vec<&str> = field.value.split('\n').collect();
    let total_lines = raw_lines.len().max(1);
    let shown_lines = total_lines.min(MAX_RENDERED_LINES);
    let select_all = field.select_all && focused;

    let mut rows_col = div()
        .id((id_prefix, 0usize))
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(p.paper)
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .font_family(mono_font.clone());

    for (idx, line_str) in raw_lines.iter().take(shown_lines).enumerate() {
        let is_active = idx == cur_line;
        let line_chars: Vec<char> = line_str.chars().collect();
        let line_len = line_chars.len();
        let trimmed = line_str.trim_start();
        let is_comment = trimmed.starts_with('#') || trimmed.starts_with("//");
        let is_header = trimmed.starts_with('[') && trimmed.ends_with(']');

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

        let content_el: Div = if is_active {
            let split = cur_col.min(line_len);
            let before: String = line_chars[..split].iter().collect();
            let after: String = line_chars[split..].iter().collect();
            let caret =
                div()
                    .w(px(2.0))
                    .h(px(15.0))
                    .flex_none()
                    .bg(if focused { p.leaf } else { p.ink3 });

            let mut row_txt = div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .text_xs()
                .text_color(text_color)
                .when(is_header, |d| d.font_weight(gpui::FontWeight::SEMIBOLD));

            if line_str.is_empty() && total_lines == 1 && !field.placeholder.is_empty() && !focused
            {
                row_txt = row_txt.text_color(p.ink3).child(field.placeholder.clone());
            } else {
                row_txt = row_txt.child(before).child(caret).child(after);
            }
            row_txt
        } else {
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_xs()
                .text_color(text_color)
                .when(is_header, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                .child(if line_str.is_empty() {
                    " ".to_string()
                } else {
                    (*line_str).to_string()
                })
        };

        let cb_line = Rc::clone(&cb);
        let row = div()
            .id((id_prefix, idx + 1))
            .w_full()
            .h(px(22.0))
            .flex_none()
            .bg(row_bg)
            .flex()
            .items_center()
            .cursor_text()
            .on_click(move |_, window, cx| cb_line(idx, line_len, window, cx))
            .child(
                div()
                    .w(px(46.0))
                    .h_full()
                    .flex_none()
                    .pr_2p5()
                    .bg(gutter_bg)
                    .border_r_1()
                    .border_color(p.rule)
                    .flex()
                    .items_center()
                    .justify_end()
                    .text_xs()
                    .when(is_active, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                    .text_color(gutter_ink)
                    .child(format!("{}", idx + 1)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px_3()
                    .flex()
                    .items_center()
                    .child(content_el),
            );

        rows_col = rows_col.child(row);
    }

    if total_lines > shown_lines {
        rows_col = rows_col.child(
            div()
                .px_4()
                .py_2()
                .bg(p.warn_bg)
                .border_t_1()
                .border_color(p.warn_line)
                .text_xs()
                .text_color(p.warn)
                .child(format!(
                    "Showing first {shown_lines} of {total_lines} lines in editor view."
                )),
        );
    }

    let tail_line = total_lines.saturating_sub(1);
    let tail_col = raw_lines.last().map_or(0, |l| l.chars().count());
    let cb_tail = Rc::clone(&cb);
    rows_col = rows_col.child(
        div()
            .id((id_prefix, shown_lines + 10))
            .flex_1()
            .min_h(px(36.0))
            .w_full()
            .cursor_text()
            .on_click(move |_, window, cx| cb_tail(tail_line, tail_col, window, cx)),
    );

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
        .child(rows_col)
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
}
