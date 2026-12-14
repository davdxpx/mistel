//! Adaptive terminal block renderer and JSON/NDJSON serialization.

use std::fmt::Write as _;

use serde_json::{json, Value};

use super::model::{Align, Block, Cell, Column, OutputContext, OutputFormat, Tone};

const MAX_FIELD_LABEL_WIDTH: usize = 24;
const NARROW_TABLE_THRESHOLD: usize = 56;
const COL_GAP: usize = 2;

/// Wraps `text` in ANSI escape sequences matching Mistel's olive-green CLI palette when `color` is enabled.
pub fn paint(text: &str, tone: Tone, color: bool) -> String {
    if !color || matches!(tone, Tone::Plain) || text.is_empty() {
        return text.to_string();
    }
    let code = match tone {
        Tone::Plain => return text.to_string(),
        Tone::Accent => "1;32",
        Tone::Ok => "32",
        Tone::Warn => "33",
        Tone::Err => "1;31",
        Tone::Info => "36",
        Tone::Muted => "2",
    };
    format!("\x1b[{code}m{text}\x1b[0m")
}

fn display_len(s: &str) -> usize {
    s.chars().count()
}

fn truncate_str(s: &str, max_len: usize) -> String {
    let len = display_len(s);
    if len <= max_len {
        return s.to_string();
    }
    if max_len <= 3 {
        return s.chars().take(max_len).collect();
    }
    let mut out: String = s.chars().take(max_len - 3).collect();
    out.push_str("...");
    out
}

fn pad_cell(s: &str, width: usize, align: Align) -> String {
    let clamped = truncate_str(s, width);
    let len = display_len(&clamped);
    let pad = width.saturating_sub(len);
    match align {
        Align::Left => format!("{clamped}{}", " ".repeat(pad)),
        Align::Right => format!("{}{clamped}", " ".repeat(pad)),
    }
}

fn render_header(
    out: &mut String,
    title: &str,
    subtitle: Option<&str>,
    badge: Option<&(String, Tone)>,
    ctx: &OutputContext,
) {
    let mut heading = paint(title, Tone::Accent, ctx.color);
    let mut plain_len = display_len(title);
    if let Some((label, tone)) = badge {
        let pill = format!("[{label}]");
        plain_len += 2 + display_len(&pill);
        heading.push_str("  ");
        heading.push_str(&paint(&pill, *tone, ctx.color));
    }
    let _ = writeln!(out, "{heading}");
    if let Some(sub) = subtitle {
        if !sub.trim().is_empty() {
            plain_len = plain_len.max(display_len(sub));
            let _ = writeln!(out, "{}", paint(sub, Tone::Muted, ctx.color));
        }
    }
    let rule_width = plain_len.clamp(24, ctx.width.min(72));
    let _ = writeln!(
        out,
        "{}",
        paint(&"-".repeat(rule_width), Tone::Muted, ctx.color)
    );
}

fn render_fields(out: &mut String, fields: &[(String, Cell)], ctx: &OutputContext) {
    if fields.is_empty() {
        return;
    }
    let max_label = fields
        .iter()
        .map(|(k, _)| display_len(k) + 1)
        .max()
        .unwrap_or(0)
        .min(MAX_FIELD_LABEL_WIDTH);
    for (key, cell) in fields {
        let label = format!("{key}:");
        let padded_label = pad_cell(&label, max_label, Align::Left);
        let styled_label = paint(&padded_label, Tone::Muted, ctx.color);
        let styled_val = paint(&cell.text, cell.tone, ctx.color);
        let _ = writeln!(out, "  {styled_label}  {styled_val}");
    }
}

