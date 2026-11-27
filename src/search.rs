//! Finding text in the cells of a sheet.

use crate::sheet::Sheet;

/// A query, matched as plain text. Lower-case queries ignore case; a query with an upper-case
/// letter matches case exactly (vim's `smartcase`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    text: String,
    ignore_case: bool,
}

impl Query {
    pub fn new(text: &str) -> Self {
        let ignore_case = !text.chars().any(char::is_uppercase);
        Self {
            text: if ignore_case {
                text.to_lowercase()
            } else {
                text.to_owned()
            },
            ignore_case,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn matches(&self, cell: &str) -> bool {
        if self.text.is_empty() {
            return false;
        }
        if self.ignore_case && self.text.is_ascii() {
            // No allocation: an ASCII query only matches ASCII bytes.
            let needle = self.text.as_bytes();
            cell.as_bytes()
                .windows(needle.len())
                .any(|window| window.eq_ignore_ascii_case(needle))
        } else if self.ignore_case {
            cell.to_lowercase().contains(&self.text)
        } else {
            cell.contains(&self.text)
        }
    }

    /// The byte ranges of `line` the query matches, for highlighting.
    pub fn ranges(&self, line: &str) -> Vec<(usize, usize)> {
        if self.text.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if self.ignore_case {
            // Lower-casing can change byte lengths: compare char by char from each start.
            let needle: Vec<char> = self.text.chars().collect();
            let chars: Vec<(usize, char)> = line.char_indices().collect();
            let mut i = 0;
            while i < chars.len() {
                let mut j = 0;
                while j < needle.len()
                    && i + j < chars.len()
                    && chars[i + j].1.to_lowercase().eq(std::iter::once(needle[j]))
                {
                    j += 1;
                }
                if j == needle.len() {
                    let end = chars.get(i + j).map_or(line.len(), |(b, _)| *b);
                    out.push((chars[i].0, end));
                    i += j;
                } else {
                    i += 1;
                }
            }
        } else {
            let mut start = 0;
            while let Some(found) = line[start..].find(&self.text) {
                out.push((start + found, start + found + self.text.len()));
                start += found + self.text.len();
            }
        }
        out
    }
}

/// Which way a search goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Backward,
}

impl Direction {
    pub fn reverse(self) -> Self {
        match self {
            Direction::Forward => Direction::Backward,
            Direction::Backward => Direction::Forward,
        }
    }

    pub fn prompt(self) -> char {
        match self {
            Direction::Forward => '/',
            Direction::Backward => '?',
        }
    }
}

/// The next cell after `from` (row, column) that matches, in reading order, going round the
/// end of the sheet. The flag is true when the search went round.
pub fn find(
    sheet: &Sheet,
    query: &Query,
    from: (usize, usize),
    direction: Direction,
) -> Option<((usize, usize), bool)> {
    let columns = sheet.columns();
    let total = sheet.rows() * columns;
    if total == 0 || query.is_empty() {
        return None;
    }
    let start = (from.0 * columns + from.1).min(total - 1);
    for step in 1..=total {
        let (index, wrapped) = match direction {
            Direction::Forward => {
                let i = start + step;
                (i % total, i >= total)
            }
            Direction::Backward => {
                if step <= start {
                    (start - step, false)
                } else {
                    (total + start - step, true)
                }
            }
        };
        let cell = (index / columns, index % columns);
        if query.matches(sheet.cell(cell.0, cell.1)) {
            return Some((cell, wrapped));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet() -> Sheet {
        Sheet::parse(b"name,city\nAna,Recife\nBruno,Natal\nana,Natal\n", b',').unwrap()
    }

    #[test]
    fn smartcase() {
        assert!(Query::new("ana").matches("ANA"));
        assert!(!Query::new("Ana").matches("ana"));
        assert!(Query::new("Ana").matches("Ana"));
    }

    #[test]
    fn finds_forward_and_backward_and_goes_round() {
        let s = sheet();
        let q = Query::new("natal");
        assert_eq!(
            find(&s, &q, (0, 0), Direction::Forward),
            Some(((2, 1), false))
        );
        assert_eq!(
            find(&s, &q, (2, 1), Direction::Forward),
            Some(((3, 1), false))
        );
        assert_eq!(
            find(&s, &q, (3, 1), Direction::Forward),
            Some(((2, 1), true))
        );
        assert_eq!(
            find(&s, &q, (3, 1), Direction::Backward),
            Some(((2, 1), false))
        );
        assert_eq!(
            find(&s, &q, (1, 0), Direction::Backward),
            Some(((3, 1), true))
        );
        assert_eq!(
            find(&s, &Query::new("nowhere"), (0, 0), Direction::Forward),
            None
        );
    }

    #[test]
    fn a_single_match_is_found_from_itself() {
        let s = sheet();
        let q = Query::new("Recife");
        assert_eq!(
            find(&s, &q, (1, 1), Direction::Forward),
            Some(((1, 1), true))
        );
    }

    #[test]
    fn ranges_for_highlighting() {
        assert_eq!(Query::new("na").ranges("Ana Nata"), [(1, 3), (4, 6)]);
        assert_eq!(Query::new("Na").ranges("Ana Nata"), [(4, 6)]);
        assert_eq!(Query::new("é").ranges("CAFÉ café"), [(3, 5), (9, 11)]);
    }
}
