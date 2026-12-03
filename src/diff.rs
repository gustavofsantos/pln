//! Comparing two sheets: which columns and rows of the old one are which of the new one, and
//! what happened to each cell.
//!
//! Columns are matched by their header text when the sheets have a header, else by position.
//! Rows are matched as a line diff matches lines (patience diff, with a longest common
//! subsequence where no row is unique), or by a key column when one is given. A run of rows
//! that the old sheet has and the new one does not, next to a run the new one has and the old
//! does not, is then paired row by row where rows look alike: such a pair is one row whose
//! cells changed, not a row removed and another added.

use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Range;

use crate::sheet::{Sheet, column_name};

/// What separates the old text from the new in a changed cell shown with both.
pub const ARROW: &str = " → ";

/// A row or a column of the comparison: its index in the old sheet, in the new one, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pair {
    pub old: Option<usize>,
    pub new: Option<usize>,
}

impl Pair {
    pub fn both(old: usize, new: usize) -> Self {
        Self {
            old: Some(old),
            new: Some(new),
        }
    }

    pub fn old(old: usize) -> Self {
        Self {
            old: Some(old),
            new: None,
        }
    }

    pub fn new(new: usize) -> Self {
        Self {
            old: None,
            new: Some(new),
        }
    }

    /// The letter of a column: the new sheet's, or the old one's for a column only it has.
    pub fn name(self) -> String {
        column_name(self.new.or(self.old).unwrap_or(0))
    }

    /// Whether both sheets have it.
    pub fn matched(self) -> bool {
        self.old.is_some() && self.new.is_some()
    }
}

/// What happened to a cell, a row or a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Same,
    /// Only in the new sheet; for a cell, empty before.
    Added,
    /// Only in the old sheet; for a cell, empty after.
    Removed,
    /// In both, with different text: for a row, in some cell of a column both sheets have;
    /// for a column, its header.
    Changed,
}

impl Change {
    /// The mark in front of a row: `+`, `-`, `~` or a blank.
    pub fn mark(self) -> char {
        match self {
            Change::Same => ' ',
            Change::Added => '+',
            Change::Removed => '-',
            Change::Changed => '~',
        }
    }
}

/// A line of the comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Row(Pair),
    /// Rows left out because they are the same in both (a patch shows only what is around
    /// its changes): how many lines of the new file, 0 when unknown.
    Gap(usize),
}

/// How to compare.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// Whether the first row names the columns.
    pub header: bool,
    /// The column that identifies a row: a header name, a column letter or a number from 1.
    pub key: Option<String>,
}

/// Two sheets and how their rows and columns match.
#[derive(Debug, Clone)]
pub struct Comparison {
    pub old: Sheet,
    pub new: Sheet,
    /// The number shown for each row of `old` and of `new` (the line it starts on, for a
    /// patch).
    pub old_numbers: Vec<usize>,
    pub new_numbers: Vec<usize>,
    pub columns: Vec<Pair>,
    pub lines: Vec<Line>,
    /// Whether `lines[0]` pairs the two headers.
    pub header: bool,
}

/// How much changed, for a summary line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub rows_added: usize,
    pub rows_removed: usize,
    pub rows_changed: usize,
    pub cells_changed: usize,
    pub columns_added: usize,
    pub columns_removed: usize,
    pub columns_renamed: usize,
}

impl Stats {
    pub fn is_empty(&self) -> bool {
        *self == Stats::default()
    }
}

impl Comparison {
    /// Compares two whole sheets.
    pub fn new(old: Sheet, new: Sheet, options: &Options) -> Result<Self, String> {
        let header = options.header && old.rows() > 0 && new.rows() > 0;
        let columns = align_columns(&old, &new, header);
        let key = resolve_key(options.key.as_deref(), &old, &new, &columns, header)?;
        let start = usize::from(header);
        let mut rows = Vec::new();
        if header {
            rows.push(Pair::both(0, 0));
        }
        rows.extend(align_rows(
            &old,
            &new,
            start..old.rows(),
            start..new.rows(),
            &columns,
            key,
        ));
        Ok(Self {
            old_numbers: (1..=old.rows()).collect(),
            new_numbers: (1..=new.rows()).collect(),
            old,
            new,
            columns,
            lines: rows.into_iter().map(Line::Row).collect(),
            header,
        })
    }

