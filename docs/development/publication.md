# 公開用リポジトリの構成

Core [v0.35.0](https://github.com/tya5/shellboy/releases/tag/v0.35.0) was published on 2027-01-02 UTC from tag commit `4ffb6766`; see the [release notes](../release-v0.35.0.md) and the [publication record](status.md#core-v0350-publication-825).

Core [v0.34.0](https://github.com/tya5/shellboy/releases/tag/v0.34.0) was published on 2026-12-31 UTC from tag commit `b375cd88`; see the [release notes](../release-v0.34.0.md) and the [publication record](status.md#core-v0340-publication-817).

Core [v0.14.0](https://github.com/tya5/shellboy/releases/tag/v0.14.0) was published on 2026-11-23 from tag commit `b644b3c`; see the [release notes](release-v0.14.0-draft.md).

2026-10-26。公開先は `tya5/shellboy`。名称変更と公開準備を終え、利用者の明示許可によりmainと [v0.1.0 Release](https://github.com/tya5/shellboy/releases/tag/v0.1.0) を公開しました。

2026-10-26、追加修正を [v0.1.1](https://github.com/tya5/shellboy/releases/tag/v0.1.1) として公開しました。tagは `e55da58`、Windows x64・macOS ARM64・Linux x64の配布物とSHA256SUMSを提供し、公開ダウンロードと照合を確認しています。v0.1.0は保持しています。

2026-10-27、検証済みcommit `77da7e3` を [v0.1.2](https://github.com/tya5/shellboy/releases/tag/v0.1.2) として公開しました。3 OSのnative CI・配布ビルド・起動確認が成功し、全archiveの認証なしダウンロードとSHA-256照合も完了しました。ローカルバイナリは公開macOS版に更新済みです。旧tag・配布物は保持しています。

2026-10-27、commit `bbb9758` を [v0.1.3](https://github.com/tya5/shellboy/releases/tag/v0.1.3) として公開しました。[3 OSのCI](https://github.com/tya5/shellboy/actions/runs/40482476917) と [配布build](https://github.com/tya5/shellboy/actions/runs/40484109212) が成功し、Windows ZIPを含む3 archive・SHA256SUMSを認証なしで取得して照合しました。ローカルbinaryも公開macOS版へ更新しています。v0.1.2とschema v9・既存設定・CLIを維持し、新設定を追加したファイルで旧版へ戻す場合は新keyを除きます。旧tag・assetは保持しています。

## 同梱するもの

通常のRustプロジェクト構成を維持し、`src/`、`tests/` と合成fixture、`migrations/`、`examples/`、固定toolchainとlockfile、CI、汎用の検証scriptを同梱します。`docs/guides/` は実行ファイルへ組み込むため全件必要です。採用済み設計、汎用セットアップ、判断、現在地、検証手順も公開します。

## ローカルに保管するもの

非公開の原仕様snapshot、元レビュー・作業台帳、実会話を含み得る画像・ログ・過去検証記録、個人用cacheと接続環境専用の検証scriptは公開対象外です。ファイルは削除せず、Git管理から外して `.gitignore` に記載します。資格情報、DB、ビルド生成物もGit管理外です。

既存履歴には非公開資料が含まれるため、公開対象ファイルだけを別ディレクトリへ配置して新しいGit履歴を作成します。旧履歴の書換えや削除は行いません。公開側へ旧リポジトリをremote追加・fetch・mergeしないでください。新しい履歴には公開用ファイルだけをcommitします。

## 名称変更の範囲

Cargo package、実行ファイル、Rustの参照、CLI使用例、環境変数、OS既定保存先、DB名、内部の製品名付き識別子を `shellboy` へ統一します。旧形式との互換・自動移行は実装しません。既存のインストール・設定・保存データには手を加えません。新しい保存先は [setup](setup.md) を参照してください。

検証結果は [acceptance](../validation/acceptance.md) に記録します。利用者の指定により [MIT License](../../LICENSE) を同梱します。

## 公開範囲の確認（2026-10-26）

公開用Gitは旧Gitのcloneではなく、選別した320ファイルから初期化した独立した履歴です。旧commitをparent・remote・alternateとして持ちません。非公開snapshot、過去の検証asset、未追跡のレビュー画像、個人cacheは公開用ディレクトリに配置していません。元のファイルと履歴はローカルに保持しています。

公開用ファイルの旧名称残存は0件、相対リンク424件の参照先欠落は0件、Rustのliteral include参照63件の欠落は0件でした。実行時ガイドを含む公開対象ファイルだけで検証します。

公式releaseのchecksumを照合したgitleaks v8.30.1で、公開用Gitの全ref・全履歴を検査しました。既定ルールを使い、allowコメントによる除外を無効にし、結果は0件でした。結果文書を含む最終commit後にも同じ検査を実施しています。実行例は `gitleaks git . --log-opts=--all --redact=100 --ignore-gitleaks-allow` です。生成した詳細reportやlogはGit管理外に置きます。

名前の確認では、[GitHubの公開先](https://github.com/tya5/shellboy) は利用者が作成済みです。[別所有者の同名repository](https://github.com/c1982/shellboy) も存在します。今回の公開先は所有者名で区別できるため変更しません。[crates.io API](https://crates.io/api/v1/crates/shellboy) は確認時点で404（未登録）でした。名前の予約は行っておらず、Cargoの `publish = false` は維持しています。

## Product version for release preparation

Bump only `[workspace.package].version` in the root `Cargo.toml`. The executable,
TUI, and protocol crate inherit that product version. Run
`cargo update --workspace` to refresh `Cargo.lock` and review the lockfile diff.
The IPC protocol number is separate.

## Authoring release notes

List only Core changes since the previous release tag in `docs/release-vX.Y.Z.md`.
Check the release range against the Unreleased queue. Use `git tag --contains
<commit>` to identify already shipped changes and remove their stale queue
entries instead of carrying them into the new notes.

Follow the earlier release structure: a Japanese section and an English
section with matching topics in the same order, including upgrade guidance.
Use absolute links pinned to the relevant release tag or exact commit, not
relative paths or moving branches. The publication workflow appends provenance;
do not copy that block into the authored file.

## Release validation gates (#57)

Review precedes hosted qualification. The reviewed changes are combined in a
landing batch, and the normal all-OS Rust checks qualify that exact batch SHA
before it becomes `main`. A task-branch push is a review handoff, not a release
qualification run. A separate full local standard check before pushing is not
part of the release gate.

The [v0.24.0 acceptance record](../validation/acceptance.md#core-v0240-release-readiness)
([run 47516142208](https://github.com/tya5/shellboy/actions/runs/47516142208),
`39022f9`) and the
[v0.25.0 acceptance record](../validation/acceptance.md#core-v0250-release-readiness)
([run 47640044180](https://github.com/tya5/shellboy/actions/runs/47640044180),
`5692d5a`) record hosted three-OS qualification of their source cuts, not a
full local `check.sh` or qualification of a different release-candidate SHA.

Before publishing the named candidate, the workflow passes the
[exact-SHA source gate](../../scripts/release_candidate.py). Its required job
list is the source of truth: `quality`, the seven OS shards, and the macOS DB
observation job must all succeed in the qualifying CI run attempt. The release
records the qualifying CI run and attempt. A missing, duplicate, skipped, or
cancelled job does not pass; the gate names jobs that did not qualify. A successful
same-SHA rerun can qualify, but keep its evidence separate from the original
failure. An older SHA, a platform-only check, and a successful archive build
do not substitute for this gate. Release tags and publication still require
the user's explicit approval.

## Third-party notices (#557)

Core release archives include `THIRD-PARTY-NOTICES.html` and
`THIRD-PARTY-PACKAGES.csv` alongside `LICENSE`.
The release workflow generates both once from the exact release checkout and
packages those same bytes for macOS arm64, Windows x64, and Linux x64. The
archive smoke step verifies the extracted files against the generated artifact.
The normal CI quality job also runs the generator against the locked graph;
there is no checked-in report to go stale.

`sh scripts/generate-third-party-notices.sh OUTPUT.html` (the list is written
beside it) uses cargo-about
0.9.3 with its own locked build, outside Core's runtime dependencies. A small
patch to the checksum-pinned tool records each package's complete SPDX
requirement and source path before identical texts are grouped. It
collects license texts for the release dependency graph, including build
and transitive dependencies but not dev-only dependencies. After fetching
locked sources, generation runs offline and fails on an unaccepted license.
The same `.github/core-release-targets.json` supplies targets to both the
license scan and the release build matrix.
`about.toml` accepts only the reviewed permissive terms; it does not accept
MPL or LGPL on their own. The report checks package-level coverage before
rendering. Canonical SPDX fallback text is not attribution. For a crate that
declares MIT but supplies no license text in the locked crate or its matching
upstream revision, `scripts/notice-sources/sources.json` must explicitly approve
the package and exact version to use the reviewed template. It supplies standard
MIT terms and discloses the missing copyright notice without naming a holder.
All other fallbacks require a reviewed source for that crate version, either
from the locked crate or a checked-in copy from a pinned upstream revision.
The combined AWS-LC notice is always included for the locked AWS-LC package.

What is covered (#751): the dependency graph of the release targets, including
build-only crates and proc-macro crates and everything under them; only dev
dependencies are left out. A notice may therefore name a build tool that is not
in the binary. That is deliberate: a graph cannot show what a build script
writes into the output, and a notice that names one tool too many is correct
while one that misses a shipped part is not.

The notice opens with a table of license kind and package count, then holds one
section per license kind. Each distinct license text, copyright line included, is
printed whole under the packages that use it; nothing is split or shortened.
`THIRD-PARTY-PACKAGES.csv` is written beside the notice from the same sections:
`package,version,license,copyright,parts`, UTF-8, RFC 4180 with CRLF, one row per
package and version, `parts` is `Core`. The shape and the copyright rule
(`scripts/notice_packages.py`) are the ones of Studio's list, which merges the
lists of Studio, Core and Services. A line counts as copyright when it starts
with `Copyright`, `©`, or `(c)`/`(C)` and a year; a row's lines are unique and
sorted. One set of sections feeds both files; a package without a text stops the
generator, and both files are replaced only after both were built.

## Synthetic upgrade check (#766)

`scripts/check-release-upgrade.py` starts `serve` explicitly, saves synthetic
conversations, a pending message, usage and a standalone RAG source, then kills
and reaps the published old owner before copying its store. It opens the copy
with the new executable and checks the migration ledger and indexes, saved rows,
senders, usage, conversation search, RAG search, and a mock `exec`. It requests
shutdown and verifies the new owner's final `stopped` frame and exit. It needs Unix (for the SIGKILL crash check), a
fresh fixture path, loopback only, and no build: use the published old archive
and the new candidate or published archive. The old release must support `serve`.

```sh
python3 scripts/check-release-upgrade.py --old OLD_PUBLISHED_BINARY \
  --old-version 0.34.0 --new NEW_BINARY --expected-version 0.35.0 --root NEW_EMPTY_PATH
```

`--old-version` has no default and must be a key of `PUBLIC_SCHEMA`; add the
release being cut to that table when it is published (the old store's
`user_version` is checked against it). The new side reads its expected schema
from `migrations/` and the RAG schema from `src/rag/store.rs`, both of the
checkout the script runs from, and the new binary's `--version` is compared with
`docs/reference/protocol.schema.json` (pass `--protocol-schema` for a binary
from another source). The result file `upgrade-result.json` lists what was not
covered: Threads on an external agent connection and their saved session
envelope, real providers and data, other operating systems, and mixed-version
clients. The check is not a release gate.

## Historical v0.3.0 preparation (#62, superseded)

This subsection records the pre-approval preparation stage, not current release
status. It is superseded by the [publication evidence](#v030-publication-2026-10-30)
below. At that stage, no v0.3.0 tag or GitHub Release had been authorized. The
version-independent README linked to releases/latest; version-specific changes
and upgrade warnings were submitted in the notes draft and issue62 for review.
The [retained notes file](release-v0.3.0-draft.md) now holds the published body.

The existing release workflow accepts optional `candidate_ref` (an exact main SHA).
For preparation, supply **both** that SHA and `release_tag=v0.3.0`, after the same
main SHA's ordinary three-OS CI is green. The tag input is an archive label, not a
created ref. Native build jobs verify checkout/package version/host, package and
extract the archive, then run --version, --help and docs list from the extracted
binary. Assembly uploads candidate-assets (three archives plus SHA256SUMS) for
30 days. Candidate mode skips the write-permission publish job. Omitting
candidate_ref uses real tag/publication mode and requires separate approval.

Keep the downloaded candidates and checksums outside Git. Final SHA, run links,
archive hashes and results are recorded in issue62/the preparation report rather
than making recursive metadata-only commits that change the chosen SHA. A later
rebuild can produce different archive bytes; never substitute it for qualified
assets without checking that new set. At the preparation stage, tags/publication,
unauthenticated v0.3.0 asset download, installed-binary updates and release
completion were later gates. Publication and public-byte verification are now
recorded below; installed-binary updates remain separately authorized work and
were not performed by this cleanup.

## v0.3.0 publication (2026-10-30)

[Shellboy v0.3.0](https://github.com/tya5/shellboy/releases/tag/v0.3.0) is public,
published at **2026-10-30T12:38:45Z**. Tag source is
`8fb885d843a39069aac80fa63708b5c70df0531c`. The
[retained release-body file](release-v0.3.0-draft.md) is an exact copy of the
published GitHub release body, retrieved with `gh release view v0.3.0 --json body`;
the old filename is retained for existing references.

### Public download verification

On 2026-10-30, anonymous HTTPS `curl --disable --fail --location` downloads
retrieved [SHA256SUMS](https://github.com/tya5/shellboy/releases/download/v0.3.0/SHA256SUMS)
and all three public archives, without GitHub credentials or curl configuration.
Every archive matches its entry in the downloaded manifest, and all three
archives extract successfully. These are **published archive hashes**, not the
earlier candidate hashes; rebuilt archives differ from the candidate artifacts.

| Public file | SHA-256 |
| --- | --- |
| `SHA256SUMS` | `c8a139f704027220fd51bc173e54aa0e2fbb67fd35e0f9b4eb3859714b447611` |
| `shellboy-v0.3.0-aarch64-apple-darwin.tar.gz` | `1e0010db3a34cd6c159e591d92ffac64062ce793f767972f0518346522d8f5d4` |
| `shellboy-v0.3.0-x86_64-pc-windows-msvc.zip` | `f708987b51106c347d9039cd8012daa5e26284f4f266c836131ac5c9f2c93046` |
| `shellboy-v0.3.0-x86_64-unknown-linux-gnu.tar.gz` | `d3ff9508b2b835f446b9d7285c9ff78f2eeb8fab292a04430ae4c8f04c0754d9` |

The executable extracted from the public macOS archive reports
`shellboy 0.3.0` on native macOS 26.3.1 arm64.
[Native public-byte smoke run 41058668366](https://github.com/tya5/shellboy/actions/runs/41058668366)
passes on all three OSes at isolated validation SHA
`fd8530ef95c31091b349c3442574a9f8056a0ac8`. The read-only manual workflow
anonymously downloads public `SHA256SUMS` and each native archive, verifies
independently pinned hashes, extracts it and runs its executable's `--version`.
It performs no build or publication, and its branch-only workflow is not merged
into main. Each native result is exactly `shellboy 0.3.0`:

| Runner observed | Public executable SHA-256 |
| --- | --- |
| Windows Server 2025 / AMD64 | `60053ea6f41524584d4786434bfb9eddca726b7ecc7e1984a8f61d55c763f94a` |
| Ubuntu 22.04 / x86_64 / glibc 2.35 | `a583930def92fe801da013d531a7d73008c38585f81569acff8c830a6bef15ac` |
| macOS 15.8.2 / arm64 | `2e9b1c76b6cb959852eaf2f7283051f186f6ca19acf7e4b2168f0b52e09372bb` |

Cleanup standard check (`sh scripts/check.sh`, native macOS arm64,
Rust1.99.1) passes: 1,658 passed / 0 failed / 32 ignored, layout88, Python6,
format and strict all-target Clippy. An earlier local check failed the existing
`tui_process::real_tui_accepts_text_renders_proxy_response_and_exits_cleanly`
repaint assertion for the index retry confirmation. Fresh validation-branch and
cleanup checks pass that test unchanged; the cause remains unresolved, not
claimed fixed or suppressed.

Earlier candidate native checks alone do not prove public bytes execute.
This public-byte smoke does not qualify physical terminals or real providers on
every OS, nor rerun the candidate's synthetic migration on every public binary.
Installed binaries and real user data are unchanged.

## Installer assets (#63; releases after v0.3.0)

Starting with the next release, assembly includes `install.sh` and `install.ps1`
as standalone Release assets alongside the three archives and `SHA256SUMS`.
The scripts in the repository are templates: assembly replaces their single
`__SHELLBOY_RELEASE_VERSION__` marker with the release tag, so both the latest
and version-specific asset URLs select matching archives, even after a later
release. `SHELLBOY_VERSION` explicitly overrides that default. Unprocessed repository
scripts require this variable; they do not resolve latest independently. Do not distribute
raw main URLs. Do not add assets to the already published v0.3.0 Release.

**Before publication:** Run **Release binaries** with `candidate_ref` set to the
exact candidate SHA and `release_tag` set to the proposed tag. Leave
`installer_checks` off. The candidate installer jobs test the unpublished
`candidate-assets` artifact: three archives, two version-bound scripts, and
`SHA256SUMS` covering all five. Candidate checks do not publish a release and
do not replace ordinary three-OS Rust CI. Publication never builds; it verifies
and uploads only the candidate named by the annotated tag.

Before creating the tag, verify the chosen candidate and exact-SHA source CI
with the same verifier used at publication. `GH_TOKEN` must have Actions and
Contents read access; `SUMS` is the SHA-256 digest of the `SHA256SUMS` file,
not an archive digest.

```sh
GITHUB_REPOSITORY=tya5/shellboy GH_TOKEN="$(gh auth token)" \
  python3 scripts/release_candidate.py verify --sha "$SHA" --tag "$TAG" --run "$RUN" --sums "$SUMS"
```

Use the verified result to put exactly one of each line in the annotated tag
message, substituting the run ID and the lowercase digest:

```text
Candidate-Run: <run id>
Candidate-Sums: <SHA-256 of SHA256SUMS>
```

Both a tag push and manual publication of an existing tag read its annotated
object, verify the assembly proof and all four installer reports for the named
manifest digest, and check the tag ref again before the first release write.
A tag push also checks that its event commit matches the annotated object's
commit; manual publication resolves the existing tag. An installer rerun may
add a missing report to the same candidate run. Reports for different bytes
do not qualify. If the checked assets expire, use a new version and candidate.
Do not move or reuse a pushed tag.

**After publication:** Run **Release binaries** with `installer_checks=true`
and `release_tag` set to the published tag under test (for example, `v0.18.0`).
Leave `candidate_ref` empty. Use a release that includes the standalone installer
assets. The workflow verifies the published scripts and archives against
`SHA256SUMS`, installs into temporary `SHELLBOY_INSTALL_DIR` directories, and
checks the installed binaries with `--version` on GitHub-hosted macOS ARM64,
Linux x64, Windows PowerShell 5.1, and PowerShell 7. This mode does not build,
tag, or publish; it does not start an owner or qualify a real-device upgrade.
Review the run results before recording evidence.

### Installer validation (2026-10-30)

[Manual branch run 41060210585](https://github.com/tya5/shellboy/actions/runs/41060210585)
at script/workflow SHA `64a5302` passes all four jobs: macOS 15 ARM64,
Ubuntu 22.04 x64 (`sh`/dash), Windows PowerShell 5.1 and PowerShell 7.
Public v0.3.0 downloads were unauthenticated. Each job uses a temporary directory
with spaces in its path, installs fresh, replaces the binary, verifies
`shellboy 0.3.0` and identical backup bytes, tests an environment version override
against a differently bound script, and tests a bound script without an override.
Mock downloads verify that checksum mismatch leaves an existing binary unchanged
and creates no fresh destination; mock CPU detection verifies explicit rejection.
PATH/restart/database-backup guidance is asserted. Build, assembly and publish
jobs are skipped in this validation mode.

Native macOS ARM64 runs the same installer checks successfully. Local validation
also rejects invalid version strings and exercises the assembly Python with
synthetic archives: three archives, two version-bound scripts and a five-entry
`SHA256SUMS` are produced. This fixture is not a release build. Full standard
checks pass locally after rebase; Rust code is unchanged. All installed-binary
checks use `SHELLBOY_INSTALL_DIR`; the user's installed binary, profiles and real
data are untouched. Downloading installer assets through the advertised Release
URLs remains untested until the next release publishes those assets; v0.3.0 is
intentionally unchanged.

### Windows running-image replacement follow-up (#63)

[Manual branch run 41062404250](https://github.com/tya5/shellboy/actions/runs/41062404250)
at `c7b155e` passes Windows PowerShell 5.1 and PowerShell 7 (and both Unix jobs).
Windows now renames the old executable to its unique backup path, then renames
the staged binary into place; a failed final rename restores the backup. If
restoration itself fails, the error names the retained backup for manual repair.
The running process is not stopped or upgraded by this operation.

The regression test keeps the real public v0.3.0 executable running, blocked on
`message send --text-stdin` with stdin left open. This holds the Windows image
without starting an interactive owner, accessing a real database or contacting
a model. Replacement succeeds while that process remains live; the new binary
runs and the backup matches the original bytes. A second live-image check
removes the staged file to inject a final-rename failure, then verifies the
original binary is restored, runnable and byte-identical, no extra backup is
left, and the held process is still live. The fixture kills and reaps its own
processes before removing its temporary installation.


## Historical v0.4.0 preparation (#70 / D-012, superseded)

This is the retained pre-approval procedure, not current release status. It is
superseded by the [publication evidence](#v040-publication-2026-10-31-jst) below.

Authorized scope stops at issue70 step8: version/notes/README, synthetic upgrade,
exact-source native CI, candidate archives/installers/checksums and isolated
installation. No v0.4.0 tag, GitHub Release (including draft), publication or user
binary replacement is authorized. The #54 review fix must be in main before
selecting the candidate. Include #41 D2 only if already in main at the cut; do
not wait for or declare the whole redesign complete.

Run Release binaries manually with both release_tag=v0.4.0 and candidate_ref set
to an exact main SHA whose ordinary three-OS CI is green. Candidate mode retains
contents:read and skips the publish job. The candidate-installers matrix consumes
the assembled candidate-assets (three archives, two stamped scripts, SHA256SUMS)
on native macOS ARM64/Linux x64 and Windows PowerShell5.1/7. All five asset hashes
are checked; template markers/wrong stamps fail. Each actual installer runs with
SHELLBOY_VERSION removed and SHELLBOY_INSTALL_DIR set to a disposable path with
spaces, then replaces that installation, verifies backup bytes, and rejects a
corrupt archive without changing existing or creating fresh destination state.
Downloads are a strict local mirror of the intended release URLs: unpublished
v0.4.0 URLs cannot be qualified before approval/publication. No public v0.3.0
asset is changed, and no user install/profile/PATH/database is touched.

scripts/check-release-upgrade.py takes an independently verified public0.3.0
binary and an exact candidate binary. Owned Unix PTYs create completed/recovery/
queued model-sender conversations through real0.3.0 operations, plus synthetic
indexes/RAG. Stop that fixture owner, preserve committed WAL via SQLite backup,
then open the copy with the candidate. Expect schema14/unchanged migration ledger,
RAG3, readable conversation/sender/pending/usage and successful loopback exec.
All endpoints are local mocks. Preserve a stopped, checkpointed RAG file without
WAL sidecars via read-only immutable backup only after every writer is reaped;
never ignore an existing conversation WAL. No real user data is used.

Keep exact candidate SHA/run links, all six SHA-256 values and installer/upgrade
results in issue70 and outside-Git artifact evidence rather than changing the
qualified SHA recursively. The retained release-note draft is review text, not
a created GitHub Release. Stop at step8 for review and publication authorization.

## v0.4.0 publication (2026-10-31 JST)

[Shellboy v0.4.0](https://github.com/tya5/shellboy/releases/tag/v0.4.0) is public,
published at **2026-10-30T22:36:57Z** (2026-10-31 JST), following explicit user
approval recorded in issue #70. Annotated tag object
`05a718c2c1306f069b945b906ffa8a31d11a192c` targets exactly
`dae2ba1fcc46c635edf1b88973ad306dd80960d4`; the tag has not been moved.
That exact main SHA passed ordinary three-OS
[Rust checks 41115910158](https://github.com/tya5/shellboy/actions/runs/41115910158).
[Tag-triggered release run 41138064021](https://github.com/tya5/shellboy/actions/runs/41138064021)
built and smoke-tested all three native archives, assembled three archives,
`install.sh`, `install.ps1` and `SHA256SUMS`, and published them through the
workflow's write-permission job. The pre-created draft held the approved issue70
[revised body](https://github.com/tya5/shellboy/issues/70#issuecomment-6532218780)
so workflow publication preserved that text rather than generated notes.
The [retained body file](release-v0.4.0-draft.md) exactly matches the published
Release body; its old filename is kept for existing references.

### Public-byte verification

Anonymous `curl --disable --fail --location` downloads retrieved all six public
files, without GitHub credentials or curl configuration. All five assets match
the downloaded `SHA256SUMS`; all three archives extract, including ZIP integrity
checking. These are **published hashes**, not the earlier candidate archive
hashes: the release rebuild produced a new archive set.

| Public file | SHA-256 |
| --- | --- |
| `install.ps1` | `d455157f547f84a28aca5dce86a36402da0300e5e5e3c560b3b2fe5d7569894e` |
| `install.sh` | `2e276b412ed5994cd96ae252230d049df58ce547416323fc406c142cbf791422` |
| `SHA256SUMS` | `00d3240ee45fede7f6725925943e7efc83aee57b3f2853cf178e2c934ae872aa` |
| `shellboy-v0.4.0-aarch64-apple-darwin.tar.gz` | `5e37608162d526825d15af945e418a54cd7b09e4c6234c9c3f209c6f181dcb34` |
| `shellboy-v0.4.0-x86_64-pc-windows-msvc.zip` | `02ce9a8b47e38dd354f3f72f3162de181100a0adb2e7c5b80ee7bfa5b81b6c12` |
| `shellboy-v0.4.0-x86_64-unknown-linux-gnu.tar.gz` | `846bc435a1802d024eb881feb854f5b78bc48bec6f7e1e5b753998a4eaa76689` |

Both `releases/latest/download/install.sh` and `install.ps1` return the exact
v0.4.0 script bytes above, with the version marker replaced by `v0.4.0`.
On native macOS 26.3.1 arm64, the publicly downloaded executable reports
`shellboy 0.4.0` and hashes to
`286f9d1701aae742ea02f82afa5cdd99b36a5c44000ea49215b0f6972b49b19f`.
The public latest one-line command succeeds with `SHELLBOY_VERSION` removed and
`SHELLBOY_INSTALL_DIR` pointing to a disposable directory containing spaces;
a second invocation leaves one byte-identical backup and a runnable 0.4.0 binary.
These checks do not start an owner or access a user database or paid provider.

[Public-byte native run 41139816831](https://github.com/tya5/shellboy/actions/runs/41139816831)
succeeds on all three OSes, with both Windows PowerShell 5.1 and PowerShell 7,
at isolated validation SHA `b28fa7b0d1f8f55f83272bf502d510c49990db86`.
The read-only manual workflow anonymously downloads all six public files,
checks independently pinned hashes and the manifest, runs the extracted native
binary's `--version`, `--help` and `docs list`, compares both latest scripts, then
runs the actual public one-line installer twice in a temporary path with spaces.
It checks fresh/replacement installation and the byte-identical backup. Every
native version is `shellboy 0.4.0`; no build or publication is performed.
The validation-only workflow is not merged into main.

| Native environment / shell | Published executable SHA-256 |
| --- | --- |
| macOS-15.8.2-arm64-arm-64bit / sh | `286f9d1701aae742ea02f82afa5cdd99b36a5c44000ea49215b0f6972b49b19f` |
| Linux-6.8.0-1070-azure-x86_64-with-glibc2.35 / sh | `7b184bed2bdc4c54b6af422efa6f49e1de0f115bcaa057fbd7c6085380ed23dc` |
| Windows-2025Server-10.0.26100-SP0 / powershell | `c2a3860b205af1fc6d512b3bdac639b862547ba46671c5a19c5d8aff966bf44b` |
| Windows-2025Server-10.0.26100-SP0 / pwsh | `c2a3860b205af1fc6d512b3bdac639b862547ba46671c5a19c5d8aff966bf44b` |

No release/native-public validation job failed or required a rerun. The complete
pre-tag standard check also passes on native macOS arm64/Rust 1.99.1:
1,737 passed / 0 failed / 32 ignored, layout93, Python9, fmt and strict Clippy.
Publication checks do not rerun the synthetic upgrade on every OS or qualify
real providers or every physical terminal. Candidate synthetic-upgrade evidence
remains in issue #70. User installation is separately authorized after this
publication task; none of these public-byte tests touches that installation,
its running owner, its configuration or real data.


### Unreleased schema 15 readback indexes (#75)

The public v0.4.0 tag stays at schema 14; it is not rebuilt or replaced by this
change. At the time, main added only derived indexes via startup migration 15. For
those synthetic upgrade checks, `scripts/check-release-upgrade.py` defaulted to
`--expected-new-schema 15` and verified the unchanged old ledger prefix plus entry
15, rather than claiming no migration. Use `--expected-new-schema 14` only to
repeat the historical v0.4.0/schema14 qualification. This script change itself is
not a new release build or an executed public-binary upgrade qualification.

## v0.5.0 publication (2026-11-01)

The reviewer pushed annotated tag `v0.5.0` (message `Shellboy v0.5.0`) from a
scratch clone at main `02fda1555d239f3a671c57a4d8af879ee815129b`, whose
ordinary main CI passed. Tag-push [release run 41270992277](https://github.com/tya5/shellboy/actions/runs/41270992277)
passed all three OS builds, assembly and publication; the published release body
was replaced with [the draft notes](release-v0.5.0-draft.md).

[Candidate run 41269475088](https://github.com/tya5/shellboy/actions/runs/41269475088)
used `release_tag=v0.5.0` and `candidate_ref=02fda155`: three builds, assembly
and all four installer checks (macOS sh, Ubuntu sh, Windows PowerShell 5.1 and
7) passed; publication was skipped. Candidate attempt
[41269371120](https://github.com/tya5/shellboy/actions/runs/41269371120) failed
the tag/version assertion because the reviewer supplied `v0.4.0`.

Downloaded public `SHA256SUMS` has SHA-256
`aea7d859cac885293c082ae63c8aec387514c9bf9846e01ded8b81cdbc67b409`; all
five listed files verified. macOS and Linux executable bytes match the candidate
(abbreviated hashes `06a25d8c` and `66d31015`); Windows executables differ
(public `9a5f4457`, candidate `2d83a11d`). All three archive hashes differ.
The reviewer backed up data before replacing the installed binary with the
candidate. Public-asset installer checks and Linux/Windows upgrade checks were
not performed; workflow `installer_checks=true` applies to v0.3.0.

The macOS arm64 PTY upgrade results and their scope are recorded in
[acceptance](../validation/acceptance-history.md#v050-publication-validation).

## Historical v0.5.0 preparation (before publication)

The reviewer requested release preparation with push approval, using the
[v0.5.0 notes](release-v0.5.0-draft.md) and package version 0.5.0. Both required
fixes #101/#117 and the extended cut #120 stage1/#119/#121 are on exact main
`a3e00bed359172d331951831ebf7ea3b8d769d65`; preparation rebases onto it without
conflicts. Notes match the integrated configuration source/guides, including
opaque extras and context_role=user for Claude via LiteLLM. Stage1 is internal
refactoring, not native Messages/opaque-block support. Its ordinary native3OS
[CI41266782750](https://github.com/tya5/shellboy/actions/runs/41266782750) attempt1 is green;
this does not qualify the preparation branch. The broader #41 and unmerged
#107-#109/#115 work are not declared complete. Guide version labels and the
description-generation requirement are
aligned with the adopted model-HTTP contract; received missing labels still
execute with command fallback and verbatim replay.

### Candidate validation plan (not results)

1. Fetch/rebase the preparation branch onto main after #101/#117 and the extended
   cut (#120 stage1/#119/#121) land.
   Run light local checks; push the branch and dispatch ordinary `ci.yml` for
   that exact SHA. The full standard check runs in CI, not locally. Require green
   native Linux/macOS/Windows checks before review/handoff and main integration.
   Historical local-check wording above describes previous releases, not this
   sandbox's current shared-build policy.
2. After integration, identify the exact main SHA with successful ordinary
   three-OS checks. The reviewer, not this preparation worker, dispatches:

   ```sh
   gh workflow run release.yml --repo tya5/shellboy --ref main \
     -f release_tag=v0.5.0 -f candidate_ref=EXACT_GREEN_MAIN_SHA
   ```

   Do not omit `candidate_ref`: empty selects publication mode. Candidate mode
   creates no tag or GitHub Release and keeps read-only contents permissions.
   Keep Rust CI and release-build run URLs distinct; release builds are not a
   substitute for ordinary exact-SHA Rust checks.
3. Require all three native builds, extracted-archive `--version` (`shellboy
   0.5.0`), `--help` and offline `docs list` smoke checks, assembled candidate
   assets and native installer checks. Check three archives, two version-stamped
   installers and the five-entry `SHA256SUMS`. Retain the checksum file's own
   SHA-256 too. Use disposable paths with spaces; test replacement/backup bytes
   and corrupt-archive rejection without changing existing or fresh destinations.
   Candidate URLs are local mirrors, not claims of public v0.5.0 availability.
4. Qualify a synthetic public-v0.4.0 to candidate upgrade with independently
   verified old bytes, a stopped owner and consistent SQLite backups preserving
   committed WAL. Expect conversation schema 14 -> 17, the unchanged ledger
   prefix followed by 15 `0015_readback_indexes`, 16 `0016_thread_observation`,
   17 `0017_thread_parent`, and standalone RAG 3. Check integrity/foreign keys,
   saved originals/senders/pending work/usage, search, mock exec and clean stop.
   Use loopback mocks and temporary stores only, never user data or paid APIs.
   At the time, `check-release-upgrade.py` defaulted to public v0.4.0 and schema17. The
   public v0.4.0 tag (`dae2ba1f`) is schema14, not16. In addition to that actual
   release path, run `--start-schema 16` to apply only production derived-index
   migrations15/16 to a stopped synthetic copy before candidate startup. This
   distinguishes public14 -> 17 from synthetic16 -> 17; never relabel the staged
   fixture as an unmodified public schema16 store. Both runs must pass:

   ```sh
   python3 scripts/check-release-upgrade.py --old VERIFIED_PUBLIC_040_BINARY \
     --old-version 0.4.0 --expected-new-schema 17 \
     --new EXACT_CANDIDATE_BINARY --root NEW_EMPTY_PATH_14
   python3 scripts/check-release-upgrade.py --old VERIFIED_PUBLIC_040_BINARY \
     --old-version 0.4.0 --expected-new-schema 17 \
     --new EXACT_CANDIDATE_BINARY --root NEW_EMPTY_PATH_16 --start-schema 16
   ```

   The helper checks the exact unchanged ledger prefix plus required suffix,
   `thread_parent(parent_thread_id,id)`, SQLite integrity/foreign keys, saved
   original rows/relationships/lineage, sender identity and completed usage.
   Synthetic recovery/pending sender work, standalone RAG3/search and new mock
   exec/clean stop remain required. SQL unit tests are not a binary-upgrade pass.
5. Record exact SHA, CI/candidate run URLs, six hashes, installer and upgrade
   results outside the qualified tree so evidence updates do not recursively
   invalidate it. Retain failed attempts/reruns separately. Publication/tagging,
   public-byte verification and installed-binary replacement remain separate
   reviewer/user-controlled steps; this worker does not perform them.

At preparation time, no final release-artifact build, installer or public v0.5.0
download check had run. Private macOS binary source0c9535fe passed both
public14 -> 17 and synthetic16 -> 17 PTY upgrades; exact hashes, preservation counts and failure history are
in [acceptance](../validation/acceptance-history.md#private-macos-synthetic-upgrade-qualification).
Rerun against the exact final candidate after preparation/main integration; the
private pre-#117 build does not qualify final release bytes. Build, release, tag
and install still require separate explicit permission. The unmodified workflow
supplies candidate mode; no publication permission/workflow change is needed.

## v0.7.1 synthetic upgrade check

For the v0.7.1 candidate, `check-release-upgrade.py` defaults to the independently
verified public v0.7.0 binary (schema 24), expected candidate version 0.7.1, and
target schema 25. This verifies migration 25's `history_tool_group_attempt`
index. Supply an empty, nonexistent fixture path:

```sh
python3 scripts/check-release-upgrade.py --old VERIFIED_PUBLIC_070_BINARY \
  --new EXACT_V071_CANDIDATE_BINARY --root NEW_EMPTY_PATH
```

The script checks the original migration ledger plus entry 25, the new attempt
lookup index and earlier preserved indexes, saved records, integrity, pending
work, synthetic search, RAG and mock exec. `public_schema`, `schema_before`, and
`synthetic_schema_staging` distinguish a real public start from a staged copy.
Historical public versions remain selectable explicitly; only synthetic, owned
fixtures and loopback mock endpoints are used.

## v0.7.0 publication (2026-11-03)

The reviewer published annotated tag `v0.7.0` at main
`abe16a341dd42e9ef27b5bfa970d6b60f7a7270c`, whose ordinary three-OS Rust checks
([run 41604406955](https://github.com/tya5/shellboy/actions/runs/41604406955))
passed. The GitHub Release was published at **2026-11-03T09:03:20Z** by tag-push
[release run 41607818833](https://github.com/tya5/shellboy/actions/runs/41607818833).
The release body is [the v0.7.0 notes](release-v0.7.0-draft.md).

[Candidate run 41606289933](https://github.com/tya5/shellboy/actions/runs/41606289933)
was a separate validation run and created no tag or Release.

The synthetic upgrade check from the public v0.6.1 binary to the candidate passed
(`scripts/check-release-upgrade.py`, `--old-version 0.6.1 --expected-version 0.7.0
--expected-new-schema 24`): conversation schema 24, and standalone RAG schema 4
after `rag init`. An earlier candidate built before the RAG schema correction
failed this check at `rag search` with `schema_unsupported`, because the RAG store
moved from schema 3 to 4 in `f41aa775` and only `rag init` migrates it. The notes
and script were corrected before publication.

Anonymous downloads retrieved all six public files without GitHub credentials,
and every file listed in the downloaded `SHA256SUMS` verified. Full hashes are
not recorded here. Native installer and public-byte upgrade checks beyond this
are not claimed.

## v0.7.2 synthetic upgrade check

For the v0.7.2 candidate, `scripts/check-release-upgrade.py` defaults to the
independently verified public v0.7.1 binary (conversation schema 25), expected
candidate version 0.7.2 and target schema 27. It checks the preserved ledger
and the migration 26 reply and migration 27 recovery indexes. Use only owned
synthetic fixtures and a new empty fixture path; the helper does not access the
live owner database. Exact-candidate binary upgrade and release artifact checks
remain separate gates.

## v0.8.0 synthetic upgrade check

The candidate checker defaults to public v0.7.2, conversation schema 27,
expected v0.8.0 and target schema 27. Use an owned disposable fixture and
previously nonexistent output directory; an exact-binary upgrade check is still
a separate release gate. No migration was added since v0.7.2.

## v0.8.1 synthetic upgrade check

The candidate checker defaults to public v0.8.0 (schema 27), expected v0.8.1 and target schema 28. Migration `0028_tool_group_recovery_candidates` adds recovery candidate markers. Run the owner-controlled upgrade check separately on an owned disposable fixture; CI alone is not that check.

## Next-release synthetic upgrade check (schema 31)

The checker defaults to public v0.9.0 (schema 31) and target schema 34 (migration `0034_thread_tags` adds the empty `thread_tag` table with its `(tag, thread_id)` index and the partial `threads_cwd_updated` index; no existing row changes). Target schema 33 (migration `0033_index_int8_scale` adds the nullable `index_space.int8_scale` column and makes logical index bytes follow the element size; existing spaces stay float32). Target schema 32 (migration `0032_thread_archive` adds the nullable `thread.archived_at` column and two partial list indexes; existing rows stay unarchived). Older public versions remain selectable with `--old-version`. Earlier text: the checker defaulted to public v0.8.3 (schema 29) and target schema 31; the expected version defaults to the Cargo.toml package version. Migration `0030_thread_auto_compact_at` adds one nullable integer column to `thread`, and `0031_thread_summary_parameters` adds two (`segment_chars`, `reduce_rounds`); existing rows stay NULL. Run it on an owned disposable fixture; CI alone is not that check.


## Feature evidence matrix

For each release, list each user-facing feature with issue, landed implementation SHA and the exact `docs/validation/acceptance.md` section, then record separately whether design, implementation, three-OS CI and real-provider validation are established. Give the relevant CI run ID and distinguish skipped or reused jobs from actual execution; mark missing evidence and pending landing explicitly rather than inferring success.
