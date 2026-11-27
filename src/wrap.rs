//! Breaking cell text into lines of a fixed display width.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// The display width of `text` on one line: tabs count as one space, control characters as
/// nothing.
pub fn width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

fn char_width(c: char) -> usize {
    if c == '\t' { 1 } else { c.width().unwrap_or(0) }
}

/// The widest line of `text`, lines being split at newlines.
pub fn widest_line(text: &str) -> usize {
    text.lines().map(width).max().unwrap_or(0)
}

/// The lines `text` takes in a column `max` cells wide. Newlines in the text start a new line;
/// a line breaks between words, and a word wider than the column is cut. Tabs become spaces
/// and control characters are dropped, so every line is at most `max` cells wide.
pub fn wrap(text: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut out = Vec::new();
    for paragraph in text.split('\n') {
        let paragraph = paragraph.strip_suffix('\r').unwrap_or(paragraph);
        wrap_paragraph(paragraph, max, &mut out);
    }
    out
}

fn wrap_paragraph(paragraph: &str, max: usize, out: &mut Vec<String>) {
    let mut line = String::new();
    let mut line_width = 0;
    for word in words(paragraph) {
        let word_width = width(word);
        let is_space = word.starts_with([' ', '\t']);
        if line_width + word_width <= max {
            push_clean(&mut line, word);
            line_width += word_width;
            continue;
        }
        if is_space {
            // A break swallows the blanks at it.
            flush(&mut line, out);
            line_width = 0;
            continue;
        }
        if line_width > 0 && word_width <= max {
            flush(&mut line, out);
            push_clean(&mut line, word);
            line_width = word_width;
            continue;
        }
        // A word longer than a whole line: cut it at the edge.
        for c in word.chars() {
            let w = char_width(c);
            if line_width + w > max && line_width > 0 {
                flush(&mut line, out);
                line_width = 0;
            }
            push_clean(&mut line, &c.to_string());
            line_width += w;
        }
    }
    flush(&mut line, out);
}

fn flush(line: &mut String, out: &mut Vec<String>) {
    let trimmed = line.trim_end().len();
    line.truncate(trimmed);
    out.push(std::mem::take(line));
}

/// Runs of blanks and runs of non-blanks, in order.
fn words(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let blank = first == ' ' || first == '\t';
        let end = rest
            .char_indices()
            .find(|&(_, c)| (c == ' ' || c == '\t') != blank)
            .map_or(rest.len(), |(i, _)| i);
        let (word, tail) = rest.split_at(end);
        rest = tail;
        Some(word)
    })
}

fn push_clean(line: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '\t' => line.push(' '),
            c if c.is_control() => {}
            c => line.push(c),
        }
    }
}

/// `text` cut to `max` display cells, ending with `…` when something was cut.
pub fn truncate(text: &str, max: usize) -> String {
    if text.width() <= max {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = char_width(c);
        if used + w + 1 > max {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_is_one_line() {
        assert_eq!(wrap("hello", 10), ["hello"]);
        assert_eq!(wrap("", 10), [""]);
    }

    #[test]
    fn lines_break_between_words() {
        assert_eq!(wrap("the quick brown fox", 10), ["the quick", "brown fox"]);
        assert_eq!(wrap("aaa bbb", 3), ["aaa", "bbb"]);
    }

    #[test]
    fn a_long_word_is_cut_at_the_edge() {
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("ab abcdefgh", 4), ["ab a", "bcde", "fgh"]);
    }

    #[test]
    fn newlines_start_new_lines() {
        assert_eq!(wrap("one\r\ntwo\n\nthree", 10), ["one", "two", "", "three"]);
    }

    #[test]
    fn wide_characters_count_twice() {
        assert_eq!(wrap("日本語テキスト", 6), ["日本語", "テキス", "ト"]);
        assert!(wrap("日本語テキスト", 5).iter().all(|l| width(l) <= 5));
    }

    #[test]
    fn no_line_is_wider_than_the_column() {
        let text = "a\tlonger   sentence, with\u{7} odd   spacing and averyveryverylongword end";
        for max in 1..20 {
            for line in wrap(text, max) {
                assert!(width(&line) <= max, "{line:?} wider than {max}");
            }
        }
    }

    #[test]
    fn truncation_marks_the_cut() {
        assert_eq!(truncate("hello", 5), "hello");
        assert_eq!(truncate("hello world", 6), "hello…");
    }
}