    /// Compares the pieces of a file a patch shows. `hunks` are the old and new rows of each
    /// hunk, as ranges of `old` and `new`, and how many lines of the new file come before it
    /// that the patch leaves out. The header is known only when the first hunk starts on the
    /// first line of both files.
    pub fn from_hunks(
        old: Sheet,
        new: Sheet,
        numbers: (Vec<usize>, Vec<usize>),
        hunks: &[(Range<usize>, Range<usize>, usize)],
        options: &Options,
    ) -> Result<Self, String> {
        let (old_numbers, new_numbers) = numbers;
        let header = options.header
            && hunks.first().is_some_and(|(o, n, _)| {
                !o.is_empty()
                    && !n.is_empty()
                    && old_numbers.get(o.start) == Some(&1)
                    && new_numbers.get(n.start) == Some(&1)
            });
        let columns = align_columns(&old, &new, header);
        let key = resolve_key(options.key.as_deref(), &old, &new, &columns, header)?;
        let mut lines = Vec::new();
        for (index, (o, n, skipped)) in hunks.iter().enumerate() {
            if *skipped > 0 || index > 0 {
                lines.push(Line::Gap(*skipped));
            }
            let (mut o, mut n) = (o.clone(), n.clone());
            if header && index == 0 {
                lines.push(Line::Row(Pair::both(0, 0)));
                o.start += 1;
                n.start += 1;
            }
            lines.extend(
                align_rows(&old, &new, o, n, &columns, key)
                    .into_iter()
                    .map(Line::Row),
            );
        }
        Ok(Self {
            old,
            new,
            old_numbers,
            new_numbers,
            columns,
            lines,
            header,
        })
    }

    /// The old and new text of a cell; empty where a side has no such row or column.
    pub fn texts(&self, row: Pair, column: Pair) -> (&str, &str) {
        fn text(sheet: &Sheet, r: Option<usize>, c: Option<usize>) -> &str {
            match (r, c) {
                (Some(r), Some(c)) => sheet.cell(r, c),
                _ => "",
            }
        }
        (
            text(&self.old, row.old, column.old),
            text(&self.new, row.new, column.new),
        )
    }

    pub fn cell_change(&self, row: Pair, column: Pair) -> Change {
        let (old, new) = self.texts(row, column);
        cell_change(old, new)
    }

    /// Added or removed for a row one sheet lacks; Changed when a cell of a column both
    /// sheets have differs. A column added or removed does not change the rows by itself.
    pub fn row_change(&self, row: Pair) -> Change {
        match (row.old, row.new) {
            (None, _) => Change::Added,
            (_, None) => Change::Removed,
            _ => {
                let changed = self
                    .columns
                    .iter()
                    .filter(|c| c.matched())
                    .any(|&c| self.cell_change(row, c) != Change::Same);
                if changed {
                    Change::Changed
                } else {
                    Change::Same
                }
            }
        }
    }

    /// Added or removed for a column one sheet lacks; Changed when its header was renamed.
    pub fn column_change(&self, column: Pair) -> Change {
        match (column.old, column.new) {
            (None, _) => Change::Added,
            (_, None) => Change::Removed,
            _ if self.header && self.cell_change(Pair::both(0, 0), column) != Change::Same => {
                Change::Changed
            }
            _ => Change::Same,
        }
    }

    /// The number of a row: the new sheet's, or the old one's for a row only it has.
    pub fn row_number(&self, row: Pair) -> usize {
        match (row.old, row.new) {
            (_, Some(new)) => self.new_numbers.get(new).copied().unwrap_or(new + 1),
            (Some(old), None) => self.old_numbers.get(old).copied().unwrap_or(old + 1),
            (None, None) => 0,
        }
    }

    pub fn stats(&self) -> Stats {
        let mut stats = Stats::default();
        for line in &self.lines {
            let Line::Row(row) = *line else { continue };
            match self.row_change(row) {
                Change::Added => stats.rows_added += 1,
                Change::Removed => stats.rows_removed += 1,
                Change::Changed => {
                    if !(self.header && row == Pair::both(0, 0)) {
                        stats.rows_changed += 1;
                    }
                    stats.cells_changed += self
                        .columns
                        .iter()
                        .filter(|c| c.matched() && self.cell_change(row, **c) != Change::Same)
                        .count();
                }
                Change::Same => {}
            }
        }
        for &column in &self.columns {
            match self.column_change(column) {
                Change::Added => stats.columns_added += 1,
                Change::Removed => stats.columns_removed += 1,
                Change::Changed => stats.columns_renamed += 1,
                Change::Same => {}
            }
        }
        stats
    }
}

