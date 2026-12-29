# 開発環境

製品の操作は [User Guide](../guides/user-guide.md)、接続は [設定ガイド](../guides/configuration.md)、開発上の契約は [適用仕様](../design/effective-spec.md) を参照してください。

## 必要なもの

Rustup、Git、OSのC/C++コンパイラとリンカーを用意します。bundled SQLiteとsqlite-vecのビルドに使います。macOSではCommand Line Tools、WindowsではMSVC版RustとVisual Studio Build ToolsのC++開発環境、LinuxではディストリビューションのC/C++開発環境を使用します。外部SQLiteや追加task runnerは不要です。

Rustは `rust-toolchain.toml` の1.99.1、rustfmt/clippyと依存解決は同ファイルおよび `Cargo.lock` で固定します。初回ビルドではツールチェーンとcrateの取得にネットワークを使います。

## ビルドと設定

リポジトリ直下で実行します。

```sh
rustup show
cargo build --locked
cargo run --locked --bin shellboy -- --help
cargo run --locked --bin shellboy -- --version
```

`config.example.toml` を自分の設定先へコピーし、Responses互換proxyのURLとモデルIDを指定します。接続先がキーを求める場合は `api_key_env` で指定した環境変数にキーを設定し、キーを TOML や Git へ保存しません。キーが不要な場合は `api_key_env` を削除します。モデル・価格・context長は接続先依存で、例のURLやモデル名は利用可能性を保証しません。embeddingは任意で、有効化後の索引作成・検索には接続先の費用が生じえます。

```sh
cargo run --locked --bin shellboy -- --config /path/to/config.toml --data-dir /path/to/data
```

対話端末で起動します。初回会話は起動cwdを使い、既存会話のcwdは維持します。別端末の接続CLIは同じdata-dirの稼働中ownerへ接続し、未起動なら自動起動しません。

## 既定保存先

| OS | 設定 | データ |
|---|---|---|
| macOS | `~/Library/Application Support/shellboy/config.toml` | `~/Library/Application Support/shellboy/data/` |
| Linux | `$XDG_CONFIG_HOME/shellboy/config.toml`、未設定時 `~/.config/shellboy/config.toml` | `$XDG_DATA_HOME/shellboy/`、未設定時 `~/.local/share/shellboy/` |
| Windows | `%APPDATA%\shellboy\config.toml` | `%LOCALAPPDATA%\shellboy\data\` |

ownerのdata-dirはCLI引数 > `SHELLBOY_DATA_DIR` > TOML > OS既定の順です。接続CLIはTOMLを読みません。相対path等の詳細は [設定設計](../design/config.md) に従います。Shellboyは旧名の保存先・環境変数・実行名を互換として探索せず、旧データを自動移動しません。既存データの移動作業は今回不要です。

Unixでは保存先の末端にsymlinkを指定できません。自分が所有する実ディレクトリを `--data-dir` で指定してください。保存先は0700へ限定しますが、symlinkのリンク先をchmodしません。通信の起動が拒否された場合は表示された原因・次操作に従い、生存または停止を確認できない通信先を手動で削除しないでください。前回のShellboyが生存していれば通常終了し、一時領域の権限・空き容量や通信資源を確認して再起動します。これは稼働後の通信障害に対する受付済みoperation確認とは別の起動診断です。

## 標準チェック

macOS/Linuxでは `sh scripts/check.sh`、Windows PowerShellでは `./scripts/check.ps1` を使います。内容は以下です。

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
```

GitHub Actionsの定義はローカル成功とは別です。pushしていない間はリモートCIを実施済みとしません。改名後の実行結果は [検証状況](../validation/acceptance.md) に記録します。

開発用dev profileでは固定版 `encoding_rs` のみ `opt-level=2` とし、testも継承します。stateful decoderの非最適化処理が大量raw出力の機能試験を支配するのを避ける設定です。製品のdecoder・依存版・機能試験の期限は変えません。cache予算をプロセスRSS上限と混同しません。

通常のdev/test buildはdebug infoを保存しません。panicのsource lineが必要な一時buildでは、たとえば `CARGO_PROFILE_DEV_DEBUG=line-tables-only cargo test --locked --no-run` として実行します。

通常試験は一時DBとloopback mockを使い、API資格情報を要求しません。ignoredの性能・実OS・実API試験は個別の明示実行であり、通常テスト成功に含めません。[端末fixture](../validation/manual-terminal.md) はAPIなしで操作を確認できます。実機がない項目は未実施と記録し、mockで代用合格にしません。

