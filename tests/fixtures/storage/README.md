# Frozen storage migration inputs

These are empty, disposable conversation DBs, not user databases or current
bootstrap templates. Tests copy a snapshot before adding their own saved rows
or fault. Only fixture setup is pre-built; the migration, commit, and reopen
being tested still run through the real owners.

Source: Core `668008c2d1920be746ac27e70b9671f8b090196d`. For v42 and v43,
use the checked-in `storage-current-schema42.sql` and
`storage-current-schema43.sql` baselines and their recorded provenance. For
other versions, apply the numbered SQL through that version on an empty DB;
for v52 also apply `src/storage/migrate/retire_summary_ledger.sql` (the original
empty historical builder did this too). The other Rust conversion hooks have
no input rows here. These are synthetic snapshots of exact starting cuts, not
claims that each cut was tagged. The snapshot page size is 1024 bytes;
all files were vacuumed and checked for integrity, foreign keys, user version,
and ledger length with SQLite 3.51.0. No sidecars are part of the fixture.

The old v6/v7 receipt-accounting variants and injected v7-to-v8 compatibility
failure are no longer separate CI cases: the first public tag, `v0.1.0`, already
shipped schema 8, so no publicly shipped database can be left at those cuts.
The old convergence matrix included unreleased v12; v12 remains only as the
synthetic input to the separate positive-vs-unknown admission conversion
witness. The five-way empty recovery matrix asserted only a repeated ledger
result; v24-to-current now checks saved rows through restart instead of comparing
empty DDL strings, and the tool-group crash
recovery suite checks the recovered data and idempotence.

The following reproduces the snapshots from the pinned source checkout using
Python 3 with SQLite 3.43 or later (`octet_length`). Run it only against that
source, into a new empty output directory, never against an existing database:

```python
import pathlib
import sqlite3

root = pathlib.Path('.')  # pinned Core checkout
out = pathlib.Path('/tmp/shellboy-frozen-storage')
out.mkdir()
migrations = sorted((root / 'migrations').glob('[0-9][0-9][0-9][0-9]_*.sql'))
for version in (8, 9, 10, 11, 12, 15, 16, 17, 23, 24, 38, 42, 43, 69):
    db = sqlite3.connect(out / f'v{version}.sqlite')
    db.execute('PRAGMA page_size=1024')
    if version in (42, 43):
        sql = root / 'tests' / 'fixtures' / f'storage-current-schema{version}.sql'
        db.executescript(sql.read_text(encoding='utf-8'))
    else:
        for number, sql in enumerate(migrations[:version], 1):
            assert int(sql.name[:4]) == number
            db.executescript(sql.read_text(encoding='utf-8'))
            if number == 52:
                retire = root / 'src/storage/migrate/retire_summary_ledger.sql'
                db.executescript(retire.read_text(encoding='utf-8'))
    assert db.execute('PRAGMA user_version').fetchone() == (version,)
    assert db.execute('SELECT count(*) FROM schema_migration').fetchone() == (version,)
    assert not db.execute('PRAGMA foreign_key_check').fetchall()
    assert db.execute('PRAGMA integrity_check').fetchone() == ('ok',)
    db.execute('VACUUM')
    db.close()
```