/// What happened to a cell whose text was `old` and is `new`.
pub fn cell_change(old: &str, new: &str) -> Change {
    if old == new {
        Change::Same
    } else if old.is_empty() {
        Change::Added
    } else if new.is_empty() {
        Change::Removed
    } else {
        Change::Changed
    }
}

/// The text a changed cell shows with both its versions.
pub fn both(old: &str, new: &str) -> String {
    format!("{old}{ARROW}{new}")
}

/// Which part of a cell shown with both versions a piece of text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Old,
    Arrow,
    New,
}

/// Splits the lines a cell shown as `both(old, new)` wraps to into its old text, the arrow and
/// its new text. The arrow is the first `→` after those the old text holds; wrapping keeps
/// every `→`, so it is found on whatever line it landed.
pub fn split_both(lines: &[String], old: &str) -> Vec<Vec<(Part, String)>> {
    let arrow = ARROW.trim();
    let mut skip = old.matches(arrow).count();
    let mut part = Part::Old;
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        let mut pieces: Vec<(Part, String)> = Vec::new();
        let mut rest = line.as_str();
        while part == Part::Old {
            let Some(at) = rest.find(arrow) else { break };
            if skip > 0 {
                skip -= 1;
                let end = at + arrow.len();
                push_piece(&mut pieces, Part::Old, &rest[..end]);
                rest = &rest[end..];
                continue;
            }
            // The blanks around the arrow go with it, so the old text is struck out alone.
            let before = rest[..at].trim_end();
            push_piece(&mut pieces, Part::Old, before);
            push_piece(
                &mut pieces,
                Part::Arrow,
                &rest[before.len()..at + arrow.len()],
            );
            rest = &rest[at + arrow.len()..];
            let after = rest.trim_start();
            push_piece(&mut pieces, Part::Arrow, &rest[..rest.len() - after.len()]);
            rest = after;
            part = Part::New;
        }
        push_piece(&mut pieces, part, rest);
        out.push(pieces);
    }
    out
}

fn push_piece(pieces: &mut Vec<(Part, String)>, part: Part, text: &str) {
    if text.is_empty() {
        return;
    }
    match pieces.last_mut() {
        Some((last, existing)) if *last == part => existing.push_str(text),
        _ => pieces.push((part, text.to_owned())),
    }
}

// ----- columns ---------------------------------------------------------------------------

/// Columns with the same header text match, in order; without a header, columns match by
/// position. Of the columns left between two matches, an old and a new one in the same place
/// whose cells are mostly the same are one column renamed.
fn align_columns(old: &Sheet, new: &Sheet, header: bool) -> Vec<Pair> {
    if !header {
        return (0..old.columns().max(new.columns()))
            .map(|c| Pair {
                old: (c < old.columns()).then_some(c),
                new: (c < new.columns()).then_some(c),
            })
            .collect();
    }
    let a: Vec<&str> = old.row(0).collect();
    let b: Vec<&str> = new.row(0).collect();
    let pairs = align(&a, &b);
    pair_runs(&pairs, false, |o, n| {
        // Compare the columns row by row, as far as both go: a sample is enough.
        let rows = old.rows().min(new.rows()).min(1000);
        let (mut same, mut total) = (0, 0);
        for row in 1..rows {
            let (x, y) = (old.cell(row, o), new.cell(row, n));
            if x.is_empty() && y.is_empty() {
                continue;
            }
            total += 1;
            same += usize::from(x == y);
        }
        total > 0 && same * 2 >= total
    })
}

/// The column `key` names, in both sheets.
fn resolve_key(
    key: Option<&str>,
    old: &Sheet,
    new: &Sheet,
    columns: &[Pair],
    header: bool,
) -> Result<Option<(usize, usize)>, String> {
    let Some(key) = key else { return Ok(None) };
    let by_title = |sheet: &Sheet, side: fn(&Pair) -> Option<usize>| {
        header
            .then(|| {
                columns
                    .iter()
                    .filter_map(side)
                    .find(|&c| sheet.cell(0, c) == key)
            })
            .flatten()
    };
    let new_column = by_title(new, |p| p.new)
        .or_else(|| {
            by_title(old, |p| p.old).and_then(|o| columns.iter().find(|p| p.old == Some(o))?.new)
        })
        .or_else(|| parse_column(key));
    let pair = new_column.and_then(|n| columns.iter().find(|p| p.new == Some(n)));
    match pair {
        Some(Pair {
            old: Some(o),
            new: Some(n),
        }) => Ok(Some((*o, *n))),
        _ => Err(format!("--key: no column {key:?} in both sheets")),
    }
}

