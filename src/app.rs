//! The state of the viewer and what each command does to it. Nothing here draws or reads the
//! terminal, so every behavior is tested without one.

use ratatui::crossterm::event::{KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use crate::diffview::DiffView;
use crate::keys::{
    Command, Key, Motion, Object, Operator, Parse, Parser, Scroll, Target, VisualKind,
};
use crate::layout::Layout;
use crate::search::{self, Direction, Query};
use crate::sheet::{Sheet, column_name};

/// The modes of the viewer. Normal reads commands; the others read a line of text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// Typing a search after `/` or `?`.
    Search {
        direction: Direction,
        input: String,
    },
    /// Typing an Ex command after `:`.
    CommandLine {
        input: String,
    },
    /// `K`: the cursor's cell open in a window over the grid, its whole text wrapped to be
    /// read, `scroll` lines down.
    Peek {
        scroll: usize,
    },
}

/// A selection in Visual mode: its kind and the cell where it started. The cursor is the
/// other corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Visual {
    pub kind: VisualKind,
    pub anchor: (usize, usize),
}

/// A rectangle of cells: (first, last) rows and (first, last) columns, inclusive.
pub type Rect = ((usize, usize), (usize, usize));

impl Mode {
    pub fn label(&self) -> &'static str {
        match self {
            Mode::Normal => "NORMAL",
            Mode::Search { .. } => "SEARCH",
            Mode::CommandLine { .. } => "COMMAND",
            Mode::Peek { .. } => "PEEK",
        }
    }
}

/// A line of feedback on the status line until the next key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub error: bool,
}

/// Where the view was when a search started, to go back on `Esc`.
#[derive(Debug, Clone, Copy)]
struct Origin {
    cursor: (usize, usize),
    top: usize,
    left: usize,
}

/// The size of the area the cells are drawn in, set by each draw.
#[derive(Debug, Clone, Copy, Default)]
pub struct Viewport {
    /// Lines for the rows that scroll (below the frozen header).
    pub height: usize,
    /// Cells for the columns, right of the row numbers.
    pub width: usize,
}

/// The extra cells a column takes on screen around its text: a blank on each side and the
/// grid line.
pub const COLUMN_CHROME: usize = 3;

/// Where things were drawn, for the mouse. Set by each draw.
#[derive(Debug, Clone, Default)]
pub struct Hits {
    /// (row, first line, lines) of every row drawn, header included.
    pub rows: Vec<(usize, u16, u16)>,
    /// (column, first cell, cells) of every column drawn.
    pub columns: Vec<(usize, u16, u16)>,
}

#[allow(clippy::struct_excessive_bools)] // Independent flags of the view.
pub struct App {
    pub sheet: Sheet,
    pub layout: Layout,
    pub name: String,
    pub mode: Mode,
    /// (row, column) of the cell under the cursor.
    pub cursor: (usize, usize),
    /// The first row shown below the frozen header.
    pub top: usize,
    /// The first column shown.
    pub left: usize,
    /// Whether the first row is a header that stays on screen.
    pub header: bool,
    pub viewport: Viewport,
    pub hits: Hits,
    pub message: Option<Message>,
    /// The search that `n` and `N` repeat.
    pub last_search: Option<(Query, Direction)>,
    /// Whether matches of the last search are highlighted (`:noh` turns it off).
    pub highlight: bool,
    /// Text for the clipboard, sent by the loop after the next draw.
    pub clipboard: Option<String>,
    pub redraw: bool,
    pub quit: bool,
    parser: Parser,
    origin: Option<Origin>,
    /// The selection while in Visual mode. Visual mode is Normal mode with a selection: a
    /// search started from it comes back to it.
    pub visual: Option<Visual>,
    /// The last selection and the cursor with it, for `gv` and `:w`.
    last_visual: Option<(Visual, (usize, usize))>,
    /// The summary of the last selection measured, kept while the selection does not change:
    /// a whole column of a large file is read once, not on every draw.
    summary: std::cell::RefCell<Option<(Rect, crate::number::Summary)>>,
    /// Colors derived from the terminal's background.
    pub theme: crate::theme::Theme,
    /// In Peek mode, the lines of the cell's text and how many show, set by each draw.
    pub peek_page: PeekPage,
    /// The comparison shown, when the sheet is a diff of two.
    pub diff: Option<DiffView>,
    /// Set by `:next` (1) and `:prev` (-1) when several files are shown, for the loop.
    pub goto_file: Option<isize>,
}

/// The size of the text in the Peek window, set by each draw.
#[derive(Debug, Clone, Copy, Default)]
pub struct PeekPage {
    /// Lines of the cell's text, wrapped to the window.
    pub lines: usize,
    /// Lines that show at once.
    pub shown: usize,
}

impl PeekPage {
    /// The furthest the text scrolls: its last line at the bottom of the window.
    pub fn max_scroll(self) -> usize {
        self.lines.saturating_sub(self.shown)
    }
}

impl App {
    pub fn new(sheet: Sheet, layout: Layout, name: String, header: bool) -> Self {
        let header = header && sheet.rows() > 1;
        let first = usize::from(header);
        Self {
            sheet,
            layout,
            name,
            mode: Mode::Normal,
            cursor: (first, 0),
            top: first,
            left: 0,
            header,
            viewport: Viewport::default(),
            hits: Hits::default(),
            message: None,
            last_search: None,
            highlight: true,
            clipboard: None,
            redraw: false,
            quit: false,
            parser: Parser::default(),
            origin: None,
            visual: None,
            last_visual: None,
            summary: std::cell::RefCell::new(None),
            theme: crate::theme::Theme::default(),
            peek_page: PeekPage::default(),
            diff: None,
            goto_file: None,
        }
    }

    /// A viewer of a comparison: its rows and columns laid out as one sheet.
    pub fn with_diff(view: DiffView, limits: crate::layout::Limits, name: String) -> Self {
        let sheet = view.sheet();
        let layout = Layout::new(&sheet, limits);
        let header = view.comparison.header;
        let mut app = Self::new(sheet, layout, name, header);
        app.diff = Some(view);
        app
    }

    /// The number shown for a row: in a diff, the row's number in its file.
    pub fn row_label(&self, row: usize) -> String {
        match &self.diff {
            Some(view) => view.row_label(row),
            None => (row + 1).to_string(),
        }
    }

    /// The letter shown for a column: in a diff, the column's letter in its file.
    pub fn column_label(&self, column: usize) -> String {
        match &self.diff {
            Some(view) => view.column_label(column),
            None => column_name(column),
        }
    }

    /// The name of the cursor's cell, as `B12`.
    pub fn cell_name(&self) -> String {
        format!(
            "{}{}",
            self.column_label(self.cursor.1),
            self.row_label(self.cursor.0)
        )
    }

