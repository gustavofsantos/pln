//! A comparison as text, for a pager or a file: the changed rows with a few around them, each
//! hunk drawn as a small sheet of the columns that changed, as `diff-so-fancy` draws a diff.

use std::fmt::Write as _;

use crate::diff::{self, Change, Comparison, Line, Pair, Part};
use crate::layout::{Layout, Limits};
use crate::sheet::Sheet;
use crate::wrap;

/// How to write a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextOptions {
    /// Whether to color with ANSI escapes.
    pub color: bool,
    /// How many unchanged rows to show around a change.
    pub context: usize,
    pub limits: Limits,
}

// ANSI styles.
const BOLD: &str = "1";
const DIM: &str = "2";
const RED: &str = "31";
const GREEN: &str = "32";
const YELLOW: &str = "33";
const STRUCK_RED: &str = "31;9";
const BOLD_RED: &str = "1;31";
const BOLD_GREEN: &str = "1;32";
const BOLD_YELLOW: &str = "1;33";

struct Painter {
    color: bool,
}

impl Painter {
    fn paint(&self, text: &str, style: &str) -> String {
        if self.color && !style.is_empty() && !text.is_empty() {
            format!("\x1b[{style}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
}

/// Writes `comparison`, titled `title` (the file, or the two files), as text.
pub fn render(comparison: &Comparison, title: &str, options: &TextOptions) -> String {
    let p = Painter {
        color: options.color,
    };
    let mut out = String::new();
    let rule = "─".repeat(wrap::width(title).clamp(10, 76) + 4);
    let _ = writeln!(out, "{}", p.paint(&rule, DIM));
    let _ = writeln!(out, "{}", p.paint(&format!("  {title}"), BOLD));
    let _ = writeln!(
        out,
        "  {}",
        p.paint(&crate::diffview::summary(comparison), DIM)
    );
    let _ = writeln!(out, "{}", p.paint(&rule, DIM));
    let hunks = hunks(comparison, options.context);
    let mut previous_end = 0;
    for (index, range) in hunks.iter().enumerate() {
        if index > 0 || range.start > usize::from(comparison.header) {
            let skipped = skipped_rows(comparison, previous_end, range.start);
            out.push('\n');
            if index > 0 || skipped > 0 {
                let _ = writeln!(out, "{}", p.paint(&same_rows(skipped), DIM));
            }
        } else {
            out.push('\n');
        }
        write_hunk(&mut out, comparison, range.clone(), options, &p);
        previous_end = range.end;
    }
    let after = skipped_rows(comparison, previous_end, comparison.lines.len());
    if !hunks.is_empty() && after > 0 {
        let _ = writeln!(out, "{}", p.paint(&same_rows(after), DIM));
    }
    out
}

fn same_rows(n: usize) -> String {
    match n {
        0 => "   ⋮".to_owned(),
        1 => "   ⋮  1 row the same".to_owned(),
        n => format!("   ⋮  {n} rows the same"),
    }
}

/// The rows between two lines of the comparison, counting what gaps leave out.
fn skipped_rows(comparison: &Comparison, from: usize, to: usize) -> usize {
    comparison.lines[from.min(to)..to]
        .iter()
        .map(|line| match line {
            Line::Row(Pair { .. }) => 1,
            Line::Gap(n) => *n,
        })
        .sum::<usize>()
        .saturating_sub(usize::from(from == 0 && comparison.header))
}

/// Whether a line of the comparison is a change worth showing.
fn interesting(comparison: &Comparison, index: usize) -> bool {
    let Line::Row(row) = comparison.lines[index] else {
        return false;
    };
    if comparison.row_change(row) != Change::Same {
        return true;
    }
    // A column added or removed shows in the header, or in the first row without one.
    let columns_changed = comparison
        .columns
        .iter()
        .any(|&c| comparison.column_change(c) != Change::Same);
    columns_changed && index == 0
}

/// The ranges of lines to show: every change with `context` rows around it, merged where
/// they meet. The header is drawn on top of every hunk, so it is not part of one.
fn hunks(comparison: &Comparison, context: usize) -> Vec<std::ops::Range<usize>> {
    let total = comparison.lines.len();
    let first = usize::from(comparison.header);
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for index in 0..total {
        if !interesting(comparison, index) {
            continue;
        }
        let start = index.saturating_sub(context).max(first);
        let end = (index + context + 1).min(total).max(start);
        match out.last_mut() {
            Some(last) if start <= last.end => last.end = last.end.max(end),
            _ => out.push(start..end),
        }
    }
    // A change only to the header (a renamed or new column) still gets its hunk.
    if out.is_empty() && (0..total).any(|i| interesting(comparison, i)) {
        out.push(first..(first + context).min(total));
    }
    out
}

/// The text a cell shows in the output.
fn cell_text(change: Change, old: &str, new: &str, color: bool) -> String {
    match change {
        Change::Changed => diff::both(old, new),
        // Without color, an arrow says which way the text went.
        Change::Added if !color => format!("{}{new}", diff::ARROW.trim_start()),
        Change::Removed if !color => format!("{old}{}", diff::ARROW.trim_end()),
        Change::Same | Change::Added => new.to_owned(),
        Change::Removed => old.to_owned(),
    }
}

/// What happened to a cell, given its row's change.
fn cell_change(comparison: &Comparison, row: Pair, column: Pair) -> Change {
    let (old, new) = comparison.texts(row, column);
    match comparison.row_change(row) {
        whole @ (Change::Added | Change::Removed) => {
            if old == new {
                Change::Same
            } else {
                whole
            }
        }
        _ => diff::cell_change(old, new),
    }
}

/// A slot of a hunk's table: a column shown (its index in the hunk's sheet and in the
/// comparison) or `⋯` for columns left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Column(usize, usize),
    Skipped,
}

/// The pieces of a changed cell's lines: its old text, the arrow, its new text.
type Halves = Vec<Vec<(Part, String)>>;

/// What every row of a hunk is drawn with.
struct Table<'a> {
    comparison: &'a Comparison,
    sheet: Sheet,
    layout: Layout,
    slots: Vec<Slot>,
    /// The widths of the old and new row numbers.
    digits: (usize, usize),
    painter: &'a Painter,
}

fn write_hunk(
    out: &mut String,
    comparison: &Comparison,
    range: std::ops::Range<usize>,
    options: &TextOptions,
    p: &Painter,
) {
    let first_line = range.start;
    let header = comparison.header.then_some(Pair::both(0, 0));
    let rows: Vec<Option<Pair>> = comparison.lines[range]
        .iter()
        .map(|line| match line {
            Line::Row(pair) => Some(*pair),
            Line::Gap(_) => None,
        })
        .collect();
    // The first column, to know the rows by, and every column that changed here.
    let all_rows = || header.into_iter().chain(rows.iter().flatten().copied());
    let shown: Vec<usize> = (0..comparison.columns.len())
        .filter(|&c| {
            let column = comparison.columns[c];
            c == 0
                || comparison.column_change(column) != Change::Same
                || all_rows().any(|row| cell_change(comparison, row, column) != Change::Same)
        })
        .collect();
    let mut slots = Vec::new();
    for (i, &c) in shown.iter().enumerate() {
        if c > i.checked_sub(1).map_or(0, |prev| shown[prev] + 1) {
            slots.push(Slot::Skipped);
        }
        slots.push(Slot::Column(i, c));
    }
    if shown
        .last()
        .is_some_and(|&c| c + 1 < comparison.columns.len())
    {
        slots.push(Slot::Skipped);
    }
    let texts = |row: Pair| -> Vec<String> {
        let whole_row = matches!(comparison.row_change(row), Change::Added | Change::Removed);
        shown
            .iter()
            .map(|&c| {
                let column = comparison.columns[c];
                let (old, new) = comparison.texts(row, column);
                let change = cell_change(comparison, row, column);
                // Arrows only where nothing else tells: a cell filled or emptied in a row
                // and a column that both sheets have.
                cell_text(change, old, new, p.color || whole_row || !column.matched())
            })
            .collect()
    };
    let table: Vec<Vec<String>> = all_rows().map(texts).collect();
    let sheet = Sheet::from_rows(table);
    let layout = Layout::new(&sheet, options.limits);
    let width = |numbers: &dyn Fn(Pair) -> Option<usize>| {
        all_rows()
            .filter_map(numbers)
            .max()
            .unwrap_or(1)
            .to_string()
            .len()
    };
    let digits = (
        width(&|row: Pair| row.old.map(|o| comparison.old_numbers[o])),
        width(&|row: Pair| row.new.map(|n| comparison.new_numbers[n])),
    );
    let table = Table {
        comparison,
        sheet,
        layout,
        slots,
        digits,
        painter: p,
    };
    write_letters(out, &table);
    let mut sheet_row = 0;
    if let Some(row) = header {
        write_row(out, &table, row, sheet_row, true);
        sheet_row += 1;
        write_rule(out, &table);
    }
    for (k, row) in rows.iter().enumerate() {
        if let Some(row) = row {
            write_row(out, &table, *row, sheet_row, false);
            sheet_row += 1;
        } else if let Line::Gap(n) = comparison.lines[first_line + k] {
            let _ = writeln!(out, "{}", p.paint(&same_rows(n), DIM));
        }
    }
}

impl Table<'_> {
    /// The width of the mark and the row numbers, before the grid line: "~ 12 13 ".
    fn gutter(&self) -> usize {
        self.digits.0 + self.digits.1 + 4
    }
}

