//! Drawing the sheet. The screen, top to bottom: the cell bar (the cursor's cell and its whole
//! text), the column names, the frozen header row, the rows, and the status line.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};

use crate::app::{App, Hits, Mode, Viewport};
use crate::keys::VisualKind;
use crate::search::Query;
use crate::sheet::column_name;
use crate::wrap;

const GRID: Style = Style::new().fg(Color::DarkGray);
const HEADER: Style = Style::new().add_modifier(Modifier::BOLD);
const NAMES: Style = Style::new().fg(Color::DarkGray);
const CURSOR: Style = Style::new().add_modifier(Modifier::REVERSED);
const MATCH: Style = Style::new().fg(Color::Black).bg(Color::Yellow);
/// Selected cells in Visual mode.
const SELECTED: Style = Style::new().fg(Color::White).bg(Color::Indexed(24));

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if area.width < 10 || area.height < 5 {
        frame
            .buffer_mut()
            .set_string(0, 0, "pln: too small", Style::new());
        return;
    }
    let gutter = gutter_width(app);
    let header_height = if app.header {
        u16::try_from(app.layout.height(&app.sheet, 0)).unwrap_or(u16::MAX) + 1
    } else {
        0
    };
    // Cell bar, column names, header, …, status line.
    let fixed = 2 + header_height + 1;
    let body_height = area.height.saturating_sub(fixed);
    app.viewport = Viewport {
        height: usize::from(body_height.max(1)),
        width: usize::from(area.width.saturating_sub(gutter)),
    };
    app.ensure_visible();

    let columns = place_columns(app, area.x + gutter, area.right());
    let mut hits = Hits {
        rows: Vec::new(),
        columns: columns.iter().map(|c| (c.column, c.x, c.width)).collect(),
    };
    let query = app.highlighted_query();
    let buf = frame.buffer_mut();

    draw_cell_bar(buf, app, Rect { height: 1, ..area }, gutter);
    draw_column_names(buf, app, &columns, area.x, area.y + 1, gutter);

    let mut y = area.y + 2;
    if app.header {
        let height = header_height - 1;
        draw_row(
            buf,
            app,
            &columns,
            &RowPlace {
                row: 0,
                y,
                height,
                x: area.x,
                gutter,
            },
            query.as_ref(),
        );
        hits.rows.push((0, y, height));
        y += height;
        draw_header_rule(buf, &columns, area.x, y, gutter);
        y += 1;
    }
    let bottom = y + body_height;
    for (row, height) in app.visible_rows() {
        if y >= bottom {
            break;
        }
        let height = u16::try_from(height).unwrap_or(u16::MAX).min(bottom - y);
        draw_row(
            buf,
            app,
            &columns,
            &RowPlace {
                row,
                y,
                height,
                x: area.x,
                gutter,
            },
            query.as_ref(),
        );
        hits.rows.push((row, y, height));
        y += height;
    }
    app.hits = hits;

    let status = Rect {
        y: area.bottom() - 1,
        height: 1,
        ..area
    };
    if let Some(cursor) = draw_status(buf, app, status) {
        frame.set_cursor_position(cursor);
    }
}

/// Where a column is drawn: its first cell and how many cells show (the last may be cut).
struct Placed {
    column: usize,
    x: u16,
    width: u16,
    /// Whether the whole column shows, grid line included.
    whole: bool,
}

fn place_columns(app: &App, start: u16, right: u16) -> Vec<Placed> {
    let mut x = start;
    let mut out = Vec::new();
    for (column, width) in app.visible_columns() {
        if x >= right {
            break;
        }
        let full = u16::try_from(width).unwrap_or(u16::MAX);
        let width = full.min(right - x);
        out.push(Placed {
            column,
            x,
            width,
            whole: width == full,
        });
        x += width;
    }
    out
}

/// The width of the row numbers' column, grid line included. The cell bar's name sits in the
/// same width, so it is wide enough for the longest name (`ZZ999`), and the grid line of the
/// cell bar lines up with the one of the rows.
fn gutter_width(app: &App) -> u16 {
    let digits = app.sheet.rows().max(1).to_string().len();
    let letters = column_name(app.sheet.columns().saturating_sub(1)).len();
    u16::try_from(letters + digits + 3).unwrap_or(u16::MAX)
}

/// The cursor's row number and column name, and the names of the selected ones.
fn active_name(app: &App) -> Style {
    Style::new()
        .fg(app.theme.accent)
        .add_modifier(Modifier::BOLD)
}