    /// `:show old|new|both`: which text changed cells of a diff show.
    fn set_show(&mut self, show: crate::diffview::Show) {
        let Some(view) = &mut self.diff else {
            self.error("Not a diff: :show is for pln diff");
            return;
        };
        view.show = show;
        self.sheet = view.sheet();
        self.layout = Layout::new(&self.sheet, self.layout.limits);
        *self.summary.borrow_mut() = None;
        self.say(format!(
            "Changed cells show the {} text",
            match show {
                crate::diffview::Show::Both => "old and the new",
                crate::diffview::Show::Old => "old",
                crate::diffview::Show::New => "new",
            }
        ));
        self.ensure_visible();
    }

    /// The first row that scrolls.
    pub fn first_body_row(&self) -> usize {
        usize::from(self.header)
    }

    fn last_row(&self) -> usize {
        self.sheet.rows().saturating_sub(1)
    }

    fn last_column(&self) -> usize {
        self.sheet.columns().saturating_sub(1)
    }

    /// The keys of a Normal mode command being typed.
    pub fn pending_keys(&self) -> String {
        self.parser.pending()
    }

    /// The query whose matches are highlighted now.
    pub fn highlighted_query(&self) -> Option<Query> {
        match &self.mode {
            Mode::Search { input, .. } if !input.is_empty() => Some(Query::new(input)),
            _ if self.highlight => self.last_search.as_ref().map(|(q, _)| q.clone()),
            _ => None,
        }
    }

    // ----- input -------------------------------------------------------------------------

    pub fn key(&mut self, event: KeyEvent) {
        let Some(key) = Key::from_event(event) else {
            return;
        };
        if matches!(self.mode, Mode::Normal | Mode::Peek { .. }) {
            self.message = None;
        }
        match self.mode.clone() {
            Mode::Normal => {
                let pending = !self.parser.pending().is_empty();
                if self.visual.is_some() {
                    if matches!(key, Key::Esc | Key::Ctrl('c')) && !pending {
                        self.leave_visual();
                        return;
                    }
                    if let Parse::Done(command) = self.parser.feed_visual(key) {
                        self.run(command);
                    }
                    return;
                }
                if key == Key::Ctrl('c') {
                    self.parser.feed(Key::Esc);
                    self.say("Type :q and press Enter to quit");
                    return;
                }
                if let Parse::Done(command) = self.parser.feed(key) {
                    self.run(command);
                }
            }
            Mode::Search { direction, input } => self.search_key(key, direction, input),
            Mode::CommandLine { input } => self.command_line_key(key, input),
            Mode::Peek { scroll } => self.peek_key(key, scroll),
        }
    }

    /// Keys in Peek mode: scroll the text, move to another cell, yank, close.
    fn peek_key(&mut self, key: Key, scroll: usize) {
        let page = self.peek_page;
        let half = (page.shown / 2).max(1);
        let full = page.shown.saturating_sub(1).max(1);
        let scroll = scroll.min(page.max_scroll());
        let scroll = match key {
            Key::Esc | Key::Ctrl('c') | Key::Char('q' | 'K') | Key::Enter => {
                self.mode = Mode::Normal;
                return;
            }
            Key::Char('j') | Key::Down | Key::Ctrl('e' | 'n') => scroll + 1,
            Key::Char('k') | Key::Up | Key::Ctrl('y' | 'p') => scroll.saturating_sub(1),
            Key::Ctrl('d') => scroll + half,
            Key::Ctrl('u') => scroll.saturating_sub(half),
            Key::Ctrl('f') | Key::PageDown | Key::Char(' ') => scroll + full,
            Key::Ctrl('b') | Key::PageUp => scroll.saturating_sub(full),
            Key::Char('g') | Key::Home => 0,
            Key::Char('G') | Key::End => page.max_scroll(),
            Key::Char(']' | 'l' | '[' | 'h') | Key::Tab | Key::BackTab => {
                let (row, column) = self.cursor;
                self.cursor = match key {
                    Key::Char(']') => ((row + 1).min(self.last_row()), column),
                    Key::Char('[') => (row.saturating_sub(1), column),
                    Key::Char('l') | Key::Tab => (row, (column + 1).min(self.last_column())),
                    _ => (row, column.saturating_sub(1)),
                };
                self.ensure_visible();
                0
            }
            Key::Char('y') => {
                let (row, column) = self.cursor;
                self.clipboard = Some(self.sheet.cell(row, column).to_owned());
                self.say(format!("Yanked {}", describe((row, row), (column, column))));
                scroll
            }
            _ => scroll,
        };
        self.mode = Mode::Peek {
            scroll: scroll.min(page.max_scroll()),
        };
    }

    pub fn mouse(&mut self, event: MouseEvent) {
        const WHEEL_ROWS: usize = 3;
        let sideways = event.modifiers.contains(KeyModifiers::SHIFT);
        if let Mode::Peek { scroll } = self.mode {
            // The wheel scrolls the text in the window; the grid under it stays.
            let scroll = match event.kind {
                MouseEventKind::ScrollDown => scroll + WHEEL_ROWS,
                MouseEventKind::ScrollUp => scroll.saturating_sub(WHEEL_ROWS),
                _ => return,
            };
            self.mode = Mode::Peek {
                scroll: scroll.min(self.peek_page.max_scroll()),
            };
            return;
        }
        match event.kind {
            MouseEventKind::ScrollDown if sideways => self.scroll(Scroll::ColumnRight, Some(1)),
            MouseEventKind::ScrollUp if sideways => self.scroll(Scroll::ColumnLeft, Some(1)),
            MouseEventKind::ScrollDown => self.scroll(Scroll::LineDown, Some(WHEEL_ROWS)),
            MouseEventKind::ScrollUp => self.scroll(Scroll::LineUp, Some(WHEEL_ROWS)),
            MouseEventKind::ScrollRight => self.scroll(Scroll::ColumnRight, Some(1)),
            MouseEventKind::ScrollLeft => self.scroll(Scroll::ColumnLeft, Some(1)),
            MouseEventKind::Down(MouseButton::Left) if self.mode == Mode::Normal => {
                // A click ends a selection; a drag from here starts a new one.
                if self.visual.is_some() {
                    self.leave_visual();
                }
                let row = self
                    .hits
                    .rows
                    .iter()
                    .find(|(_, y, h)| (*y..y + h).contains(&event.row))
                    .map(|(row, _, _)| *row);
                let column = self
                    .hits
                    .columns
                    .iter()
                    .find(|(_, x, w)| (*x..x + w).contains(&event.column))
                    .map(|(column, _, _)| *column);
                if let Some(column) = column {
                    self.cursor = (row.unwrap_or(self.cursor.0), column);
                    self.ensure_visible();
                } else if let Some(row) = row {
                    self.cursor.0 = row;
                    self.ensure_visible();
                }
            }
            MouseEventKind::Drag(MouseButton::Left) if self.mode == Mode::Normal => {
                let row = self
                    .hits
                    .rows
                    .iter()
                    .find(|(_, y, h)| (*y..y + h).contains(&event.row))
                    .map(|(row, _, _)| *row);
                let column = self
                    .hits
                    .columns
                    .iter()
                    .find(|(_, x, w)| (*x..x + w).contains(&event.column))
                    .map(|(column, _, _)| *column);
                let cell = (
                    row.unwrap_or(self.cursor.0),
                    column.unwrap_or(self.cursor.1),
                );
                if cell != self.cursor && self.visual.is_none() {
                    self.visual = Some(Visual {
                        kind: VisualKind::Block,
                        anchor: self.cursor,
                    });
                }
                if self.visual.is_some() {
                    self.cursor = cell;
                    self.ensure_visible();
                }
            }
            _ => {}
        }
    }

