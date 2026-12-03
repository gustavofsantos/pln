//! Workbooks: Excel (`.xlsx`, `.xlsm`, `.xlsb`, `.xls`) and `OpenDocument` (`.ods`) files, read
//! as one sheet of text cells per worksheet.

use std::io::Cursor;
use std::path::Path;

use calamine::{Data, ExcelDateTime, Ods, Range, Reader, SheetType, Xls, Xlsb, Xlsx};

use crate::sheet::Sheet;

/// A worksheet of a workbook, by name.
#[derive(Debug)]
pub struct Worksheet {
    pub name: String,
    pub sheet: Sheet,
}

/// Whether `path` names a workbook by its extension.
pub fn has_extension(path: &Path) -> bool {
    format(path).is_some()
}

/// Whether `bytes` start like a workbook: a zip archive (xlsx, xlsb, ods) or an OLE compound
/// file (xls). Used where no extension says what the bytes are, such as standard input.
pub fn looks_like(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1")
}

#[derive(Clone, Copy)]
enum Format {
    Xlsx,
    Xlsb,
    Xls,
    Ods,
}

fn format(path: &Path) -> Option<Format> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "xlsx" | "xlsm" | "xltx" | "xltm" => Some(Format::Xlsx),
        "xlsb" => Some(Format::Xlsb),
        "xls" | "xla" => Some(Format::Xls),
        "ods" => Some(Format::Ods),
        _ => None,
    }
}

/// Reads the worksheets of a workbook, in the workbook's order. The format is the one the
/// extension of `path` names, else the one the bytes are in. Chart sheets, which have no cells,
/// are left out.
pub fn read(path: &Path, bytes: Vec<u8>) -> Result<Vec<Worksheet>, String> {
    let fail = |e: &dyn std::fmt::Display| format!("cannot read {}: {e}", path.display());
    let fail_str = |e: String| fail(&e);
    let data = Cursor::new(bytes);
    let worksheets = match format(path) {
        Some(Format::Xlsx) => worksheets(&mut Xlsx::new(data).map_err(|e| fail(&e))?),
        Some(Format::Xlsb) => worksheets(&mut Xlsb::new(data).map_err(|e| fail(&e))?),
        Some(Format::Xls) => worksheets(&mut Xls::new(data).map_err(|e| fail(&e))?),
        Some(Format::Ods) => worksheets(&mut Ods::new(data).map_err(|e| fail(&e))?),
        None => worksheets(&mut calamine::open_workbook_auto_from_rs(data).map_err(|e| fail(&e))?),
    }
    .map_err(fail_str)?;
    if worksheets.is_empty() {
        return Err(format!("{} has no worksheet", path.display()));
    }
    Ok(worksheets)
}

fn worksheets<R, RS>(workbook: &mut R) -> Result<Vec<Worksheet>, String>
where
    R: Reader<RS>,
    R::Error: std::fmt::Display,
    RS: std::io::Read + std::io::Seek,
{
    let names: Vec<String> = workbook
        .sheets_metadata()
        .iter()
        .filter(|s| !matches!(s.typ, SheetType::ChartSheet))
        .map(|s| s.name.clone())
        .collect();
    names
        .into_iter()
        .map(|name| {
            let range = workbook
                .worksheet_range(&name)
                .map_err(|e| format!("worksheet {name}: {e}"))?;
            Ok(Worksheet {
                name,
                sheet: Sheet::from_rows(grid(&range)),
            })
        })
        .collect()
}

/// The cells of `range` as text, where the workbook has them: a range that starts at C3 has two
/// empty rows and two empty columns before it, so the column letters and row numbers match the
/// ones the spreadsheet program shows. Empty rows and columns at the end are dropped.
fn grid(range: &Range<Data>) -> Vec<Vec<String>> {
    let (top, left) = range
        .start()
        .map_or((0, 0), |(r, c)| (r as usize, c as usize));
    let mut rows: Vec<Vec<String>> = vec![Vec::new(); top];
    for row in range.rows() {
        let mut cells = vec![String::new(); left];
        cells.extend(row.iter().map(text));
        while cells.last().is_some_and(String::is_empty) {
            cells.pop();
        }
        rows.push(cells);
    }
    while rows.last().is_some_and(Vec::is_empty) {
        rows.pop();
    }
    rows
}