/// The cursor's cell name and its text, newlines shown as `↵`.
fn draw_cell_bar(buf: &mut Buffer, app: &App, area: Rect, gutter: u16) {
    let (row, column) = app.cursor;
    // Right-aligned, as the row numbers under it are.
    let inner = usize::from(gutter - 3);
    let name = format!(
        " {:>inner$} ",
        format!("{}{}", column_name(column), row + 1)
    );
    buf.set_style(area, Style::new().bg(app.theme.stripe));
    buf.set_string(area.x, area.y, &name, active_name(app).bg(app.theme.stripe));
    let x = area.x + gutter - 1;
    buf.set_string(x, area.y, "│ ", GRID.bg(app.theme.stripe));
    let text: String = app
        .sheet
        .cell(row, column)
        .chars()
        .map(|c| match c {
            '\n' => '↵',
            '\t' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let room = usize::from(area.right().saturating_sub(x + 2));
    buf.set_stringn(
        x + 2,
        area.y,
        wrap::truncate(&text, room),
        room,
        Style::new().bg(app.theme.stripe),
    );
}

fn draw_column_names(buf: &mut Buffer, app: &App, columns: &[Placed], x: u16, y: u16, gutter: u16) {
    buf.set_string(x, y, " ".repeat(usize::from(gutter - 1)), NAMES);
    buf.set_string(x + gutter - 1, y, "│", GRID);
    for placed in columns {
        let name = column_name(placed.column);
        let inner = usize::from(placed.width.saturating_sub(1));
        let text = format!("{name:^inner$}");
        let in_selection = app
            .selection()
            .is_some_and(|(_, c)| (c.0..=c.1).contains(&placed.column));
        let style = if placed.column == app.cursor.1 || in_selection {
            active_name(app)
        } else {
            NAMES
        };
        buf.set_stringn(placed.x, y, &text, inner, style);
        if placed.whole {
            buf.set_string(placed.x + placed.width - 1, y, "│", GRID);
        }
    }
}

fn draw_header_rule(buf: &mut Buffer, columns: &[Placed], x: u16, y: u16, gutter: u16) {
    buf.set_string(x, y, "─".repeat(usize::from(gutter - 1)), GRID);
    buf.set_string(x + gutter - 1, y, "┼", GRID);
    for placed in columns {
        buf.set_string(placed.x, y, "─".repeat(usize::from(placed.width)), GRID);
        if placed.whole {
            buf.set_string(placed.x + placed.width - 1, y, "┼", GRID);
        }
    }
}

struct RowPlace {
    row: usize,
    y: u16,
    height: u16,
    x: u16,
    gutter: u16,
}

fn draw_row(
    buf: &mut Buffer,
    app: &App,
    columns: &[Placed],
    place: &RowPlace,
    query: Option<&Query>,
) {
    let row = place.row;
    let is_header = app.header && row == 0;
    let mut base = if is_header { HEADER } else { Style::new() };
    if !is_header && row % 2 == 1 {
        base = base.bg(app.theme.stripe);
    }
    // Row number, on the first line of the row.
    let selection = app.selection();
    let number_style =
        if row == app.cursor.0 || selection.is_some_and(|(r, _)| (r.0..=r.1).contains(&row)) {
            active_name(app)
        } else {
            NAMES
        };
    for line in 0..place.height {
        let y = place.y + line;
        let label = if line == 0 {
            (row + 1).to_string()
        } else {
            String::new()
        };
        let digits = usize::from(place.gutter - 3);
        buf.set_string(place.x, y, format!(" {label:>digits$} "), number_style);
        buf.set_string(place.x + place.gutter - 1, y, "│", GRID);
    }
    for placed in columns {
        let column = placed.column;
        let text = app.sheet.cell(row, column);
        let lines = app.layout.cell_lines(text, column);
        let width = app.layout.width(column);
        let numeric = is_number(text);
        let is_cursor = (row, column) == app.cursor;
        let selected = selection
            .is_some_and(|(r, c)| (r.0..=r.1).contains(&row) && (c.0..=c.1).contains(&column));
        let style = if is_cursor {
            base.patch(CURSOR)
        } else if selected {
            base.patch(SELECTED)
        } else {
            base
        };
        let inner = usize::from(placed.width.saturating_sub(1));
        for line in 0..usize::from(place.height) {
            let y = place.y + u16::try_from(line).unwrap_or(u16::MAX);
            let content = lines.get(line).map_or("", String::as_str);
            let padding = width.saturating_sub(wrap::width(content));
            let (left, right) = if numeric { (padding, 0) } else { (0, padding) };
            let cell = format!(" {}{content}{} ", " ".repeat(left), " ".repeat(right));
            buf.set_stringn(placed.x, y, &cell, inner, style);
            if let Some(query) = query {
                for (start, end) in query.ranges(content) {
                    let offset = 1 + left + wrap::width(&content[..start]);
                    if offset >= inner {
                        continue;
                    }
                    let x = placed.x + u16::try_from(offset).unwrap_or(u16::MAX);
                    let room = inner - offset;
                    let style = if is_cursor {
                        MATCH.add_modifier(Modifier::REVERSED)
                    } else {
                        MATCH
                    };
                    buf.set_stringn(x, y, &content[start..end], room, style);
                }
            }
            if placed.whole {
                buf.set_string(
                    placed.x + placed.width - 1,
                    y,
                    "│",
                    GRID.bg(base.bg.unwrap_or(Color::Reset)),
                );
            }
        }
    }
}

/// A number as a spreadsheet reads one: right-aligned in its cell.
fn is_number(text: &str) -> bool {
    crate::number::parse(text).is_some()
}

/// The status line; in Search and Command mode it is the line being typed, and the returned
/// position is where the terminal cursor goes.
fn draw_status(buf: &mut Buffer, app: &App, area: Rect) -> Option<Position> {
    buf.set_style(area, Style::new());
    match &app.mode {
        Mode::Search { direction, input } => {
            let line = format!("{}{input}", direction.prompt());
            return Some(draw_input(buf, area, &line));
        }
        Mode::CommandLine { input } => return Some(draw_input(buf, area, &format!(":{input}"))),
        Mode::Normal => {}
    }
    let (label, color) = match app.visual.map(|v| v.kind) {
        Some(VisualKind::Block) => ("VISUAL BLOCK", Color::Magenta),
        Some(VisualKind::Rows) => ("VISUAL ROWS", Color::Magenta),
        None => (app.mode.label(), Color::Green),
    };
    let mode = format!(" {label} ");
    buf.set_string(
        area.x,
        area.y,
        &mode,
        Style::new()
            .fg(Color::Black)
            .bg(color)
            .add_modifier(Modifier::BOLD),
    );
    let mut x = area.x + u16::try_from(mode.len()).unwrap_or(0) + 1;

    let (row, column) = app.cursor;
    // The size of the selection, as rows × columns, in place of the cell's name.
    let size = app
        .selection()
        .map(|(r, c)| format!("{}×{}  ", r.1 - r.0 + 1, c.1 - c.0 + 1))
        .unwrap_or_default();
    let summary = app
        .selection_summary()
        .map(|summary| format!("{}  ", summary.label()))
        .unwrap_or_default();
    let right = format!(
        "{:>6}  {summary}{size}{}{}  {}/{}  {}/{} ",
        app.pending_keys(),
        column_name(column),
        row + 1,
        row + 1,
        app.sheet.rows(),
        column + 1,
        app.sheet.columns()
    );
    let right_width = u16::try_from(wrap::width(&right)).unwrap_or(0);
    let right_x = area.right().saturating_sub(right_width);

    let (text, style) = match &app.message {
        Some(message) if message.error => (
            message.text.clone(),
            Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
        ),
        Some(message) => (message.text.clone(), Style::new()),
        None => (app.name.clone(), Style::new().add_modifier(Modifier::BOLD)),
    };
    let room = usize::from(right_x.saturating_sub(x + 1));
    buf.set_stringn(x, area.y, wrap::truncate(&text, room), room, style);
    x = right_x;
    buf.set_string(x, area.y, &right, NAMES);
    // The sum or count stands out from the rest of the line.
    if !summary.is_empty() {
        let before = format!("{:>6}  ", app.pending_keys());
        let at = x + u16::try_from(wrap::width(&before)).unwrap_or(0);
        buf.set_string(
            at,
            area.y,
            summary.trim_end(),
            Style::new().fg(Color::Reset).add_modifier(Modifier::BOLD),
        );
    }
    None
}

fn draw_input(buf: &mut Buffer, area: Rect, line: &str) -> Position {
    let width = usize::from(area.width.saturating_sub(1));
    // Keep the end of a long line in view.
    let shown: String = {
        let total = wrap::width(line);
        if total <= width {
            line.to_owned()
        } else {
            let mut skip = total - width;
            line.chars()
                .skip_while(|c| {
                    let w = wrap::width(&c.to_string());
                    if skip == 0 {
                        return false;
                    }
                    skip = skip.saturating_sub(w);
                    true
                })
                .collect()
        }
    };
    buf.set_string(area.x, area.y, &shown, Style::new());
    let x = area.x + u16::try_from(wrap::width(&shown)).unwrap_or(0);
    Position::new(x.min(area.right() - 1), area.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Layout, Limits};
    use crate::sheet::Sheet;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn screen(csv: &str, width: u16, height: u16, limits: Limits) -> (Vec<String>, App) {
        let sheet = Sheet::parse(csv.as_bytes(), b',').unwrap();
        let layout = Layout::new(&sheet, limits);
        let mut app = App::new(sheet, layout, "t.csv".into(), true);
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let lines = (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol().to_owned())
                    .collect::<String>()
            })
            .collect();
        (lines, app)
    }

    #[test]
    fn a_sheet_draws_as_a_grid_with_wrapped_cells() {
        let (lines, _) = screen(
            "name,notes,total\nAna,a long note that wraps,10\nBruno,short,2.5\n",
            48,
            10,
            Limits {
                max_width: 10,
                max_lines: 8,
            },
        );
        let text = lines.join("\n");
        assert!(lines[0].contains("A2"), "{text}");
        assert!(
            lines[1].contains('A') && lines[1].contains('B') && lines[1].contains('C'),
            "{text}"
        );
        assert!(
            lines[2].contains("name") && lines[2].contains("notes"),
            "{text}"
        );
        assert!(lines[3].contains('┼'), "{text}");
        // The note takes three lines; the other cells of the row are padded to them.
        assert!(
            lines[4].contains("Ana") && lines[4].contains("a long"),
            "{text}"
        );
        assert!(lines[5].contains("note that"), "{text}");
        assert!(lines[6].contains("wraps"), "{text}");
        assert!(
            lines[7].contains("Bruno") && lines[7].contains("2.5"),
            "{text}"
        );
        assert!(lines[9].contains("NORMAL"), "{text}");
        // The grid lines up on every line of the wrapped row.
        let bar = |line: &String| {
            line.char_indices()
                .filter(|(_, c)| *c == '│')
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        };
        assert_eq!(bar(&lines[4]), bar(&lines[5]));
        assert_eq!(bar(&lines[5]), bar(&lines[6]));
    }

    #[test]
    fn columns_past_the_edge_are_cut_and_scroll() {
        let csv =
            "a,b,c,d,e,f\n1111111111,2222222222,3333333333,4444444444,5555555555,6666666666\n";
        let (lines, mut app) = screen(csv, 40, 6, Limits::default());
        assert!(!lines[2].contains('f'), "{lines:?}");
        app.cursor.1 = 5;
        let mut terminal = Terminal::new(TestBackend::new(40, 6)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        assert!(app.left > 0);
        let hits: Vec<usize> = app.hits.columns.iter().map(|c| c.0).collect();
        assert!(hits.contains(&5), "{hits:?}");
    }

    #[test]
    fn the_cell_bar_lines_up_with_the_row_numbers() {
        let csv: String = std::iter::once("a,b\n".to_owned())
            .chain((0..150).map(|i| format!("{i},x\n")))
            .collect();
        let (lines, _) = screen(&csv, 40, 8, Limits::default());
        let bar = |line: &String| line.chars().position(|c| c == '│' || c == '┼');
        assert_eq!(bar(&lines[0]), bar(&lines[1]), "{lines:#?}");
        assert_eq!(bar(&lines[0]), bar(&lines[2]), "{lines:#?}");
        assert_eq!(bar(&lines[0]), bar(&lines[3]), "{lines:#?}");
        assert!(lines[0].contains("A2 │"), "{lines:#?}");
    }

    #[test]
    fn numbers_read_as_numbers() {
        assert!(is_number("12"));
        assert!(is_number("-3.5"));
        assert!(is_number("1,234.50"));
        assert!(is_number("12%"));
        assert!(!is_number("12 apples"));
        assert!(!is_number("e"));
        assert!(!is_number(""));
    }
}