    fn search_key(&mut self, key: Key, direction: Direction, mut input: String) {
        match key {
            Key::Esc | Key::Ctrl('c') => {
                self.restore_origin();
                self.mode = Mode::Normal;
            }
            Key::Enter => {
                self.mode = Mode::Normal;
                self.origin = None;
                if input.is_empty() {
                    // An empty search repeats the last one, as in vim.
                    if let Some((query, _)) = self.last_search.clone() {
                        self.last_search = Some((query, direction));
                        self.repeat_search(false);
                    }
                    return;
                }
                let query = Query::new(&input);
                self.last_search = Some((query, direction));
                self.highlight = true;
                if self.cursor_matches() {
                    self.ensure_visible();
                } else {
                    self.error(format!("Pattern not found: {input}"));
                }
            }
            Key::Backspace if input.is_empty() => {
                self.restore_origin();
                self.mode = Mode::Normal;
            }
            Key::Backspace | Key::Char(_) | Key::Ctrl('w' | 'u') => {
                match key {
                    Key::Backspace => {
                        input.pop();
                    }
                    Key::Ctrl('u') => input.clear(),
                    Key::Ctrl('w') => {
                        let kept = input.trim_end().rfind(' ').map_or(0, |i| i + 1);
                        input.truncate(kept);
                    }
                    Key::Char(c) => input.push(c),
                    _ => {}
                }
                self.incremental(direction, &input);
                self.mode = Mode::Search { direction, input };
            }
            _ => {}
        }
    }

    /// Moves to the first match of `input` from where the search started.
    fn incremental(&mut self, direction: Direction, input: &str) {
        self.restore_origin();
        let query = Query::new(input);
        if let Some(origin) = self.origin
            && let Some((cell, _)) = search::find(&self.sheet, &query, origin.cursor, direction)
        {
            self.cursor = cell;
            self.ensure_visible();
        }
    }

    fn cursor_matches(&self) -> bool {
        self.last_search
            .as_ref()
            .is_some_and(|(q, _)| q.matches(self.sheet.cell(self.cursor.0, self.cursor.1)))
    }

    fn restore_origin(&mut self) {
        if let Some(origin) = self.origin {
            self.cursor = origin.cursor;
            self.top = origin.top;
            self.left = origin.left;
        }
    }

    fn command_line_key(&mut self, key: Key, mut input: String) {
        match key {
            Key::Esc | Key::Ctrl('c') => self.mode = Mode::Normal,
            Key::Backspace if input.is_empty() => self.mode = Mode::Normal,
            Key::Backspace => {
                input.pop();
                self.mode = Mode::CommandLine { input };
            }
            Key::Ctrl('u') => {
                self.mode = Mode::CommandLine {
                    input: String::new(),
                }
            }
            Key::Char(c) => {
                input.push(c);
                self.mode = Mode::CommandLine { input };
            }
            Key::Enter => {
                self.mode = Mode::Normal;
                self.ex(input.trim());
            }
            _ => {}
        }
    }

    /// Runs an Ex command typed after `:`.
    pub fn ex(&mut self, line: &str) {
        // `'<,'>` names the last selection, as in vim; the commands that take one use it
        // anyway, so it may be left out.
        let line = line.strip_prefix("'<,'>").unwrap_or(line).trim();
        if line.is_empty() {
            return;
        }
        if let Some((command, path)) = line.split_once(char::is_whitespace)
            && matches!(command, "w" | "w!" | "write" | "write!")
        {
            self.write_selection(path.trim(), command.ends_with('!'));
            return;
        }
        if let Ok(number) = line.parse::<usize>() {
            self.go_to_row(number);
            return;
        }
        if let Some(what) = line.strip_prefix("show") {
            match crate::diffview::Show::parse(what.trim()) {
                Some(show) => self.set_show(show),
                None => self.error("Show what: :show old, :show new or :show both"),
            }
            return;
        }
        match line {
            "q" | "q!" | "qa" | "qa!" | "quit" | "x" | "wq" => self.quit = true,
            "n" | "next" | "bn" => self.goto_file = Some(1),
            "N" | "prev" | "previous" | "bp" => self.goto_file = Some(-1),
            "noh" | "nohl" | "nohlsearch" => self.highlight = false,
            "$" => {
                self.cursor.0 = self.last_row();
                self.ensure_visible();
            }
            "w" | "w!" | "write" => self.error("Name a file: :w FILE writes the selected cells"),
            other => self.error(format!("Not a command: {other}")),
        }
    }

    // ----- Normal mode commands -----------------------------------------------------------

    pub fn run(&mut self, command: Command) {
        match command {
            Command::Move { motion, count } => {
                if let Some(cell) = self.motion_target(motion, count) {
                    self.cursor = cell;
                    self.ensure_visible();
                }
            }
            Command::Operate {
                operator,
                target,
                count,
            } => self.operate(operator, target, count),
            Command::Scroll { scroll, count } => self.scroll(scroll, count),
            Command::SearchForward => self.start_search(Direction::Forward),
            Command::SearchBackward => self.start_search(Direction::Backward),
            Command::SearchCellForward => self.search_cell(Direction::Forward),
            Command::SearchCellBackward => self.search_cell(Direction::Backward),
            Command::ExLine => {
                let input = if self.visual.is_some() {
                    self.leave_visual();
                    "'<,'>".to_owned()
                } else {
                    String::new()
                };
                self.mode = Mode::CommandLine { input }
            }
            Command::Quit => self.quit = true,
            Command::Redraw => self.redraw = true,
            Command::Peek => self.mode = Mode::Peek { scroll: 0 },
            Command::Visual(kind) => match self.visual {
                Some(visual) if visual.kind == kind => self.leave_visual(),
                Some(visual) => self.visual = Some(Visual { kind, ..visual }),
                None => {
                    self.visual = Some(Visual {
                        kind,
                        anchor: self.cursor,
                    });
                }
            },
            Command::Reselect => match self.last_visual {
                Some((visual, cursor)) => {
                    let (rows, columns) = (self.last_row(), self.last_column());
                    let clamp = |(r, c): (usize, usize)| (r.min(rows), c.min(columns));
                    self.visual = Some(Visual {
                        anchor: clamp(visual.anchor),
                        ..visual
                    });
                    self.cursor = clamp(cursor);
                    self.ensure_visible();
                }
                None => self.error("Nothing was selected yet"),
            },
            Command::SwapCorner => {
                if let Some(visual) = &mut self.visual {
                    std::mem::swap(&mut visual.anchor, &mut self.cursor);
                    self.ensure_visible();
                }
            }
            Command::SelectObject(object) => {
                let (last_row, last_column) = (self.last_row(), self.last_column());
                if let Some(visual) = &mut self.visual {
                    match object {
                        Object::Column => {
                            visual.anchor.0 = 0;
                            self.cursor.0 = last_row;
                        }
                        Object::Row => {
                            visual.anchor.1 = 0;
                            self.cursor.1 = last_column;
                        }
                        Object::Cell => visual.anchor = self.cursor,
                    }
                    self.ensure_visible();
                }
            }
            Command::ShowPosition => {
                let text = match &self.diff {
                    Some(view) => format!(
                        "\"{}\" {} -- {}",
                        self.name,
                        view.summary(),
                        self.cell_name()
                    ),
                    None => format!(
                        "\"{}\" {} rows, {} columns -- {}",
                        self.name,
                        self.sheet.rows(),
                        self.sheet.columns(),
                        self.cell_name()
                    ),
                };
                self.say(text);
            }
        }
    }

