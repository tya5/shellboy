"""Validate cargo-about package coverage before rendering the notice document."""

from collections import defaultdict
from html import escape
import json
from pathlib import Path
import re
import sys


# Pinned cargo-about 0.9.3 emits this before it coalesces identical texts;
# source_path on the resulting group describes only its first contributor.
FALLBACK = re.compile(
    r"unable to find text for license '([^']+)' for crate '([^']+)', falling back to canonical text"
)
SOURCES = Path(__file__).with_name('notice-sources')


def collect(report, log, sources):
    packages = {row['package']['id']: row['package'] for row in report['crates']}
    third_party = {key for key, pkg in packages.items() if pkg['source'] is not None}
    names = {key: f"{pkg['name']} {pkg['version']}" for key, pkg in packages.items()}
    coverage = defaultdict(set)
    sections = []
    for row in report['licenses']:
        used_by = {item['crate']['id'] for item in row['used_by']} & third_party
        if not used_by:
            continue
        for key in used_by:
            if row['id'] == 'CC0-1.0' and names[key] != 'dunce 1.0.5':
                raise ValueError(f"Unreviewed CC0-1.0 selection for {names[key]}")
            coverage[key].add(row['id'])
        if not row['text'].strip():
            raise ValueError(f"Empty license text: {row['id']}")
        sections.append((row['name'], tuple(sorted(names[key] for key in used_by)), row['text']))
    if third_party != coverage.keys():
        raise ValueError(f"Packages without license text: {sorted(third_party - coverage.keys())}")

    missing = set(FALLBACK.findall(log))
    for row in report['licenses']:
        if row['source_path'] is None:
            for item in row['used_by']:
                identity = names[item['crate']['id']]
                if (row['id'], identity) not in missing:
                    raise ValueError(f"Missing fallback diagnostic: {identity} ({row['id']})")

    for key in sorted(third_party, key=names.__getitem__):
        pkg, identity = packages[key], names[key]
        needed = {license_id for license_id in coverage[key] if (license_id, identity) in missing}
        # The combined AWS-LC notice is required even when the scanner finds
        # constituent SPDX texts. New versions require a new source review.
        if not needed and pkg['name'] != 'aws-lc-sys':
            continue
        source = sources.get(identity)
        if pkg['source'] != 'registry+https://github.com/rust-lang/crates.io-index' or not source or not needed <= set(source['licenses']):
            raise ValueError(f"No reviewed notice source for {identity}: {sorted(needed)}")
        if 'package_file' in source:
            path = Path(pkg['manifest_path']).with_name(source['package_file'])
        else:
            path = SOURCES / source['upstream_file']
        text = path.read_text(encoding='utf-8')
        if not text.strip():
            raise ValueError(f"Empty notice source for {identity}: {path.name}")
        if 'upstream_url' in source:
            text = f"Source: {source['upstream_url']}\n\n{text}"
        sections.append(('Upstream notice', (identity,), text))
    return sections


def main(report_file, log_file, output):
    report = json.loads(report_file.read_text(encoding='utf-8'))
    sources = json.loads((SOURCES / 'sources.json').read_text(encoding='utf-8'))
    sections = collect(report, log_file.read_text(encoding='utf-8'), sources)
    html = ['<!doctype html>\n<html lang="en">\n<meta charset="utf-8">',
            '<title>Shellboy third-party notices</title>', '<h1>Shellboy third-party notices</h1>',
            '<p>The SQLite engine bundled by libsqlite3-sys is in the public domain.</p>']
    for heading, crates, text in sorted(sections):
        html.extend(('<section>', f'<h2>{escape(heading)}</h2>', '<ul>'))
        html.extend(f'<li>{escape(crate)}</li>' for crate in crates)
        html.extend(('</ul>', f'<pre>{escape(text)}</pre>', '</section>'))
    output.write_text('\n'.join(html + ['</html>', '']), encoding='utf-8')


if __name__ == '__main__':
    main(*(Path(arg) for arg in sys.argv[1:]))