/// A column letter (`C`, `AB`) or number from 1 (`3`), as an index.
fn parse_column(text: &str) -> Option<usize> {
    if let Ok(number) = text.parse::<usize>() {
        return number.checked_sub(1);
    }
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_alphabetic()) || text.len() > 4 {
        return None;
    }
    let mut index = 0usize;
    for c in text.to_ascii_uppercase().bytes() {
        index = index * 26 + usize::from(c - b'A') + 1;
    }
    Some(index - 1)
}

// ----- rows ------------------------------------------------------------------------------

/// Matches the rows `old_rows` of `old` with the rows `new_rows` of `new`.
fn align_rows(
    old: &Sheet,
    new: &Sheet,
    old_rows: Range<usize>,
    new_rows: Range<usize>,
    columns: &[Pair],
    key: Option<(usize, usize)>,
) -> Vec<Pair> {
    let matched: Vec<(usize, usize)> = columns
        .iter()
        .filter_map(|c| Some((c.old?, c.new?)))
        .collect();
    if let Some(key) = key {
        return align_by_key(old, new, old_rows, new_rows, key);
    }
    // A row is the text of the columns both sheets have.
    let project = |sheet: &Sheet, row: usize, side: fn(&(usize, usize)) -> usize| {
        let mut text = String::new();
        for column in &matched {
            text.push_str(sheet.cell(row, side(column)));
            text.push('\u{1f}');
        }
        text
    };
    let a: Vec<String> = old_rows.clone().map(|r| project(old, r, |c| c.0)).collect();
    let b: Vec<String> = new_rows.clone().map(|r| project(new, r, |c| c.1)).collect();
    let pairs = align(&a, &b).into_iter().map(|p| Pair {
        old: p.old.map(|o| o + old_rows.start),
        new: p.new.map(|n| n + new_rows.start),
    });
    pair_runs(&pairs.collect::<Vec<_>>(), true, |o, n| {
        rows_alike(old, new, o, n, &matched)
    })
}

/// Whether two rows look like one row edited: their first common column holds the same text
/// (often an id or a name), or at least half of the cells that hold something are the same.
fn rows_alike(old: &Sheet, new: &Sheet, o: usize, n: usize, columns: &[(usize, usize)]) -> bool {
    if let Some(&(a, b)) = columns.first() {
        let first = old.cell(o, a);
        if !first.is_empty() && first == new.cell(n, b) {
            return true;
        }
    }
    let (mut same, mut total) = (0, 0);
    for &(a, b) in columns {
        let (x, y) = (old.cell(o, a), new.cell(n, b));
        if x.is_empty() && y.is_empty() {
            continue;
        }
        total += 1;
        same += usize::from(x == y);
    }
    same > 0 && same * 2 >= total
}

/// Rows with the same text in the key column match, wherever they are. A row only the old
/// sheet has stays after the row it followed.
fn align_by_key(
    old: &Sheet,
    new: &Sheet,
    old_rows: Range<usize>,
    new_rows: Range<usize>,
    (old_key, new_key): (usize, usize),
) -> Vec<Pair> {
    let mut index: HashMap<&str, usize> = HashMap::new();
    for row in old_rows.clone() {
        let key = old.cell(row, old_key);
        if !key.is_empty() {
            index.entry(key).or_insert(row);
        }
    }
    let mut old_match: HashMap<usize, usize> = HashMap::new();
    let mut new_match = Vec::with_capacity(new_rows.len());
    for row in new_rows.clone() {
        let found = index
            .get(new.cell(row, new_key))
            .copied()
            .filter(|o| !old_match.contains_key(o));
        if let Some(o) = found {
            old_match.insert(o, row);
        }
        new_match.push(found);
    }
    // after[0]: before the first new row; after[k + 1]: after new row k (relative).
    let mut after: Vec<Vec<usize>> = vec![Vec::new(); new_rows.len() + 1];
    let mut anchor = 0;
    for row in old_rows {
        match old_match.get(&row) {
            Some(&n) => anchor = n - new_rows.start + 1,
            None => after[anchor].push(row),
        }
    }
    let mut out = Vec::new();
    out.extend(after[0].iter().map(|&o| Pair::old(o)));
    for (k, row) in new_rows.enumerate() {
        out.push(Pair {
            old: new_match[k],
            new: Some(row),
        });
        out.extend(after[k + 1].iter().map(|&o| Pair::old(o)));
    }
    out
}