    fn start_search(&mut self, direction: Direction) {
        self.origin = Some(Origin {
            cursor: self.cursor,
            top: self.top,
            left: self.left,
        });
        self.mode = Mode::Search {
            direction,
            input: String::new(),
        };
    }

    fn search_cell(&mut self, direction: Direction) {
        let text = self.sheet.cell(self.cursor.0, self.cursor.1);
        if text.is_empty() {
            self.error("No text under the cursor");
            return;
        }
        self.last_search = Some((Query::new(text), direction));
        self.highlight = true;
        self.repeat_search(false);
    }

    /// `n` (or `N` with `reverse`): the next match of the last search.
    fn repeat_search(&mut self, reverse: bool) {
        if let Some(cell) = self.search_target(reverse) {
            self.cursor = cell;
            self.ensure_visible();
        }
    }

    fn search_target(&mut self, reverse: bool) -> Option<(usize, usize)> {
        let Some((query, direction)) = self.last_search.clone() else {
            self.error("No previous search");
            return None;
        };
        self.highlight = true;
        let direction = if reverse {
            direction.reverse()
        } else {
            direction
        };
        if let Some((cell, wrapped)) = search::find(&self.sheet, &query, self.cursor, direction) {
            if wrapped {
                self.say(match direction {
                    Direction::Forward => "Search hit BOTTOM, continuing at TOP",
                    Direction::Backward => "Search hit TOP, continuing at BOTTOM",
                });
            }
            Some(cell)
        } else {
            self.error(format!("Pattern not found: {}", query.text()));
            None
        }
    }

    fn go_to_row(&mut self, number: usize) {
        if let Some(view) = &self.diff {
            if let Some(row) = view.find_row(number) {
                self.cursor.0 = row;
                self.ensure_visible();
            } else {
                self.error(format!("No row {number} in the diff"));
            }
            return;
        }
        self.cursor.0 = number.saturating_sub(1).min(self.last_row());
        self.ensure_visible();
    }

    /// The cell a motion goes to from the cursor, without moving it.
    fn motion_target(&mut self, motion: Motion, count: Option<usize>) -> Option<(usize, usize)> {
        let n = count.unwrap_or(1).max(1);
        let (row, column) = self.cursor;
        let (last_row, last_column) = (self.last_row(), self.last_column());
        Some(match motion {
            Motion::Left => (row, column.saturating_sub(n)),
            Motion::Right => (row, column.saturating_add(n).min(last_column)),
            Motion::Up => (row.saturating_sub(n), column),
            Motion::Down => (row.saturating_add(n).min(last_row), column),
            Motion::NextCell => {
                let columns = self.sheet.columns().max(1);
                let index = (row * columns + column).saturating_add(n);
                let index = index.min(self.sheet.rows() * columns - 1);
                (index / columns, index % columns)
            }
            Motion::PrevCell => {
                let columns = self.sheet.columns().max(1);
                let index = (row * columns + column).saturating_sub(n);
                (index / columns, index % columns)
            }
            Motion::FirstColumn => (row, 0),
            Motion::LastColumn => (row, last_column),
            Motion::FirstRow => (
                count.map_or(0, |c| c.saturating_sub(1)).min(last_row),
                column,
            ),
            Motion::LastRow => (
                count
                    .map_or(last_row, |c| c.saturating_sub(1))
                    .min(last_row),
                column,
            ),
            Motion::Column => (
                row,
                count.map_or(0, |c| c.saturating_sub(1)).min(last_column),
            ),
            Motion::ScreenTop | Motion::ScreenMiddle | Motion::ScreenBottom => {
                let rows = self.fully_visible_rows();
                let index = match motion {
                    Motion::ScreenTop => (n - 1).min(rows.len().saturating_sub(1)),
                    Motion::ScreenMiddle => rows.len().saturating_sub(1) / 2,
                    _ => rows.len().saturating_sub(n),
                };
                (rows.get(index).copied().unwrap_or(row), column)
            }
            Motion::NextBlank => {
                let blank = (row + 1..=last_row).find(|&r| self.sheet.cell(r, column).is_empty());
                (blank.unwrap_or(last_row), column)
            }
            Motion::PrevBlank => {
                let blank = (0..row)
                    .rev()
                    .find(|&r| self.sheet.cell(r, column).is_empty());
                (blank.unwrap_or(0), column)
            }
            Motion::SearchNext => self.search_target(false)?,
            Motion::SearchPrev => self.search_target(true)?,
            Motion::NextChange | Motion::PrevChange => {
                let Some(view) = &self.diff else {
                    self.error("Not a diff: ]c and [c move between changes in pln diff");
                    return None;
                };
                let backward = motion == Motion::PrevChange;
                let Some(target) = view.next_change(row, n, backward) else {
                    self.error(if backward {
                        "No change above"
                    } else {
                        "No change below"
                    });
                    return None;
                };
                // Onto the first changed cell when the cursor's own did not change.
                let column = if view.cell(target, column).0 == crate::diff::Change::Same {
                    view.first_changed_column(target).unwrap_or(column)
                } else {
                    column
                };
                (target, column)
            }
        })
    }

    fn operate(&mut self, operator: Operator, target: Target, count: Option<usize>) {
        let (row, column) = self.cursor;
        let n = count.unwrap_or(1).max(1);
        // The rectangle the operator covers: rows and columns, inclusive.
        let (rows, columns) = match target {
            Target::Rows => (
                (row, (row + n - 1).min(self.last_row())),
                (0, self.last_column()),
            ),
            Target::Object(Object::Cell) => ((row, row), (column, column)),
            Target::Object(Object::Row) => ((row, row), (0, self.last_column())),
            Target::Object(Object::Column) => ((0, self.last_row()), (column, column)),
            Target::Selection => {
                let Some(selection) = self.selection() else {
                    return;
                };
                // As in vim, the operator ends Visual mode at the selection's first cell.
                self.leave_visual();
                self.cursor = (selection.0.0, selection.1.0);
                self.ensure_visible();
                selection
            }
            Target::Motion(motion) => {
                let Some(to) = self.motion_target(motion, count) else {
                    return;
                };
                let rows = (row.min(to.0), row.max(to.0));
                if linewise(motion) {
                    (rows, (0, self.last_column()))
                } else {
                    (rows, (column.min(to.1), column.max(to.1)))
                }
            }
        };
        match operator {
            Operator::Yank => {
                let text = self.copy_text(rows, columns);
                let what = describe(rows, columns);
                self.clipboard = Some(text);
                self.say(format!("Yanked {what}"));
            }
        }
    }

