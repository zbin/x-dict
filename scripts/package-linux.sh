#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)" != Linux ]]; then
    echo "Build the x-dict AppImage on Linux." >&2
    exit 2
fi

repo="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
destination="${1:-$repo/.nsh/linux}"
mkdir -p -- "$destination"
destination="$(cd -- "$destination" && pwd)"
cd "$repo"

build="${CARGO_TARGET_DIR:-$repo/target}"
cargo build --release --locked --target-dir "$build" -p x-dict-kernel -p x-dict-cli
nsh package --target linux --format appimage -o "$destination"

install -D -m 755 "$build/release/x-dict" "$destination/bin/x-dict"
install -D -m 755 "$build/release/x-dict-daemon" "$destination/bin/x-dict-daemon"
