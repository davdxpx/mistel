//! A reader for TOML 1.0.0 documents.
//!
//! It reads what Python's tomllib reads and refuses what it refuses, for the documents the format uses, as the C
//! library's reader does. Tables keep their keys in the order in which they first appear. Integers are 64-bit
//! signed, as TOML 1.0 says; a literal outside that range is an error. Nothing in a document lies deeper than
//! [`MAX_NESTING`] levels (the document itself is level 0), checked while parsing, so that a hostile document
//! cannot exhaust the stack.

use std::collections::HashMap;

use crate::value::{Table, Value};

/// Values and tables deeper than this are an error (spec, section 2).
pub const MAX_NESTING: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    None,
    Implicit,
    Header,
    Dotted,
    Inline,
    TableArray,
}

enum Node {
    Value(Value),
    Array(Vec<Node>, Origin),
    Table(Tab),
}

struct Tab {
    origin: Origin,
    keys: Vec<(String, Node)>,
    index: HashMap<String, usize>,
}

impl Tab {
    fn new(origin: Origin) -> Tab {
        Tab { origin, keys: Vec::new(), index: HashMap::new() }
    }
    fn get(&self, key: &str) -> Option<&Node> {
        let i = *self.index.get(key)?;
        Some(&self.keys[i].1)
    }
    fn get_mut(&mut self, key: &str) -> Option<&mut Node> {
        let i = *self.index.get(key)?;
        Some(&mut self.keys[i].1)
    }
    fn has(&self, key: &str) -> bool {
        self.index.contains_key(key)
    }
    fn put(&mut self, key: String, node: Node) -> &mut Node {
        let i = self.keys.len();
        self.index.insert(key.clone(), i);
        self.keys.push((key, node));
        &mut self.keys[i].1
    }
}

fn origin_of(n: &Node) -> Origin {
    match n {
        Node::Value(_) => Origin::None,
        Node::Array(_, o) => *o,
        Node::Table(t) => t.origin,
    }
}

fn describe(n: &Node) -> &'static str {
    match origin_of(n) {
        Origin::Implicit => "a table",
        Origin::Header => "a table defined by a header",
        Origin::Dotted => "a table defined by dotted keys",
        Origin::Inline => "an inline table",
        Origin::TableArray => "an array of tables",
        Origin::None => match n {
            Node::Array(..) => "an array",
            _ => "a value",
        },
    }
}

fn finish(n: Node) -> Value {
    match n {
        Node::Value(v) => v,
        Node::Array(items, _) => Value::Array(items.into_iter().map(finish).collect()),
        Node::Table(t) => Value::Table(Table::from_pairs(t.keys.into_iter().map(|(k, v)| (k, finish(v))).collect())),
    }
}

/// The error of a document that is not TOML 1.0: what is wrong, with its line and column.
#[derive(Debug, Clone)]
pub struct TomlError(pub String);

type R<T> = Result<T, TomlError>;

struct Parser<'a> {
    src: &'a [u8],
    text: &'a str,
    pos: usize,
}

fn is_digit(c: Option<u8>) -> bool {
    matches!(c, Some(b'0'..=b'9'))
}