/// In every run of unmatched entries between two matches, pairs an old entry with a new one
/// when `alike` says so, keeping both orders; with `pair_single`, a run of one old and one new
/// entry is always a pair. The rest stay unmatched.
fn pair_runs(pairs: &[Pair], pair_single: bool, alike: impl Fn(usize, usize) -> bool) -> Vec<Pair> {
    /// How far ahead among the new entries an old one looks for its pair.
    const WINDOW: usize = 16;
    let mut out = Vec::with_capacity(pairs.len());
    let mut i = 0;
    while i < pairs.len() {
        if pairs[i].matched() {
            out.push(pairs[i]);
            i += 1;
            continue;
        }
        let start = i;
        while i < pairs.len() && !pairs[i].matched() {
            i += 1;
        }
        let run = &pairs[start..i];
        let olds: Vec<usize> = run.iter().filter_map(|p| p.old).collect();
        let news: Vec<usize> = run.iter().filter_map(|p| p.new).collect();
        let single = pair_single && olds.len() == 1 && news.len() == 1;
        let mut next = 0;
        for &o in &olds {
            let end = (next + WINDOW).min(news.len());
            if let Some(k) = (next..end).find(|&k| single || alike(o, news[k])) {
                out.extend(news[next..k].iter().map(|&n| Pair::new(n)));
                out.push(Pair::both(o, news[k]));
                next = k + 1;
            } else {
                out.push(Pair::old(o));
            }
        }
        out.extend(news[next..].iter().map(|&n| Pair::new(n)));
    }
    out
}

/// The largest table the longest-common-subsequence fallback fills, in cells.
const LCS_LIMIT: usize = 4_000_000;

/// Matches two sequences as a line diff does: what both start and end with, then the items
/// that occur once in each (patience diff), then, between those, the longest common
/// subsequence when it is small enough to find.
pub fn align<T: Eq + Hash>(a: &[T], b: &[T]) -> Vec<Pair> {
    let mut out = Vec::with_capacity(a.len().max(b.len()));
    align_range(a, b, 0..a.len(), 0..b.len(), &mut out);
    out
}

fn align_range<T: Eq + Hash>(
    a: &[T],
    b: &[T],
    mut ar: Range<usize>,
    mut br: Range<usize>,
    out: &mut Vec<Pair>,
) {
    while !ar.is_empty() && !br.is_empty() && a[ar.start] == b[br.start] {
        out.push(Pair::both(ar.start, br.start));
        ar.start += 1;
        br.start += 1;
    }
    let mut suffix = 0;
    while !ar.is_empty() && !br.is_empty() && a[ar.end - 1] == b[br.end - 1] {
        ar.end -= 1;
        br.end -= 1;
        suffix += 1;
    }
    if ar.is_empty() || br.is_empty() {
        out.extend(ar.clone().map(Pair::old));
        out.extend(br.clone().map(Pair::new));
    } else {
        let anchors = unique_anchors(a, b, ar.clone(), br.clone());
        if !anchors.is_empty() {
            let (mut i, mut j) = (ar.start, br.start);
            for (x, y) in anchors {
                align_range(a, b, i..x, j..y, out);
                out.push(Pair::both(x, y));
                i = x + 1;
                j = y + 1;
            }
            align_range(a, b, i..ar.end, j..br.end, out);
        } else if ar.len().saturating_mul(br.len()) <= LCS_LIMIT {
            lcs(a, b, ar.clone(), br.clone(), out);
        } else {
            out.extend(ar.clone().map(Pair::old));
            out.extend(br.clone().map(Pair::new));
        }
    }
    out.extend((0..suffix).map(|k| Pair::both(ar.end + k, br.end + k)));
}