/// The column letters, with the mark of a column added, removed or renamed.
fn write_letters(out: &mut String, table: &Table) {
    let (comparison, p) = (table.comparison, table.painter);
    let mut line = " ".repeat(table.gutter() + 1);
    for slot in &table.slots {
        match *slot {
            Slot::Skipped => line.push_str(&p.paint(" ⋯ ", DIM)),
            Slot::Column(i, c) => {
                let column = comparison.columns[c];
                let change = comparison.column_change(column);
                let name = match change {
                    Change::Same => column.name(),
                    change => format!("{}{}", change.mark(), column.name()),
                };
                let width = table.layout.width(i) + 2;
                let style = match change {
                    Change::Added => BOLD_GREEN,
                    Change::Removed => BOLD_RED,
                    Change::Changed => BOLD_YELLOW,
                    Change::Same => DIM,
                };
                line.push_str(&p.paint(&format!("{name:^width$}"), style));
            }
        }
        line.push(' ');
    }
    let _ = writeln!(out, "{}", line.trim_end());
}

/// The rule under the header.
fn write_rule(out: &mut String, table: &Table) {
    let mut rule = "─".repeat(table.gutter());
    for slot in &table.slots {
        rule.push('┼');
        let width = match *slot {
            Slot::Skipped => 3,
            Slot::Column(i, _) => table.layout.width(i) + 2,
        };
        rule.push_str(&"─".repeat(width));
    }
    let _ = writeln!(out, "{}", table.painter.paint(&rule, DIM));
}

