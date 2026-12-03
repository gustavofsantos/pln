//! The grammar of Normal mode, as in vim: `[count] command`, `[count] operator [count] motion`,
//! `[count] operator operator` (the whole row) and `operator i|a object`.
//!
//! Keys are collected until they make a whole command, then parsed from the start. Adding a
//! command is adding a case to `motion`, `operator`, `object` or `simple`.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// A key, reduced to what the grammar reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Esc,
    Backspace,
    Tab,
    BackTab,
}

impl Key {
    pub fn from_event(event: KeyEvent) -> Option<Self> {
        let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
        Some(match event.code {
            KeyCode::Char(c) if ctrl => Key::Ctrl(c.to_ascii_lowercase()),
            KeyCode::Char(c) => Key::Char(c),
            KeyCode::Up => Key::Up,
            KeyCode::Down => Key::Down,
            KeyCode::Left => Key::Left,
            KeyCode::Right => Key::Right,
            KeyCode::PageUp => Key::PageUp,
            KeyCode::PageDown => Key::PageDown,
            KeyCode::Home => Key::Home,
            KeyCode::End => Key::End,
            KeyCode::Enter => Key::Enter,
            KeyCode::Esc => Key::Esc,
            KeyCode::Backspace => Key::Backspace,
            KeyCode::Tab => Key::Tab,
            KeyCode::BackTab => Key::BackTab,
            _ => return None,
        })
    }

    /// How the key reads in the pending-keys display.
    pub fn label(self) -> String {
        match self {
            Key::Char(c) => c.to_string(),
            Key::Ctrl(c) => format!("^{}", c.to_ascii_uppercase()),
            other => format!("<{other:?}>"),
        }
    }
}

/// Where a motion takes the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    /// `w`: the next cell, on to the next row after the last column.
    NextCell,
    /// `b`: the previous cell, back to the previous row before the first column.
    PrevCell,
    /// `0`, `^`, Home: the first column.
    FirstColumn,
    /// `$`, End: the last column.
    LastColumn,
    /// `gg`: the first row, or row `count`.
    FirstRow,
    /// `G`: the last row, or row `count`.
    LastRow,
    /// `|`: column `count`.
    Column,
    /// `H`, `M`, `L`: the top, middle and bottom row on screen.
    ScreenTop,
    ScreenMiddle,
    ScreenBottom,
    /// `}` and `{`: the next and previous row whose cell in this column is empty.
    NextBlank,
    PrevBlank,
    /// `n`, `N`: the next and previous match of the last search.
    SearchNext,
    SearchPrev,
    /// `]c`, `[c`: the start of the next and previous change of a diff.
    NextChange,
    PrevChange,
}

/// What an operator does with the cells it covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operator {
    /// `y`: copy to the clipboard.
    Yank,
}

/// A text object: the cells around the cursor that `i` or `a` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Object {
    /// `iw`, `aw`: the cell under the cursor (a cell is pln's "word").
    Cell,
    /// `ir`, `ar`: the whole row.
    Row,
    /// `ic`, `ac`: the whole column.
    Column,
}

/// What an operator acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The cells from the cursor to where the motion goes.
    Motion(Motion),
    /// The operator twice (`yy`): the rows from the cursor down.
    Rows,
    Object(Object),
    /// The cells selected in Visual mode.
    Selection,
}

/// What Visual mode selects between the cell where it started and the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualKind {
    /// `v`, `Ctrl-v`: the rectangle of cells between the two corners.
    Block,
    /// `V`: whole rows.
    Rows,
}

/// Moving the view without moving the data under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroll {
    /// `Ctrl-e`, `Ctrl-y`: one row.
    LineDown,
    LineUp,
    /// `Ctrl-d`, `Ctrl-u`: half a screen, the cursor moving with it.
    HalfDown,
    HalfUp,
    /// `Ctrl-f`, `Ctrl-b`, `PageDown`, `PageUp`: a screen.
    PageDown,
    PageUp,
    /// `zt`, `zz`, `zb`: the cursor row at the top, middle, bottom.
    CursorTop,
    CursorMiddle,
    CursorBottom,
    /// `zl`, `zh`: one column.
    ColumnRight,
    ColumnLeft,
}

