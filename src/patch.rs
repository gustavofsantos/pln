//! Reading a unified diff (`diff -u`, `git diff`) into the pieces of each file it changes.

use std::path::Path;

use crate::diff::{Comparison, Options};
use crate::sheet::{Sheet, delimiter_for_extension, sniff_delimiter};

/// A file a patch changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilePatch {
    /// The path before and after, without git's `a/` and `b/`; `/dev/null` for a file
    /// created or deleted.
    pub old_path: String,
    pub new_path: String,
    pub hunks: Vec<Hunk>,
}

impl FilePatch {
    /// The path to show: the new one, or the old one for a file deleted.
    pub fn path(&self) -> &str {
        if self.new_path == "/dev/null" {
            &self.old_path
        } else {
            &self.new_path
        }
    }
}

impl FilePatch {
    /// Reads the hunks as rows and compares them. The delimiter is `delimiter` when given,
    /// else the one the file's extension names, else the one its first lines suggest.
    pub fn compare(&self, delimiter: Option<u8>, options: &Options) -> Result<Comparison, String> {
        let sample = self
            .hunks
            .first()
            .map(|h| {
                if h.new_text.is_empty() {
                    &h.old_text
                } else {
                    &h.new_text
                }
            })
            .map_or(&b""[..], |t| t.as_bytes());
        let delimiter = delimiter
            .or_else(|| delimiter_for_extension(Path::new(self.path())))
            .unwrap_or_else(|| sniff_delimiter(sample));
        let (mut old_rows, mut new_rows) = (Vec::new(), Vec::new());
        let (mut old_numbers, mut new_numbers) = (Vec::new(), Vec::new());
        let mut hunks = Vec::new();
        // The first line of the new file after the last hunk.
        let mut next_line = 1;
        for hunk in &self.hunks {
            let parse = |text: &str| {
                Sheet::parse_numbered(text.as_bytes(), delimiter)
                    .map_err(|e| format!("cannot parse {}: {e}", self.path()))
            };
            let (old, old_lines) = parse(&hunk.old_text)?;
            let (new, new_lines) = parse(&hunk.new_text)?;
            let old_range = old_rows.len()..old_rows.len() + old.rows();
            let new_range = new_rows.len()..new_rows.len() + new.rows();
            old_rows.extend(old.into_rows());
            new_rows.extend(new.into_rows());
            old_numbers.extend(old_lines.iter().map(|l| hunk.old_start.max(1) + l - 1));
            new_numbers.extend(new_lines.iter().map(|l| hunk.new_start.max(1) + l - 1));
            hunks.push((
                old_range,
                new_range,
                hunk.new_start.saturating_sub(next_line),
            ));
            next_line = hunk.new_start + hunk.new_lines;
        }
        Comparison::from_hunks(
            Sheet::from_rows(old_rows),
            Sheet::from_rows(new_rows),
            (old_numbers, new_numbers),
            &hunks,
            options,
        )
    }
}

/// A piece of a file a patch changes: its lines before and after.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hunk {
    /// The line each side starts on, from 1 (0 for an empty side).
    pub old_start: usize,
    pub new_start: usize,
    pub old_text: String,
    pub new_text: String,
    /// How many lines each side has.
    pub old_lines: usize,
    pub new_lines: usize,
}

/// The files `text` changes, in order. Lines that are not part of a file's patch (a commit
/// message, `index` lines) are skipped.
pub fn parse(text: &str) -> Vec<FilePatch> {
    let mut files: Vec<FilePatch> = Vec::new();
    let mut lines = text.lines().peekable();
    let mut git = false;
    while let Some(line) = lines.next() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            git = true;
            let (old, new) = git_paths(rest);
            files.push(FilePatch {
                old_path: old,
                new_path: new,
                hunks: Vec::new(),
            });
            continue;
        }
        if let Some(old) = line.strip_prefix("--- ")
            && let Some(new) = lines.peek().and_then(|l| l.strip_prefix("+++ "))
        {
            let (old, new) = (path(old, git), path(new, git));
            lines.next();
            // `diff --git` already started this file.
            match files.last_mut() {
                Some(file) if git && file.hunks.is_empty() => {
                    file.old_path = old;
                    file.new_path = new;
                }
                _ => files.push(FilePatch {
                    old_path: old,
                    new_path: new,
                    hunks: Vec::new(),
                }),
            }
            continue;
        }
        if let Some((old_start, old_count, new_start, new_count)) = hunk_header(line)
            && let Some(file) = files.last_mut()
        {
            let mut hunk = Hunk {
                old_start,
                new_start,
                ..Hunk::default()
            };
            let (mut old_left, mut new_left) = (old_count, new_count);
            while old_left > 0 || new_left > 0 {
                let Some(body) = lines.next() else { break };
                // Some tools drop the blank of an empty context line.
                let (tag, content) = match body.chars().next() {
                    Some(c @ (' ' | '-' | '+')) => (c, &body[1..]),
                    Some('\\') => continue,
                    None => (' ', ""),
                    Some(_) => break,
                };
                if tag != '+' && old_left > 0 {
                    hunk.old_text.push_str(content);
                    hunk.old_text.push('\n');
                    hunk.old_lines += 1;
                    old_left -= 1;
                }
                if tag != '-' && new_left > 0 {
                    hunk.new_text.push_str(content);
                    hunk.new_text.push('\n');
                    hunk.new_lines += 1;
                    new_left -= 1;
                }
            }
            // "\ No newline at end of file" after the last line.
            while lines.peek().is_some_and(|l| l.starts_with('\\')) {
                lines.next();
            }
            file.hunks.push(hunk);
        }
    }
    files.retain(|f| !f.hunks.is_empty());
    files
}

