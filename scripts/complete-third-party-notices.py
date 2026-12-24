"""Validate cargo-about package coverage, then render the notice and the package list from the same sections."""

from collections import Counter, defaultdict
from hashlib import sha256
from html import escape
from html.parser import HTMLParser
import json
import os
from pathlib import Path
import sys

import notice_packages


SOURCES = Path(__file__).with_name('notice-sources')
PART = 'Core'


def reviewed_text(path, digest):
    data = path.read_bytes()
    if sha256(data).hexdigest() != digest:
        raise ValueError(f'Notice source differs from reviewed bytes: {path}')
    return data.decode('utf-8')


def supplement(pkg, identity, source, templates):
    root = Path(pkg['manifest_path']).parent
    if 'template' in source:
        name = source['template']
        template = templates[name]
        if source['licenses'] != template['licenses']:
            raise ValueError(f'Notice template does not match the reviewed requirements: {identity}')
        text = reviewed_text(SOURCES / name, template['sha256'])
    elif 'package_file' in source:
        text = reviewed_text(root / source['package_file'], source['sha256'])
    else:
        text = reviewed_text(SOURCES / source['upstream_file'], source['sha256'])
    if 'copyright_file' in source:
        lines = reviewed_text(root / source['copyright_file'], source['copyright_sha256']).splitlines()
        number = source['copyright_line']
        if not 1 <= number <= len(lines):
            raise ValueError(f'Invalid reviewed copyright line: {identity}')
        line = lines[number - 1].strip().removeprefix('// ').removeprefix('* ')
        text = f"{line} (source: {source['copyright_file']})\n\n{text}"
    if 'upstream_url' in source:
        text = f"Source: {source['upstream_url']}\n\n{text}"
    return text


def collect(report, sources):
    """Sections `(kind, ((package, license), ...), text)`: `kind` is the SPDX identifier of the text, or
    `Upstream notice` for a reviewed source; `license` is the requirement the text answers for that package."""
    templates = sources['templates']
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
            used_by.add((names[key], requirement))
        if used_by:
            if not row['text'].strip():
                raise ValueError(f"Empty license text: {row['id']}")
            sections.append((row['id'], tuple(sorted(used_by)), row['text']))
    if third_party != coverage:
        raise ValueError(f"Packages without license text: {sorted(third_party - coverage)}")

    for key in sorted(third_party, key=names.__getitem__):
        pkg, identity = packages[key], names[key]
        needed = missing[key]
        # The combined AWS-LC notice is required even when the scanner finds
        # constituent SPDX texts. New versions require a new source review.
        if not needed and pkg['name'] != 'aws-lc-sys':
            continue
        source = sources['packages'].get(identity)
        if pkg['source'] != 'registry+https://github.com/rust-lang/crates.io-index' or not source or not needed <= set(source['licenses']):
            raise ValueError(f"No reviewed notice source for {identity}: {sorted(needed)}")
        text = supplement(pkg, identity, source, templates)
        sections.append(('Upstream notice', tuple((identity, license) for license in sorted(source['licenses'])), text))
    return sections


def packages(sections):
    """One package list row per package, from the same sections the notice prints."""
    licenses, texts = defaultdict(set), defaultdict(list)
    for _, used_by, text in sections:
        for identity, license in used_by:
            licenses[identity].add(license)
            if text not in texts[identity]:
                texts[identity].append(text)
    return [notice_packages.row(*identity.rsplit(' ', 1), licenses[identity], texts[identity], PART)
            for identity in sorted(licenses)]


def render(sections, rows):
    kinds = Counter(license for item in rows for license in item['license'].split(' AND '))
    html = ['<!doctype html>\n<html lang="en">\n<meta charset="utf-8">',
            '<title>Shellboy third-party notices</title>', '<h1>Shellboy third-party notices</h1>',
            '<table><thead><tr><th>License</th><th>Packages</th></tr></thead><tbody>',
            *(f'<tr><td>{escape(kind)}</td><td>{count}</td></tr>' for kind, count in sorted(kinds.items())),
            f'</tbody><tfoot><tr><td>All packages</td><td>{len(rows)}</td></tr></tfoot></table>',
            '<p>The SQLite engine bundled by libsqlite3-sys is in the public domain.</p>']
    by_kind = defaultdict(list)
    for kind, used_by, text in sections:
        by_kind[kind].append((tuple(sorted({identity for identity, _ in used_by})), text))
    for kind in sorted(by_kind):
        html.append(f'<section><h2>{escape(kind)}</h2>')
        for names, text in sorted(by_kind[kind]):
            html.extend(('<ul>', *(f'<li>{escape(name)}</li>' for name in names), f'</ul><pre>{escape(text)}</pre>'))
        html.append('</section>')
    return '\n'.join(html + ['</html>', ''])


class PrintedNotice(HTMLParser):
    """The packages and texts a rendered notice prints: `texts[package]` are the `<pre>` texts under its `<li>`."""

    def __init__(self):
        super().__init__()
        self.names, self.texts, self.tag = [], defaultdict(list), None

    def handle_starttag(self, tag, attrs):
        self.tag = tag
        if tag == 'ul':
            self.names = []

    def handle_endtag(self, tag):
        self.tag = None

    def handle_data(self, data):
        if self.tag == 'li':
            self.names.append(data)
        elif self.tag == 'pre':
            for name in self.names:
                self.texts[name].append(data)


def check_same_data(html, data, packages):
    """The list must be exactly the packages the notice prints and the copyright lines of their texts."""
    printed = PrintedNotice()
    printed.feed(html)
    rows = notice_packages.parse(data, PART)
    listed = {f"{item['package']} {item['version']}": item for item in rows}
    if len(listed) != len(rows) or set(listed) != set(printed.texts) or set(listed) != packages:
        raise ValueError('The package list and the notice name different packages')
    for identity, item in listed.items():
        if sorted(item['copyright'].splitlines()) != sorted(notice_packages.copyright_lines(printed.texts[identity])):
            raise ValueError(f'The package list and the notice differ on the copyright of {identity}')


def main(report_file, output, sources_file=SOURCES / 'sources.json'):
    report = json.loads(report_file.read_text(encoding='utf-8'))
    sources = json.loads(sources_file.read_text(encoding='utf-8'))
    sections = collect(report, sources)
    rows = packages(sections)
    html, data = render(sections, rows), notice_packages.render(rows)
    third_party = {f"{row['package']['name']} {row['package']['version']}"
                   for row in report['crates'] if row['package']['source'] is not None}
    check_same_data(html, data, third_party)
    # Both files are built and checked before either is replaced.
    listing = output.with_name(notice_packages.FILE)
    staged = [(output, html.encode('utf-8')), (listing, data)]
    temporary = [path.with_name(path.name + '.part') for path, _ in staged]
    try:
        for path, (_, content) in zip(temporary, staged):
            path.write_bytes(content)
        for path, (target, _) in zip(temporary, staged):
            os.replace(path, target)
    finally:
        for path in temporary:
            path.unlink(missing_ok=True)


if __name__ == '__main__':
    main(*(Path(arg) for arg in sys.argv[1:]))
