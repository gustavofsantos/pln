//! pln: a modal, vim-like spreadsheet viewer for the terminal.

mod app;
mod diff;
mod difftext;
mod diffview;
mod keys;
mod layout;
mod number;
mod patch;
mod search;
mod sheet;
mod theme;
mod ui;
mod workbook;
mod wrap;

use std::io::{self, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind,
};
use ratatui::crossterm::execute;

use crate::app::App;
use crate::layout::{Layout, Limits};
use crate::sheet::Sheet;

const USAGE: &str = "\
pln: view a spreadsheet in the terminal

Usage: pln [options] [+ROW] FILE
       pln diff [options] OLD NEW    Show what changed between two sheets
       pln diff [options] [PATCH]    Show a unified diff (git diff | pln diff)
       pln manual                    Print the full manual (pln manual | less)

FILE is a CSV or TSV file, a workbook (.xlsx, .xlsm, .xlsb, .xls, .ods),
or - for standard input.

Options:
  +ROW                 Start on row ROW
  -d, --delimiter C    The field separator (default: from the extension, else guessed);
                       \\t or tab for a tab
  -H, --no-header      Do not keep the first row on screen as a header
  -w, --max-width N    The widest a column gets before its text wraps (default 30)
  -l, --max-lines N    The most lines a row takes (default 8)
  -t, --theme T        auto (default: ask the terminal), light or dark
  -h, --help           Show this help
  -V, --version        Show the version

Options of pln diff (and the ones above but +ROW):
  -k, --key COL        Match rows by this column (a header name, a letter or a number)
  -T, --text           Write the changes as text, even to a terminal
  -U, --context N      Unchanged rows around a change in the text (default 2)
      --color WHEN     auto (default), always or never

Keys (Normal mode): hjkl move, w/b next/previous cell, 0/$ first/last column,
gg/G first/last row, Ctrl-d/Ctrl-u half a screen, / ? n N search,
yy yank row, yiw yank cell, :q quit. See `pln manual` for the rest.";

/// The full manual, printed by `pln manual`.
const MANUAL: &str = include_str!("manual.txt");

#[derive(Debug, PartialEq, Eq)]
struct Options {
    file: PathBuf,
    delimiter: Option<u8>,
    header: bool,
    limits: Limits,
    row: Option<usize>,
    theme: theme::Choice,
}

/// When `pln diff` colors its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Color {
    Auto,
    Always,
    Never,
}

#[derive(Debug, PartialEq, Eq)]
struct DiffOptions {
    /// Two sheets, a patch (or none: standard input), or the seven or nine arguments git
    /// gives an external diff.
    inputs: Vec<PathBuf>,
    delimiter: Option<u8>,
    header: bool,
    limits: Limits,
    theme: theme::Choice,
    key: Option<String>,
    text: bool,
    context: usize,
    color: Color,
}

enum Parsed {
    Run(Options),
    Diff(DiffOptions),
    Exit(String),
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Parsed, String> {
    let mut args = args.into_iter().peekable();
    // `manual` is a command only as the first argument; `pln ./manual` opens a file of that name.
    if args.peek().map(String::as_str) == Some("manual") {
        args.next();
        return match args.next() {
            None => Ok(Parsed::Exit(MANUAL.to_owned())),
            Some(extra) => Err(format!("manual takes no arguments, not {extra}")),
        };
    }
    // `diff` too; `pln ./diff` opens a file of that name.
    if args.peek().map(String::as_str) == Some("diff") {
        args.next();
        return parse_diff_args(args);
    }
    let mut file = None;
    let mut delimiter = None;
    let mut header = true;
    let mut limits = Limits::default();
    let mut row = None;
    let mut theme = theme::Choice::Auto;
    let number = |name: &str, value: Option<String>| -> Result<usize, String> {
        let value = value.ok_or_else(|| format!("{name} needs a value"))?;
        value
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("{name}: not a positive number: {value}"))
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Parsed::Exit(USAGE.to_owned())),
            "-V" | "--version" => {
                return Ok(Parsed::Exit(format!("pln {}", env!("CARGO_PKG_VERSION"))));
            }
            "-H" | "--no-header" => header = false,
            "-t" | "--theme" => {
                let value = args.next().ok_or("--theme needs a value")?;
                theme = theme::Choice::parse(&value)
                    .ok_or_else(|| format!("--theme: auto, light or dark, not {value:?}"))?;
            }
            "-d" | "--delimiter" => {
                let value = args.next().ok_or("--delimiter needs a value")?;
                delimiter = Some(self::delimiter(&value)?);
            }
            "-w" | "--max-width" => limits.max_width = number("--max-width", args.next())?,
            "-l" | "--max-lines" => limits.max_lines = number("--max-lines", args.next())?,
            "-" => file = Some(PathBuf::from("-")),
            a if a.starts_with('+') && a.len() > 1 => {
                row = Some(number("+ROW", Some(a[1..].to_owned()))?);
            }
            a if a.starts_with('-') => return Err(format!("unknown option {a}\n\n{USAGE}")),
            a => {
                if file.replace(PathBuf::from(a)).is_some() {
                    return Err("only one file at a time".to_owned());
                }
            }
        }
    }
    let file = file.ok_or_else(|| format!("no file given\n\n{USAGE}"))?;
    Ok(Parsed::Run(Options {
        file,
        delimiter,
        header,
        limits,
        row,
        theme,
    }))
}

