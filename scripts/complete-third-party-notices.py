"""Validate cargo-about package coverage before rendering the notice document."""

from collections import defaultdict
from hashlib import sha256
from html import escape
import json
from pathlib import Path
import sys


SOURCES = Path(__file__).with_name('notice-sources')


def reviewed_text(path, digest):
    data = path.read_bytes()
    if sha256(data).hexdigest() != digest:
        raise ValueError(f'Notice source differs from reviewed bytes: {path}')
    return data.decode('utf-8')


def supplement(pkg, identity, source):
    root = Path(pkg['manifest_path']).parent
    if source.get('standard_mit'):
        if source['licenses'] != ['MIT']:
            raise ValueError(f'Standard MIT source is only valid for MIT: {identity}')
        authors = [author.split('<', 1)[0].strip() for author in pkg['authors']]
        holder = ', '.join(filter(None, authors)) or source.get('repository_owner')
        if not holder:
            raise ValueError(f'Missing MIT attribution for {identity}')
        text = reviewed_text(SOURCES / 'standard-MIT.txt', source['sha256']).format(holder=holder)
        text = 'standard MIT text; the crate ships no license text\n\n' + text
    elif 'package_file' in source:
        text = reviewed_text(root / source['package_file'], source['sha256'])
    else:
        text = reviewed_text(SOURCES / source['upstream_file'], source['sha256'])
    if 'copyright_file' in source:
        line = source['copyright_line']
        reviewed_text(root / source['copyright_file'], source['copyright_sha256'])
        text = f"{line} (source: {source['copyright_file']})\n\n{text}"
    if 'upstream_url' in source:
        text = f"Source: {source['upstream_url']}\n\n{text}"
    return text


def collect(report, sources):
    packages = {row['package']['id']: row['package'] for row in report['crates']}
    third_party = {key for key, pkg in packages.items() if pkg['source'] is not None}
    names = {key: f"{pkg['name']} {pkg['version']}" for key, pkg in packages.items()}
    coverage = set()
    missing = defaultdict(set)
    sections = []
    for row in report['licenses']:
        used_by = set()
        for item in row['used_by']:
            key = item['crate']['id']
            if key not in third_party:
                continue
            requirement = item.get('requirement')
            if not requirement or 'path' not in item:
                raise ValueError(f"Missing license provenance for {names[key]}")
            if requirement == 'CC0-1.0' and names[key] != 'dunce 1.0.5':
                raise ValueError(f"Unreviewed CC0-1.0 selection for {names[key]}")
            if item['path'] is None:
                missing[key].add(requirement)
            coverage.add(key)
            used_by.add(names[key])
        if used_by:
            if not row['text'].strip():
                raise ValueError(f"Empty license text: {row['id']}")
            sections.append((row['name'], tuple(sorted(used_by)), row['text']))
    if third_party != coverage:
        raise ValueError(f"Packages without license text: {sorted(third_party - coverage)}")

    for key in sorted(third_party, key=names.__getitem__):
        pkg, identity = packages[key], names[key]
        needed = missing[key]
        # The combined AWS-LC notice is required even when the scanner finds
        # constituent SPDX texts. New versions require a new source review.
        if not needed and pkg['name'] != 'aws-lc-sys':
            continue
        source = sources.get(identity)
        if pkg['source'] != 'registry+https://github.com/rust-lang/crates.io-index' or not source or not needed <= set(source['licenses']):
            raise ValueError(f"No reviewed notice source for {identity}: {sorted(needed)}")
        text = supplement(pkg, identity, source)
        sections.append(('Upstream notice', (identity,), text))
    return sections


def main(report_file, output, sources_file=SOURCES / 'sources.json'):
    report = json.loads(report_file.read_text(encoding='utf-8'))
    sources = json.loads(sources_file.read_text(encoding='utf-8'))
    sections = collect(report, sources)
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