    /// The cells selected in Visual mode.
    pub fn selection(&self) -> Option<Rect> {
        Some(selected(self.visual?, self.cursor, self.last_column()))
    }

    /// The sum of the selected cells when every one is a number or empty, else how many hold
    /// something, as spreadsheets show on their status bar. The frozen header row is left
    /// out, so selecting a whole column sums its values, not its title.
    pub fn selection_summary(&self) -> Option<crate::number::Summary> {
        let rect = self.selection()?;
        if let Some((cached, summary)) = *self.summary.borrow()
            && cached == rect
        {
            return Some(summary);
        }
        let ((first_row, last_row), (first_column, last_column)) = rect;
        let first_row = first_row.max(self.first_body_row());
        let cells = (first_row..=last_row).flat_map(|row| {
            (first_column..=last_column).map(move |column| self.sheet.cell(row, column))
        });
        let summary = if first_row > last_row {
            // Only the header is selected.
            crate::number::Summary::Count(0)
        } else {
            crate::number::Summary::of(cells)
        };
        *self.summary.borrow_mut() = Some((rect, summary));
        Some(summary)
    }

    /// Ends Visual mode, remembering the selection for `gv` and `:w`.
    fn leave_visual(&mut self) {
        if let Some(visual) = self.visual.take() {
            self.last_visual = Some((visual, self.cursor));
        }
    }

    /// The rectangle of the last selection.
    fn last_selection(&self) -> Option<Rect> {
        let (visual, cursor) = self.last_visual?;
        Some(selected(visual, cursor, self.last_column()))
    }

    /// `:w FILE`: writes the last selection as CSV, or tab-separated values for `.tsv` and
    /// `.tab`. An existing file is replaced only with `!`.
    fn write_selection(&mut self, path: &str, force: bool) {
        let Some((rows, columns)) = self.last_selection() else {
            self.error("Nothing selected: select cells with v, V or Ctrl-v, then :w FILE");
            return;
        };
        let path = match path.strip_prefix("~/") {
            Some(rest) => std::env::var_os("HOME").map_or_else(
                || std::path::PathBuf::from(path),
                |home| std::path::Path::new(&home).join(rest),
            ),
            None => std::path::PathBuf::from(path),
        };
        if path.exists() && !force {
            self.error(format!("{} exists: :w! FILE replaces it", path.display()));
            return;
        }
        let tab = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("tsv") || e.eq_ignore_ascii_case("tab"));
        let result = (|| -> Result<(), csv::Error> {
            let mut writer = csv::WriterBuilder::new()
                .delimiter(if tab { b'\t' } else { b',' })
                .from_path(&path)?;
            for row in rows.0..=rows.1 {
                writer.write_record((columns.0..=columns.1).map(|c| self.sheet.cell(row, c)))?;
            }
            writer.flush()?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                let what = describe(rows, columns);
                self.say(format!("Wrote {what} to {}", path.display()));
            }
            Err(error) => self.error(format!("Cannot write {}: {error}", path.display())),
        }
    }

    /// The cells of a rectangle as text: one cell as it is, more as tab-separated lines.
    fn copy_text(&self, rows: (usize, usize), columns: (usize, usize)) -> String {
        if rows.0 == rows.1 && columns.0 == columns.1 {
            return self.sheet.cell(rows.0, columns.0).to_owned();
        }
        let mut out = String::new();
        for row in rows.0..=rows.1 {
            let cells: Vec<String> = (columns.0..=columns.1)
                .map(|column| tsv_field(self.sheet.cell(row, column)))
                .collect();
            out.push_str(&cells.join("\t"));
            out.push('\n');
        }
        out
    }

    // ----- the view -----------------------------------------------------------------------

    /// The rows drawn below the header from `top`, with their heights; the last one may be cut.
    pub fn visible_rows(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut used = 0;
        let mut row = self.top;
        while row < self.sheet.rows() && used < self.viewport.height.max(1) {
            let height = self.layout.height(&self.sheet, row);
            out.push((row, height));
            used += height;
            row += 1;
        }
        out
    }

    /// The rows that fit whole on screen; the first one always counts.
    fn fully_visible_rows(&self) -> Vec<usize> {
        let mut used = 0;
        let mut out = Vec::new();
        for (row, height) in self.visible_rows() {
            used += height;
            if used > self.viewport.height.max(1) && !out.is_empty() {
                break;
            }
            out.push(row);
        }
        out
    }

    /// The columns drawn from `left`, with their widths on screen; the last one may be cut.
    pub fn visible_columns(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut used = 0;
        let mut column = self.left;
        while column < self.sheet.columns() && used < self.viewport.width.max(1) {
            let width = self.layout.width(column) + COLUMN_CHROME;
            out.push((column, width));
            used += width;
            column += 1;
        }
        out
    }

    /// The first row that puts `row` at the bottom of the screen.
    fn top_for_bottom(&self, row: usize) -> usize {
        let mut used = 0;
        let mut top = row;
        let first = self.first_body_row();
        loop {
            used += self.layout.height(&self.sheet, top);
            if top == first
                || used + self.layout.height(&self.sheet, top - 1) > self.viewport.height.max(1)
            {
                return top;
            }
            top -= 1;
        }
    }

    /// Scrolls so the cursor's cell is on screen.
    pub fn ensure_visible(&mut self) {
        let first = self.first_body_row();
        self.top = self.top.clamp(first, self.last_row().max(first));
        let row = self.cursor.0;
        if row < first {
            self.top = first;
        } else if row < self.top {
            self.top = row;
        } else if !self.fully_visible_rows().contains(&row) {
            self.top = self.top_for_bottom(row);
        }
        let column = self.cursor.1;
        if column < self.left {
            self.left = column;
        } else {
            // Move right until the cursor's column fits whole, or is the first shown.
            while self.left < column {
                let needed: usize = (self.left..=column)
                    .map(|c| self.layout.width(c) + COLUMN_CHROME)
                    .sum();
                if needed <= self.viewport.width.max(1) {
                    break;
                }
                self.left += 1;
            }
        }
    }

    /// Moves the cursor onto the screen after the view scrolled.
    fn keep_cursor_on_screen(&mut self) {
        if self.cursor.0 >= self.first_body_row() {
            let rows = self.fully_visible_rows();
            if let (Some(&first), Some(&last)) = (rows.first(), rows.last()) {
                self.cursor.0 = self.cursor.0.clamp(first, last);
            }
        }
        let columns = self.visible_columns();
        let mut used = 0;
        let mut whole = Vec::new();
        for (column, width) in columns {
            used += width;
            if used > self.viewport.width.max(1) && !whole.is_empty() {
                break;
            }
            whole.push(column);
        }
        if let (Some(&first), Some(&last)) = (whole.first(), whole.last()) {
            self.cursor.1 = self.cursor.1.clamp(first, last);
        }
    }

    pub fn scroll(&mut self, scroll: Scroll, count: Option<usize>) {
        let first = self.first_body_row();
        let last = self.last_row().max(first);
        let n = count.unwrap_or(1).max(1);
        match scroll {
            Scroll::LineDown => self.top = (self.top + n).min(last),
            Scroll::LineUp => self.top = self.top.saturating_sub(n).max(first),
            Scroll::HalfDown | Scroll::HalfUp => {
                let half = count.unwrap_or_else(|| (self.fully_visible_rows().len() / 2).max(1));
                if scroll == Scroll::HalfDown {
                    self.top = (self.top + half).min(last);
                    self.cursor.0 = (self.cursor.0 + half).min(self.last_row());
                } else {
                    self.top = self.top.saturating_sub(half).max(first);
                    self.cursor.0 = self
                        .cursor
                        .0
                        .saturating_sub(half)
                        .max(first.min(self.cursor.0));
                }
            }
            Scroll::PageDown => {
                for _ in 0..n {
                    let rows = self.fully_visible_rows();
                    let bottom = rows.last().copied().unwrap_or(self.top);
                    self.top = if rows.len() > 2 {
                        bottom - 1
                    } else {
                        bottom + 1
                    }
                    .min(last);
                }
            }
            Scroll::PageUp => {
                for _ in 0..n {
                    self.top = if self.top <= first {
                        first
                    } else {
                        self.top_for_bottom(self.top - 1).max(first)
                    };
                }
            }
            Scroll::CursorTop | Scroll::CursorMiddle | Scroll::CursorBottom => {
                if let Some(row) = count {
                    self.cursor.0 = row.saturating_sub(1).min(self.last_row());
                }
                let row = self.cursor.0.max(first);
                self.top = match scroll {
                    Scroll::CursorTop => row,
                    Scroll::CursorBottom => self.top_for_bottom(row),
                    _ => self.top_for_middle(row),
                };
            }
            Scroll::ColumnRight => self.left = (self.left + n).min(self.last_column()),
            Scroll::ColumnLeft => self.left = self.left.saturating_sub(n),
        }
        self.keep_cursor_on_screen();
    }

    fn top_for_middle(&self, row: usize) -> usize {
        let half = self.viewport.height.max(1) / 2;
        let mut used = self.layout.height(&self.sheet, row) / 2;
        let mut top = row;
        while top > self.first_body_row() {
            let above = self.layout.height(&self.sheet, top - 1);
            if used + above > half {
                break;
            }
            used += above;
            top -= 1;
        }
        top
    }

    // ----- messages -----------------------------------------------------------------------

    pub fn say(&mut self, text: impl Into<String>) {
        self.message = Some(Message {
            text: text.into(),
            error: false,
        });
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.message = Some(Message {
            text: text.into(),
            error: true,
        });
    }
}

