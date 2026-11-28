"""Generate a Homebrew formula from a release's SHA256SUMS file."""

import argparse
import re
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("tag", help="release tag, such as v0.1.0")
parser.add_argument("checksums", type=Path)
args = parser.parse_args()
if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", args.tag):
    parser.error("expected a tag in vMAJOR.MINOR.PATCH format")

checksums = {}
for line in args.checksums.read_text().splitlines():
    match = re.fullmatch(r"([a-fA-F0-9]{64}) [ *](\S+)", line)
    if not match:
        parser.error(f"invalid checksum line: {line!r}")
    digest, filename = match.groups()
    if filename in checksums:
        parser.error(f"duplicate checksum for {filename}")
    checksums[filename] = digest.lower()

repository = "https://github.com/gustavofsantos/pln"
version = args.tag.removeprefix("v")
platforms = []
for os_name in ("macos", "linux"):
    for arch, rust_arch in (("arm", "aarch64"), ("intel", "x86_64")):
        filename = f"pln-{version}-{os_name}-{rust_arch}.tar.gz"
        if filename not in checksums:
            parser.error(f"missing checksum for {filename}")
        url = f"{repository}/releases/download/{args.tag}/{filename}"
        platforms.append(
            f'  on_{os_name} do\n'
            f'    on_{arch} do\n'
            f'      url "{url}"\n'
            f'      sha256 "{checksums[filename]}"\n'
            f'    end\n'
            f'  end'
        )

platform_blocks = "\n\n".join(platforms)
print(f'''class Pln < Formula
  desc "Vim-like terminal viewer for delimited files"
  homepage "{repository}"
  version "{version}"
  license "MIT"

{platform_blocks}

  def install
    bin.install "pln"
  end

  test do
    assert_equal "pln #{{version}}", shell_output("#{{bin}}/pln --version").strip
  end
end''')
