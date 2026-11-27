//! The size of cells on screen: every column has a width, every row a height in lines.
//!
//! A column is as wide as its widest line, up to a maximum. Text wider than that wraps, and the
//! row takes the height of its tallest cell (up to a maximum of lines), so every cell of a row
//! lines up with the others.

use std::cell::RefCell;

use crate::sheet::Sheet;
use crate::wrap;

/// The limits a sheet is laid out with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The widest a column gets, in cells, not counting its padding.
    pub max_width: usize,
    /// The tallest a row gets, in lines; a cell with more shows `…` on its last line.
    pub max_lines: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_width: 30,
            max_lines: 8,
        }
    }
}

/// The narrowest a column gets.
pub const MIN_WIDTH: usize = 3;

/// Column widths, computed once, and row heights, computed when a row is first shown.
#[derive(Debug)]
pub struct Layout {
    pub limits: Limits,
    widths: Vec<usize>,
    /// 0 is "not measured yet": a row is at least one line tall.
    heights: RefCell<Vec<u16>>,
}

impl Layout {
    pub fn new(sheet: &Sheet, limits: Limits) -> Self {
        let mut widths = vec![MIN_WIDTH; sheet.columns()];
        for row in 0..sheet.rows() {
            for (column, text) in sheet.row(row).enumerate() {
                let w = wrap::widest_line(text).min(limits.max_width);
                if w > widths[column] {
                    widths[column] = w;
                }
            }
        }
        Self {
            limits,
            widths,
            heights: RefCell::new(vec![0; sheet.rows()]),
        }
    }

    /// The width of the text of `column`, without padding.
    pub fn width(&self, column: usize) -> usize {
        self.widths.get(column).copied().unwrap_or(MIN_WIDTH)
    }

    /// The lines `row` takes on screen.
    pub fn height(&self, sheet: &Sheet, row: usize) -> usize {
        let mut heights = self.heights.borrow_mut();
        let Some(slot) = heights.get_mut(row) else {
            return 1;
        };
        if *slot == 0 {
            let tallest = sheet
                .row(row)
                .enumerate()
                .map(|(column, text)| self.cell_lines_uncapped(text, column))
                .max()
                .unwrap_or(1);
            *slot =
                u16::try_from(tallest.clamp(1, self.limits.max_lines.max(1))).unwrap_or(u16::MAX);
        }
        usize::from(*slot)
    }

    fn cell_lines_uncapped(&self, text: &str, column: usize) -> usize {
        if text.is_empty() || (!text.contains('\n') && wrap::width(text) <= self.width(column)) {
            1
        } else {
            wrap::wrap(text, self.width(column)).len()
        }
    }

    /// The lines a cell shows: its text wrapped to the column, cut to `max_lines` with `…`
    /// at the end of the last one when something was left out.
    pub fn cell_lines(&self, text: &str, column: usize) -> Vec<String> {
        let width = self.width(column);
        let mut lines = wrap::wrap(text, width);
        let max = self.limits.max_lines.max(1);
        if lines.len() > max {
            lines.truncate(max);
            let last = lines.pop().unwrap_or_default();
            // Room for the mark: cut the last line one cell short when it is full.
            let marked = if wrap::width(&last) < width {
                format!("{last}…")
            } else {
                let mut cut = String::new();
                for c in last.chars() {
                    if wrap::width(&cut) + wrap::width(&c.to_string()) + 1 > width {
                        break;
                    }
                    cut.push(c);
                }
                format!("{}…", cut.trim_end())
            };
            lines.push(marked);
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(rows: &[&[&str]]) -> Sheet {
        Sheet::from_rows(
            rows.iter()
                .map(|r| r.iter().map(|s| (*s).to_owned()).collect())
                .collect(),
        )
    }

    #[test]
    fn columns_fit_their_widest_cell_within_limits() {
        let s = sheet(&[&["id", "a very long description of something"], &["1", "x"]]);
        let layout = Layout::new(
            &s,
            Limits {
                max_width: 10,
                max_lines: 8,
            },
        );
        assert_eq!(layout.width(0), MIN_WIDTH);
        assert_eq!(layout.width(1), 10);
    }

    #[test]
    fn a_row_is_as_tall_as_its_tallest_cell() {
        let s = sheet(&[&["1", "aaaa bbbb cccc", "x"], &["2", "y", "z"]]);
        let layout = Layout::new(
            &s,
            Limits {
                max_width: 4,
                max_lines: 8,
            },
        );
        assert_eq!(layout.height(&s, 0), 3);
        assert_eq!(layout.height(&s, 1), 1);
    }

    #[test]
    fn rows_stop_at_the_line_limit_and_mark_the_cut() {
        let s = sheet(&[&["a b c d e f"]]);
        let layout = Layout::new(
            &s,
            Limits {
                max_width: 3,
                max_lines: 2,
            },
        );
        assert_eq!(layout.height(&s, 0), 2);
        let lines = layout.cell_lines("a b c d e f", 0);
        assert_eq!(lines.len(), 2);
        assert!(lines[1].ends_with('…'));
        assert!(lines.iter().all(|l| wrap::width(l) <= 3));
    }
}
