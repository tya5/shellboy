# Regenerate the README demo

The README GIF was recorded on macOS from a build of the v0.32.0 release
product source (`06b30a2811e9e7e7929e7e20d1e4cf9584ea56ef`). To regenerate it,
build the release product source and run from the repository root:

```sh
TMPDIR=/tmp env -u SHELLBOY_SOCKET -u SHELLBOY_INSTANCE -u SHELLBOY_ORIGIN \
  python3 scripts/dev/record-readme-demo.py --binary /path/to/shellboy
```

The recorder creates a synthetic home with default Shellboy config and data
paths, an isolated owner, and a small checkout project at `/private/tmp/s`.
It refuses to run if that path already exists and removes only its own project
when finished. Its scripted model only listens on loopback. The parent runs the real shipping check, asks a
helper Thread, and shows the open duty before and after closing the first PTY.
After reopening the parent conversation, the recorder releases the helper reply.
The reply wakes the parent without further input. The person answers the next
request, and the parent edits the checkout and runs the check again.

The GIF uses actual terminal output at 80 columns by 22 rows. The recorder
shortens waits and holds selected frames for reading; the captions above the
terminal are the only added text. The dark render uses the 16 named terminal
colors from VS Code Dark+ and adjusts low-contrast text (including muted text)
against its actual background to meet a WCAG contrast ratio of at least 4.5:1.
The caption bar uses a separate background. The final passing frame holds for
two extra seconds. The script requires a 30–40 second run time and a GIF of at most 2 MB.

Python 3, Swift/AppKit (macOS command-line tools), and FFmpeg with `palettegen`
and `paletteuse` are recording-only dependencies. AppKit rasterizes the VT cells
without screen recording permissions. With `--evidence DIR`, the script also
writes one dark PNG and terminal transcript per second, one PNG per caption,
and `contrast.txt` with the computed ratios for the named palette and every
foreground/background pair in the capture.
