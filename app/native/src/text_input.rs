//! Keyboard-editable single-line and multi-line text inputs for GPUI.

use gpui::{
    div, prelude::*, px, App, ClipboardItem, Div, ElementId, KeyDownEvent, SharedString, Stateful,
    Window,
};

use crate::theme::Palette;

/// Mutable text buffer with char-indexed cursor and optional masking.
#[derive(Debug, Clone, Default)]
pub struct TextField {
    pub value: String,
    pub cursor: usize,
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
    }

    /// Handles a key down event. Returns `true` if the field state changed and needs redraw.
    pub fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut App) -> bool {
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;

        if ctrl {
            if key.eq_ignore_ascii_case("a") {
                self.select_all = !self.value.is_empty();
                self.cursor = self.char_len();
                return true;
            }
            if key.eq_ignore_ascii_case("c") {
                if !self.secret && !self.value.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.value.clone()));
                }
                return false;
            }
            if key.eq_ignore_ascii_case("x") {
                if !self.secret && !self.value.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.value.clone()));
                    self.value.clear();
                    self.cursor = 0;
                    self.select_all = false;
                    return true;
                }
                return false;
            }
            if key.eq_ignore_ascii_case("v") {
                if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.insert_str(&clip);
                    return true;
                }
                return false;
            }
            return false;
        }

        match key {
            "backspace" => {
                if self.select_all {
                    self.value.clear();
                    self.cursor = 0;
                    self.select_all = false;
                    return true;
                }
                if self.cursor > 0 {
                    let end = self.byte_index(self.cursor);
                    let start = self.byte_index(self.cursor - 1);
                    self.value.replace_range(start..end, "");
                    self.cursor -= 1;
                    return true;
                }
                false
            }
            "delete" => {
                if self.select_all {
                    self.value.clear();
                    self.cursor = 0;
                    self.select_all = false;
                    return true;
                }
                let len = self.char_len();
                if self.cursor < len {
                    let start = self.byte_index(self.cursor);
                    let end = self.byte_index(self.cursor + 1);
                    self.value.replace_range(start..end, "");
                    return true;
                }
                false
            }
            "left" => {
                self.select_all = false;
                if self.cursor > 0 {
                    self.cursor -= 1;
                }
                true
            }
            "right" => {
                self.select_all = false;
                let len = self.char_len();
                if self.cursor < len {
                    self.cursor += 1;
                }
                true
            }
            "home" => {
                self.select_all = false;
                self.cursor = 0;
                true
            }
            "end" => {
                self.select_all = false;
                self.cursor = self.char_len();
                true
            }
            "enter" => {
                if self.multiline {
                    self.insert_str("\n");
                    return true;
                }
                false
            }
            "tab" => {
                if self.multiline {
                    self.insert_str("  ");
                    return true;
                }
                false
            }
            _ => {
                if let Some(ch) = &event.keystroke.key_char {
                    if !ch.chars().any(char::is_control) {
                        self.insert_str(ch);
                        return true;
                    }
                }
                false
            }
        }
    }
}

/// Renders an editorial `.fld` text field (1px rule border, 5px corners, crisp caret).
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

    let border = if focused { p.ink } else { p.rule2 };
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
            inner = inner.child(div().w(px(1.5)).h(px(14.0)).bg(p.ink));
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
                d.child(div().w(px(1.5)).h(px(14.0)).flex_none().bg(p.ink))
            })
            .child(after),
    )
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
}
