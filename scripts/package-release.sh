#!/usr/bin/env bash
set -euo pipefail

platform=${1:?Supply the archive platform name}
version=$(cargo +1.88.0 metadata --locked --no-deps --format-version 1 | jq -er '.packages[0].version')
if [[ ${GITHUB_REF_TYPE:-} == tag && ${GITHUB_REF_NAME:-} != "v$version" ]]; then
  printf 'Expected tag v%s for Cargo version %s, got %s\n' "$version" "$version" "$GITHUB_REF_NAME" >&2
  exit 1
fi

cargo +1.88.0 build --release --locked
archive="pln-$version-$platform"
staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
mkdir -p "dist" "$staging/$archive"
cp "${CARGO_TARGET_DIR:-target}/release/pln" LICENSE README.md "$staging/$archive/"
tar -C "$staging" -czf "dist/$archive.tar.gz" "$archive"

mkdir "$staging/extracted"
tar -C "$staging/extracted" -xzf "dist/$archive.tar.gz"
test "$("$staging/extracted/$archive/pln" --version)" = "pln $version"
"$staging/extracted/$archive/pln" manual > /dev/null
