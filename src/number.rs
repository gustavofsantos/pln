//! Reading numbers out of cell text, as a spreadsheet does, and summing a range of cells.

/// A number read from a cell, with the decimal places it was written with, so a sum can be
/// shown with as many.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Number {
    pub value: f64,
    pub decimals: usize,
}

/// The number `text` holds, if it is one: an optional sign, an optional currency symbol
/// (`R$`, `$`, `€`, `£`), digits with optional thousands separators and decimals, an optional
/// exponent, and an optional `%` (which divides by 100).
///
/// Both ways of writing decimals are read. With both `.` and `,` the last one is the decimal
/// separator (`1,234.56`, `1.234,56`). With only one of them, it separates thousands when it
/// makes groups of three digits after a first group of one to three (`1,234`, `1.234.567`)
/// and appears more than once, or is a comma in that position; otherwise it is the decimal
/// separator (`3.5`, `3,5`, `1.234`).
pub fn parse(text: &str) -> Option<Number> {
    let mut s = text.trim();
    let mut negative = false;
    if let Some(rest) = s.strip_prefix('-') {
        negative = true;
        s = rest.trim_start();
    } else if let Some(rest) = s.strip_prefix('+') {
        s = rest.trim_start();
    }
    for symbol in ["R$", "$", "€", "£"] {
        if let Some(rest) = s.strip_prefix(symbol) {
            s = rest.trim_start();
            break;
        }
    }
    if !negative && let Some(rest) = s.strip_prefix('-') {
        // `R$ -10`
        negative = true;
        s = rest;
    }
    let (s, percent) = match s.strip_suffix('%') {
        Some(rest) => (rest.trim_end(), true),
        None => (s, false),
    };
    if s.is_empty() || !s.starts_with(|c: char| c.is_ascii_digit() || c == '.' || c == ',') {
        return None;
    }
    let (mantissa, exponent) = match s.find(['e', 'E']) {
        Some(at) => {
            let exponent: i32 = s[at + 1..].parse().ok()?;
            (&s[..at], exponent)
        }
        None => (s, 0),
    };
    if !mantissa
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
    {
        return None;
    }
    if !mantissa.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let decimal = decimal_separator(mantissa).ok()?;
    let (whole, fraction) = match decimal {
        Some(separator) => {
            let at = mantissa
                .rfind(separator)
                .expect("the separator is in the text");
            (&mantissa[..at], &mantissa[at + 1..])
        }
        None => (mantissa, ""),
    };
    let thousands = match decimal {
        Some('.') => ',',
        Some(_) => '.',
        None => mantissa
            .chars()
            .find(|c| !c.is_ascii_digit())
            .unwrap_or(','),
    };
    if !grouped(whole, thousands) || !fraction.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let digits: String = whole.chars().filter(char::is_ascii_digit).collect();
    let plain = format!(
        "{}.{}",
        if digits.is_empty() { "0" } else { &digits },
        fraction
    );
    let mut value: f64 = plain.parse().ok()?;
    value *= 10f64.powi(exponent);
    let mut decimals = fraction.len();
    decimals =
        usize::try_from(i64::try_from(decimals).unwrap_or(0) - i64::from(exponent)).unwrap_or(0);
    if percent {
        value /= 100.0;
        decimals += 2;
    }
    if negative {
        value = -value;
    }
    Some(Number {
        value,
        decimals: decimals.min(10),
    })
}

/// Which of `.` and `,` separates the decimals, `None` when the number has none; an error
/// when the separators make no number.
fn decimal_separator(mantissa: &str) -> Result<Option<char>, ()> {
    let dots = mantissa.matches('.').count();
    let commas = mantissa.matches(',').count();
    Ok(match (dots, commas) {
        (0, 0) => None,
        (_, _) if dots > 0 && commas > 0 => {
            let last = if mantissa.rfind('.') > mantissa.rfind(',') {
                '.'
            } else {
                ','
            };
            // The decimal separator appears once.
            if mantissa.matches(last).count() > 1 {
                return Err(());
            }
            Some(last)
        }
        (1, 0) => Some('.'),
        (0, 1) => {
            if grouped(mantissa, ',') && mantissa.contains(',') {
                None
            } else {
                Some(',')
            }
        }
        // `1.234.567`, `1,234,567`: thousands only.
        _ => None,
    })
}

/// Whether `whole` is digits, or groups of three digits after a first group of one to three
/// joined by `separator`.
fn grouped(whole: &str, separator: char) -> bool {
    if whole.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    let mut groups = whole.split(separator);
    let first = groups.next().unwrap_or("");
    (1..=3).contains(&first.len())
        && first.chars().all(|c| c.is_ascii_digit())
        && groups.all(|g| g.len() == 3 && g.chars().all(|c| c.is_ascii_digit()))
}

