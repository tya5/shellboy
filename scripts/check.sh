#!/usr/bin/env sh
set -eu
cd "$(dirname "$0")/.."
python3 scripts/schema_files.py --check
python3 scripts/check-test-layout.py
python3 -m unittest discover -s scripts/tests
cargo fmt --all -- --check
python3 scripts/clippy-unix.py --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
cargo test --locked --features test-db-observation --test db_observation_feature
