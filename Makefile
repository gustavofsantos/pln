.PHONY: build run install uninstall test lint fmt check clean

build:
	cargo build --release

# make run ARGS="data.csv"
run:
	cargo run --release -- $(ARGS)

# PREFIX is where `make install` puts bin/pln. Unset, cargo's own install root
# applies: $$CARGO_INSTALL_ROOT, else ~/.cargo, so ~/.cargo/bin/pln.
PREFIX ?=
ROOT := $(or $(PREFIX),$(CARGO_INSTALL_ROOT),$(HOME)/.cargo)

install:
	cargo install --path . --locked --force --root '$(ROOT)'

uninstall:
	cargo uninstall pln-viewer --root '$(ROOT)'

test:
	cargo test

lint:
	cargo clippy --all-targets -- -D warnings
	cargo fmt --check

fmt:
	cargo fmt

# What CI runs. Run it before pushing.
check: lint test

clean:
	cargo clean