## One local build directory for all worktrees

Use the same Cargo output directory for ordinary checks and measurements across
local worktrees. Do not create a target directory per measurement or candidate.
From any worktree in this clone, set this before Cargo or measurement commands:

```sh
shellboy_git_common="$(git rev-parse --path-format=absolute --git-common-dir)"
shellboy_build_root="$(cd "$shellboy_git_common/.." && pwd -P)"
export CARGO_TARGET_DIR="$shellboy_build_root/target"
export CARGO_INCREMENTAL=0
```

In PowerShell, use the same repository-common location:

```powershell
$shellboyGitCommon = git rev-parse --path-format=absolute --git-common-dir
$env:CARGO_TARGET_DIR = Join-Path (Split-Path -Parent $shellboyGitCommon) 'target'
$env:CARGO_INCREMENTAL = '0'
```

For current #41 work, announce long Rust builds or clippy in the issue before
starting, so other sandbox workers can coordinate their serial build queue.
Run baseline and candidate builds sequentially. Preserve their source SHA,
configuration and measurement results; rebuild each source before running it
rather than assuming a shared executable still represents the previous checkout.
Keep logs/results outside Cargo output. Remove obsolete measurement executables
and retired target directories after all processes using them have exited.
Keep modified source worktrees and uncommitted measurement instrumentation.
A shared directory can still accumulate obsolete artifacts; inspect disk use
and clean only idle, reproducible build output when necessary.

## Integration layout and native timing (#46)

Python 3.11 or newer is used by the layout/timing scripts (standard library
only); it is not a product runtime dependency. Six timing-gate self-checks
cover lost counts, ignored identity, failure continuation, empty exact filters
and Unicode failure reporting under a strict-ASCII child console.
Standard checks first run
`python3 scripts/check-test-layout.py` (`python` on Windows). Register each new
ordinary `tests/*.rs` file as a module in `tests/integration/main.rs`; the two
self-spawning native suites remain explicit Cargo targets. The completeness
check rejects missing or duplicate registrations.

Use a notification, channel, or receipt when the producer exposes one. When
only state reads are available, use the shared `test_watchdog::wait_for_condition`
helper with a named observable condition. Its bound is a deadlock guard, never
success evidence. Drive timer behavior with a paused clock and explicit advance;
do not wait for real time to pass or retry a failed assertion. Run freshly written
shell scripts through their interpreter, or use a checked-in executable fixture
when the test must exercise direct execution.

Run a complete profiled check with:

```sh
python3 scripts/test-timings.py --output .local/test-timings
cargo test --locked --test integration storage::
cargo test --locked --test integration attachment_provenance:: -- --nocapture
```

The timing script builds all targets and executes every discovered harness,
records exit codes and inventories, and fails on any test failure or count
mismatch. `--per-test storage,index,control_db` adds individual-process profiles;
these timings include process startup and do not claim concurrent test durations.
Use `--profile-only` to collect just inventories and the requested isolated
profiles. `--compare /path/to/baseline/results.json` requires same-OS identity
and ignored-set equality, allowing only the structural module prefix change.

Normal three-OS CI uploads timings and failing test names. Repeated overflow,
closed-proxy and attachment diagnostics are available through the Rust checks
workflow's manual `diagnostics` input; their underlying cases still run normally.
The Rust checks manual `performance` input profiles both the chosen baseline
and candidate on Windows with two test threads, plus a separate four-thread
contention comparison. Cache/runner conditions
and build versus execution times must accompany any claimed improvement.

