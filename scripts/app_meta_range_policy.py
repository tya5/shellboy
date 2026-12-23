"""app_meta prefix reads use key ranges, not LIKE (#740).

`key LIKE 'stem.%'` cannot seek the BINARY app_meta primary key (LIKE is
case-insensitive), so SQLite scans every app_meta row, including the
summary.* history. Read a prefix with `crate::storage::key_range(stem)` bound
as `key>=?1 AND key<?2`. A LIKE read that must stay is listed in ALLOWED with
its reason; an entry that no longer matches is itself a finding.
"""
from pathlib import Path
import re

LITERAL = re.compile(r'r(#*)"(?:.|\n)*?"\1|"(?:[^"\\]|\\.)*"')
# `key LIKE` or `alias.key LIKE`; NEW.key / OLD.key are trigger conditions, not reads.
LIKE_READ = re.compile(r'(?<![\w.])(?:(?!NEW\.|OLD\.)\w+\.)?key\s+(?:NOT\s+)?LIKE\b', re.I)

INDEXED_BY = ('INDEXED BY a partial index whose WHERE is this LIKE; SQLite uses a partial '
              'index only when the statement repeats its predicate, and the seek is on the node id')
TRIGGER_ORACLE = ('test of a trigger-kept quota_counter: it changes or recomputes exactly the rows '
                  'the trigger\'s own LIKE predicate covers (storage/current.sql logical_*_app_meta_*)')
ALLOWED = {
    ('src/index/mod.rs', "INDEXED BY index_bootstrap_source WHERE key LIKE 'index.bootstrap.%'"): INDEXED_BY,
    ('src/index/mod.rs', "INDEXED BY index_auto_source WHERE key LIKE 'index.auto.%'"): INDEXED_BY,
    ('src/gc/usage.rs', "FROM app_meta WHERE key LIKE 'summary.part.%' OR key LIKE 'wait.pending.%'"): TRIGGER_ORACLE,
    ('src/gc/usage.rs', "SUM(length(CAST(value AS BLOB))),0) FROM app_meta WHERE key LIKE 'index.%'"): TRIGGER_ORACLE,
    ('src/gc/usage.rs', "DELETE FROM app_meta WHERE key LIKE 'index.%'"): TRIGGER_ORACLE,
    ('src/index/space_gc.rs', "sum(octet_length(value)),0) FROM app_meta WHERE key LIKE 'index.%'"): TRIGGER_ORACLE,
    ('src/index/shrink_tests.rs', "SUM(octet_length(value)),0) FROM app_meta WHERE key LIKE 'index.%'"): TRIGGER_ORACLE,
}


def literal_findings(path, text):
    """(line, literal) for every string literal that reads app_meta with key LIKE."""
    for match in LITERAL.finditer(text):
        literal = match.group(0)
        if 'app_meta' in literal and LIKE_READ.search(literal):
            yield text.count('\n', 0, match.start()) + 1, literal


def findings(root):
    errors, used = [], set()
    for path in sorted((root / 'src').rglob('*.rs')):
        relative = path.relative_to(root).as_posix()
        text = path.read_text(encoding='utf-8')
        for line, literal in literal_findings(path, text):
            allowed = [key for key in ALLOWED if key[0] == relative and key[1] in literal]
            if allowed:
                used.update(allowed)
                continue
            errors.append(f'{relative}:{line}: app_meta prefix read uses LIKE; '
                          'bind crate::storage::key_range(stem) as key>=?1 AND key<?2 (#740)')
    for key in sorted(set(ALLOWED) - used):
        errors.append(f'{key[0]}: allowed app_meta LIKE read no longer exists; remove it from '
                      f'scripts/app_meta_range_policy.py: {key[1]}')
    return errors
