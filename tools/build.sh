#!/bin/sh
# Tests, then builds both programs into dist/.
set -eu
cd "$(dirname "$0")/.."
cargo test --quiet
# Without the name of the home folder in the programs.
flags="rustflags=['--remap-path-prefix=$HOME=~']"
cargo build --release --locked --quiet --target x86_64-unknown-linux-musl --target x86_64-pc-windows-gnu \
  --config "target.x86_64-unknown-linux-musl.$flags" --config "target.x86_64-pc-windows-gnu.$flags"
mkdir -p dist
cp target/x86_64-unknown-linux-musl/release/msitemp target/x86_64-pc-windows-gnu/release/msitemp.exe dist/
sed 's/\r*$/\r/' tools/install.ps1 > dist/install.ps1
sed 's/\r*$/\r/' tools/uninstall.ps1 > dist/uninstall.ps1
sed 's/\r*$/\r/' tools/install.cmd > dist/install.cmd
sed 's/\r*$/\r/' tools/setup.txt > dist/setup.txt
ls -l dist