Those inputs are for authorized diagnostics, not routine task-branch
qualification. See the [batched dispatch policy](#batched-integration-and-exact-sha-ci-reuse-92).

### Locate a native test failure (#623, #629, #717)

Ubuntu and Windows each have two native test shards; macOS has three. Shard 1
runs the library and binary harnesses. Ubuntu and Windows put standalone
integration harnesses in shard 2. On macOS, shard 2 runs `integration`,
`termination_signals`, and `tool_group_crash_recovery`; other harnesses stay in
shard 1. The separate `check (macOS DB observation)` job still qualifies the
feature-gated DB observation witness. A passing shard does not qualify any of
the other jobs.

One harness can be split by test-name prefix when it alone no longer fits a
shard (#717). `SPLITS` in `scripts/test_shards.py` is a checked-in table: a test
whose name starts with a listed prefix runs only in that part's shard; every
other test of the harness, including one under a module added later, runs in the
harness's home shard. The runner passes the prefixes as libtest filters to the
part shard and as `--skip` to the home shard. Before running, it lists the
harness with and without those filters and fails unless the filters select
exactly the planned part, so every test runs exactly once per OS. libtest
matches substrings, so a nested module that repeats a split prefix (for example
`outer::control::`) fails this check instead of running twice or not at all.
`python3 -m unittest discover -s scripts/tests` checks the same partition.

The current split moves `control::` of macOS `lib:shellboy` to shard 3; it held
50.5% of that harness's per-test seconds in the measured record (efbb48c, three
test threads, per-test sum 3.0 times the harness wall time). Expected job times
from the records of runs 49959135509 and 50003508607 (worst of the two; setup,
build, tests, and later steps, against the 45-minute cap):

| OS | Shard 1 | Shard 2 | Shard 3 |
| --- | --- | --- | --- |
| Ubuntu | 23 min | 27 min | - |
| Windows | 20 min | 27 min | - |
| macOS | 29 min | 40 min | 29 min |

The macOS shard 1 and 3 figures move 50.5% of the longest `lib:shellboy` run
(35m16s) to shard 3; shard 3's build is bounded by shard 1's (7m46s), because
it builds a subset. Two macOS shards cannot fit with margin: their measured
jobs total 85 minutes, 42.5 minutes each before shard 2 also builds the library. macOS shard 2 is the next limit; split
`test:integration` the same way when it nears the cap, with a new measured row.

Open the relevant shard's `native-test-timings-<OS>-shard-<n>` artifact for the
build log, executable inventory, test timings, and any split filters. To print
its Cargo arguments from a checkout without running tests:

```sh
python3 scripts/test_shards.py --os macOS --shard 3
```

The build selector and timing runner resolve the same partition from Cargo
metadata. The runner rejects missing, extra, and duplicate harnesses.

## CI execution policy (#57)

Push task branches for review. Use the
[batched dispatch policy](#batched-integration-and-exact-sha-ci-reuse-92) for
integration and the [publication gates](publication.md#release-validation-gates-57)
for release qualification. If main CI is red, investigate and restore it before
landing other work.

## Batched integration and exact-SHA CI reuse (#92)

Review comes before hosted qualification. The landing pipeline combines accepted
changes on current `main` and dispatches ordinary all-OS Rust checks once per
batch. Contributors do not dispatch qualification for individual task branches.
Platform-only code that cannot be built locally gets a pre-review run from the
pipeline, not from the contributor.

For Rust changes, formatting (`cargo fmt`) and `cargo check --tests` are the
dispatch checks. Focused tests can run alongside CI and do not gate dispatch
or the review handoff.

The pipeline fast-forwards `main` to the exact passing batch SHA. If main moves,
rebuild and qualify the new batch rather than carrying results across SHAs. The
main-push workflow can reuse qualifying evidence for the same SHA; a reuse-only
run cannot itself qualify a later reuse. See the
[reuse design](../design/ci-test-performance.md#exact-sha-reuse-and-integration-batches-92).

Failed batches are split by constituent branch. Preserve the original failure
and any same-SHA diagnostic rerun separately; return conflicts and reproduced
failures to the owning contributor. A diagnostic run is not batch qualification.

### Documentation-only main pushes (#245)

The `reuse` job (`scripts/ci-reuse.cjs`) also emits `docs_only`. For a push to
main it compares `before...after` from the push payload; when every changed
path (including a rename's previous path) is under `docs/` or is a top-level
`*.md`, the three-OS `check` job is skipped and the Linux `docs-checks` job runs
the language-classification audit plus the Python tests listed in `docTestFiles`
(`ci-reuse.cjs`; those referencing `docs/` or `README.md`). Everything else runs the full checks: any other path,
an empty or 3000-file diff, a missing/all-zero `before`, a compare API failure,
and `workflow_dispatch` or any non-main ref. Exact-SHA reuse is evaluated first;
when it reuses, `docs_only` is false.

Documents that Rust reads are never light: `embeddedDocPrefixes` in
`ci-reuse.cjs` (the one list; currently `docs/guides/`, `include_str!`-embedded by
`src/docs.rs`, `src/ui/operations.rs`, `src/frontend/ui_diagnostics.rs`) forces
the full run. Add a prefix there when Rust or a test starts reading another doc.
The decision is unit-tested in `scripts/tests/ci-reuse.test.cjs`. The skip itself
can only be observed on real main pushes; record those runs in the validation
status when they occur.

### Protocol number at landing (#356)

Wire-changing patches do not change `PROTOCOL_VERSION` or the schema's `$id`,
`title` and `protocol_version`; they regenerate the schema definitions as
before and describe the change in their own file
`docs/design/protocol-versions/next-<issue>.md`, headed `# Protocol next (#issue)`
with `##` subsections, so two wire patches never edit the same lines. After composing a
batch, the integration owner runs `python3 scripts/land-protocol.py origin/main`
before pushing it: it bumps to main + 1 once, merges every `next-*.md` in issue
order into `protocol-versions/N.md` headed `# Protocol N (#A, #B)`, deletes them,
points title links at the new file without a fragment, preserves subsection
links, and commits "Protocol N: #A, #B" (no-op without a wire change; safe to
rerun). A stray in-file `Protocol next` heading is numbered in place, not moved.
When rebasing an older wire patch, move its notes into `next-<issue>.md`.

### Migration numbers at landing (#359)

Add and commit `migrations/next_<slug>.sql` with its forward upgrade SQL.
Pick a new slug, not a number. Do not include a ledger insert or `user_version`:
those are generated. A table rebuild still starts with
`-- rebuild: foreign keys off`.

If needed, add `migrations/next_<slug>.json` with only the applicable fields:

- `foreign_keys`: `"index-only"` or the list of affected table names. Omit it
  for the existing unspecified-impact policy.
- `fresh_sql`: the complete fresh-bootstrap body, including any DDL, DML,
  and triggers in their authored order. Omit it if the upgrade body also
  works on a fresh database, or use `""` if no fresh change is needed.
- `order`: the old provisional tie-break value for multiple migrations first
  added in the same commit. Commit order remains primary; ties use `order`
  then slug. Prefer one migration per commit.
- `upgrade_reads`: one reason per existing table whose rows the upgrade reads
  (see below).

Upgrade reads (#727). Upgrade migrations run before ready, so a statement that
reads existing rows makes startup scale with history. A migration may touch rows
of a table that already exists only with a reason in `upgrade_reads`: either the
work is bounded (say by what, not by history), or the result is needed on the
path to ready (name the read, file:line, and why no existing index serves it).
A partial index is never a reason: SQLite reads every row of the table to build
any index. The schema generator checks this in Cargo previews, `--check` and
landing by running each statement on an in-memory copy of the schema before the
migration and reading SQLite's authorizer actions, so comments, quoting, CTEs
and triggers are parsed by SQLite. An existing table is marked when a statement
or a trigger it fires inserts into, updates, deletes from, reads, indexes,
alters (any `ALTER TABLE`, `ADD COLUMN` included) or drops it; a `PRAGMA`
statement is marked as `PRAGMA name`. Tables created by the same migration,
`CREATE TRIGGER` and `DROP INDEX` mark nothing; `VACUUM`, `REINDEX` and
`ANALYZE` are refused, and a statement that fails on that schema fails the
check. A missing reason fails with `reads existing rows of TABLE (KINDS; with the
existing triggers …). Declare "upgrade_reads": {"TABLE": "..."}`; a declaration
for an unmarked table fails with `declares upgrade_reads for TABLE, but the
migration reads no existing rows of it`.

Commit the new inputs before building so the generator can determine their
order. Cargo generates an isolated preview under its build directory when
there are pending inputs. It uses the same generator as landing and never
changes the tracked schema files. Use a Python build whose SQLite supports
the current schema for this work. `python3 scripts/schema_files.py --check`
verifies the tracked artifacts against the landing base.

Landing assigns the next contiguous numbers, adds the upgrade ledger and
version footer, renames SQL and metadata together, and rewrites `next_<slug>`
references outside the migration inputs. `src/storage/current.sql` is generated, never
edited: it is the final shape of the schema (#753). The generator runs the
landed file and then each fresh body with its generated ledger and version
statements, in migration order, in memory, in the same foreign-key-enabled
transaction Core uses to bootstrap an empty database, and writes what SQLite
holds: every table with all its columns, the indexes, the seed rows, the
triggers, the ledger and `user_version`. Added columns and dropped indexes are
not replayed, so a first start does not pay for them (every `ADD COLUMN`
makes SQLite read the whole schema again). The generator then bootstraps the
written file and fails unless it gives the same object text, columns, rows
(the ledger's `applied_at` is stamped at bootstrap and not compared) and
`user_version` as the replay. `--check` requires the tracked file to be exactly
this rendering of the landing base's file, so a hand edit fails. Seed rows
of different tables that refer to each other need foreign keys that are
`DEFERRABLE INITIALLY DEFERRED`; a table's own rows may refer to each other.
Historical upgrade fixtures still build forward to a pinned schema; do not
add inverse DDL or change a shipped migration.

## Small developer tools

`python3 scripts/dev/record-delta.py [--base origin/main] [--repo WORKTREE]`
prints one JSON line with base/current line counts, deltas, Git added/deleted
counts and `only_additions` for status, acceptance and decisions. It reads the
working tree (staged and unstaged), does not fetch or edit files, and exits1 if
any baseline lines are deleted/replaced; missing files or an invalid base exit2.
`only_additions` permits insertions anywhere, not only EOF; newline-only changes
follow Git diff rules. Use `--help` for the JSON/error and exit conventions.

## Disposable PTY capture

`python3 scripts/dev/pty-capture.py --binary target/debug/shellboy --cols 80 --rows 36`
uses an existing trusted binary (no build), a fresh temporary data/config/HOME,
and fixed OSC52 copying. Output is one JSON line of completed screens; add
`--out NEW.json` for a new result file and a short stdout summary. Example:

```sh
python3 scripts/dev/pty-capture.py --binary target/debug/shellboy \
  --steps '[{"command":"/help","until":"Esc / Enter / F1","label":"help"}]' \
  --out /tmp/new-help-capture.json
python3 scripts/dev/pty-capture.py --replay capture.raw --cols 80 --rows 36 --until CODE_END
```

Use `--steps-stdin` for action JSON from stdin. Each step has one `command`,
`paste`, or named `key`, visible `until` text on a fresh completed frame, and an
optional label. `--palette light`, `--term vt100` and `--no-color` select native
capabilities. See `--help` for allowed commands/keys and bounds. Image-clipboard,
OS link-opening and raw-byte actions are not exposed by the CLI. No user
config/data path is accepted. Child environment is allowlisted; HOME/XDG/temp
paths are inside the fixture. Escape output is parsed, never forwarded to a GUI.
Raw-key/existing-root Python APIs are for trusted repository-owned temporary
fixtures only, with OSC52/loopback/no-auth/owner-stopped preflight; they are not a
sandbox for arbitrary programs, actions or fixture contents.

The shared standard-library driver now backs check-paste-commands and row-kind
capture. Its VT decoder covers this TUI's output, not a full terminal or font
engine: CJK/combining/wide emoji and basic ZWJ clusters, indexed/RGB cells,
Ratatui completed-frame boundaries, and OSC removal. Unknown cell operations,
narrow-base emoji presentation widths, oversized clusters/output/screen sizes
fail closed. Limits are 60s watchdogs, 4 MiB output and 400x200 cells. Live PTYs
require Unix; replay and most unit tests are portable. No third-party Python
module or Rust build is required to use the helper.

## Exact batch text replacement

Normally use literal full-line blocks with a quoted heredoc (no escaping):

```sh
python3 scripts/dev/replace.py --root . --blocks <<'EOF'
@@ replace: path/to/existing.txt
old lines with "quotes", $variables and \backslashes
@@ with
new lines with "quotes", $variables and \backslashes
@@ end
EOF
```

Repeat blocks for the same or different files. Payload lines include their exact
newlines; markers count only as entire exact lines. If the payload itself has a
delimiter line, use `--blocks --marker '%%'` and replace delimiter prefixes with
`%%`. Missing with/end or nested headers reject the whole request before writes.
For partial-line changes (or a final line without a newline), use the JSON form:
`[{"file":"path/to/existing.txt","before":"old text","after":"new text"}]`
on stdin without `--blocks`. Both inputs use the same preflight/commit engine.
Only explicit existing UTF-8 regular files inside the root are considered; no
path is selected implicitly. Empty input is rejected; an empty array is a no-op.
All needles must match exactly once, including overlapping matches. Multiple
rules for the same file apply in array order, in memory; every rule/file is
validated before any target is written. Newlines are exact, not normalized.
Empty needles, missing/binary/linked/out-of-root/read-only files are rejected.

Changed files are staged beside each target, originals are retained via hard
links, and each replacement is atomic. Precommit rechecks detect changed files;
ordinary write failures roll back earlier replacements. This is not a cross-file
filesystem transaction against crashes or uncoordinated concurrent editors. If
rollback itself fails or a committed file changes externally, originals are
retained in reported recovery directories rather than overwriting new user
changes. Exit0 means success, exit1 a non-unique needle, exit2 invalid input/I/O,
and exit3 incomplete recovery. Output is one short JSON line; no file content is
logged. Input is capped at 4MiB/256 rules and aggregate source/result text32MiB.
The helper is standard-library-only and does not build Rust or access Shellboy
settings, data, clipboard or credentials. Use it only on owned source changes;
no inputs/default paths are inferred from user configuration.

### IPC-gated preview lifetime fixture

After building `--bin shellboy --example preview_gate`, run
`python3 scripts/check-preview-lifetime.py --binary target/debug/shellboy --fixture target/debug/examples/preview_gate --out NEW_OUTPUT_DIRECTORY`.
The driver creates only marked temporary roots, uses OSC52 and no provider,
and releases the attached client's queued preview reads via one loopback
connection after open/close/reopen. It verifies fixed observation text and no new
UI preview requests across unrelated title changes. The example rejects existing
data, unmarked roots, non-loopback configuration and credential headers. Both
fixture and driver are opt-in development tools; no product debug command exists.

Conflict forecast: `python3 scripts/dev/conflict-forecast.py [REF ...] [--json]` (Git2.40+).
Textual prediction only; files/index/refs unchanged, loose objects permitted. See `--help`.

### Canonical Code Copy PTY Qualification

After building `shellboy` and `visual_fixture`, run
`python3 scripts/check-code-copy.py --binary target/debug/shellboy --fixture target/debug/examples/visual_fixture --out /tmp/UNIQUE-code-copy-capture`.
The eight-case 80/140-column dark/light/NO_COLOR/vt100 matrix creates disposable
histories, decodes intercepted OSC52 bytes, and checks sole/numbered/full-body
copy plus cancellation without a host clipboard or provider call. The only
real-time bound is the shared 60-second watchdog. Raw terminal and text snapshots
stay outside the repository, with binary SHA-256 provenance in the manifest.

### Operation Form and Help PTY Qualification

After building the current `shellboy` source, run
`python3 scripts/check-operation-popups.py --binary target/debug/shellboy --out /tmp/UNIQUE-operation-popups`.
Use the existing shared CARGO_TARGET_DIR binary when working from a worktree;
do not create another target directory for this capture. The eight-case
80/140-column dark/light/NO_COLOR/vt100 matrix opens owner read, send, standalone
read and saved-change forms, verifies their Enter verbs, opens per-operation F1
help and returns to the retained form/list. It never submits an operation and
creates only isolated disposable data through the shared PTY helper. The sole
real-time bound is that helper's60-second watchdog. Text/raw frames and a binary
SHA-256 manifest are evidence of the native Unix process/PTY only, not physical
terminal screenshots or Windows UI success. Retain failures as well as passes;
the existence of this driver is not a qualification result.

### Notification Reference PTYs

After building the current source into the shared CARGO_TARGET_DIR, run
`python3 scripts/check-notice-references.py --binary SHARED_TARGET/debug/shellboy --fixture SHARED_TARGET/debug/examples/visual_fixture --out NEW_TEMP_DIRECTORY`.
Use that shared build directly; do not copy executables or create another target
directory for a measurement. Record the source and binary digest before capture.
It creates disposable synthetic databases and captures sixteen 80/140-column
shell/child scenes across dark/light/NO_COLOR/vt100, including exact original
access, duplicate short names, reactive rename and deletion. It never uses user
data, real providers or the host clipboard. The only timeout is the shared 60s
watchdog; observations are not latency acceptance gates.

## Optional External Shell Error Catalogue (#72)

Python3.10+ with SQLite3.43+ (JSON and current-schema octet_length support) can
run this standalone script; Rust Core,
owner startup, UI and conversation schema are unchanged. Always supply an explicit
data directory. No provider credentials, owner process or network is needed.

```bash
python3 scripts/shellboy-errors.py --data-dir DATA build --repo-root REPO
python3 scripts/shellboy-errors.py --data-dir DATA build --incremental --repo-root REPO
python3 scripts/shellboy-errors.py --data-dir DATA top --since 2026-10-31T00:00:00Z
python3 scripts/shellboy-errors.py --data-dir DATA similar --execution EXECUTION_ID
```

The derived file is `DATA/derived/errors.sqlite3`; deleting it and explicitly
building again recreates it. The current schema17 reader fails closed on unknown
schemas or more than10,000 source executions (no silent partial statistics).
Incremental refresh still scans the bounded current set to catch in-place terminal
changes and deletion, compares sanitized facts, and skips writing an unchanged
snapshot. A changed snapshot is replaced atomically, not a per-row read delta.
Do not use its durations as a claim of faster append-only indexing.

Outputs are historical associations, never recommendations. Read the source IDs
and verify actual conditions before using a successful command. Sanitization is
heuristic, not a guarantee of detecting arbitrary secrets; keep derived data
private and inspect before sharing. The [design](../design/error-catalog.md)
records text/identity/step limits and deletion/privacy semantics.

Tests use temporary synthetic current-schema databases only:
`python3 -m unittest discover -s scripts/tests -p test_error_catalog.py`.
`python3 scripts/measure-error-catalog.py` builds10,000 synthetic executions,
records one full/changed-fact incremental duration under the60s watchdog and
removes all generated data. It never locates or reads a real user's data-dir.

## Optional Linux Resource Benchmark

For cost-free, deterministic owner-tree PSS and PTY startup observations, see
[`scripts/bench/README.md`](../../scripts/bench/README.md) (#116 stage 1).
Use `python3 scripts/bench/footprint.py --help` for arguments. The existing
`ci.yml` workflow has an opt-in `footprint` input and retains a JSON artifact;
there are no performance thresholds and no cross-agent/provider comparisons.
Stage 2 (`scripts/bench/compare.py`, same README) adds Claude Code, Codex CLI,
opencode and jcode on the same fake model; the same `footprint` input runs its
`compare` job, which installs pinned agents with `install_agents.py`.

### Stage C language inventory

`python3 scripts/dev/language-audit.py --repo . --classifications scripts/dev/language-classifications.json --ui-pending`
lists all pending `src/ui.rs` and `src/ui/**` records, including glyph-width
alternatives; it is a review queue, not proof that a string is generated or should
be translated. Omitting classifications reports all otherwise unclassified
literals, including already reviewed ones.
`python3 scripts/dev/language-audit.py --repo . --summary` reads Japanese Rust
string literals without changing files or contacting providers. Use the full
JSON output for literal IDs/lines and the `--classifications` reviewed JSON map
for explicit decisions (`category` a/b/c/protected, `reason`, and
`source_tokens_sha256`). Protected canonical tokens additionally require both
`canonical_evidence` and `projection_evidence`; the report retains them. Use
`--table --ownership scripts/dev/language-ownership.json` for reproducible
Markdown counts/owner boundaries. Owners do not exempt literals from review.
The initial reviewed map is `scripts/dev/language-classifications.json`; add
`--classifications scripts/dev/language-classifications.json` to reproduce the
table's reviewed counts. Manual fingerprints identify the exact literal token,
not its enclosing function or file. Review changes to language routing separately;
a stable literal fingerprint does not prove the branch is still correct. `--check` fails while
(c) remains, and stale reviewed IDs are errors. Conservative (c) candidates
still require source-boundary review; never bulk-translate provider/user/saved
content. See [the Stage C table](../validation/language-audit-stage-c.md).

### Focused shutdown PTY repetitions

For #211, dispatch `ci.yml` with `shutdown_repeats=true` and an exact
`shutdown_baseline` SHA. Only the native `macos-latest` observation job runs
(plus CI reuse metadata); it builds and repeats the unchanged baseline first,
then the current tip, 50 times each. `shutdown-repeats-macOS` retains build logs,
per-iteration logs and both `results.json` records. Baseline failures are
observations, not silently retried; the current phase must have zero failures.
Check both records contain 50 results and their intended source SHAs before
reporting a comparison. No provider calls or user data are needed.

The same helper runs locally as
`python3 scripts/dev/repeat-shutdown-test.py --output NEW_DIRECTORY --count 5`.
It builds one registered integration target, refuses a zero-test selection,
and records every failure instead of stopping on the first. In the sandbox,
run it through `rust-slot` so the shared binary cannot change during a repeat.
