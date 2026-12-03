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
output=$1
set --
targets=$(jq -er '.include[].target | if test("^[a-z0-9_-]+$") then . else error("invalid release target") end' .github/core-release-targets.json)
for target in $targets; do
    set -- "$@" --target "$target"
done
[ "$#" -gt 0 ]
cargo "+$rust" fetch --locked
if ! PATH="$tool_dir/bin:$PATH" cargo "+$rust" about -L debug generate --frozen --fail \
    "$@" --format json --output-file "$tool_dir/licenses.json" 2>"$tool_dir/about.log"; then
    tail -100 "$tool_dir/about.log" >&2
    exit 1
fi
python3 scripts/complete-third-party-notices.py "$tool_dir/licenses.json" "$tool_dir/about.log" "$output"