/// The text a cell shows: its value, with numbers to 15 significant digits (as many as the
/// spreadsheet program shows) and dates in ISO 8601.
fn text(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        // As the dates of Excel workbooks read: 2026-01-05 14:30:00.
        Data::DateTimeIso(s) => s.replacen('T', " ", 1),
        Data::DurationIso(s) => iso_duration(s).unwrap_or_else(|| s.clone()),
        Data::Int(n) => n.to_string(),
        Data::Float(f) => number(*f),
        Data::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_owned(),
        Data::Error(e) => e.to_string(),
        Data::DateTime(d) => date(d),
    }
}

fn number(f: f64) -> String {
    if !f.is_finite() {
        return f.to_string();
    }
    // Rounded to 15 significant digits, then written as briefly as it reads back: 0.1 + 0.2 is
    // 0.3, not 0.30000000000000004.
    let rounded: f64 = format!("{f:.14e}").parse().unwrap_or(f);
    if rounded == 0.0 {
        "0".to_owned()
    } else {
        rounded.to_string()
    }
}

/// A duration such as `PT36H00M00S` (the form `OpenDocument` files use) as hours, minutes and
/// seconds: 36:00:00. `None` for a form with days, months or years.
fn iso_duration(text: &str) -> Option<String> {
    let (sign, rest) = text
        .strip_prefix('-')
        .map_or(("", text), |rest| ("-", rest));
    let mut rest = rest.strip_prefix("PT")?;
    let mut parts = [0u64; 3];
    let mut fraction = "";
    for (i, unit) in ['H', 'M', 'S'].into_iter().enumerate() {
        if let Some(end) = rest.find(unit) {
            let number = &rest[..end];
            let (whole, frac) = number.split_once('.').unwrap_or((number, ""));
            parts[i] = whole.parse().ok()?;
            if unit == 'S' {
                fraction = frac.trim_end_matches('0');
            } else if !frac.is_empty() {
                return None;
            }
            rest = &rest[end + 1..];
        }
    }
    if !rest.is_empty() {
        return None;
    }
    let total = parts[0] * 3600 + parts[1] * 60 + parts[2];
    let mut out = format!(
        "{sign}{}:{:02}:{:02}",
        total / 3600,
        total / 60 % 60,
        total % 60
    );
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(fraction);
    }
    Some(out)
}