/// `@@ -12,3 +12,4 @@ …`: the start and length of each side; a length left out is 1.
fn hunk_header(line: &str) -> Option<(usize, usize, usize, usize)> {
    let rest = line.strip_prefix("@@ -")?;
    let (ranges, _) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let range = |text: &str| -> Option<(usize, usize)> {
        match text.split_once(',') {
            Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
            None => Some((text.parse().ok()?, 1)),
        }
    };
    let (a, b) = range(old)?;
    let (c, d) = range(new)?;
    Some((a, b, c, d))
}

/// The paths of `diff --git a/x b/y`. A path with spaces is ambiguous there; the `---` and
/// `+++` lines that follow settle it.
fn git_paths(rest: &str) -> (String, String) {
    let half = rest.len() / 2;
    let (old, new) = if rest.len() % 2 == 1 && rest.as_bytes().get(half) == Some(&b' ') {
        (&rest[..half], &rest[half + 1..])
    } else {
        rest.split_once(' ').unwrap_or((rest, rest))
    };
    (path(old, true), path(new, true))
}

/// A path of a `---` or `+++` line: without a timestamp after a tab, quotes, or git's
/// `a/` and `b/`.
fn path(text: &str, git: bool) -> String {
    let text = text.split('\t').next().unwrap_or(text).trim_end();
    let text = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(text);
    if git && let Some(rest) = text.strip_prefix("a/").or_else(|| text.strip_prefix("b/")) {
        return rest.to_owned();
    }
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIT: &str = "\
commit 123
Author: someone

    change the totals

diff --git a/data/sales.csv b/data/sales.csv
index 1111111..2222222 100644
--- a/data/sales.csv
+++ b/data/sales.csv
@@ -1,4 +1,5 @@
 id,name,total
 1,Ana,10
-2,Bia,20
+2,Bia,25
+4,Davi,40
 3,Caio,30
@@ -10,2 +11,2 @@ some context
 9,Ivo,90
--- 10,Juca,100
+10,Juca,101
\\ No newline at end of file
diff --git a/notes.txt b/notes.txt
new file mode 100644
--- /dev/null
+++ b/notes.txt
@@ -0,0 +1 @@
+hello
";

    #[test]
    fn a_git_patch_reads_as_files_and_hunks() {
        let files = parse(GIT);
        assert_eq!(files.len(), 2);
        let sales = &files[0];
        assert_eq!(sales.path(), "data/sales.csv");
        assert_eq!(sales.hunks.len(), 2);
        let first = &sales.hunks[0];
        assert_eq!((first.old_start, first.new_start), (1, 1));
        assert_eq!(
            first.old_text,
            "id,name,total\n1,Ana,10\n2,Bia,20\n3,Caio,30\n"
        );
        assert_eq!(
            first.new_text,
            "id,name,total\n1,Ana,10\n2,Bia,25\n4,Davi,40\n3,Caio,30\n"
        );
        // A removed line that starts with "--" is not a new file.
        let second = &sales.hunks[1];
        assert_eq!(second.old_text, "9,Ivo,90\n-- 10,Juca,100\n");
        assert_eq!(second.new_text, "9,Ivo,90\n10,Juca,101\n");
        assert_eq!(files[1].old_path, "/dev/null");
        assert_eq!(files[1].path(), "notes.txt");
        assert_eq!(files[1].hunks[0].new_text, "hello\n");
    }

    #[test]
    fn a_plain_unified_diff_keeps_its_paths() {
        let text =
            "--- old.csv\t2026-01-01 10:00\n+++ new.csv\t2026-01-02 10:00\n@@ -1 +1 @@\n-a\n+b\n";
        let files = parse(text);
        assert_eq!(files[0].old_path, "old.csv");
        assert_eq!(files[0].new_path, "new.csv");
        assert_eq!(files[0].hunks[0].old_text, "a\n");
    }

    #[test]
    fn a_file_patch_compares_its_hunks_with_their_line_numbers() {
        use crate::diff::{Change, Line};
        let files = parse(GIT);
        let c = files[0]
            .compare(
                None,
                &Options {
                    header: true,
                    key: None,
                },
            )
            .unwrap();
        assert!(c.header);
        let lines: Vec<String> = c
            .lines
            .iter()
            .map(|l| match *l {
                Line::Gap(n) => format!("gap {n}"),
                Line::Row(p) => format!("{} {:?}", c.row_number(p), c.row_change(p)),
            })
            .collect();
        assert_eq!(
            lines,
            [
                "1 Same",
                "2 Same",
                "3 Changed",
                "4 Added",
                "5 Same",
                "gap 5",
                "11 Same",
                "12 Changed"
            ]
        );
        assert_eq!(
            c.row_change(match c.lines[2] {
                Line::Row(p) => p,
                Line::Gap(_) => unreachable!(),
            }),
            Change::Changed
        );
    }

    #[test]
    fn hunk_headers() {
        assert_eq!(hunk_header("@@ -1,4 +1,5 @@"), Some((1, 4, 1, 5)));
        assert_eq!(hunk_header("@@ -3 +3,0 @@ fn x"), Some((3, 1, 3, 0)));
        assert_eq!(hunk_header("@@ nope"), None);
    }
}
