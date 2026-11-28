# Releasing pln

The crate is `pln-viewer` and the executable is `pln`. GitHub Releases supplies
the archives for mise and the Homebrew tap.

## Prepare a release

1. Update the version in `Cargo.toml` and refresh `Cargo.lock`. Merge the version
   change and wait for CI to pass on `main`.
2. Run the Release workflow manually on `main` to check packaging on all four
   platforms. This run uploads artifacts to Actions.
3. Tag the tested commit and push the tag. For the first release, use:

   ```sh
   git tag -a v0.1.0 -m "Release v0.1.0"
   git push origin v0.1.0
   ```

4. The tag run builds and tests the four archives, adds `SHA256SUMS`, and creates
   a draft GitHub release. Review its notes and assets before publishing it.
   Use a new version if a published archive needs to change.

## Publish distribution packages

### Cargo

From a clean checkout of the release tag, verify and publish the crate with a
crates.io account authorized to publish it.

```sh
cargo publish --dry-run --locked
cargo publish --locked
cargo install --locked --version 0.1.0 pln-viewer
pln --version
```

### Homebrew

Create the public `gustavofsantos/homebrew-tap` repository once. For each
release, generate a formula from the published checksum file. From the pln
checkout, with the tap cloned next to it, run:

```sh
tag=v0.1.0
release_dir=$(mktemp -d)
mkdir -p "../homebrew-tap/Formula"
gh release download "$tag" --pattern SHA256SUMS --output "$release_dir/SHA256SUMS"
python3 scripts/homebrew-formula.py "$tag" "$release_dir/SHA256SUMS" > "$release_dir/pln.rb"
cp "$release_dir/pln.rb" ../homebrew-tap/Formula/pln.rb
```

Publish the formula in the tap. Then install and test it.

```sh
brew install gustavofsantos/tap/pln
brew test gustavofsantos/tap/pln
```

### mise

mise discovers published releases through its GitHub backend. Verify the
selected archive and executable after publishing the GitHub release.

```sh
mise exec github:gustavofsantos/pln@0.1.0 -- pln --version
```

Update the README availability table as the channels go live.
