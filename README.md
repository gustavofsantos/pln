# pln

A modal, vim-like spreadsheet viewer for the terminal, written in Rust with
[ratatui](https://ratatui.rs).

```sh
pln data.csv
pln +120 report.tsv          # start on row 120
some-query | pln -           # read standard input
pln -d ';' -w 40 export.csv  # semicolons, columns up to 40 cells wide
pln manual | less            # the full manual
```

`pln manual` prints the whole manual as plain text: every option, key, mode and Ex command.
It is the reference; this README is an overview.

The sheet is drawn as a spreadsheet: column letters on top, row numbers on the left, a grid,
and the first row kept on screen as a header. Each column is as wide as its widest text, up
to a maximum (`--max-width`, 30 by default). Longer text wraps inside its cell, and the row
grows to fit its tallest cell (up to `--max-lines`, 8 by default; a cell cut short ends with
`…`), so the grid always lines up. Numbers are right-aligned. The line at the top shows the
cell under the cursor and its whole text; `K` opens the cell in a window to read all of it.

## Install

```sh
make install                 # ~/.cargo/bin/pln
make install PREFIX=~/.local # ~/.local/bin/pln
make uninstall               # same PREFIX as the install
```

`make install` builds a release binary with `cargo install --locked` and puts it in
`$PREFIX/bin`. Without `PREFIX`, cargo's own install root applies: `$CARGO_INSTALL_ROOT`,
else `~/.cargo`.

Other targets: `make build`, `make run ARGS="data.csv"`, `make test`, `make lint`,
`make fmt`, `make check` (lint and tests, what CI runs) and `make clean`.

## Options

| Option | Meaning |
|---|---|
| `+ROW` | Start on row `ROW`. |
| `-d`, `--delimiter C` | The field separator. By default `.tsv`/`.tab` use a tab, `.psv` a `\|`, and anything else is guessed from the first line (`,` `;` tab `\|`). `\t` or `tab` names a tab. |
| `-H`, `--no-header` | The first row is data: it scrolls with the others. |
| `-w`, `--max-width N` | The widest a column gets before its text wraps. |
| `-l`, `--max-lines N` | The most lines a row takes. |
| `-t`, `--theme T` | `auto` (default), `light` or `dark`. `auto` asks the terminal for its background color, and the row stripes are that color mixed with a little black (light themes) or white (dark themes). |

## Keys

pln is modal, like vim. **Normal** mode reads commands, `/` and `?` open **Search**, `:` opens
the **Command** line. A count goes before a command (`10j`, `5G`).

### Moving

| Keys | Moves to |
|---|---|
| `h` `j` `k` `l`, arrows | the next cell left, down, up, right |
| `w` / `b`, `Tab` / `Shift-Tab` | the next / previous cell, across rows |
| `0` `^` `Home` / `$` `End` | the first / last column |
| `gg` / `G` | the first / last row; `5G` or `5gg` row 5 |
| `\|` | column `count` (`3\|` is column C) |
| `H` `M` `L` | the top, middle, bottom row on screen |
| `}` / `{` | the next / previous row whose cell in this column is empty |
| `:N` | row N; `:$` the last row |

### Scrolling

| Keys | Scrolls |
|---|---|
| `Ctrl-e` / `Ctrl-y` | one row down / up |
| `Ctrl-d` / `Ctrl-u` | half a screen, with the cursor |
| `Ctrl-f` / `Ctrl-b`, `PageDown` / `PageUp` | a screen |
| `zt` `zz` `zb` | the cursor's row to the top, middle, bottom |
| `zl` / `zh` | one column right / left |
| mouse wheel | three rows; with `Shift`, or a horizontal wheel, one column |
| mouse click | moves the cursor to the cell |

### Searching

| Keys | Does |
|---|---|
| `/text` `Enter`, `?text` `Enter` | search forward, backward. The cursor follows the first match as you type; `Esc` goes back. |
| `n` / `N` | the next / previous match, going round the end of the sheet |
| `*` / `#` | search for the text of the cell under the cursor |
| `:noh` | hide the highlight until the next search |

The search is plain text in every cell. It ignores case unless the text has an upper-case
letter (vim's `smartcase`). Matches are highlighted.

### Reading a cell (Peek mode)

A long cell (a note, a description) is cut in the grid and squeezed into one line in the cell
bar. `K` opens the cursor's cell in a window over the grid, its whole text wrapped to about 76
columns and its line breaks kept, with the cell's name and its column's header on top. In
**PEEK** mode:

| Keys | Does |
|---|---|
| `j` / `k`, arrows, `Ctrl-d` / `Ctrl-u`, `Ctrl-f` / `Ctrl-b`, `g` / `G`, mouse wheel | scroll the text, when it is taller than the window |
| `]` / `[` | open the cell below / above (read down a column of notes) |
| `l` / `h`, `Tab` / `Shift-Tab` | open the cell right / left |
| `y` | yank the cell |
| `q`, `Esc`, `K`, `Enter` | close the window |

### Yanking

Yanked text goes to the system clipboard through OSC 52, which most terminals (and tmux with
`set -g set-clipboard on`) pass on. One cell is copied as it is; more cells are copied as
tab-separated lines, which paste into any spreadsheet.

| Keys | Yanks |
|---|---|
| `yy`, `3yy` | the row, three rows |
| `yiw` | the cell under the cursor (a cell is pln's "word") |
| `yir` / `yic` | the whole row / the whole column |
| `y` + motion | from the cursor to where the motion goes: `yl`, `y$`, `y3j`, `yG`. Vertical motions take whole rows, as vim's linewise motions take whole lines. |

### Selecting (Visual mode)

`Ctrl-v` (or `v`) starts **VISUAL BLOCK** mode and `V` starts **VISUAL ROWS** mode. The cell
where it started is one corner, the cursor the other, and every motion, scroll and search
moves the cursor.

| Keys | Does |
|---|---|
| `y` | yank the selection (tab-separated) and leave Visual mode |
| `ic` / `ir` | grow to whole columns / whole rows |
| `o` | go to the opposite corner |
| `:w FILE`, `:w! FILE` | write the selection as CSV (TSV for `.tsv`); `!` replaces a file |
| `gv` | select the last selection again |
| `Esc` | leave Visual mode |
| mouse drag | select a block |

While cells are selected the status line shows their **sum** (`Sum: 1,234.50`) when every
cell is a number or empty (empty counts as zero), or else how many cells are not empty
(`Count: 12`), as spreadsheets do. The frozen header is left out. Numbers may use `1,234.56`
or `1.234,56`, a currency symbol (`R$`, `$`, `€`, `£`) and `%`; see `pln manual`.

`Ctrl-v ic y` copies a whole column; `Ctrl-v 9j y` ten cells of one; `Ctrl-v 4j 2l y` a
block; `V G :w rest.csv` writes the rows from the cursor to the end to a file.

### Other

| Keys | Does |
|---|---|
| `q`, `:q`, `ZZ` | quit |
| `K` | open the cell in a window to read it whole (see Peek mode) |
| `Ctrl-g` | show the file, its size and the cursor's cell |
| `Ctrl-l` | redraw the screen |

## How it is built

| Module | Responsibility |
|---|---|
| `sheet.rs` | Loading a delimited file into a grid of cells; delimiter guessing. |
| `wrap.rs` | Display width and word wrapping of cell text. |
| `layout.rs` | Column widths (computed once) and row heights (computed when a row is first drawn). |
| `keys.rs` | The Normal mode grammar: `[count] command`, `[count] operator [count] motion`, `operator operator`, `operator i/a object`. |
| `app.rs` | The state (mode, cursor, scroll, search) and what each command does to it. No terminal. |
| `search.rs` | Matching and finding text. |
| `theme.rs` | Colors derived from the terminal's background (OSC 11). |
| `number.rs` | Reading numbers in cells; the sum or count of a selection. |
| `ui.rs` | Drawing with ratatui. |
| `main.rs` | Arguments, the terminal and the event loop. |
| `manual.txt` | The manual `pln manual` prints. Keep it in step with the keys. |

The grammar is the extension point. A new motion is a `Motion` variant, a case in
`keys::motion` and one in `App::motion_target`; every operator then works with it. A new
operator (say `d` to hide rows, or `gU`) is an `Operator` variant, a case in `keys::operator`
and one in `App::operate`; it then works with every motion and object. A new text object is
an `Object` variant and a case in `keys::object`. New modes (Visual, say) are `Mode` variants
with their own key handler in `App::key`.

```sh
make check
```

## License

MIT