/// A whole Normal mode command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Move {
        motion: Motion,
        count: Option<usize>,
    },
    Operate {
        operator: Operator,
        target: Target,
        count: Option<usize>,
    },
    Scroll {
        scroll: Scroll,
        count: Option<usize>,
    },
    /// `/` and `?`.
    SearchForward,
    SearchBackward,
    /// `*` and `#`: search for the text of the cell under the cursor.
    SearchCellForward,
    SearchCellBackward,
    /// `:`.
    ExLine,
    /// `q`, `ZZ`, `ZQ`.
    Quit,
    /// `Ctrl-l`.
    Redraw,
    /// `Ctrl-g`: say where the cursor is.
    ShowPosition,
    /// `K`: open the cursor's cell in a window, to read its whole text.
    Peek,
    /// `v`, `Ctrl-v`, `V`: start Visual mode, or in Visual mode switch its kind (the same kind
    /// again leaves it).
    Visual(VisualKind),
    /// `gv`: select again what was selected last.
    Reselect,
    /// Visual `o`, `O`: move the cursor to the other corner of the selection.
    SwapCorner,
    /// Visual `ir`/`ar`, `ic`/`ac`, `iw`/`aw`: grow the selection to whole rows, whole
    /// columns, or shrink it to the cursor's cell.
    SelectObject(Object),
}

/// What the keys typed so far make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parse {
    Done(Command),
    /// A prefix of a command: wait for more keys.
    Pending,
    /// No command starts like this.
    Invalid,
}

/// Collects Normal mode keys into commands.
#[derive(Debug, Default)]
pub struct Parser {
    keys: Vec<Key>,
}

impl Parser {
    /// Adds `key`; returns the command when the keys make one. `Esc` drops what was typed.
    pub fn feed(&mut self, key: Key) -> Parse {
        if key == Key::Esc {
            self.keys.clear();
            return Parse::Invalid;
        }
        self.keys.push(key);
        let parse = parse(&self.keys);
        if parse != Parse::Pending {
            self.keys.clear();
        }
        parse
    }

    /// As `feed`, with the grammar of Visual mode: an operator acts on the selection at once,
    /// `i`/`a` select an object, `o` swaps corners; motions and the rest are Normal mode's.
    pub fn feed_visual(&mut self, key: Key) -> Parse {
        if key == Key::Esc {
            self.keys.clear();
            return Parse::Invalid;
        }
        self.keys.push(key);
        let parse = parse_visual(&self.keys);
        if parse != Parse::Pending {
            self.keys.clear();
        }
        parse
    }

    /// The keys of the command being typed, for the status line.
    pub fn pending(&self) -> String {
        self.keys.iter().map(|k| k.label()).collect()
    }
}

/// Parses a whole key sequence.
pub fn parse(keys: &[Key]) -> Parse {
    let (count, rest) = take_count(keys);
    let Some(&first) = rest.first() else {
        return Parse::Pending;
    };
    if let Some(operator) = operator(first) {
        return parse_operator(operator, count, &rest[1..], first);
    }
    match motion(rest) {
        Some(Ok(motion)) => return Parse::Done(Command::Move { motion, count }),
        Some(Err(())) => return Parse::Pending,
        None => {}
    }
    simple(rest, count)
}

/// Parses a key sequence typed in Visual mode.
pub fn parse_visual(keys: &[Key]) -> Parse {
    let (count, rest) = take_count(keys);
    let Some(&first) = rest.first() else {
        return Parse::Pending;
    };
    if let Some(operator) = operator(first) {
        return if rest.len() == 1 {
            Parse::Done(Command::Operate {
                operator,
                target: Target::Selection,
                count,
            })
        } else {
            Parse::Invalid
        };
    }
    match first {
        Key::Char('o' | 'O') if rest.len() == 1 => Parse::Done(Command::SwapCorner),
        Key::Char('i' | 'a') => match rest.get(1) {
            None => Parse::Pending,
            Some(&key) => match object(key) {
                Some(object) if rest.len() == 2 => Parse::Done(Command::SelectObject(object)),
                _ => Parse::Invalid,
            },
        },
        _ => parse(keys),
    }
}