fn date(d: &ExcelDateTime) -> String {
    let value = d.as_f64();
    if d.is_duration() {
        // A duration in days, shown as hours, minutes and seconds: 1.5 is 36:00:00.
        #[allow(clippy::cast_possible_truncation)]
        let seconds = (value * 86_400.0).round() as i64;
        let sign = if seconds < 0 { "-" } else { "" };
        let seconds = seconds.unsigned_abs();
        return format!(
            "{sign}{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        );
    }
    let (year, month, day, hour, minute, second, milli) = d.to_ymd_hms_milli();
    let time = if milli == 0 {
        format!("{hour:02}:{minute:02}:{second:02}")
    } else {
        format!("{hour:02}:{minute:02}:{second:02}.{milli:03}")
    };
    if (0.0..1.0).contains(&value) {
        // A time of day with no date.
        time
    } else if (hour, minute, second, milli) == (0, 0, 0, 0) {
        format!("{year:04}-{month:02}-{day:02}")
    } else {
        format!("{year:04}-{month:02}-{day:02} {time}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use calamine::{CellErrorType, ExcelDateTimeType};

    #[test]
    fn numbers_show_fifteen_significant_digits() {
        assert_eq!(number(0.1 + 0.2), "0.3");
        assert_eq!(number(42.0), "42");
        assert_eq!(number(-0.0), "0");
        assert_eq!(number(1234.5), "1234.5");
        assert_eq!(number(1.0 / 3.0), "0.333333333333333");
    }

    #[test]
    fn cells_read_as_text() {
        assert_eq!(text(&Data::Int(-7)), "-7");
        assert_eq!(text(&Data::Bool(true)), "TRUE");
        assert_eq!(text(&Data::Error(CellErrorType::Div0)), "#DIV/0!");
        assert_eq!(text(&Data::Empty), "");
    }

    #[test]
    fn dates_read_as_iso_8601() {
        let at = |value| {
            date(&ExcelDateTime::new(
                value,
                ExcelDateTimeType::DateTime,
                false,
            ))
        };
        assert_eq!(at(45943.0), "2025-10-13");
        assert_eq!(at(45943.5), "2025-10-13 12:00:00");
        assert_eq!(at(0.75), "18:00:00");
        let duration = ExcelDateTime::new(1.5, ExcelDateTimeType::TimeDelta, false);
        assert_eq!(date(&duration), "36:00:00");
    }

    #[test]
    fn opendocument_dates_read_like_excel_ones() {
        assert_eq!(
            text(&Data::DateTimeIso("2026-01-05T14:30:00".into())),
            "2026-01-05 14:30:00"
        );
        assert_eq!(text(&Data::DateTimeIso("2026-01-05".into())), "2026-01-05");
        assert_eq!(text(&Data::DurationIso("PT36H00M00S".into())), "36:00:00");
        assert_eq!(text(&Data::DurationIso("PT1M30.50S".into())), "0:01:30.5");
        assert_eq!(text(&Data::DurationIso("-PT2H".into())), "-2:00:00");
        assert_eq!(text(&Data::DurationIso("P1DT2H".into())), "P1DT2H");
    }

    #[test]
    fn the_grid_keeps_the_cells_where_the_workbook_has_them() {
        let mut range = Range::new((1, 2), (2, 3));
        range.set_value((1, 2), Data::String("a".into()));
        range.set_value((2, 3), Data::Float(2.5));
        let rows = grid(&range);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], Vec::<String>::new());
        assert_eq!(rows[1], ["", "", "a"]);
        assert_eq!(rows[2], ["", "", "", "2.5"]);
    }

    /// `testdata/book.xlsx` and `book.ods` hold the same workbook: a sheet of sales with
    /// formulas, dates and booleans, a sheet whose cells start at B2, and an empty sheet.
    fn check_book(path: &str, bytes: &[u8]) {
        let book = read(Path::new(path), bytes.to_vec()).unwrap();
        let names: Vec<&str> = book.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["Vendas", "Notas", "Gráfico"]);
        let sales = &book[0].sheet;
        let row = |r| sales.row(r).collect::<Vec<_>>();
        assert_eq!(row(0), ["Produto", "Qtd", "Preço", "Total", "Data", "Pago"]);
        assert_eq!(row(1), ["Café", "3", "0.1", "0.3", "2026-12-02", "TRUE"]);
        assert_eq!(
            row(2),
            ["Pão", "10", "0.2", "2", "2026-01-05 14:30:00", "FALSE"]
        );
        assert_eq!(row(3), ["Soma", "13", "", "2.3", "", ""]);
        let notes = &book[1].sheet;
        assert_eq!(notes.cell(1, 1), "começa em B2");
        assert_eq!(notes.cell(2, 2), "42");
        assert_eq!(book[2].sheet.rows(), 0);
    }

    #[test]
    fn workbooks_read_as_their_worksheets() {
        check_book("book.xlsx", include_bytes!("../testdata/book.xlsx"));
        check_book("book.ods", include_bytes!("../testdata/book.ods"));
        // With no extension, the format is told by the bytes.
        check_book("-", include_bytes!("../testdata/book.xlsx"));
        assert!(looks_like(include_bytes!("../testdata/book.ods")));
        assert!(!looks_like(b"a,b\n1,2\n"));
    }
}