fn is_bare(c: Option<u8>) -> bool {
    matches!(c, Some(b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

fn hex_value(c: u8) -> Option<u32> {
    (c as char).to_digit(16)
}

impl<'a> Parser<'a> {
    fn fail<T>(&self, at: usize, reason: impl Into<String>) -> R<T> {
        let at = at.min(self.src.len());
        let mut line = 1;
        let mut line_start = 0;
        for (i, &b) in self.src[..at].iter().enumerate() {
            if b == b'\n' {
                line += 1;
                line_start = i + 1;
            }
        }
        let col = String::from_utf8_lossy(&self.src[line_start..at]).chars().count() + 1;
        Err(TomlError(format!("{} (at line {}, column {})", reason.into(), line, col)))
    }

    fn at(&self, i: usize) -> Option<u8> {
        self.src.get(i).copied()
    }
    fn peek(&self) -> Option<u8> {
        self.at(self.pos)
    }
    fn starts(&self, s: &str) -> bool {
        self.src[self.pos..].starts_with(s.as_bytes())
    }

    fn found(&self) -> String {
        match self.peek() {
            None => "the end of the file".into(),
            Some(b'\n' | b'\r') => "the end of the line".into(),
            Some(c) if c > b' ' && c < 0x7F => format!("'{}'", c as char),
            Some(_) => {
                let ch = self.text[self.pos..].chars().next().unwrap_or('\0');
                format!("U+{:04X}", ch as u32)
            }
        }
    }

    fn skip_spaces(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.pos += 1;
        }
    }

    /// The length of the character at pos that may stand in a string or a comment.
    fn text_char(&self) -> R<usize> {
        let c = self.src[self.pos];
        if (c < b' ' && c != b'\t') || c == 0x7F {
            return self.fail(self.pos, format!("control character U+{:04X} is not allowed", c));
        }
        Ok(self.text[self.pos..].chars().next().map_or(1, char::len_utf8))
    }

    /// Skips a line feed, or a carriage return and a line feed.
    fn newline(&mut self) -> R<bool> {
        match self.peek() {
            Some(b'\n') => {
                self.pos += 1;
                Ok(true)
            }
            Some(b'\r') => {
                if self.at(self.pos + 1) != Some(b'\n') {
                    return self.fail(self.pos, "a carriage return must be followed by a line feed");
                }
                self.pos += 2;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn comment(&mut self) -> R<()> {
        self.pos += 1;
        while self.pos < self.src.len() {
            let c = self.src[self.pos];
            if c == b'\n' || (c == b'\r' && self.at(self.pos + 1) == Some(b'\n')) {
                return Ok(());
            }
            self.pos += self.text_char()?;
        }
        Ok(())
    }

    fn skip_blank(&mut self) -> R<()> {
        loop {
            self.skip_spaces();
            if self.peek() == Some(b'#') {
                self.comment()?;
            }
            if !self.newline()? {
                return Ok(());
            }
        }
    }

    fn end_of_line(&mut self) -> R<()> {
        self.skip_spaces();
        if self.peek() == Some(b'#') {
            self.comment()?;
        }
        if self.pos < self.src.len() && !self.newline()? {
            return self.fail(self.pos, format!("expected the end of the line, found {}", self.found()));
        }
        Ok(())
    }

    fn expect(&mut self, token: &str) -> R<()> {
        if !self.starts(token) {
            return self.fail(self.pos, format!("expected '{}', found {}", token, self.found()));
        }
        self.pos += token.len();
        Ok(())
    }

    // ---- strings

    fn unicode_escape(&mut self, out: &mut String, start: usize, digits: usize) -> R<()> {
        let mut code: u32 = 0;
        for _ in 0..digits {
            let d = match self.peek().and_then(hex_value) {
                Some(d) => d,
                None => {
                    return self
                        .fail(start, format!("a \\{} escape needs {} hex digits", self.src[start + 1] as char, digits))
                }
            };
            code = if code > 0x0FFF_FFFF { 0x7FFF_FFFF } else { code * 16 + d };
            self.pos += 1;
        }
        match char::from_u32(code) {
            Some(ch) => {
                out.push(ch);
                Ok(())
            }
            None => self.fail(start, format!("escape {} is not a Unicode scalar value", &self.text[start..self.pos])),
        }
    }

    fn escape(&mut self, out: &mut String) -> R<()> {
        let start = self.pos;
        let c = self.at(self.pos + 1);
        self.pos += 2;
        match c {
            Some(b'b') => out.push('\u{8}'),
            Some(b't') => out.push('\t'),
            Some(b'n') => out.push('\n'),
            Some(b'f') => out.push('\u{c}'),
            Some(b'r') => out.push('\r'),
            Some(b'"') => out.push('"'),
            Some(b'\\') => out.push('\\'),
            Some(b'u') => return self.unicode_escape(out, start, 4),
            Some(b'U') => return self.unicode_escape(out, start, 8),
            Some(c) if c > b' ' && c < 0x7F => {
                return self.fail(start, format!("invalid escape sequence \\{}", c as char))
            }
            _ => return self.fail(start, "invalid escape sequence"),
        }
        Ok(())
    }

    fn add_text_char(&mut self, out: &mut String) -> R<()> {
        let n = self.text_char()?;
        out.push_str(&self.text[self.pos..self.pos + n]);
        self.pos += n;
        Ok(())
    }

    fn basic_string(&mut self) -> R<String> {
        let start = self.pos;
        self.pos += 1;
        let mut out = String::new();
        loop {
            match self.peek() {
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                None | Some(b'\n' | b'\r') => return self.fail(start, "unterminated string"),
                Some(b'\\') => self.escape(&mut out)?,
                Some(_) => self.add_text_char(&mut out)?,
            }
        }
    }

    fn literal_string(&mut self) -> R<String> {
        let start = self.pos;
        self.pos += 1;
        loop {
            match self.peek() {
                Some(b'\'') => {
                    self.pos += 1;
                    return Ok(self.text[start + 1..self.pos - 1].to_string());
                }
                None | Some(b'\n' | b'\r') => return self.fail(start, "unterminated string"),
                Some(_) => self.pos += self.text_char()?,
            }
        }
    }

    /// A run of quotes in a multi-line string: three close it, and up to two more before them belong to it.
    fn closing_quotes(&mut self, quote: u8, out: &mut String) -> bool {
        let mut run = 0;
        while run < 5 && self.at(self.pos + run) == Some(quote) {
            run += 1;
        }
        let closes = run >= 3;
        for _ in (if closes { 3 } else { 0 })..run {
            out.push(quote as char);
        }
        self.pos += run;
        closes
    }

    /// Skips a backslash at the end of a line with all spaces and new lines after it.
    fn line_ending_backslash(&mut self) -> R<bool> {
        let mut q = self.pos + 1;
        while matches!(self.at(q), Some(b' ' | b'\t')) {
            q += 1;
        }
        if !matches!(self.at(q), Some(b'\n' | b'\r')) {
            return Ok(false);
        }
        self.pos = q;
        loop {
            if matches!(self.peek(), Some(b' ' | b'\t')) {
                self.pos += 1;
            } else if !self.newline()? {
                return Ok(true);
            }
        }
    }

    fn multi_line_string(&mut self, quote: u8) -> R<String> {
        let start = self.pos;
        self.pos += 3;
        let mut out = String::new();
        self.newline()?;
        loop {
            match self.peek() {
                None => return self.fail(start, "unterminated multi-line string"),
                Some(c) if c == quote => {
                    if self.closing_quotes(quote, &mut out) {
                        return Ok(out);
                    }
                }
                Some(b'\\') if quote == b'"' => {
                    if !self.line_ending_backslash()? {
                        self.escape(&mut out)?;
                    }
                }
                Some(_) => {
                    if self.newline()? {
                        out.push('\n');
                    } else {
                        self.add_text_char(&mut out)?;
                    }
                }
            }
        }
    }

    // ---- keys

    fn simple_key(&mut self) -> R<String> {
        match self.peek() {
            Some(c @ (b'"' | b'\'')) => {
                if self.starts(if c == b'"' { "\"\"\"" } else { "'''" }) {
                    return self.fail(self.pos, "a key cannot be a multi-line string");
                }
                if c == b'"' {
                    self.basic_string()
                } else {
                    self.literal_string()
                }
            }
            _ => {
                let start = self.pos;
                while is_bare(self.peek()) {
                    self.pos += 1;
                }
                if self.pos == start {
                    return self.fail(self.pos, format!("expected a key, found {}", self.found()));
                }
                Ok(self.text[start..self.pos].to_string())
            }
        }
    }

    fn read_key(&mut self) -> R<Vec<String>> {
        let mut parts = Vec::new();
        loop {
            parts.push(self.simple_key()?);
            self.skip_spaces();
            if self.peek() != Some(b'.') {
                return Ok(parts);
            }
            self.pos += 1;
            self.skip_spaces();
        }
    }

    // ---- values

    fn too_deep<T>(&self, depth: usize) -> R<T> {
        let _ = depth;
        self.fail(self.pos, format!("arrays and tables nest deeper than {} levels", MAX_NESTING))
    }

    /// An array at `depth`.
    fn array(&mut self, depth: usize) -> R<Node> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_blank()?;
        while self.peek() != Some(b']') {
            items.push(self.value(depth + 1)?);
            self.skip_blank()?;
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_blank()?;
                }
                None => return self.fail(self.pos, "unterminated array"),
                Some(b']') => {}
                Some(_) => return self.fail(self.pos, format!("expected ',' or ']', found {}", self.found())),
            }
        }
        self.pos += 1;
        Ok(Node::Array(items, Origin::None))
    }

    /// An inline table at `depth`.
    fn inline_table(&mut self, depth: usize) -> R<Node> {
        self.pos += 1;
        let mut t = Tab::new(Origin::Inline);
        self.skip_spaces();
        if self.peek() != Some(b'}') {
            loop {
                self.key_value(&mut t, depth)?;
                self.skip_spaces();
                if self.peek() != Some(b',') {
                    break;
                }
                self.pos += 1;
                self.skip_spaces();
            }
            if self.peek() != Some(b'}') {
                return self.fail(self.pos, format!("expected ',' or '}}', found {}", self.found()));
            }
        }
        self.pos += 1;
        Ok(Node::Table(t))
    }

    fn number(&mut self) -> R<Node> {
        let start = self.pos;
        while is_bare(self.peek()) || matches!(self.peek(), Some(b'+' | b'.')) {
            self.pos += 1;
        }
        let s = &self.text[start..self.pos];
        if s.is_empty() {
            return self.fail(start, format!("expected a value, found {}", self.found()));
        }
        match parse_number(s) {
            Number::Int(i) => Ok(Node::Value(Value::Int(i as i128))),
            Number::Float(f) => Ok(Node::Value(Value::Float(f))),
            Number::TooBig => self.fail(start, format!("integer {} does not fit in 64 bits", s)),
            Number::Invalid => self.fail(start, format!("invalid value {}", s)),
        }
    }

    fn digits_at(&self, from: usize, count: usize) -> bool {
        (0..count).all(|i| is_digit(self.at(from + i)))
    }

    fn read_digits(&mut self, count: usize) -> R<u32> {
        let mut v = 0;
        for _ in 0..count {
            match self.peek() {
                Some(c @ b'0'..=b'9') => {
                    v = v * 10 + (c - b'0') as u32;
                    self.pos += 1;
                }
                _ => return self.fail(self.pos, format!("expected a digit, found {}", self.found())),
            }
        }
        Ok(v)
    }

    fn date_time(&mut self) -> R<Node> {
        let start = self.pos;
        let has_date = self.at(self.pos + 2) != Some(b':');
        let mut has_time = !has_date;
        if has_date {
            let year = self.read_digits(4)?;
            self.expect("-")?;
            let month = self.read_digits(2)?;
            self.expect("-")?;
            let day = self.read_digits(2)?;
            if !(1..=12).contains(&month) {
                return self.fail(start, format!("invalid month {}", month));
            }
            let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let days = match month {
                2 => {
                    if leap {
                        29
                    } else {
                        28
                    }
                }
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            if day < 1 || day > days {
                return self.fail(start, format!("invalid day {} in month {} of {}", day, month, year));
            }
            let c = self.peek();
            has_time = matches!(c, Some(b'T' | b't')) || (c == Some(b' ') && is_digit(self.at(self.pos + 1)));
            if has_time {
                self.pos += 1;
            }
        }
        if has_time {
            let hour = self.read_digits(2)?;
            self.expect(":")?;
            let minute = self.read_digits(2)?;
            self.expect(":")?;
            let second = self.read_digits(2)?;
            if self.peek() == Some(b'.') {
                self.pos += 1;
                let from = self.pos;
                while is_digit(self.peek()) {
                    self.pos += 1;
                }
                if self.pos == from {
                    return self.fail(self.pos, format!("expected a digit, found {}", self.found()));
                }
            }
            if hour > 23 {
                return self.fail(start, format!("invalid hour {}", hour));
            }
            if minute > 59 {
                return self.fail(start, format!("invalid minute {}", minute));
            }
            if second > 60 {
                return self.fail(start, format!("invalid second {}", second));
            }
            match self.peek() {
                Some(b'Z' | b'z') if has_date => self.pos += 1,
                Some(b'+' | b'-') if has_date => {
                    let offset_start = self.pos;
                    self.pos += 1;
                    let oh = self.read_digits(2)?;
                    self.expect(":")?;
                    let om = self.read_digits(2)?;
                    if oh > 23 || om > 59 {
                        return self
                            .fail(offset_start, format!("invalid offset {}", &self.text[offset_start..self.pos]));
                    }
                }
                _ => {}
            }
        }
        Ok(Node::Value(Value::Datetime(self.text[start..self.pos].to_string())))
    }

    /// A value at `depth`.
    fn value(&mut self, depth: usize) -> R<Node> {
        if depth > MAX_NESTING {
            return self.too_deep(depth);
        }
        if self.starts("true") {
            self.pos += 4;
            return Ok(Node::Value(Value::Bool(true)));
        }
        if self.starts("false") {
            self.pos += 5;
            return Ok(Node::Value(Value::Bool(false)));
        }
        match self.peek() {
            Some(b'"') => {
                let s = if self.starts("\"\"\"") { self.multi_line_string(b'"')? } else { self.basic_string()? };
                Ok(Node::Value(Value::Str(s)))
            }
            Some(b'\'') => {
                let s = if self.starts("'''") { self.multi_line_string(b'\'')? } else { self.literal_string()? };
                Ok(Node::Value(Value::Str(s)))
            }
            Some(b'[') => self.array(depth),
            Some(b'{') => self.inline_table(depth),
            _ => {
                if (self.digits_at(self.pos, 4) && self.at(self.pos + 4) == Some(b'-'))
                    || (self.digits_at(self.pos, 2) && self.at(self.pos + 2) == Some(b':'))
                {
                    self.date_time()
                } else {
                    self.number()
                }
            }
        }
    }

    /// A key and its value in a table at `depth`.
    fn key_value(&mut self, table: &mut Tab, depth: usize) -> R<()> {
        let start = self.pos;
        let key = self.read_key()?;
        self.expect("=")?;
        self.skip_spaces();
        let (last, path) = key.split_last().expect("a key has a part");
        if depth + key.len() > MAX_NESTING {
            return self.too_deep(depth + key.len());
        }
        let mut target = table;
        for (i, part) in path.iter().enumerate() {
            if !target.has(part) {
                target.put(part.clone(), Node::Table(Tab::new(Origin::Dotted)));
            }
            let ok = matches!(target.get(part), Some(Node::Table(t)) if t.origin == Origin::Implicit || t.origin == Origin::Dotted);
            if !ok {
                let what = describe(target.get(part).expect("just put"));
                return self.fail(start, format!("cannot add keys to {}, it is {}", key_name(&key[..=i]), what));
            }
            match target.get_mut(part) {
                Some(Node::Table(t)) => {
                    t.origin = Origin::Dotted;
                    target = t;
                }
                _ => unreachable!(),
            }
        }
        if target.has(last) {
            return self.fail(start, format!("duplicate key {}", key_name(&key)));
        }
        let v = self.value(depth + key.len())?;
        target.put(last.clone(), v);
        Ok(())
    }

    /// The table a header names, made where it is missing, and its depth.
    fn table_header<'t>(&mut self, root: &'t mut Tab) -> R<(&'t mut Tab, usize)> {
        let start = self.pos;
        let is_array = self.starts("[[");
        self.pos += if is_array { 2 } else { 1 };
        self.skip_spaces();
        let key = self.read_key()?;
        self.expect(if is_array { "]]" } else { "]" })?;
        let (last, path) = key.split_last().expect("a key has a part");
        // Each part is one level, and one more where it steps into an array of tables; the last part of [[x]] too.
        if key.len() + usize::from(is_array) > MAX_NESTING {
            return self.too_deep(key.len());
        }
        let mut parent = root;
        let mut depth = 0;
        for (i, part) in path.iter().enumerate() {
            if !parent.has(part) {
                parent.put(part.clone(), Node::Table(Tab::new(Origin::Implicit)));
            }
            let ok = match parent.get(part).expect("just put") {
                Node::Array(_, Origin::TableArray) => true,
                Node::Table(t) => matches!(t.origin, Origin::Implicit | Origin::Header | Origin::Dotted),
                _ => false,
            };
            if !ok {
                let what = describe(parent.get(part).expect("just put"));
                return self.fail(start, format!("cannot add a table to {}, it is {}", key_name(&key[..=i]), what));
            }
            let child = parent.get_mut(part).expect("just put");
            depth += if matches!(child, Node::Array(..)) { 2 } else { 1 };
            parent = match child {
                Node::Array(items, _) => match items.last_mut() {
                    Some(Node::Table(t)) => t,
                    _ => unreachable!("an array of tables holds tables"),
                },
                Node::Table(t) => t,
                Node::Value(_) => unreachable!(),
            };
        }
        let depth = depth + 1 + usize::from(is_array);
        if depth > MAX_NESTING {
            return self.too_deep(depth);
        }
        if is_array {
            if !parent.has(last) {
                parent.put(last.clone(), Node::Array(Vec::new(), Origin::TableArray));
            }
            if !matches!(parent.get(last), Some(Node::Array(_, Origin::TableArray))) {
                let what = describe(parent.get(last).expect("just put"));
                return self.fail(start, format!("cannot append a table to {}, it is {}", key_name(&key), what));
            }
            return match parent.get_mut(last) {
                Some(Node::Array(items, _)) => {
                    items.push(Node::Table(Tab::new(Origin::Header)));
                    match items.last_mut() {
                        Some(Node::Table(t)) => Ok((t, depth)),
                        _ => unreachable!(),
                    }
                }
                _ => unreachable!(),
            };
        }
        if !parent.has(last) {
            return match parent.put(last.clone(), Node::Table(Tab::new(Origin::Header))) {
                Node::Table(t) => Ok((t, depth)),
                _ => unreachable!(),
            };
        }
        let implicit = matches!(parent.get(last), Some(Node::Table(t)) if t.origin == Origin::Implicit);
        if !implicit {
            let what = describe(parent.get(last).expect("has it"));
            return self.fail(start, format!("cannot define table {}, it is already {}", key_name(&key), what));
        }
        match parent.get_mut(last) {
            Some(Node::Table(t)) => {
                t.origin = Origin::Header;
                Ok((t, depth))
            }
            _ => unreachable!(),
        }
    }
}

/// The parts of a key as TOML writes them, for an error message.
fn key_name(parts: &[String]) -> String {
    let mut out = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            out.push('.');
        }
        if !part.is_empty() && part.bytes().all(|b| is_bare(Some(b))) {
            out.push_str(part);
        } else {
            out.push('"');
            for ch in part.chars() {
                if ch == '"' || ch == '\\' {
                    out.push('\\');
                }
                out.push(ch);
            }
            out.push('"');
        }
    }
    out
}