/// The options of `pln diff`.
fn parse_diff_args(args: impl Iterator<Item = String>) -> Result<Parsed, String> {
    let mut options = DiffOptions {
        inputs: Vec::new(),
        delimiter: None,
        header: true,
        limits: Limits::default(),
        theme: theme::Choice::Auto,
        key: None,
        text: false,
        context: 2,
        color: Color::Auto,
    };
    let mut args = args.peekable();
    let mut files_only = false;
    while let Some(arg) = args.next() {
        if files_only || arg == "-" || !arg.starts_with('-') {
            options.inputs.push(PathBuf::from(arg));
            continue;
        }
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--" => files_only = true,
            "-h" | "--help" => return Ok(Parsed::Exit(USAGE.to_owned())),
            "-H" | "--no-header" => options.header = false,
            "-T" | "--text" => options.text = true,
            "-k" | "--key" => options.key = Some(value("--key")?),
            "-U" | "--context" => {
                let text = value("--context")?;
                options.context = text
                    .parse()
                    .map_err(|_| format!("--context: not a number: {text}"))?;
            }
            "--color" | "--colour" => {
                let text = value("--color")?;
                options.color = match text.as_str() {
                    "auto" => Color::Auto,
                    "always" => Color::Always,
                    "never" => Color::Never,
                    _ => return Err(format!("--color: auto, always or never, not {text:?}")),
                };
            }
            "-t" | "--theme" => {
                let text = value("--theme")?;
                options.theme = theme::Choice::parse(&text)
                    .ok_or_else(|| format!("--theme: auto, light or dark, not {text:?}"))?;
            }
            "-d" | "--delimiter" => options.delimiter = Some(delimiter(&value("--delimiter")?)?),
            "-w" | "--max-width" => {
                options.limits.max_width = positive("--max-width", &value("--max-width")?)?;
            }
            "-l" | "--max-lines" => {
                options.limits.max_lines = positive("--max-lines", &value("--max-lines")?)?;
            }
            a => return Err(format!("unknown option {a}\n\n{USAGE}")),
        }
    }
    if ![0, 1, 2, 7, 9].contains(&options.inputs.len()) {
        return Err(format!(
            "diff takes two sheets or one patch, not {} files",
            options.inputs.len()
        ));
    }
    Ok(Parsed::Diff(options))
}

fn delimiter(value: &str) -> Result<u8, String> {
    match value {
        "\\t" | "tab" | "\t" => Ok(b'\t'),
        v if v.len() == 1 => Ok(v.as_bytes()[0]),
        v => Err(format!("--delimiter: one character, not {v:?}")),
    }
}

fn positive(name: &str, value: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| format!("{name}: not a positive number: {value}"))
}