fn parse_operator(operator: Operator, count: Option<usize>, rest: &[Key], key: Key) -> Parse {
    let Some(&next) = rest.first() else {
        return Parse::Pending;
    };
    if next == key {
        return if rest.len() == 1 {
            Parse::Done(Command::Operate {
                operator,
                target: Target::Rows,
                count,
            })
        } else {
            Parse::Invalid
        };
    }
    if let Key::Char('i' | 'a') = next {
        return match rest.get(1) {
            None => Parse::Pending,
            Some(&key) => match object(key) {
                Some(object) if rest.len() == 2 => Parse::Done(Command::Operate {
                    operator,
                    target: Target::Object(object),
                    count,
                }),
                _ => Parse::Invalid,
            },
        };
    }
    let (inner, rest) = take_count(rest);
    if rest.is_empty() {
        return Parse::Pending;
    }
    match motion(rest) {
        Some(Ok(motion)) => Parse::Done(Command::Operate {
            operator,
            target: Target::Motion(motion),
            count: multiply(count, inner),
        }),
        Some(Err(())) => Parse::Pending,
        None => Parse::Invalid,
    }
}

/// `3y2j` moves six rows, as in vim.
fn multiply(a: Option<usize>, b: Option<usize>) -> Option<usize> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.saturating_mul(b)),
        (a, b) => a.or(b),
    }
}

/// A count in front of the keys; `0` alone is a motion, not a count.
fn take_count(keys: &[Key]) -> (Option<usize>, &[Key]) {
    let mut count: Option<usize> = None;
    let mut used = 0;
    for key in keys {
        match key {
            Key::Char(c @ '0'..='9') if !(*c == '0' && count.is_none()) => {
                let digit = c.to_digit(10).expect("a digit") as usize;
                count = Some(count.unwrap_or(0).saturating_mul(10).saturating_add(digit));
                used += 1;
            }
            _ => break,
        }
    }
    (count, &keys[used..])
}

fn operator(key: Key) -> Option<Operator> {
    match key {
        Key::Char('y') => Some(Operator::Yank),
        _ => None,
    }
}

fn object(key: Key) -> Option<Object> {
    match key {
        Key::Char('w' | 'W') => Some(Object::Cell),
        Key::Char('r') => Some(Object::Row),
        Key::Char('c') => Some(Object::Column),
        _ => None,
    }
}

/// The motion `keys` make: `Some(Err(()))` when they are the start of one.
fn motion(keys: &[Key]) -> Option<Result<Motion, ()>> {
    let one = |motion| (keys.len() == 1).then_some(Ok(motion));
    match keys.first()? {
        Key::Char('h') | Key::Left | Key::Backspace => one(Motion::Left),
        Key::Char('l' | ' ') | Key::Right => one(Motion::Right),
        Key::Char('k') | Key::Up | Key::Ctrl('p') => one(Motion::Up),
        Key::Char('j') | Key::Down | Key::Enter | Key::Ctrl('n') => one(Motion::Down),
        Key::Char('w' | 'W' | 'e' | 'E') | Key::Tab => one(Motion::NextCell),
        Key::Char('b' | 'B') | Key::BackTab => one(Motion::PrevCell),
        Key::Char('0' | '^') | Key::Home => one(Motion::FirstColumn),
        Key::Char('$') | Key::End => one(Motion::LastColumn),
        Key::Char('G') => one(Motion::LastRow),
        Key::Char('|') => one(Motion::Column),
        Key::Char('H') => one(Motion::ScreenTop),
        Key::Char('M') => one(Motion::ScreenMiddle),
        Key::Char('L') => one(Motion::ScreenBottom),
        Key::Char('}') => one(Motion::NextBlank),
        Key::Char('{') => one(Motion::PrevBlank),
        Key::Char('n') => one(Motion::SearchNext),
        Key::Char('N') => one(Motion::SearchPrev),
        Key::Char(c @ (']' | '[')) => match keys.get(1) {
            None => Some(Err(())),
            Some(Key::Char('c')) if keys.len() == 2 => Some(Ok(if *c == ']' {
                Motion::NextChange
            } else {
                Motion::PrevChange
            })),
            _ => None,
        },
        Key::Char('g') => match keys.get(1) {
            None => Some(Err(())),
            Some(Key::Char('g')) if keys.len() == 2 => Some(Ok(Motion::FirstRow)),
            Some(Key::Char('0' | '^')) if keys.len() == 2 => Some(Ok(Motion::FirstColumn)),
            Some(Key::Char('$')) if keys.len() == 2 => Some(Ok(Motion::LastColumn)),
            _ => None,
        },
        _ => None,
    }
}

