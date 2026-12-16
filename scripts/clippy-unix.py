#!/usr/bin/env python3
"""Run native Unix Clippy with the additional Unix socket methods banned."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
UNIX_METHODS = """
    { path = "std::os::unix::net::UnixStream::set_read_timeout", reason = "Use a committed event, a controlled clock, or the shared hang watchdog in tests" },
    { path = "std::os::unix::net::UnixStream::set_write_timeout", reason = "Use a committed event, a controlled clock, or the shared hang watchdog in tests" },
"""


def main():
    if os.name != "posix":
        raise SystemExit("Use cargo clippy directly on Windows")
    base = (ROOT / "clippy.toml").read_text(encoding="utf-8")
    prefix = "disallowed-methods = [\n"
    if base.count(prefix) != 1:
        raise SystemExit("Expected one disallowed-methods array in clippy.toml")
    with tempfile.TemporaryDirectory(prefix="shellboy-clippy-") as config:
        (Path(config) / "clippy.toml").write_text(
            base.replace(prefix, prefix + UNIX_METHODS, 1), encoding="utf-8"
        )
        return subprocess.call(
            ["cargo", "clippy", *sys.argv[1:]], cwd=ROOT,
            env={**os.environ, "CLIPPY_CONF_DIR": config},
        )


if __name__ == "__main__":
    raise SystemExit(main())