fn main() -> ExitCode {
    let options = match parse_args(std::env::args().skip(1)) {
        Ok(Parsed::Run(options)) => options,
        Ok(Parsed::Diff(options)) => return diff_main(&options),
        Ok(Parsed::Exit(text)) => return print(&text),
        Err(error) => {
            eprintln!("pln: {error}");
            return ExitCode::from(2);
        }
    };
    let sheets = match Sheet::load(&options.file, options.delimiter) {
        Ok(sheets) => sheets,
        Err(error) => {
            eprintln!("pln: {error}");
            return ExitCode::FAILURE;
        }
    };
    let file = if options.file.as_os_str() == "-" {
        "[stdin]".to_owned()
    } else {
        options.file.display().to_string()
    };
    // Asked before the terminal is taken over: the answer comes back as input.
    let theme = theme::Theme::detect(options.theme);
    let count = sheets.len();
    let what = if sheets[0].0.is_some() {
        "worksheet"
    } else {
        "file"
    };
    let mut apps: Vec<App> = sheets
        .into_iter()
        .enumerate()
        .map(|(i, (worksheet, sheet))| {
            let name = match worksheet {
                Some(worksheet) if count > 1 => format!("{file} [{worksheet}] ({}/{count})", i + 1),
                Some(worksheet) => format!("{file} [{worksheet}]"),
                None => file.clone(),
            };
            let layout = Layout::new(&sheet, options.limits);
            let mut app = App::new(sheet, layout, name, options.header);
            app.theme = theme;
            if count > 1 {
                app.say(format!(
                    "{count} worksheets: :n and :N go to the next and previous one"
                ));
            }
            if let Some(row) = options.row {
                app.ex(&row.to_string());
            }
            app
        })
        .collect();
    match run(&mut apps, what) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pln: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Writes `text` to standard output. A reader that stops early, such as `less` quit before
/// the end, is not an error.
fn print(text: &str) -> ExitCode {
    let mut out = io::stdout().lock();
    let written = out
        .write_all(text.as_bytes())
        .and_then(|()| {
            if text.ends_with('\n') {
                Ok(())
            } else {
                out.write_all(b"\n")
            }
        })
        .and_then(|()| out.flush());
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pln: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `pln diff`: compares, then shows the comparisons in the viewer or writes them as text.
fn diff_main(options: &DiffOptions) -> ExitCode {
    let compared = match compare(options) {
        Ok(compared) => compared,
        Err(error) => {
            eprintln!("pln: {error}");
            return ExitCode::FAILURE;
        }
    };
    if compared.is_empty() {
        // An empty patch: nothing changed.
        return print("pln: the patch changes no file");
    }
    let stdout_is_terminal = io::stdout().is_terminal();
    if options.text || !stdout_is_terminal {
        let color = match options.color {
            Color::Always => true,
            Color::Never => false,
            // Git sets GIT_PAGER_IN_USE for a diff program whose output goes to its pager.
            Color::Auto => {
                std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
                    && (stdout_is_terminal || std::env::var_os("GIT_PAGER_IN_USE").is_some())
            }
        };
        let text_options = difftext::TextOptions {
            color,
            context: options.context,
            limits: options.limits,
        };
        let text: Vec<String> = compared
            .iter()
            .map(|(title, comparison)| difftext::render(comparison, title, &text_options))
            .collect();
        return print(&text.join("\n"));
    }
    let theme = theme::Theme::detect(options.theme);
    let count = compared.len();
    let mut apps: Vec<App> = compared
        .into_iter()
        .enumerate()
        .map(|(i, (title, comparison))| {
            let view = diffview::DiffView::new(comparison);
            let summary = view.summary();
            let name = if count > 1 {
                format!("{title} ({}/{count})", i + 1)
            } else {
                title
            };
            let mut app = App::with_diff(view, options.limits, name);
            app.theme = theme;
            app.say(summary);
            app
        })
        .collect();
    match run(&mut apps, "file") {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pln: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The comparisons `pln diff` shows, each with its title.
fn compare(options: &DiffOptions) -> Result<Vec<(String, diff::Comparison)>, String> {
    let compare_options = diff::Options {
        header: options.header,
        key: options.key.clone(),
    };
    // Two sheets compare as they are; two workbooks compare worksheet by worksheet, matched
    // by name.
    let sheets = |old: &PathBuf, new: &PathBuf, title: String| {
        let mut old = Sheet::load(old, options.delimiter)?;
        let mut new = Sheet::load(new, options.delimiter)?;
        match_unnamed(&mut old, &mut new);
        if let ([(_, old)], [(_, new)]) = (&old[..], &new[..]) {
            let comparison = diff::Comparison::new(old.clone(), new.clone(), &compare_options)?;
            return Ok(vec![(title, comparison)]);
        }
        let mut names: Vec<Option<String>> = old.iter().map(|(name, _)| name.clone()).collect();
        for (name, _) in &new {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        let find = |sheets: &[(Option<String>, Sheet)], name: &Option<String>| {
            sheets
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, sheet)| sheet.clone())
                .unwrap_or_default()
        };
        names
            .iter()
            .map(|name| {
                let comparison =
                    diff::Comparison::new(find(&old, name), find(&new, name), &compare_options)?;
                let title = match name {
                    Some(name) => format!("{title} [{name}]"),
                    None => title.clone(),
                };
                Ok((title, comparison))
            })
            .collect::<Result<Vec<_>, String>>()
    };
    let inputs = &options.inputs;
    match inputs.len() {
        2 => {
            let title = format!("{} → {}", inputs[0].display(), inputs[1].display());
            sheets(&inputs[0], &inputs[1], title)
        }
        // git's external diff: path old-file old-hex old-mode new-file new-hex new-mode, and
        // for a rename the new path and a description.
        7 | 9 => {
            let title = if inputs.len() == 9 {
                format!("{} → {}", inputs[0].display(), inputs[7].display())
            } else {
                inputs[0].display().to_string()
            };
            sheets(&inputs[1], &inputs[4], title)
        }
        _ => {
            let path = inputs
                .first()
                .cloned()
                .unwrap_or_else(|| PathBuf::from("-"));
            let text = if path.as_os_str() == "-" {
                if io::stdin().is_terminal() {
                    return Err(format!(
                        "give two sheets, or a patch on standard input\n\n{USAGE}"
                    ));
                }
                let mut text = String::new();
                io::stdin()
                    .read_to_string(&mut text)
                    .map_err(|e| format!("cannot read standard input: {e}"))?;
                text
            } else {
                let bytes = std::fs::read(&path)
                    .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
                String::from_utf8_lossy(&bytes).into_owned()
            };
            let mut files = patch::parse(&text);
            // A patch that touches sheets and other files: the sheets.
            if files.iter().any(|f| is_sheet(f.path())) {
                files.retain(|f| is_sheet(f.path()));
            }
            files
                .iter()
                .map(|file| {
                    Ok((
                        file.path().to_owned(),
                        file.compare(options.delimiter, &compare_options)?,
                    ))
                })
                .collect()
        }
    }
}

/// Readies the sheets of a comparison where one side is a delimited file and the other a
/// workbook. An empty file, such as the /dev/null git gives for a file it adds or deletes, has
/// no worksheet; any other takes the name of the workbook's first worksheet, to compare with it.
fn match_unnamed(old: &mut Vec<(Option<String>, Sheet)>, new: &mut Vec<(Option<String>, Sheet)>) {
    fn ready(this: &mut Vec<(Option<String>, Sheet)>, other: &[(Option<String>, Sheet)]) {
        let Some(first) = other.first().and_then(|(name, _)| name.clone()) else {
            return;
        };
        if let [(name @ None, sheet)] = &mut this[..] {
            if sheet.rows() == 0 {
                this.clear();
            } else {
                *name = Some(first);
            }
        }
    }
    ready(old, new);
    ready(new, old);
}

/// Whether a path names a delimited file by its extension.
fn is_sheet(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            ["csv", "tsv", "tab", "psv"]
                .iter()
                .any(|known| e.eq_ignore_ascii_case(known))
        })
}

/// Runs the viewer on `apps`, one at a time: `:next` and `:prev` go from one to the other.
fn run(apps: &mut [App], what: &str) -> io::Result<()> {
    let mut terminal = ratatui::init();
    execute!(io::stdout(), EnableMouseCapture)?;
    let result = event_loop(&mut terminal, apps, what);
    let _ = execute!(io::stdout(), DisableMouseCapture);
    ratatui::restore();
    result
}

/// `what` names the things `apps` show, for the messages at the ends: file or worksheet.
fn event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    apps: &mut [App],
    what: &str,
) -> io::Result<()> {
    let mut current = 0;
    loop {
        let app = &mut apps[current];
        if std::mem::take(&mut app.redraw) {
            terminal.clear()?;
        }
        terminal.draw(|frame| ui::draw(frame, app))?;
        if let Some(text) = app.clipboard.take() {
            copy(&text)?;
        }
        match event::read()? {
            Event::Key(key) if key.kind != KeyEventKind::Release => app.key(key),
            Event::Mouse(mouse) => app.mouse(mouse),
            _ => {}
        }
        if app.quit {
            return Ok(());
        }
        if let Some(step) = app.goto_file.take() {
            let target = current.checked_add_signed(step).filter(|&t| t < apps.len());
            match target {
                Some(target) => {
                    current = target;
                    apps[current].redraw = true;
                    let name = apps[current].name.clone();
                    apps[current].say(name);
                }
                None if apps.len() == 1 => apps[current].error(format!("Only one {what}")),
                None if step > 0 => apps[current].error(format!("This is the last {what}")),
                None => apps[current].error(format!("This is the first {what}")),
            }
        }
    }
}