fn write_row(out: &mut String, table: &Table, row: Pair, sheet_row: usize, is_header: bool) {
    let (comparison, p) = (table.comparison, table.painter);
    let (sheet, layout) = (&table.sheet, &table.layout);
    let change = if is_header && comparison.row_change(row) == Change::Changed {
        Change::Same
    } else {
        comparison.row_change(row)
    };
    let (mark_style, row_style) = match change {
        Change::Added => (BOLD_GREEN, GREEN),
        Change::Removed => (BOLD_RED, RED),
        Change::Changed => (BOLD_YELLOW, ""),
        Change::Same => ("", ""),
    };
    let base = if is_header { BOLD } else { row_style };
    let height = layout.height(sheet, sheet_row);
    let columns = sheet.columns();
    let cells: Vec<Vec<String>> = (0..columns)
        .map(|i| layout.cell_lines(sheet.cell(sheet_row, i), i))
        .collect();
    // The old and new halves of the changed cells, line by line.
    let parts: Vec<Option<Halves>> = table
        .slots
        .iter()
        .filter_map(|slot| match *slot {
            Slot::Column(i, c) => Some((i, c)),
            Slot::Skipped => None,
        })
        .map(|(i, c)| {
            let column = comparison.columns[c];
            (cell_change(comparison, row, column) == Change::Changed).then(|| {
                let (old, _) = comparison.texts(row, column);
                diff::split_both(&cells[i], old)
            })
        })
        .collect();
    let (old_digits, new_digits) = table.digits;
    for line in 0..height {
        let number = |n: Option<usize>, numbers: &[usize]| match n {
            Some(n) if line == 0 => numbers[n].to_string(),
            _ => String::new(),
        };
        let old = number(row.old, &comparison.old_numbers);
        let new = number(row.new, &comparison.new_numbers);
        let mark = if line == 0 { change.mark() } else { ' ' };
        let _ = write!(
            out,
            "{} {} {} {}",
            p.paint(&mark.to_string(), mark_style),
            p.paint(&format!("{old:>old_digits$}"), DIM),
            p.paint(&format!("{new:>new_digits$}"), DIM),
            p.paint("│", DIM)
        );
        for (k, slot) in table.slots.iter().enumerate() {
            let Slot::Column(i, c) = *slot else {
                out.push_str(&p.paint(" ⋯ ", DIM));
                if k + 1 < table.slots.len() {
                    out.push_str(&p.paint("│", DIM));
                }
                continue;
            };
            let column = comparison.columns[c];
            let cell_change = cell_change(comparison, row, column);
            let content = cells[i].get(line).map_or("", String::as_str);
            let width = layout.width(i);
            let padding = width.saturating_sub(wrap::width(content));
            let numeric = crate::number::parse(sheet.cell(sheet_row, i)).is_some();
            let (left, right) = if numeric { (padding, 0) } else { (0, padding) };
            out.push(' ');
            out.push_str(&" ".repeat(left));
            if let Some(Some(parts)) = parts.get(i)
                && p.color
            {
                for (part, text) in parts.get(line).into_iter().flatten() {
                    let style = match part {
                        Part::Old => STRUCK_RED,
                        Part::Arrow => DIM,
                        Part::New => GREEN,
                    };
                    out.push_str(&p.paint(text, style));
                }
            } else {
                let style = match (cell_change, change) {
                    (_, Change::Added | Change::Removed) | (Change::Same, _) => base,
                    (Change::Added, _) => GREEN,
                    (Change::Removed, _) => STRUCK_RED,
                    (Change::Changed, _) => YELLOW,
                };
                out.push_str(&p.paint(content, style));
            }
            out.push_str(&" ".repeat(right));
            out.push(' ');
            if k + 1 < table.slots.len() {
                out.push_str(&p.paint("│", DIM));
            }
        }
        let trimmed = out.trim_end_matches(' ').len();
        out.truncate(trimmed);
        out.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::Options;

    fn text(old: &str, new: &str, context: usize) -> String {
        let sheet = |t: &str| Sheet::parse(t.as_bytes(), b',').unwrap();
        let c = Comparison::new(
            sheet(old),
            sheet(new),
            &Options {
                header: true,
                key: None,
            },
        )
        .unwrap();
        render(
            &c,
            "old.csv → new.csv",
            &TextOptions {
                color: false,
                context,
                limits: Limits::default(),
            },
        )
    }

    #[test]
    fn changed_rows_show_with_their_context_and_the_header() {
        let old: String = std::iter::once("id,name,city,total\n".to_owned())
            .chain((1..=20).map(|i| format!("{i},n{i},c{i},{i}\n")))
            .collect();
        let new = old
            .replace("5,n5,c5,5\n", "5,n5,c5,50\n")
            .replace("15,n15,c15,15\n", "")
            + "21,n21,c21,21\n";
        let out = text(&old, &new, 1);
        assert!(out.contains("old.csv → new.csv"), "{out}");
        assert!(out.contains("rows +1 -1 ~1"), "{out}");
        // Where only a cell changed: the first column and that cell's.
        let first_hunk = out.split("rows the same").nth(1).unwrap();
        assert!(first_hunk.contains("total"), "{out}");
        assert!(!first_hunk.contains("city"), "{out}");
        assert!(out.contains("5 → 50"), "{out}");
        // The old and the new row number.
        assert!(out.contains("~ 6 6 │   5 │ ⋯ │ 5 → 50"), "{out}");
        assert!(out.contains("- 16    │  15"), "{out}");
        assert!(out.contains("+    21 │  21"), "{out}");
        // Columns left out between those shown.
        assert!(out.contains("│ ⋯ │"), "{out}");
        // Unchanged rows far from a change are left out and counted.
        assert!(!out.contains("│ 10 "), "{out}");
        assert!(out.contains("rows the same"), "{out}");
        // The header is drawn on top of every hunk.
        assert_eq!(out.matches("│ id").count(), 3, "{out}");
    }

    #[test]
    fn identical_sheets_say_so() {
        let out = text("a,b\n1,2\n", "a,b\n1,2\n", 3);
        assert!(out.contains("no changes"), "{out}");
        assert!(!out.contains('│'), "{out}");
    }

    #[test]
    fn a_new_column_shows_in_the_header() {
        let out = text(
            "id,name\n1,Ana\n2,Bia\n",
            "id,name,email\n1,Ana,a@x\n2,Bia,b@x\n",
            1,
        );
        assert!(out.contains("+C"), "{out}");
        assert!(out.contains("email"), "{out}");
        assert!(out.contains("a@x"), "{out}");
    }

    #[test]
    fn colors_mark_old_and_new() {
        let sheet = |t: &str| Sheet::parse(t.as_bytes(), b',').unwrap();
        let c = Comparison::new(
            sheet("id,v\n1,a\n"),
            sheet("id,v\n1,b\n"),
            &Options {
                header: true,
                key: None,
            },
        )
        .unwrap();
        let out = render(
            &c,
            "t",
            &TextOptions {
                color: true,
                context: 1,
                limits: Limits::default(),
            },
        );
        assert!(
            out.contains("\x1b[31;9ma\x1b[0m\x1b[2m → \x1b[0m\x1b[32mb\x1b[0m"),
            "{out:?}"
        );
    }
}