/// What the status line says about a range of cells.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Summary {
    /// Every cell holds a number or nothing: their sum, empty cells counting as zero.
    Sum(Number),
    /// Some cell holds text that is not a number: how many cells hold something.
    Count(usize),
}

impl Summary {
    /// Sums `cells`, or counts the ones that are not empty when one is not a number.
    pub fn of<'a>(cells: impl IntoIterator<Item = &'a str>) -> Self {
        let mut sum = 0.0;
        let mut decimals = 0;
        let mut filled = 0;
        let mut numeric = true;
        for cell in cells {
            if cell.trim().is_empty() {
                continue;
            }
            filled += 1;
            if numeric {
                match parse(cell) {
                    Some(number) => {
                        sum += number.value;
                        decimals = decimals.max(number.decimals);
                    }
                    None => numeric = false,
                }
            }
        }
        if numeric {
            Summary::Sum(Number {
                value: sum,
                decimals,
            })
        } else {
            Summary::Count(filled)
        }
    }

    pub fn label(self) -> String {
        match self {
            Summary::Sum(number) => format!("Sum: {}", format_number(number)),
            Summary::Count(count) => format!("Count: {count}"),
        }
    }
}

/// A number with its decimal places and `,` between thousands: `-1,234,567.50`.
pub fn format_number(number: Number) -> String {
    let text = format!("{:.*}", number.decimals, number.value.abs());
    let (whole, fraction) = text
        .split_once('.')
        .map_or((text.as_str(), None), |(w, f)| (w, Some(f)));
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    // No `-0.00` from rounding a tiny negative sum.
    let negative = number.value < 0.0 && text.chars().any(|c| c.is_ascii_digit() && c != '0');
    let sign = if negative { "-" } else { "" };
    match fraction {
        Some(fraction) => format!("{sign}{grouped}.{fraction}"),
        None => format!("{sign}{grouped}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> Option<f64> {
        parse(text).map(|n| n.value)
    }

    #[test]
    fn plain_numbers() {
        assert_eq!(value("12"), Some(12.0));
        assert_eq!(value(" -3.5 "), Some(-3.5));
        assert_eq!(value("+7"), Some(7.0));
        assert_eq!(value("1e3"), Some(1000.0));
        assert_eq!(value(".5"), Some(0.5));
        assert_eq!(parse("3.50").unwrap().decimals, 2);
    }

    #[test]
    fn thousands_and_decimals_both_ways() {
        assert_eq!(value("1,234.56"), Some(1234.56));
        assert_eq!(value("1.234,56"), Some(1234.56));
        assert_eq!(value("1.234.567"), Some(1_234_567.0));
        assert_eq!(value("1,234,567"), Some(1_234_567.0));
        assert_eq!(value("1,234"), Some(1234.0));
        assert_eq!(value("3,5"), Some(3.5));
        assert_eq!(value("1234,56"), Some(1234.56));
        assert_eq!(value("1.234"), Some(1.234));
    }

    #[test]
    fn currency_and_percent() {
        assert_eq!(value("R$ 1.234,50"), Some(1234.5));
        assert_eq!(value("-R$ 10,00"), Some(-10.0));
        assert_eq!(value("R$ -10,00"), Some(-10.0));
        assert_eq!(value("$5"), Some(5.0));
        assert_eq!(value("12%"), Some(0.12));
        assert_eq!(parse("12.5%").unwrap().decimals, 3);
    }

    #[test]
    fn text_is_not_a_number() {
        for text in [
            "",
            "abc",
            "12 apples",
            "e",
            "1,2,3",
            "1.2.3,4.5",
            "2026-08-17",
            "-",
            "R$",
            "1,23,456",
            "%",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn numbers_and_empty_cells_sum() {
        let summary = Summary::of(["10", "", "2.50", " ", "-1"]);
        assert_eq!(summary.label(), "Sum: 11.50");
        assert_eq!(Summary::of(["", ""]).label(), "Sum: 0");
        assert_eq!(Summary::of(["1.234,5", "1000"]).label(), "Sum: 2,234.5");
    }

    #[test]
    fn any_text_makes_it_a_count_of_filled_cells() {
        assert_eq!(Summary::of(["10", "", "abc", "3"]).label(), "Count: 3");
    }

    #[test]
    fn sums_print_with_grouping_and_no_float_noise() {
        assert_eq!(Summary::of(["0.1", "0.2"]).label(), "Sum: 0.3");
        let n = |value, decimals| format_number(Number { value, decimals });
        assert_eq!(n(-1_234_567.5, 2), "-1,234,567.50");
        assert_eq!(n(-0.0001, 2), "0.00");
        assert_eq!(n(999.0, 0), "999");
    }
}