/// Puts `text` on the clipboard with OSC 52, which most terminals and tmux pass on.
fn copy(text: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    write!(out, "\x1b]52;c;{}\x07", base64(text.as_bytes()))?;
    out.flush()
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(TABLE[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Result<Parsed, String> {
        parse_args(line.split_whitespace().map(str::to_owned))
    }

    fn run_options(line: &str) -> Options {
        match args(line) {
            Ok(Parsed::Run(options)) => options,
            _ => panic!("{line} did not parse"),
        }
    }

    #[test]
    fn options_parse() {
        let options = run_options("-d ; -H -w 20 -l 3 +12 data.csv");
        assert_eq!(options.file, PathBuf::from("data.csv"));
        assert_eq!(options.delimiter, Some(b';'));
        assert!(!options.header);
        assert_eq!(
            options.limits,
            Limits {
                max_width: 20,
                max_lines: 3
            }
        );
        assert_eq!(options.row, Some(12));
        assert_eq!(run_options("-d tab -").delimiter, Some(b'\t'));
    }

    #[test]
    fn manual_prints_the_manual_and_only_as_the_first_argument() {
        match args("manual") {
            Ok(Parsed::Exit(text)) => {
                assert!(text.starts_with("PLN(1)"));
                assert!(text.contains("SEARCH MODE"));
            }
            _ => panic!("manual did not print"),
        }
        assert!(args("manual extra").is_err());
        assert_eq!(run_options("./manual").file, PathBuf::from("./manual"));
        assert_eq!(run_options("-H manual").file, PathBuf::from("manual"));
    }

    #[test]
    fn the_manual_fits_eighty_columns_and_has_no_escapes() {
        for line in MANUAL.lines() {
            assert!(line.chars().count() <= 80, "too wide: {line}");
            assert!(!line.contains('\x1b'), "escape in: {line}");
        }
    }

    #[test]
    fn diff_takes_two_sheets_a_patch_or_git_arguments() {
        let diff = |line: &str| match args(line) {
            Ok(Parsed::Diff(options)) => options,
            _ => panic!("{line} did not parse as a diff"),
        };
        let options = diff("diff -k id -U 5 --color never -T -d ; a.csv b.csv");
        assert_eq!(
            options.inputs,
            [PathBuf::from("a.csv"), PathBuf::from("b.csv")]
        );
        assert_eq!(options.key.as_deref(), Some("id"));
        assert_eq!(options.context, 5);
        assert_eq!(options.color, Color::Never);
        assert!(options.text);
        assert_eq!(options.delimiter, Some(b';'));
        assert_eq!(diff("diff").inputs, Vec::<PathBuf>::new());
        assert_eq!(diff("diff -").inputs, [PathBuf::from("-")]);
        assert_eq!(diff("diff p /tmp/a 1 100644 b 2 100644").inputs.len(), 7);
        assert!(args("diff a b c").is_err());
        assert!(args("diff --color sometimes a b").is_err());
        assert_eq!(run_options("./diff").file, PathBuf::from("./diff"));
        assert!(is_sheet("data/x.CSV"));
        assert!(!is_sheet("src/main.rs"));
    }

    #[test]
    fn bad_options_are_refused() {
        assert!(args("").is_err());
        assert!(args("a.csv b.csv").is_err());
        assert!(args("-w 0 a.csv").is_err());
        assert!(args("--nope a.csv").is_err());
        assert!(matches!(args("--help"), Ok(Parsed::Exit(_))));
    }

    #[test]
    fn base64_pads() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"hello world"), "aGVsbG8gd29ybGQ=");
    }
}