fn compute_column_widths(columns: &[Column], rows: &[Vec<Cell>], max_width: usize) -> Vec<usize> {
    let mut widths: Vec<usize> = columns
        .iter()
        .enumerate()
        .map(|(idx, col)| {
            let max_row = rows
                .iter()
                .filter_map(|r| r.get(idx))
                .map(|c| display_len(&c.text))
                .max()
                .unwrap_or(0);
            display_len(&col.header).max(max_row).max(col.min_width)
        })
        .collect();

    if widths.is_empty() {
        return widths;
    }

    let gap_total = COL_GAP * columns.len().saturating_sub(1);
    let calc_total = |w: &[usize]| w.iter().sum::<usize>() + gap_total;

    if calc_total(&widths) <= max_width {
        return widths;
    }

    // Shrink highest-priority-number (least critical) columns first down to their `min_width`.
    let mut order: Vec<usize> = (0..columns.len()).collect();
    order.sort_by(|&a, &b| {
        columns[b]
            .priority
            .cmp(&columns[a].priority)
            .then_with(|| widths[b].cmp(&widths[a]))
    });

    while calc_total(&widths) > max_width {
        let mut shrank = false;
        for &idx in &order {
            if calc_total(&widths) <= max_width {
                break;
            }
            let min_w = columns[idx]
                .min_width
                .min(display_len(&columns[idx].header));
            if widths[idx] > min_w {
                widths[idx] -= 1;
                shrank = true;
            }
        }
        if !shrank {
            break;
        }
    }

    widths
}

fn render_table(
    out: &mut String,
    columns: &[Column],
    rows: &[Vec<Cell>],
    empty_message: Option<&str>,
    ctx: &OutputContext,
) {
    if columns.is_empty() {
        return;
    }
    if rows.is_empty() {
        let msg = empty_message.unwrap_or("No items.");
        let _ = writeln!(out, "  {}", paint(msg, Tone::Muted, ctx.color));
        return;
    }

    let available = ctx.width.saturating_sub(2).max(20);
    let widths = compute_column_widths(columns, rows, available);
    let gap_total = COL_GAP * columns.len().saturating_sub(1);
    let total_width = widths.iter().sum::<usize>() + gap_total;

    if ctx.width < NARROW_TABLE_THRESHOLD || total_width > available {
        render_narrow_records(out, columns, rows, ctx);
        return;
    }

    // Header row
    let mut hdr_line = String::from("  ");
    let mut rule_line = String::from("  ");
    for (i, col) in columns.iter().enumerate() {
        if i > 0 {
            hdr_line.push_str(&" ".repeat(COL_GAP));
            rule_line.push_str(&" ".repeat(COL_GAP));
        }
        let cell = pad_cell(&col.header, widths[i], col.align);
        hdr_line.push_str(&paint(&cell, Tone::Info, ctx.color));
        rule_line.push_str(&paint(&"-".repeat(widths[i]), Tone::Muted, ctx.color));
    }
    let _ = writeln!(out, "{hdr_line}");
    let _ = writeln!(out, "{rule_line}");

    for row in rows {
        let mut line = String::from("  ");
        for (i, col) in columns.iter().enumerate() {
            if i > 0 {
                line.push_str(&" ".repeat(COL_GAP));
            }
            let empty = Cell::plain("");
            let cell = row.get(i).unwrap_or(&empty);
            let padded = pad_cell(&cell.text, widths[i], col.align);
            line.push_str(&paint(&padded, cell.tone, ctx.color));
        }
        let _ = writeln!(out, "{line}");
    }
}

fn render_narrow_records(
    out: &mut String,
    columns: &[Column],
    rows: &[Vec<Cell>],
    ctx: &OutputContext,
) {
    for (row_idx, row) in rows.iter().enumerate() {
        if row_idx > 0 {
            let _ = writeln!(out);
        }
        let title = format!("-- Item {} --", row_idx + 1);
        let _ = writeln!(out, "  {}", paint(&title, Tone::Muted, ctx.color));
        let pairs: Vec<(String, Cell)> = columns
            .iter()
            .enumerate()
            .map(|(i, col)| {
                let val = row.get(i).cloned().unwrap_or_else(|| Cell::plain("-"));
                (col.header.clone(), val)
            })
            .collect();
        render_fields(out, &pairs, ctx);
    }
}