/// Commands that are neither a motion nor an operator.
fn simple(keys: &[Key], count: Option<usize>) -> Parse {
    let scroll = |scroll| Parse::Done(Command::Scroll { scroll, count });
    let one = |command| {
        if keys.len() == 1 {
            Parse::Done(command)
        } else {
            Parse::Invalid
        }
    };
    match keys[0] {
        Key::Ctrl('e') => scroll(Scroll::LineDown),
        Key::Ctrl('y') => scroll(Scroll::LineUp),
        Key::Ctrl('d') => scroll(Scroll::HalfDown),
        Key::Ctrl('u') => scroll(Scroll::HalfUp),
        Key::Ctrl('f') | Key::PageDown => scroll(Scroll::PageDown),
        Key::Ctrl('b') | Key::PageUp => scroll(Scroll::PageUp),
        Key::Ctrl('l') => one(Command::Redraw),
        Key::Ctrl('g') => one(Command::ShowPosition),
        Key::Char('K') => one(Command::Peek),
        Key::Char('/') => one(Command::SearchForward),
        Key::Char('?') => one(Command::SearchBackward),
        Key::Char('*') => one(Command::SearchCellForward),
        Key::Char('#') => one(Command::SearchCellBackward),
        Key::Char(':') => one(Command::ExLine),
        Key::Char('q') => one(Command::Quit),
        Key::Char('v') | Key::Ctrl('v') => one(Command::Visual(VisualKind::Block)),
        Key::Char('V') => one(Command::Visual(VisualKind::Rows)),
        Key::Char('g') => match keys.get(1) {
            Some(Key::Char('v')) if keys.len() == 2 => Parse::Done(Command::Reselect),
            _ => Parse::Invalid,
        },
        Key::Char('z') => match keys.get(1) {
            None => Parse::Pending,
            Some(key) if keys.len() == 2 => match key {
                Key::Char('t') | Key::Enter => scroll(Scroll::CursorTop),
                Key::Char('z' | '.') => scroll(Scroll::CursorMiddle),
                Key::Char('b' | '-') => scroll(Scroll::CursorBottom),
                Key::Char('l') | Key::Right => scroll(Scroll::ColumnRight),
                Key::Char('h') | Key::Left => scroll(Scroll::ColumnLeft),
                _ => Parse::Invalid,
            },
            Some(_) => Parse::Invalid,
        },
        Key::Char('Z') => match keys.get(1) {
            None => Parse::Pending,
            Some(Key::Char('Z' | 'Q')) if keys.len() == 2 => Parse::Done(Command::Quit),
            Some(_) => Parse::Invalid,
        },
        _ => Parse::Invalid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(text: &str) -> Vec<Key> {
        text.chars().map(Key::Char).collect()
    }

    fn run(text: &str) -> Parse {
        let mut parser = Parser::default();
        let mut last = Parse::Pending;
        for key in keys(text) {
            last = parser.feed(key);
        }
        last
    }

    fn moved(motion: Motion, count: Option<usize>) -> Parse {
        Parse::Done(Command::Move { motion, count })
    }

    fn yank(target: Target, count: Option<usize>) -> Parse {
        Parse::Done(Command::Operate {
            operator: Operator::Yank,
            target,
            count,
        })
    }

    #[test]
    fn motions_take_a_count() {
        assert_eq!(run("j"), moved(Motion::Down, None));
        assert_eq!(run("12j"), moved(Motion::Down, Some(12)));
        assert_eq!(run("gg"), moved(Motion::FirstRow, None));
        assert_eq!(run("5G"), moved(Motion::LastRow, Some(5)));
        assert_eq!(run("0"), moved(Motion::FirstColumn, None));
        assert_eq!(run("10l"), moved(Motion::Right, Some(10)));
        assert_eq!(run("]c"), moved(Motion::NextChange, None));
        assert_eq!(run("2[c"), moved(Motion::PrevChange, Some(2)));
    }

    #[test]
    fn prefixes_wait_for_more_keys() {
        assert_eq!(parse(&keys("g")), Parse::Pending);
        assert_eq!(parse(&keys("3")), Parse::Pending);
        assert_eq!(parse(&keys("y")), Parse::Pending);
        assert_eq!(parse(&keys("yi")), Parse::Pending);
        assert_eq!(parse(&keys("y2")), Parse::Pending);
        assert_eq!(parse(&keys("yg")), Parse::Pending);
        assert_eq!(parse(&keys("z")), Parse::Pending);
    }

    #[test]
    fn operators_take_rows_objects_and_motions() {
        assert_eq!(run("yy"), yank(Target::Rows, None));
        assert_eq!(run("3yy"), yank(Target::Rows, Some(3)));
        assert_eq!(run("yiw"), yank(Target::Object(Object::Cell), None));
        assert_eq!(run("yac"), yank(Target::Object(Object::Column), None));
        assert_eq!(run("yj"), yank(Target::Motion(Motion::Down), None));
        assert_eq!(run("2y3l"), yank(Target::Motion(Motion::Right), Some(6)));
        assert_eq!(run("ygg"), yank(Target::Motion(Motion::FirstRow), None));
        assert_eq!(run("y$"), yank(Target::Motion(Motion::LastColumn), None));
    }

    #[test]
    fn unknown_keys_are_dropped() {
        let mut parser = Parser::default();
        assert_eq!(parser.feed(Key::Char('y')), Parse::Pending);
        assert_eq!(parser.pending(), "y");
        assert_eq!(parser.feed(Key::Char('x')), Parse::Invalid);
        assert_eq!(parser.pending(), "");
        assert_eq!(parser.feed(Key::Char('j')), moved(Motion::Down, None));
        assert_eq!(run("yix"), Parse::Invalid);
        assert_eq!(run("gx"), Parse::Invalid);
    }

    #[test]
    fn visual_mode_keys() {
        assert_eq!(run("v"), Parse::Done(Command::Visual(VisualKind::Block)));
        assert_eq!(
            parse(&[Key::Ctrl('v')]),
            Parse::Done(Command::Visual(VisualKind::Block))
        );
        assert_eq!(run("V"), Parse::Done(Command::Visual(VisualKind::Rows)));
        assert_eq!(run("gv"), Parse::Done(Command::Reselect));
        let visual = |text: &str| parse_visual(&keys(text));
        assert_eq!(visual("y"), yank(Target::Selection, None));
        assert_eq!(
            visual("ic"),
            Parse::Done(Command::SelectObject(Object::Column))
        );
        assert_eq!(visual("i"), Parse::Pending);
        assert_eq!(visual("o"), Parse::Done(Command::SwapCorner));
        assert_eq!(visual("3j"), moved(Motion::Down, Some(3)));
        assert_eq!(visual("gg"), moved(Motion::FirstRow, None));
        assert_eq!(visual("yy"), Parse::Invalid);
    }

    #[test]
    fn escape_cancels() {
        let mut parser = Parser::default();
        parser.feed(Key::Char('3'));
        parser.feed(Key::Char('y'));
        assert_eq!(parser.feed(Key::Esc), Parse::Invalid);
        assert_eq!(parser.pending(), "");
    }

    #[test]
    fn scrolls_and_simple_commands() {
        assert_eq!(
            run("zz"),
            Parse::Done(Command::Scroll {
                scroll: Scroll::CursorMiddle,
                count: None
            })
        );
        assert_eq!(run("ZZ"), Parse::Done(Command::Quit));
        assert_eq!(run("/"), Parse::Done(Command::SearchForward));
        assert_eq!(
            parse(&[Key::Ctrl('d')]),
            Parse::Done(Command::Scroll {
                scroll: Scroll::HalfDown,
                count: None
            })
        );
    }
}
