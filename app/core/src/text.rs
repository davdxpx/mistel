//! Small changes to the text of a TOML file that keep everything else as it is, and the few bits of Python's text
//! forms that messages need.

use mncf::write::{key, string};

/// (index, line, whether it starts outside a multi-line string) for each line of a TOML text.
pub fn lines(text: &str) -> Vec<(usize, &str, bool)> {
    let mut out = Vec::new();
    let mut inside: Option<&str> = None;
    for (i, line) in text.split('\n').enumerate() {
        out.push((i, line, inside.is_none()));
        let c: Vec<char> = line.chars().collect();
        let starts = |j: usize, s: &str| s.chars().enumerate().all(|(k, ch)| c.get(j + k) == Some(&ch));
        let mut j = 0;
        while j < c.len() {
            match inside {
                None => {
                    if c[j] == '#' {
                        break;
                    }
                    if starts(j, "\"\"\"") || starts(j, "'''") {
                        inside = Some(if c[j] == '"' { "\"\"\"" } else { "'''" });
                        j += 3;
                        continue;
                    }
                    if c[j] == '"' || c[j] == '\'' {
                        let q = c[j];
                        j += 1;
                        while j < c.len() && c[j] != q {
                            j += if q == '"' && c[j] == '\\' { 2 } else { 1 };
                        }
                    }
                }
                Some(q) => {
                    if starts(j, q) && !(q == "\"\"\"" && j > 0 && c[j - 1] == '\\') {
                        inside = None;
                        j += 3;
                        continue;
                    }
                }
            }
            j += 1;
        }
    }
    out
}

fn header(line: &str) -> Option<&str> {
    let s = line.trim();
    s.starts_with('[').then_some(s)
}

/// The lines of a TOML file, with small changes that keep everything else as it is.
pub struct Text {
    pub lines: Vec<String>,
}

impl Text {
    pub fn new(text: &str) -> Text {
        Text { lines: text.split('\n').map(str::to_string).collect() }
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    fn scan<T>(&self, f: impl Fn(usize, &str, bool) -> Option<T>) -> Option<T> {
        let text = self.text();
        lines(&text).into_iter().find_map(|(i, l, o)| f(i, l, o))
    }

    pub fn first_header(&self, after: usize) -> usize {
        self.scan(|i, l, o| (i >= after && o && header(l).is_some()).then_some(i)).unwrap_or(self.lines.len())
    }

    pub fn find_header(&self, name: &str) -> Option<usize> {
        self.scan(|i, l, o| (o && header(l) == Some(name)).then_some(i))
    }

    fn key_line(&self, k: &str, start: usize, end: usize) -> Option<usize> {
        let is_key = |l: &str| l.trim_start().strip_prefix(k).is_some_and(|rest| rest.trim_start().starts_with('='));
        self.scan(|i, l, o| (start <= i && i < end && o && is_key(l)).then_some(i))
    }

    /// Sets one of the file's own keys, written on one line: replaces its line, or adds it after the first of the
    /// keys `after` that the file has, or at the end of its own keys.
    pub fn set_top(&mut self, k: &str, value_text: &str, after: &[&str]) {
        let mut end = self.first_header(0);
        let line = format!("{} = {}", k, value_text);
        if let Some(i) = self.key_line(k, 0, end) {
            self.lines[i] = line;
            return;
        }
        for a in after {
            if let Some(j) = self.key_line(a, 0, end) {
                self.lines.insert(j + 1, line);
                return;
            }
        }
        while end > 0 && self.lines[end - 1].trim().is_empty() {
            end -= 1;
        }
        self.lines.insert(end, line);
    }

    /// Sets a key of a table; adds the table before the first table of the file where it has none.
    pub fn set_in_table(&mut self, head: &str, k: &str, value_text: &str) {
        let line = format!("{} = {}", k, value_text);
        let Some(h) = self.find_header(head) else {
            let at = self.first_header(0);
            self.lines.splice(at..at, [head.to_string(), line, String::new()]);
            return;
        };
        let end = self.first_header(h + 1);
        match self.key_line(k, h + 1, end) {
            Some(i) => self.lines[i] = line,
            None => self.lines.insert(h + 1, line),
        }
    }

    /// Adds a `[[changes]]` entry before the first one, or after `[update]`, or before the first table.
    pub fn add_entry(&mut self, block: Vec<String>) {
        let at = match self.find_header("[[changes]]") {
            Some(at) => at,
            None => match self.find_header("[update]") {
                Some(u) => self.first_header(u + 1),
                None => self.first_header(0),
            },
        };
        self.lines.splice(at..at, block.into_iter().chain([String::new()]));
    }
}

/// `["a", "b"]`, as the writer writes a list of strings.
pub fn string_list<S: AsRef<str>>(items: &[S]) -> String {
    format!("[{}]", items.iter().map(|s| string(s.as_ref())).collect::<Vec<_>>().join(", "))
}

/// `{ old = "new" }`, as the writer writes `renamed`.
pub fn inline_strings(pairs: &[(String, String)]) -> String {
    if pairs.is_empty() {
        return "{}".into();
    }
    let parts: Vec<String> = pairs.iter().map(|(k, v)| format!("{} = {}", key(k), string(v))).collect();
    format!("{{ {} }}", parts.join(", "))
}

/// Python's repr of a string.
pub fn repr(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::from(q);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == q => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7F => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(q);
    out
}

/// Python's repr of a list of strings.
pub fn repr_list<S: AsRef<str>>(items: &[S]) -> String {
    format!("[{}]", items.iter().map(|s| repr(s.as_ref())).collect::<Vec<_>>().join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_inside_a_string_is_no_header() {
        assert_eq!(Text::new("a = \"\"\"\n[x]\n\"\"\"\n\n[game]\nb = 1\n").first_header(0), 4);
    }

    #[test]
    fn set_top_keeps_the_rest() {
        let mut t = Text::new("format = \"mncf/1\"\nname = \"N\"  # a comment\n\n[game]\nid = \"x\"\n");
        t.set_top("file_version", "\"2\"", &["id", "name"]);
        t.set_top("id", "\"example.org/n\"", &["name"]);
        assert_eq!(
            t.text(),
            "format = \"mncf/1\"\nname = \"N\"  # a comment\nid = \"example.org/n\"\nfile_version = \"2\"\n\n[game]\nid = \"x\"\n"
        );
    }

    #[test]
    fn reprs() {
        assert_eq!(repr("x=y"), "'x=y'");
        assert_eq!(repr("it's"), "\"it's\"");
        assert_eq!(repr_list(&["a", "b"]), "['a', 'b']");
        assert_eq!(repr_list::<&str>(&[]), "[]");
    }
}
