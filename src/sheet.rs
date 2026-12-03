//! The data of a spreadsheet: a grid of text cells read from a delimited file or a workbook.

use std::io::Read;
use std::path::Path;

use crate::workbook;

/// A rectangular view over the records of a file. Short records read as if padded with empty
/// cells, so every row has `columns()` cells.
#[derive(Debug, Default, Clone)]
pub struct Sheet {
    rows: Vec<Vec<String>>,
    columns: usize,
}

impl Sheet {
    pub fn from_rows(rows: Vec<Vec<String>>) -> Self {
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        Self { rows, columns }
    }

    /// Parses delimited text. Records may have different lengths and quoted fields may span
    /// lines.
    pub fn parse(text: &[u8], delimiter: u8) -> Result<Self, csv::Error> {
        Self::parse_numbered(text, delimiter).map(|(sheet, _)| sheet)
    }

    /// As `parse`, with the line of the text each row starts on, from 1. A quoted field that
    /// spans lines makes the next row start further down.
    pub fn parse_numbered(text: &[u8], delimiter: u8) -> Result<(Self, Vec<usize>), csv::Error> {
        let mut reader = csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .has_headers(false)
            .flexible(true)
            .from_reader(text);
        let mut rows = Vec::new();
        let mut lines = Vec::new();
        for record in reader.byte_records() {
            let record = record?;
            let line = record.position().map_or(lines.len() + 1, |p| {
                usize::try_from(p.line()).unwrap_or(usize::MAX)
            });
            lines.push(line);
            rows.push(
                record
                    .iter()
                    .map(|field| String::from_utf8_lossy(field).into_owned())
                    .collect(),
            );
        }
        Ok((Self::from_rows(rows), lines))
    }

    /// Reads `path` (`-` is standard input): each worksheet of a workbook, with its name, or
    /// the one sheet of a delimited file, with no name. The delimiter is `delimiter` when given,
    /// else the one the extension names (`.tsv`, `.tab`), else the one the first line suggests.
    pub fn load(path: &Path, delimiter: Option<u8>) -> Result<Vec<(Option<String>, Self)>, String> {
        let mut bytes = Vec::new();
        if path.as_os_str() == "-" {
            std::io::stdin()
                .read_to_end(&mut bytes)
                .map_err(|e| format!("cannot read standard input: {e}"))?;
        } else {
            bytes =
                std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        }
        if workbook::has_extension(path)
            || (delimiter_for_extension(path).is_none() && workbook::looks_like(&bytes))
        {
            let worksheets = workbook::read(path, bytes)?;
            return Ok(worksheets
                .into_iter()
                .map(|w| (Some(w.name), w.sheet))
                .collect());
        }
        // A UTF-8 byte order mark is not part of the first cell.
        let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        let delimiter = delimiter
            .or_else(|| delimiter_for_extension(path))
            .unwrap_or_else(|| sniff_delimiter(text));
        let sheet = Self::parse(text, delimiter)
            .map_err(|e| format!("cannot parse {}: {e}", path.display()))?;
        Ok(vec![(None, sheet)])
    }

    /// The rows, as they were read.
    pub fn into_rows(self) -> Vec<Vec<String>> {
        self.rows
    }

    pub fn rows(&self) -> usize {
        self.rows.len()
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    /// The text of a cell; empty outside the data.
    pub fn cell(&self, row: usize, column: usize) -> &str {
        self.rows
            .get(row)
            .and_then(|r| r.get(column))
            .map_or("", String::as_str)
    }

    /// The cells of `row`, padded to the sheet's width.
    pub fn row(&self, row: usize) -> impl Iterator<Item = &str> {
        (0..self.columns).map(move |column| self.cell(row, column))
    }
}

pub fn delimiter_for_extension(path: &Path) -> Option<u8> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "tsv" | "tab" => Some(b'\t'),
        "psv" => Some(b'|'),
        _ => None,
    }
}

/// The candidate that occurs most often outside quotes on the first line; a comma when none
/// does.
pub fn sniff_delimiter(text: &[u8]) -> u8 {
    const CANDIDATES: [u8; 4] = *b",;\t|";
    let mut counts = [0usize; 4];
    let mut quoted = false;
    for &byte in text {
        match byte {
            b'"' => quoted = !quoted,
            b'\n' if !quoted => break,
            _ if !quoted => {
                if let Some(i) = CANDIDATES.iter().position(|&c| c == byte) {
                    counts[i] += 1;
                }
            }
            _ => {}
        }
    }
    let (best, count) = counts
        .iter()
        .enumerate()
        .max_by_key(|&(i, count)| (*count, std::cmp::Reverse(i)))
        .expect("four candidates");
    if *count == 0 { b',' } else { CANDIDATES[best] }
}

/// The spreadsheet name of a column: A, B, …, Z, AA, AB, …
pub fn column_name(mut column: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push(b'A' + u8::try_from(column % 26).expect("below 26"));
        if column < 26 {
            break;
        }
        column = column / 26 - 1;
    }
    name.reverse();
    String::from_utf8(name).expect("ASCII")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_records_are_padded_and_quotes_span_lines() {
        let sheet = Sheet::parse(b"a,b,c\n1,\"two\nlines\"\nx\n", b',').unwrap();
        assert_eq!(sheet.rows(), 3);
        assert_eq!(sheet.columns(), 3);
        assert_eq!(sheet.cell(1, 1), "two\nlines");
        assert_eq!(sheet.cell(2, 2), "");
        assert_eq!(sheet.cell(9, 9), "");
        assert_eq!(sheet.row(2).collect::<Vec<_>>(), ["x", "", ""]);
    }

    #[test]
    fn the_delimiter_is_guessed_from_the_first_line() {
        assert_eq!(sniff_delimiter(b"a;b;c\n1,2;3"), b';');
        assert_eq!(sniff_delimiter(b"a\tb\n"), b'\t');
        assert_eq!(sniff_delimiter(b"\"x;y\",b\n"), b',');
        assert_eq!(sniff_delimiter(b"single"), b',');
    }

    #[test]
    fn columns_are_named_like_a_spreadsheet() {
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(27), "AB");
        assert_eq!(column_name(701), "ZZ");
        assert_eq!(column_name(702), "AAA");
    }
}