/// Renders structured [`Block`]s to a formatted string.
pub fn render_blocks(blocks: &[Block], ctx: &OutputContext) -> String {
    let mut out = String::new();
    let mut prev_was_section = false;

    for (idx, block) in blocks.iter().enumerate() {
        if ctx.quiet && matches!(block, Block::Hint(_)) {
            continue;
        }
        if idx > 0 && !prev_was_section {
            match block {
                Block::Section { .. } | Block::Table { .. } | Block::Fields(_) | Block::Hint(_) => {
                    out.push('\n')
                }
                _ => {}
            }
        }
        prev_was_section = matches!(block, Block::Section { .. });

        match block {
            Block::Header {
                title,
                subtitle,
                badge,
            } => render_header(&mut out, title, subtitle.as_deref(), badge.as_ref(), ctx),
            Block::Section { title } => {
                let _ = writeln!(out, "{}", paint(title, Tone::Info, ctx.color));
            }
            Block::Fields(fields) => render_fields(&mut out, fields, ctx),
            Block::Table {
                columns,
                rows,
                empty_message,
            } => render_table(&mut out, columns, rows, empty_message.as_deref(), ctx),
            Block::List { title, items } => {
                if let Some(t) = title {
                    let _ = writeln!(out, "{}", paint(t, Tone::Info, ctx.color));
                }
                for item in items {
                    let _ = writeln!(out, "  - {}", paint(&item.text, item.tone, ctx.color));
                }
            }
            Block::Badge {
                label,
                tone,
                detail,
            } => {
                let tag = paint(&format!("[{label}]"), *tone, ctx.color);
                if let Some(d) = detail {
                    let _ = writeln!(out, "  {tag} {d}");
                } else {
                    let _ = writeln!(out, "  {tag}");
                }
            }
            Block::Hint(hint) => {
                let prefix = paint("Hint:", Tone::Info, ctx.color);
                let _ = writeln!(out, "{prefix} {hint}");
            }
            Block::Raw(raw) => {
                out.push_str(raw);
                if !raw.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
    }

    out
}

/// Writes rendered [`Block`]s to stdout.
pub fn print_blocks(blocks: &[Block], ctx: &OutputContext) {
    let rendered = render_blocks(blocks, ctx);
    print!("{rendered}");
}

/// Prints a JSON [`Value`] according to [`OutputFormat::Json`] or [`OutputFormat::Ndjson`].
pub fn print_json_value(value: &Value, ctx: &OutputContext) {
    match ctx.format {
        OutputFormat::Ndjson => match value {
            Value::Array(items) => {
                for item in items {
                    println!(
                        "{}",
                        serde_json::to_string(item).unwrap_or_else(|_| "{}".to_string())
                    );
                }
            }
            other => {
                println!(
                    "{}",
                    serde_json::to_string(other).unwrap_or_else(|_| "{}".to_string())
                );
            }
        },
        OutputFormat::Json | OutputFormat::Table => {
            println!(
                "{}",
                serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_string())
            );
        }
    }
}

/// Formats an error message cleanly for terminal or machine output.
pub fn render_error(cmd: &str, msg: &str, hint: Option<&str>, ctx: &OutputContext) -> String {
    if ctx.is_machine() {
        let mut obj = json!({
            "ok": false,
            "command": cmd,
            "error": msg,
        });
        if let Some(h) = hint {
            if let Some(map) = obj.as_object_mut() {
                map.insert("hint".to_string(), json!(h));
            }
        }
        return serde_json::to_string_pretty(&obj).unwrap_or_else(|_| msg.to_string());
    }
    let tag = paint("error", Tone::Err, ctx.stderr_color);
    let prefix = if cmd.is_empty() {
        format!("{tag}:")
    } else {
        format!("mistel-cli {cmd}: {tag}:")
    };
    let mut out = format!("{prefix} {msg}");
    if let Some(h) = hint {
        let hint_tag = paint("hint:", Tone::Info, ctx.stderr_color);
        let _ = write!(out, "\n  {hint_tag} {h}");
    }
    out
}

/// Prints a formatted error message to stderr (or stdout JSON in machine mode so JSON callers still parse stdout if preferred? Wait: keeping stderr keeps backward compatibility with `stderr` assertions!).
pub fn print_error(cmd: &str, msg: &str, hint: Option<&str>, ctx: &OutputContext) {
    eprintln!("{}", render_error(cmd, msg, hint, ctx));
}