enum Number {
    Int(i64),
    Float(f64),
    TooBig,
    Invalid,
}

/// Whether the token is digits with single underscores between them, from the given base.
fn digits_ok(s: &[u8], base: u32) -> bool {
    if s.is_empty() {
        return false;
    }
    let mut prev_digit = false;
    for (i, &c) in s.iter().enumerate() {
        if c == b'_' {
            if !prev_digit || i + 1 == s.len() {
                return false;
            }
            prev_digit = false;
            continue;
        }
        match hex_value(c) {
            Some(d) if d < base => prev_digit = true,
            _ => return false,
        }
    }
    true
}

/// The length of the decimal integer part, [+-]?(0|[1-9](_?[0-9])*), or 0.
fn decimal_part(s: &[u8]) -> usize {
    let mut i = 0;
    if matches!(s.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let start = i;
    if !is_digit(s.get(i).copied()) {
        return 0;
    }
    if s[i] == b'0' {
        return i + 1;
    }
    while i < s.len() && (s[i].is_ascii_digit() || s[i] == b'_') {
        i += 1;
    }
    while i > start && s[i - 1] == b'_' {
        i -= 1;
    }
    if digits_ok(&s[start..i], 10) {
        i
    } else {
        0
    }
}

fn parse_uint(s: &[u8], base: u64, limit: u64) -> Option<u64> {
    let mut v: u64 = 0;
    for &c in s {
        if c == b'_' {
            continue;
        }
        let d = hex_value(c)? as u64;
        if v > (limit - d) / base {
            return None;
        }
        v = v * base + d;
    }
    Some(v)
}

fn parse_number(text: &str) -> Number {
    let s = text.as_bytes();
    let n = s.len();
    let dec = decimal_part(s);
    if dec == n {
        let negative = s[0] == b'-';
        let skip = usize::from(s[0] == b'+' || s[0] == b'-');
        let limit = if negative { 1u64 << 63 } else { i64::MAX as u64 };
        return match parse_uint(&s[skip..], 10, limit) {
            Some(mag) if negative => Number::Int((mag as i64).wrapping_neg()),
            Some(mag) => Number::Int(mag as i64),
            None => Number::TooBig,
        };
    }
    if n > 2 && s[0] == b'0' && matches!(s[1], b'x' | b'o' | b'b') {
        let base = match s[1] {
            b'x' => 16,
            b'o' => 8,
            _ => 2,
        };
        if digits_ok(&s[2..], base) {
            return match parse_uint(&s[2..], base as u64, i64::MAX as u64) {
                Some(mag) => Number::Int(mag as i64),
                None => Number::TooBig,
            };
        }
    }
    if dec > 0 {
        let mut i = dec;
        let mut has = false;
        let mut ok = true;
        if i < n && s[i] == b'.' {
            let f = i + 1;
            let mut e = f;
            while e < n && (s[e].is_ascii_digit() || s[e] == b'_') {
                e += 1;
            }
            ok &= digits_ok(&s[f..e], 10);
            i = e;
            has = true;
        }
        if ok && i < n && (s[i] == b'e' || s[i] == b'E') {
            let mut f = i + 1;
            if f < n && (s[f] == b'+' || s[f] == b'-') {
                f += 1;
            }
            let mut e = f;
            while e < n && (s[e].is_ascii_digit() || s[e] == b'_') {
                e += 1;
            }
            ok &= digits_ok(&s[f..e], 10);
            i = e;
            has = true;
        }
        if ok && has && i == n {
            let clean: String = text.chars().filter(|&c| c != '_').collect();
            if let Ok(f) = clean.parse::<f64>() {
                return Number::Float(f);
            }
            return Number::Invalid;
        }
        if !ok {
            return Number::Invalid;
        }
    }
    let skip = usize::from(s[0] == b'+' || s[0] == b'-');
    match &text[skip..] {
        "inf" => Number::Float(if s[0] == b'-' { f64::NEG_INFINITY } else { f64::INFINITY }),
        "nan" => Number::Float(if s[0] == b'-' { -f64::NAN } else { f64::NAN }),
        _ => Number::Invalid,
    }
}

/// The document of a text, as a table of values in the order of the text.
pub fn parse(text: &str) -> Result<Table, TomlError> {
    let mut p = Parser { src: text.as_bytes(), text, pos: 0 };
    let mut root = Tab::new(Origin::Header);
    // The table key/value lines go into, as the path of its header from the root, and its depth.
    let mut current: Option<(Vec<String>, usize)> = None;
    while p.pos < p.src.len() {
        p.skip_spaces();
        match p.peek() {
            Some(b'[') => {
                let start = p.pos;
                let (_, depth) = p.table_header(&mut root)?;
                current = Some((header_path(&p.text[start..p.pos]), depth));
            }
            Some(b'#' | b'\n' | b'\r') | None => {}
            Some(_) => {
                let (table, depth) = match &current {
                    None => (&mut root, 0),
                    Some((path, depth)) => (walk(&mut root, path), *depth),
                };
                p.key_value(table, depth)?;
            }
        }
        p.end_of_line()?;
    }
    match finish(Node::Table(root)) {
        Value::Table(t) => Ok(t),
        _ => unreachable!(),
    }
}

/// The key parts of a header, from its text, which `table_header` has already checked.
fn header_path(header: &str) -> Vec<String> {
    let mut p = Parser { src: header.as_bytes(), text: header, pos: 0 };
    let is_array = p.starts("[[");
    p.pos += if is_array { 2 } else { 1 };
    p.skip_spaces();
    p.read_key().expect("a checked header")
}

/// The table a header path names, in a tree where every step exists: for an array of tables, its last table.
fn walk<'t>(root: &'t mut Tab, path: &[String]) -> &'t mut Tab {
    let mut t = root;
    for key in path {
        t = match t.get_mut(key).expect("a header's table exists") {
            Node::Table(x) => x,
            Node::Array(items, _) => match items.last_mut() {
                Some(Node::Table(x)) => x,
                _ => unreachable!(),
            },
            Node::Value(_) => unreachable!(),
        };
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_refuses() {
        let t = parse("format = \"x\"\n[a.b]\nc = 1\n[[d]]\ne = [1, 2.5, 'x']\n[[d]]\n").unwrap();
        assert_eq!(t.keys().collect::<Vec<_>>(), ["format", "a", "d"]);
        assert!(parse("a = 1\na = 2\n").is_err());
        assert!(parse("a = {b=1,\n}\n").is_err());
        assert!(parse("a = \"\\e\"\n").is_err());
        assert!(parse("a = 9223372036854775808\n").is_err());
        assert!(parse("[a]\nb.c = 1\n[a.b]\n").is_err());
        // The value `1` is at level 1 + brackets: level 128 is the deepest allowed.
        let deep = format!("a = {}1{}\n", "[".repeat(128), "]".repeat(128));
        assert!(parse(&deep).is_err());
        let ok = format!("a = {}1{}\n", "[".repeat(127), "]".repeat(127));
        assert!(parse(&ok).is_ok());
        assert!(parse(&format!("[{}]\n", vec!["a"; 128].join("."))).is_ok());
        assert!(parse(&format!("[{}]\n", vec!["a"; 129].join("."))).is_err());
        assert!(parse(&format!("[{}]\n", vec!["a"; 100_000].join("."))).is_err());
        assert!(parse(&format!("{} = 1\n", vec!["a"; 100_000].join("."))).is_err());
    }
}
