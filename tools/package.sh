#!/bin/sh
# Puts what tools/build.sh made into the three files of a release, in release/.
set -eu
cd "$(dirname "$0")/.."
rm -rf release && mkdir -p release
notices=dist/THIRD-PARTY.txt
{
  echo "msitemp contains parts of the programs below, each under its own licence."
  echo "It also contains the Rust standard library (MIT or Apache-2.0, The Rust Project contributors,"
  echo "https://github.com/rust-lang/rust). The WSL command contains musl (MIT, Rich Felker and others,"
  echo "https://musl.libc.org), the Windows program parts of mingw-w64 (https://www.mingw-w64.org)."
  echo "msitemp-setup.exe is made with NSIS (zlib licence, its LZMA part CPL-1.0, https://nsis.sourceforge.io)."
} > "$notices"
cargo metadata --locked --format-version 1 |
  jq -r '.packages[] | select(.source) | [.name, .version, .license, .manifest_path] | @tsv' |
  while IFS="$(printf '\t')" read -r name version licence manifest; do
    printf '\n==== %s %s (%s)\n\n' "$name" "$version" "$licence"
    folder=$(dirname "$manifest")
    found=
    for f in "$folder"/LICENSE-MIT* "$folder"/license-mit* "$folder"/LICENSE* "$folder"/COPYING*; do
      if [ -f "$f" ]; then cat "$f"; found=1; break; fi
    done
    [ -n "$found" ] || { echo "No licence text for $name" >&2; exit 1; }
  done >> "$notices"
cp LICENSE dist/
(cd dist && zip -qX ../release/msitemp-windows.zip msitemp.exe install.cmd install.ps1 uninstall.ps1 LICENSE THIRD-PARTY.txt)
version=$(cargo metadata --locked --no-deps --format-version 1 | jq -r '.packages[0].version')
makensis -V2 -WX -NOCD -DVERSION="$version" -DOUT="$PWD/release/msitemp-setup.exe" tools/setup.nsi
tar -C dist --owner=0 --group=0 -czf release/msitemp-wsl.tar.gz msitemp LICENSE THIRD-PARTY.txt
ls -l release
