//! A comparison laid out as one sheet, for the viewer: every row and column of both sheets,
//! in order, each cell holding its new text, its old text or both.

use crate::diff::{self, Change, Comparison, Line, Pair};
use crate::sheet::Sheet;

/// Which text a changed cell shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Show {
    /// `old → new`.
    #[default]
    Both,
    Old,
    New,
}

impl Show {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "both" => Some(Show::Both),
            "old" => Some(Show::Old),
            "new" => Some(Show::New),
            _ => None,
        }
    }
}

/// A comparison and how it shows.
#[derive(Debug, Clone)]
pub struct DiffView {
    pub comparison: Comparison,
    pub show: Show,
}

impl DiffView {
    pub fn new(comparison: Comparison) -> Self {
        Self {
            comparison,
            show: Show::default(),
        }
    }

    /// The sheet the viewer draws: a row per line of the comparison, a column per column.
    pub fn sheet(&self) -> Sheet {
        let c = &self.comparison;
        let rows = c
            .lines
            .iter()
            .map(|line| match *line {
                Line::Gap(_) => vec![String::new(); c.columns.len()],
                Line::Row(row) => c
                    .columns
                    .iter()
                    .map(|&column| self.text(row, column))
                    .collect(),
            })
            .collect();
        Sheet::from_rows(rows)
    }

    fn text(&self, row: Pair, column: Pair) -> String {
        let (old, new) = self.comparison.texts(row, column);
        match diff::cell_change(old, new) {
            Change::Same | Change::Added => new.to_owned(),
            Change::Removed => old.to_owned(),
            Change::Changed => match self.show {
                Show::Both => diff::both(old, new),
                Show::Old => old.to_owned(),
                Show::New => new.to_owned(),
            },
        }
    }

    fn pair(&self, row: usize) -> Option<Pair> {
        match self.comparison.lines.get(row)? {
            Line::Row(pair) => Some(*pair),
            Line::Gap(_) => None,
        }
    }

    fn column(&self, column: usize) -> Option<Pair> {
        self.comparison.columns.get(column).copied()
    }

    /// What happened to a row; `None` for a gap.
    pub fn row_change(&self, row: usize) -> Option<Change> {
        Some(self.comparison.row_change(self.pair(row)?))
    }

    /// How many rows a gap leaves out (0 when unknown); `None` for a row.
    pub fn gap(&self, row: usize) -> Option<usize> {
        match self.comparison.lines.get(row)? {
            Line::Gap(n) => Some(*n),
            Line::Row(_) => None,
        }
    }

    /// What happened to a cell, and its old and new text.
    pub fn cell(&self, row: usize, column: usize) -> (Change, &str, &str) {
        let (Some(row), Some(column)) = (self.pair(row), self.column(column)) else {
            return (Change::Same, "", "");
        };
        let (old, new) = self.comparison.texts(row, column);
        let change = match self.comparison.row_change(row) {
            whole @ (Change::Added | Change::Removed) if old != new => whole,
            _ => diff::cell_change(old, new),
        };
        (change, old, new)
    }

    pub fn column_change(&self, column: usize) -> Change {
        self.column(column)
            .map_or(Change::Same, |c| self.comparison.column_change(c))
    }

    /// The number shown for a row: the new sheet's, or the old one's for a removed row;
    /// empty for a gap.
    pub fn row_label(&self, row: usize) -> String {
        self.pair(row)
            .map(|p| self.comparison.row_number(p).to_string())
            .unwrap_or_default()
    }

    /// The letter shown for a column: the new sheet's, or the old one's for a removed column.
    pub fn column_label(&self, column: usize) -> String {
        self.column(column).map(Pair::name).unwrap_or_default()
    }

    /// The row numbered `number`: of the new sheet, else of a removed row.
    pub fn find_row(&self, number: usize) -> Option<usize> {
        let c = &self.comparison;
        let rows = || {
            c.lines.iter().enumerate().filter_map(|(i, l)| match l {
                Line::Row(p) => Some((i, *p)),
                Line::Gap(_) => None,
            })
        };
        rows()
            .find(|(_, p)| p.new.is_some() && c.row_number(*p) == number)
            .or_else(|| rows().find(|(_, p)| c.row_number(*p) == number))
            .map(|(i, _)| i)
    }

    /// Whether a row is part of a change: added, removed or with a cell changed.
    pub fn is_change(&self, row: usize) -> bool {
        self.row_change(row)
            .is_some_and(|change| change != Change::Same)
    }