/// The rectangle between a selection's anchor and `cursor`.
fn selected(visual: Visual, cursor: (usize, usize), last_column: usize) -> Rect {
    let (anchor, kind) = (visual.anchor, visual.kind);
    let rows = (anchor.0.min(cursor.0), anchor.0.max(cursor.0));
    let columns = match kind {
        VisualKind::Rows => (0, last_column),
        VisualKind::Block => (anchor.1.min(cursor.1), anchor.1.max(cursor.1)),
    };
    (rows, columns)
}

/// Vertical motions cover whole rows, as vim's linewise motions cover whole lines.
fn linewise(motion: Motion) -> bool {
    matches!(
        motion,
        Motion::Up
            | Motion::Down
            | Motion::FirstRow
            | Motion::LastRow
            | Motion::ScreenTop
            | Motion::ScreenMiddle
            | Motion::ScreenBottom
            | Motion::NextBlank
            | Motion::PrevBlank
            | Motion::NextChange
            | Motion::PrevChange
    )
}

fn describe(rows: (usize, usize), columns: (usize, usize)) -> String {
    let (r, c) = (rows.1 - rows.0 + 1, columns.1 - columns.0 + 1);
    let plural = |n: usize, word: &str| {
        if n == 1 {
            format!("1 {word}")
        } else {
            format!("{n} {word}s")
        }
    };
    if r == 1 && c == 1 {
        format!("cell {}{}", column_name(columns.0), rows.0 + 1)
    } else {
        format!("{} × {}", plural(r, "row"), plural(c, "column"))
    }
}