/// The items that occur once in each range, as (index in a, index in b), keeping the longest
/// run in the same order in both.
fn unique_anchors<T: Eq + Hash>(
    a: &[T],
    b: &[T],
    ar: Range<usize>,
    br: Range<usize>,
) -> Vec<(usize, usize)> {
    // item -> (times in a, index in a, times in b, index in b)
    let mut seen: HashMap<&T, (usize, usize, usize, usize)> = HashMap::new();
    for i in ar {
        let entry = seen.entry(&a[i]).or_insert((0, i, 0, 0));
        entry.0 += 1;
    }
    for j in br {
        if let Some(entry) = seen.get_mut(&b[j]) {
            entry.2 += 1;
            entry.3 = j;
        }
    }
    let mut common: Vec<(usize, usize)> = seen
        .values()
        .filter(|e| e.0 == 1 && e.2 == 1)
        .map(|e| (e.1, e.3))
        .collect();
    common.sort_unstable();
    longest_increasing(&common)
}

/// The longest subsequence of `pairs` (sorted by their first index) whose second indexes
/// increase too, by patience sorting.
fn longest_increasing(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    // tails[k]: the index in `pairs` of the smallest end of a run of length k + 1.
    let mut tails: Vec<usize> = Vec::new();
    let mut previous = vec![usize::MAX; pairs.len()];
    for (i, &(_, y)) in pairs.iter().enumerate() {
        let at = tails.partition_point(|&t| pairs[t].1 < y);
        if at > 0 {
            previous[i] = tails[at - 1];
        }
        if at == tails.len() {
            tails.push(i);
        } else {
            tails[at] = i;
        }
    }
    let mut out = Vec::with_capacity(tails.len());
    let mut i = tails.last().copied().unwrap_or(usize::MAX);
    while i != usize::MAX {
        out.push(pairs[i]);
        i = previous[i];
    }
    out.reverse();
    out
}

