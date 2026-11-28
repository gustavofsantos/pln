# Contributing

Open a [GitHub issue](https://github.com/gustavofsantos/pln/issues) to report a
bug or propose a change. For a bug, include the output of `pln --version`, your
OS and terminal, and the commands or keys that reproduce it. Include a small
sample CSV or TSV when the behavior depends on the input.

## Build and test

Use Rust 1.88 or later and install the `rustfmt` and `clippy` components.

```sh
cargo run --locked -- data.csv
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

To install from a checkout, run `cargo install --path . --locked`.
With Make, use `make install` or pass `PREFIX=~/.local` to install under
`~/.local/bin`. Use the same prefix with `make uninstall`.

Update `src/manual.txt` when you change options, keys, modes, or Ex commands.
