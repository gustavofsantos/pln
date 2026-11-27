//! pln: a modal, vim-like spreadsheet viewer for the terminal.

mod app;
mod keys;
mod layout;
mod number;
mod search;
mod sheet;
mod theme;
mod ui;
mod wrap;

use std::io::{self, Write};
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
       pln manual          Print the full manual (pln manual | less)

FILE is a CSV or TSV file, or - for standard input.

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

enum Parsed {
    Run(Options),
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
                delimiter = Some(match value.as_str() {
                    "\\t" | "tab" | "\t" => b'\t',
                    v if v.len() == 1 => v.as_bytes()[0],
                    v => return Err(format!("--delimiter: one character, not {v:?}")),
                });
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

fn main() -> ExitCode {
    let options = match parse_args(std::env::args().skip(1)) {
        Ok(Parsed::Run(options)) => options,
        Ok(Parsed::Exit(text)) => return print(&text),
        Err(error) => {
            eprintln!("pln: {error}");
            return ExitCode::from(2);
        }
    };
    let sheet = match Sheet::load(&options.file, options.delimiter) {
        Ok(sheet) => sheet,
        Err(error) => {
            eprintln!("pln: {error}");
            return ExitCode::FAILURE;
        }
    };
    let name = if options.file.as_os_str() == "-" {
        "[stdin]".to_owned()
    } else {
        options.file.display().to_string()
    };
    let layout = Layout::new(&sheet, options.limits);
    let mut app = App::new(sheet, layout, name, options.header);
    // Asked before the terminal is taken over: the answer comes back as input.
    app.theme = theme::Theme::detect(options.theme);
    if let Some(row) = options.row {
        app.ex(&row.to_string());
    }
    match run(&mut app) {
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

fn run(app: &mut App) -> io::Result<()> {
    let mut terminal = ratatui::init();
    execute!(io::stdout(), EnableMouseCapture)?;
    let result = event_loop(&mut terminal, app);
    let _ = execute!(io::stdout(), DisableMouseCapture);
    ratatui::restore();
    result
}

fn event_loop(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> io::Result<()> {
    loop {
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
