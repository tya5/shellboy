#!/bin/sh
set -eu

if [ "$#" -ne 1 ]; then
    echo "Usage: $0 OUTPUT.html" >&2
    exit 2
fi

version=0.9.3
rust=1.99.1
tool_dir=$(mktemp -d)
trap 'rm -rf "$tool_dir"' EXIT
cargo "+$rust" install --locked --features cli --version "=$version" --root "$tool_dir" cargo-about
cargo "+$rust" fetch --locked
PATH="$tool_dir/bin:$PATH" cargo "+$rust" about generate --frozen --fail \
    --output-file "$tool_dir/notices.html" scripts/third-party-notices.hbs
cargo "+$rust" metadata --frozen --format-version 1 > "$tool_dir/metadata.json"
python3 scripts/complete-third-party-notices.py "$tool_dir/notices.html" "$tool_dir/metadata.json" "$1"