/// A cell as a field of tab-separated text: quoted when it holds a tab, a line break or a quote.
fn tsv_field(text: &str) -> String {
    if text.contains(['\t', '\n', '\r', '"']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Limits;
    use ratatui::crossterm::event::KeyCode;

    fn app_with(rows: usize, columns: usize, header: bool) -> App {
        let data: Vec<Vec<String>> = (0..rows)
            .map(|r| (0..columns).map(|c| format!("r{r}c{c}")).collect())
            .collect();
        let sheet = Sheet::from_rows(data);
        let layout = Layout::new(&sheet, Limits::default());
        let mut app = App::new(sheet, layout, "test.csv".into(), header);
        // Ten lines of rows, and room for three columns of "r00c0" (5 + 3 cells each).
        app.viewport = Viewport {
            height: 10,
            width: 24,
        };
        app
    }

    fn press(app: &mut App, keys: &str) {
        for c in keys.chars() {
            let code = match c {
                '\n' => KeyCode::Enter,
                '\u{1b}' => KeyCode::Esc,
                '\u{8}' => KeyCode::Backspace,
                c => KeyCode::Char(c),
            };
            app.key(KeyEvent::new(code, KeyModifiers::NONE));
        }
    }

    fn ctrl(app: &mut App, c: char) {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
    }

    fn diff_app() -> App {
        let sheet = |t: &str| Sheet::parse(t.as_bytes(), b',').unwrap();
        let comparison = crate::diff::Comparison::new(
            sheet("id,v\n1,a\n2,b\n3,c\n4,d\n5,e\n"),
            sheet("id,v\n1,A\n2,b\n4,d\n5,E\n6,f\n"),
            &crate::diff::Options {
                header: true,
                key: None,
            },
        )
        .unwrap();
        let mut app = App::with_diff(DiffView::new(comparison), Limits::default(), "d".into());
        app.viewport = Viewport {
            height: 10,
            width: 40,
        };
        app
    }

    #[test]
    fn in_a_diff_bracket_c_goes_from_change_to_change() {
        let mut app = diff_app();
        // Rows: header, ~1, 2, -3, 4, ~5, +6.
        assert_eq!(app.sheet.rows(), 7);
        assert_eq!(app.cursor, (1, 0));
        press(&mut app, "]c");
        // Onto the changed cell when the cursor's did not change.
        assert_eq!(app.cursor, (3, 0));
        press(&mut app, "]c");
        assert_eq!(app.cursor, (5, 1));
        press(&mut app, "]c");
        assert_eq!(app.cursor, (5, 1));
        assert!(app.message.as_ref().is_some_and(|m| m.error));
        press(&mut app, "2[c");
        assert_eq!(app.cursor.0, 1);
        // Rows are numbered as in their file: 6 is the new sheet's row 6.
        press(&mut app, ":6\n");
        assert_eq!(app.cursor.0, 6);
        assert_eq!(app.row_label(6), "6");
        assert_eq!(app.row_label(3), "4");
        let mut plain = app_with(3, 3, true);
        press(&mut plain, "]c");
        assert!(plain.message.as_ref().is_some_and(|m| m.error));
    }

    #[test]
    fn show_picks_the_text_of_changed_cells() {
        let mut app = diff_app();
        assert_eq!(app.sheet.cell(1, 1), "a → A");
        press(&mut app, ":show new\n");
        assert_eq!(app.sheet.cell(1, 1), "A");
        press(&mut app, ":show old\n");
        assert_eq!(app.sheet.cell(1, 1), "a");
        press(&mut app, ":show nope\n");
        assert!(app.message.as_ref().is_some_and(|m| m.error));
        press(&mut app, ":next\n");
        assert_eq!(app.goto_file, Some(1));
    }

    #[test]
    fn k_opens_the_cell_to_read_and_scrolls_within_its_text() {
        let mut app = app_with(5, 3, true);
        press(&mut app, "K");
        assert_eq!(app.mode, Mode::Peek { scroll: 0 });
        assert_eq!(app.mode.label(), "PEEK");
        // As a draw would set it: 20 lines, 5 on screen.
        app.peek_page = PeekPage {
            lines: 20,
            shown: 5,
        };
        press(&mut app, "jjj");
        assert_eq!(app.mode, Mode::Peek { scroll: 3 });
        press(&mut app, "k");
        assert_eq!(app.mode, Mode::Peek { scroll: 2 });
        press(&mut app, "G");
        assert_eq!(app.mode, Mode::Peek { scroll: 15 });
        press(&mut app, "j");
        assert_eq!(app.mode, Mode::Peek { scroll: 15 });
        ctrl(&mut app, 'u');
        assert_eq!(app.mode, Mode::Peek { scroll: 13 });
        press(&mut app, "g");
        assert_eq!(app.mode, Mode::Peek { scroll: 0 });
        press(&mut app, "q");
        assert_eq!(app.mode, Mode::Normal);
        press(&mut app, "K\u{1b}");
        assert_eq!(app.mode, Mode::Normal);
        press(&mut app, "KK");
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn peek_moves_between_cells_and_yanks() {
        let mut app = app_with(5, 3, true);
        press(&mut app, "K");
        app.peek_page = PeekPage {
            lines: 20,
            shown: 5,
        };
        press(&mut app, "jj]");
        // The next row's cell opens at its start.
        assert_eq!(app.cursor, (2, 0));
        assert_eq!(app.mode, Mode::Peek { scroll: 0 });
        press(&mut app, "l");
        assert_eq!(app.cursor, (2, 1));
        press(&mut app, "[h");
        assert_eq!(app.cursor, (1, 0));
        press(&mut app, "y");
        assert_eq!(app.clipboard.as_deref(), Some("r1c0"));
        assert!(matches!(app.mode, Mode::Peek { .. }));
        assert_eq!(app.message.as_ref().unwrap().text, "Yanked cell A2");
    }

    #[test]
    fn the_cursor_starts_below_the_header() {
        let app = app_with(5, 3, true);
        assert_eq!(app.cursor, (1, 0));
        let app = app_with(5, 3, false);
        assert_eq!(app.cursor, (0, 0));
    }

    #[test]
    fn hjkl_move_and_stop_at_the_edges() {
        let mut app = app_with(5, 3, false);
        press(&mut app, "jjl");
        assert_eq!(app.cursor, (2, 1));
        press(&mut app, "10j10l");
        assert_eq!(app.cursor, (4, 2));
        press(&mut app, "kh");
        assert_eq!(app.cursor, (3, 1));
        press(&mut app, "gg0");
        assert_eq!(app.cursor, (0, 0));
        press(&mut app, "G$");
        assert_eq!(app.cursor, (4, 2));
        press(&mut app, "2G");
        assert_eq!(app.cursor, (1, 2));
        press(&mut app, ":4\n");
        assert_eq!(app.cursor, (3, 2));
    }

    #[test]
    fn w_and_b_walk_cells_across_rows() {
        let mut app = app_with(3, 3, false);
        press(&mut app, "$w");
        assert_eq!(app.cursor, (1, 0));
        press(&mut app, "b");
        assert_eq!(app.cursor, (0, 2));
    }

    #[test]
    fn moving_down_scrolls_the_rows() {
        let mut app = app_with(100, 3, true);
        press(&mut app, "20j");
        assert_eq!(app.cursor.0, 21);
        assert!(app.visible_rows().iter().any(|(r, _)| *r == 21));
        assert_eq!(app.top, 12);
        press(&mut app, "gg");
        assert_eq!(app.top, 1);
    }

    #[test]
    fn moving_right_scrolls_the_columns() {
        let mut app = app_with(3, 10, false);
        press(&mut app, "5l");
        assert_eq!(app.left, 3);
        press(&mut app, "0");
        assert_eq!(app.left, 0);
    }

    #[test]
    fn scrolling_keeps_the_cursor_on_screen() {
        let mut app = app_with(100, 3, false);
        ctrl(&mut app, 'e');
        assert_eq!((app.top, app.cursor.0), (1, 1));
        ctrl(&mut app, 'd');
        assert_eq!((app.top, app.cursor.0), (6, 6));
        ctrl(&mut app, 'f');
        assert!(app.top > 6);
        press(&mut app, "50Gzz");
        assert_eq!(app.top, 44);
        press(&mut app, "zt");
        assert_eq!(app.top, 49);
    }

    #[test]
    fn the_mouse_wheel_scrolls() {
        let mut app = app_with(100, 10, false);
        let wheel = |kind, modifiers| MouseEvent {
            kind,
            column: 5,
            row: 5,
            modifiers,
        };
        app.mouse(wheel(MouseEventKind::ScrollDown, KeyModifiers::NONE));
        assert_eq!(app.top, 3);
        assert_eq!(app.cursor.0, 3);
        app.mouse(wheel(MouseEventKind::ScrollDown, KeyModifiers::SHIFT));
        assert_eq!(app.left, 1);
        assert_eq!(app.cursor.1, 1);
    }

    #[test]
    fn search_moves_to_matches_and_escape_goes_back() {
        let mut app = app_with(50, 3, true);
        press(&mut app, "/r30c2");
        assert_eq!(app.cursor, (30, 2));
        press(&mut app, "\u{1b}");
        assert_eq!(app.cursor, (1, 0));
        assert_eq!(app.mode, Mode::Normal);

        press(&mut app, "/c1\n");
        assert_eq!(app.cursor, (1, 1));
        press(&mut app, "n");
        assert_eq!(app.cursor, (2, 1));
        press(&mut app, "N");
        assert_eq!(app.cursor, (1, 1));
        press(&mut app, "/nothing\n");
        assert!(app.message.as_ref().unwrap().error);
    }

    #[test]
    fn yank_copies_cells_rows_and_ranges() {
        let mut app = app_with(5, 3, true);
        press(&mut app, "yiw");
        assert_eq!(app.clipboard.take().as_deref(), Some("r1c0"));
        press(&mut app, "yy");
        assert_eq!(app.clipboard.take().as_deref(), Some("r1c0\tr1c1\tr1c2\n"));
        press(&mut app, "2yy");
        assert_eq!(app.clipboard.take().unwrap().lines().count(), 2);
        press(&mut app, "yl");
        assert_eq!(app.clipboard.take().as_deref(), Some("r1c0\tr1c1\n"));
        press(&mut app, "yj");
        assert_eq!(app.clipboard.take().unwrap().lines().count(), 2);
        press(&mut app, "yic");
        assert_eq!(app.clipboard.take().unwrap().lines().count(), 5);
        assert_eq!(app.cursor, (1, 0));
    }

    #[test]
    fn quit_takes_q_or_ex() {
        let mut app = app_with(2, 2, false);
        press(&mut app, ":nope\n");
        assert!(!app.quit);
        press(&mut app, ":q\n");
        assert!(app.quit);
    }

    #[test]
    fn ctrl_v_selects_a_block_and_y_yanks_it() {
        let mut app = app_with(6, 4, true);
        ctrl(&mut app, 'v');
        assert!(app.visual.is_some());
        press(&mut app, "2jl");
        assert_eq!(app.selection(), Some(((1, 3), (0, 1))));
        press(&mut app, "y");
        assert_eq!(
            app.clipboard.take().as_deref(),
            Some("r1c0\tr1c1\nr2c0\tr2c1\nr3c0\tr3c1\n")
        );
        assert!(app.visual.is_none());
        assert_eq!(app.cursor, (1, 0));
    }

    #[test]
    fn a_whole_column_or_part_of_one() {
        let mut app = app_with(6, 4, true);
        press(&mut app, "l");
        ctrl(&mut app, 'v');
        press(&mut app, "ic");
        assert_eq!(app.selection(), Some(((0, 5), (1, 1))));
        press(&mut app, "y");
        assert_eq!(app.clipboard.take().unwrap().lines().count(), 6);

        press(&mut app, "3G");
        ctrl(&mut app, 'v');
        press(&mut app, "2j");
        assert_eq!(app.selection(), Some(((2, 4), (1, 1))));
    }

    #[test]
    fn v_rows_corners_and_leaving() {
        let mut app = app_with(6, 4, false);
        press(&mut app, "lV");
        press(&mut app, "j");
        assert_eq!(app.selection(), Some(((0, 1), (0, 3))));
        // The same key again leaves; another kind switches.
        press(&mut app, "v");
        assert_eq!(app.selection(), Some(((0, 1), (1, 1))));
        press(&mut app, "l");
        press(&mut app, "o");
        assert_eq!(app.cursor, (0, 1));
        assert_eq!(app.selection(), Some(((0, 1), (1, 2))));
        press(&mut app, "ir");
        assert_eq!(app.selection(), Some(((0, 1), (0, 3))));
        press(&mut app, "\u{1b}");
        assert!(app.visual.is_none());
        press(&mut app, "gv");
        assert_eq!(app.selection(), Some(((0, 1), (0, 3))));
        press(&mut app, "v");
        assert!(app.visual.is_none());
    }

    #[test]
    fn a_search_from_visual_mode_extends_the_selection() {
        let mut app = app_with(10, 3, false);
        press(&mut app, "v/r5c2\n");
        assert_eq!(app.selection(), Some(((0, 5), (0, 2))));
    }

    #[test]
    fn w_writes_the_selection_to_a_file() {
        let dir = std::env::temp_dir().join(format!("pln-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("out.csv");
        let _ = std::fs::remove_file(&file);
        let mut app = app_with(5, 3, true);
        press(&mut app, ":w x.csv\n");
        assert!(app.message.as_ref().unwrap().error, "nothing selected yet");

        press(&mut app, "vjl:");
        assert_eq!(
            app.mode,
            Mode::CommandLine {
                input: "'<,'>".into()
            }
        );
        press(&mut app, &format!("w {}\n", file.display()));
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "r1c0,r1c1\nr2c0,r2c1\n"
        );

        press(&mut app, &format!(":w {}\n", file.display()));
        assert!(
            app.message.as_ref().unwrap().error,
            "no replacing without !"
        );
        press(&mut app, "Vy");
        press(&mut app, &format!(":w! {}\n", file.display()));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "r2c0,r2c1,r2c2\n");

        let tsv = dir.join("out.tsv");
        let _ = std::fs::remove_file(&tsv);
        press(&mut app, &format!(":w {}\n", tsv.display()));
        assert_eq!(std::fs::read_to_string(&tsv).unwrap(), "r2c0\tr2c1\tr2c2\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dragging_the_mouse_selects() {
        let mut app = app_with(6, 3, false);
        app.hits = Hits {
            rows: (0..6)
                .map(|r| (r, u16::try_from(r).unwrap() + 3, 1))
                .collect(),
            columns: (0..3)
                .map(|c| (c, u16::try_from(c).unwrap() * 8 + 5, 8))
                .collect(),
        };
        let at = |kind, column, row| MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        };
        app.mouse(at(MouseEventKind::Down(MouseButton::Left), 6, 3));
        app.mouse(at(MouseEventKind::Drag(MouseButton::Left), 14, 5));
        assert_eq!(app.selection(), Some(((0, 2), (0, 1))));
        app.mouse(at(MouseEventKind::Down(MouseButton::Left), 6, 3));
        assert!(app.visual.is_none());
    }

    #[test]
    fn the_selection_is_summed_or_counted_without_the_header() {
        let sheet =
            Sheet::parse(b"item,amount,note\na,10,x\nb,,y\nc,2.5,\nd,-1,z\n", b',').unwrap();
        let layout = Layout::new(&sheet, Limits::default());
        let mut app = App::new(sheet, layout, "t.csv".into(), true);
        app.viewport = Viewport {
            height: 10,
            width: 40,
        };
        assert_eq!(app.selection_summary(), None);
        press(&mut app, "l");
        ctrl(&mut app, 'v');
        press(&mut app, "ic");
        assert_eq!(app.selection_summary().unwrap().label(), "Sum: 11.5");
        press(&mut app, "l");
        assert_eq!(app.selection_summary().unwrap().label(), "Count: 6");
        press(&mut app, "\u{1b}gg");
        ctrl(&mut app, 'v');
        assert_eq!(app.selection_summary().unwrap().label(), "Count: 0");
    }

    #[test]
    fn tsv_quotes_what_needs_it() {
        assert_eq!(tsv_field("plain"), "plain");
        assert_eq!(tsv_field("a\tb"), "\"a\tb\"");
        assert_eq!(tsv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    }
}