    /// The first row of the `count`th block of changed rows after `row` (before it with
    /// `backward`), as vim's `]c` and `[c`.
    pub fn next_change(&self, row: usize, count: usize, backward: bool) -> Option<usize> {
        let starts = |r: usize| self.is_change(r) && (r == 0 || !self.is_change(r - 1));
        let total = self.comparison.lines.len();
        let mut found = None;
        let mut at = row;
        for _ in 0..count.max(1) {
            let next = if backward {
                (0..at).rev().find(|&r| starts(r))
            } else {
                (at + 1..total).find(|&r| starts(r))
            };
            match next {
                Some(r) => {
                    found = Some(r);
                    at = r;
                }
                None => break,
            }
        }
        found
    }

    /// The first column of `row` whose cell changed.
    pub fn first_changed_column(&self, row: usize) -> Option<usize> {
        (0..self.comparison.columns.len()).find(|&c| self.cell(row, c).0 != Change::Same)
    }

    /// A summary such as `rows +2 -1 ~3, columns +1`.
    pub fn summary(&self) -> String {
        summary(&self.comparison)
    }
}

/// How much changed, in a few words: `rows +2 -1 ~3 · columns +1 -1 ~1`, or `no changes`.
pub fn summary(comparison: &Comparison) -> String {
    let stats = comparison.stats();
    if stats.is_empty() {
        return "no changes".to_owned();
    }
    let mut parts = Vec::new();
    let mut counts = |name: &str, added: usize, removed: usize, changed: usize| {
        let mut words = Vec::new();
        if added > 0 {
            words.push(format!("+{added}"));
        }
        if removed > 0 {
            words.push(format!("-{removed}"));
        }
        if changed > 0 {
            words.push(format!("~{changed}"));
        }
        if !words.is_empty() {
            parts.push(format!("{name} {}", words.join(" ")));
        }
    };
    counts(
        "rows",
        stats.rows_added,
        stats.rows_removed,
        stats.rows_changed,
    );
    counts(
        "columns",
        stats.columns_added,
        stats.columns_removed,
        stats.columns_renamed,
    );
    if stats.cells_changed > 0 {
        let s = if stats.cells_changed == 1 { "" } else { "s" };
        parts.push(format!("{} cell{s} changed", stats.cells_changed));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::Options;

    fn view(old: &str, new: &str) -> DiffView {
        let sheet = |t: &str| Sheet::parse(t.as_bytes(), b',').unwrap();
        DiffView::new(
            Comparison::new(
                sheet(old),
                sheet(new),
                &Options {
                    header: true,
                    key: None,
                },
            )
            .unwrap(),
        )
    }

    #[test]
    fn the_merged_sheet_holds_every_row_and_column() {
        let mut v = view(
            "id,name,fax\n1,Ana,9\n2,Bia,8\n3,Caio,7\n",
            "id,name,email\n1,Ana,a@x\n2,Bea,b@x\n",
        );
        let sheet = v.sheet();
        assert_eq!(sheet.rows(), 4);
        assert_eq!(sheet.columns(), 4);
        assert_eq!(
            sheet.row(0).collect::<Vec<_>>(),
            ["id", "name", "fax", "email"]
        );
        assert_eq!(sheet.cell(2, 1), "Bia → Bea");
        assert_eq!(sheet.cell(3, 1), "Caio");
        assert_eq!(v.row_change(3), Some(Change::Removed));
        assert_eq!(v.cell(3, 1).0, Change::Removed);
        assert_eq!(v.column_change(2), Change::Removed);
        assert_eq!(v.column_change(3), Change::Added);
        assert_eq!(v.column_label(3), "C");
        assert_eq!(v.column_label(2), "C");
        assert_eq!(v.row_label(3), "4");
        v.show = Show::New;
        assert_eq!(v.sheet().cell(2, 1), "Bea");
        v.show = Show::Old;
        assert_eq!(v.sheet().cell(2, 1), "Bia");
        assert_eq!(v.summary(), "rows -1 ~1 · columns +1 -1 · 1 cell changed");
    }

    #[test]
    fn changes_are_found_block_by_block() {
        let v = view("id\n1\n2\n3\n4\n5\n6\n", "id\n1\nx\ny\n4\n5\nz\n");
        assert_eq!(v.next_change(0, 1, false), Some(2));
        // Rows 2 to 5 are 2 and 3 removed, x and y added: one block.
        assert_eq!(v.next_change(2, 1, false), Some(8));
        assert_eq!(v.next_change(0, 2, false), Some(8));
        assert_eq!(v.next_change(8, 1, true), Some(2));
        assert_eq!(v.next_change(8, 1, false), None);
    }
}