fn lcs<T: Eq>(a: &[T], b: &[T], ar: Range<usize>, br: Range<usize>, out: &mut Vec<Pair>) {
    let (rows, columns) = (ar.len(), br.len());
    let width = columns + 1;
    // table[i * width + j]: the longest common subsequence of a[i..] and b[j..].
    let mut table = vec![0u32; (rows + 1) * width];
    for x in (0..rows).rev() {
        for y in (0..columns).rev() {
            table[x * width + y] = if a[ar.start + x] == b[br.start + y] {
                table[(x + 1) * width + y + 1] + 1
            } else {
                table[(x + 1) * width + y].max(table[x * width + y + 1])
            };
        }
    }
    let (mut x, mut y) = (0, 0);
    while x < rows && y < columns {
        if a[ar.start + x] == b[br.start + y] {
            out.push(Pair::both(ar.start + x, br.start + y));
            x += 1;
            y += 1;
        } else if table[(x + 1) * width + y] >= table[x * width + y + 1] {
            out.push(Pair::old(ar.start + x));
            x += 1;
        } else {
            out.push(Pair::new(br.start + y));
            y += 1;
        }
    }
    out.extend((ar.start + x..ar.end).map(Pair::old));
    out.extend((br.start + y..br.end).map(Pair::new));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(csv: &str) -> Sheet {
        Sheet::parse(csv.as_bytes(), b',').unwrap()
    }

    fn compare(old: &str, new: &str) -> Comparison {
        Comparison::new(
            sheet(old),
            sheet(new),
            &Options {
                header: true,
                key: None,
            },
        )
        .unwrap()
    }

    fn rows(c: &Comparison) -> Vec<(Option<usize>, Option<usize>, Change)> {
        c.lines
            .iter()
            .filter_map(|l| match *l {
                Line::Row(p) => Some((p.old, p.new, c.row_change(p))),
                Line::Gap(_) => None,
            })
            .collect()
    }

    #[test]
    fn sequences_align_as_a_line_diff() {
        let pairs = align(&["a", "b", "c", "d"], &["a", "c", "x", "d"]);
        assert_eq!(
            pairs,
            [
                Pair::both(0, 0),
                Pair::old(1),
                Pair::both(2, 1),
                Pair::new(2),
                Pair::both(3, 3)
            ]
        );
        // Repeated items, no unique ones: the LCS finds the matches.
        let pairs = align(&["x", "y", "x", "y"], &["y", "x", "y"]);
        assert_eq!(pairs.iter().filter(|p| p.matched()).count(), 3);
    }

    #[test]
    fn identical_sheets_have_no_changes() {
        let c = compare("id,name\n1,Ana\n2,Bia\n", "id,name\n1,Ana\n2,Bia\n");
        assert!(c.stats().is_empty());
    }

    #[test]
    fn added_removed_and_changed_rows() {
        let c = compare(
            "id,name,total\n1,Ana,10\n2,Bia,20\n3,Caio,30\n",
            "id,name,total\n1,Ana,10\n2,Bia,25\n4,Davi,40\n3,Caio,30\n5,Eva,50\n",
        );
        assert_eq!(
            rows(&c),
            [
                (Some(0), Some(0), Change::Same),
                (Some(1), Some(1), Change::Same),
                (Some(2), Some(2), Change::Changed),
                (None, Some(3), Change::Added),
                (Some(3), Some(4), Change::Same),
                (None, Some(5), Change::Added),
            ]
        );
        let stats = c.stats();
        assert_eq!(
            (stats.rows_added, stats.rows_removed, stats.rows_changed),
            (2, 0, 1)
        );
        assert_eq!(stats.cells_changed, 1);
    }

    #[test]
    fn every_row_edited_still_pairs_row_by_row() {
        let old: String = std::iter::once("id,v\n".to_owned())
            .chain((0..50).map(|i| format!("{i},{i}\n")))
            .collect();
        let new: String = std::iter::once("id,v\n".to_owned())
            .chain((0..50).map(|i| format!("{i},{}\n", i * 2 + 1)))
            .collect();
        let c = compare(&old, &new);
        let r = rows(&c);
        assert_eq!(r.len(), 51);
        assert!(
            r[1..]
                .iter()
                .all(|(o, n, ch)| o == n && *ch == Change::Changed)
        );
    }

    #[test]
    fn columns_match_by_header_and_renames_by_content() {
        let c = compare(
            "id,name,fax\n1,Ana,111\n2,Bia,222\n",
            "id,email,name,phone\n1,a@x,Ana,111\n2,b@x,Bia,222\n",
        );
        let changes: Vec<Change> = c.columns.iter().map(|&p| c.column_change(p)).collect();
        assert_eq!(
            changes,
            [Change::Same, Change::Added, Change::Same, Change::Changed]
        );
        // A column added is no change to the rows.
        assert_eq!(c.stats().rows_changed, 0);
        assert_eq!(c.stats().columns_added, 1);
        assert_eq!(c.stats().columns_renamed, 1);

        let c = compare("id,fax\n1,111\n", "id,email\n1,a@x\n");
        let changes: Vec<Change> = c.columns.iter().map(|&p| c.column_change(p)).collect();
        assert_eq!(changes, [Change::Same, Change::Removed, Change::Added]);
    }

    #[test]
    fn a_key_matches_rows_wherever_they_moved() {
        let c = Comparison::new(
            sheet("id,v\n1,a\n2,b\n3,c\n"),
            sheet("id,v\n3,c\n1,A\n"),
            &Options {
                header: true,
                key: Some("id".into()),
            },
        )
        .unwrap();
        assert_eq!(
            rows(&c),
            [
                (Some(0), Some(0), Change::Same),
                (Some(3), Some(1), Change::Same),
                (Some(1), Some(2), Change::Changed),
                (Some(2), None, Change::Removed),
            ]
        );
        assert!(
            Comparison::new(
                sheet("id\n1\n"),
                sheet("id\n1\n"),
                &Options {
                    header: true,
                    key: Some("nope".into())
                }
            )
            .is_err()
        );
        assert_eq!(parse_column("A"), Some(0));
        assert_eq!(parse_column("ab"), Some(27));
        assert_eq!(parse_column("3"), Some(2));
    }

    #[test]
    fn cells_emptied_or_filled_are_removed_or_added() {
        assert_eq!(cell_change("", "x"), Change::Added);
        assert_eq!(cell_change("x", ""), Change::Removed);
        assert_eq!(cell_change("x", "y"), Change::Changed);
        assert_eq!(cell_change("x", "x"), Change::Same);
    }

    #[test]
    fn both_versions_split_at_the_right_arrow() {
        let lines = vec!["a → b".to_owned(), "→ c d".to_owned()];
        let parts = split_both(&lines, "a → b");
        assert_eq!(parts[0], [(Part::Old, "a → b".to_owned())]);
        assert_eq!(
            parts[1],
            [
                (Part::Arrow, "→ ".to_owned()),
                (Part::New, "c d".to_owned())
            ]
        );
        let lines = vec![both("old", "new")];
        let parts = split_both(&lines, "old");
        assert_eq!(
            parts[0],
            [
                (Part::Old, "old".to_owned()),
                (Part::Arrow, " → ".to_owned()),
                (Part::New, "new".to_owned())
            ]
        );
    }
}
