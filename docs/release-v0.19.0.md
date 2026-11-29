# Shellboy Core v0.19.0

This commit is the v0.19.0 release candidate, based on Core `main` at `a5db41badee7ef7c14894dbf819aaabb9c1a9d91`. It has not been tagged.

## Terminal UI

- **Keep native views within their cache budgets (#476):** Popup layouts and rendered rows share the native layout budget. Reopening a view can reuse retained layout work; open views keep the rows they need, and inactive Watch rows no longer occupy the visible working set.
- **Keep shell input in the CLI (#494):** The Operations catalogue no longer offers Shell Input or Shell EOF. `shell write` and `shell eof` still work for executions started with stdin open.

## Interface changes

- **Use the cursor for the kind of wait you are doing (#421):** `events wait` uses `--change-cursor`; `wait` uses `--settlement-cursor` for Thread settlement. The old `--after` flags are rejected. Shell output conditions still use the byte `cursor` returned by `shell read`.
- **Read grouped usage with fewer pages (#484):** If `usage.get` groups model attempts and no `limit` is supplied, each bounded scan returns as many groups as fit in the response frame. Follow `next_cursor`; a group can recur on later pages. Sum `cache.paired_input_tokens` and `cache.paired_cached_tokens` as exact decimal integers before computing a combined cache ratio. Shell exit grouping keeps its old default limit.
- **Combine Awaiting with other Thread filters (#489):** `thread list` can combine Awaiting with search, tags, and working directory. Creation order works with discovery filters and is required for Awaiting. Follow `next_cursor` even if a page is sparse, and restart older Awaiting lists without their old cursor.
- **Inspect what actually holds a message (#495):** A briefly busy owner registry no longer produces an `unknown` hold on its own. If the evidence still does not identify a blocker, `unknown` remains possible.
- **Find all query terms within a guide section (#496):** `shellboy docs search` matches every term in any order within one section, ignoring case and keeping quoted phrases intact. Queries are limited to 16 terms and 4,096 bytes. An empty result distinguishes a complete search from content that could not be searched.
- **Discover named recipients with pending asks (#497):** `shellboy message recipients` lists names in name order with a pending count that is exact through 16 and reported as at least 17 above that. Use `--limit` and follow `next_cursor` with `--cursor`. For one recipient’s asks, use `shellboy message list --awaiting --to NAME`. Thread recipients are not included.

## Guides and reliability

- **Read the owner lifecycle and verification evidence separately (#463):** The guides explain the owner handshake, shutdown, and deletion rules. The v0.18.0 readiness record separates the published build and partial real-host swap from unverified real-terminal work.
- **Simplify raw-output retention and local endpoint handling (#481):** Raw-output deletion markers now live on shell executions, avoiding the old full marker scan at startup. Service endpoint availability follows the running shell execution; a natural reap and a requested stop remain distinct. Docs failures keep their typed reasons, and the Docs design records the adopted source model.
- **Run formatting and linting before starting the OS matrix (#485):** One quality job runs formatting and strict Clippy first. The Linux, Windows, and macOS test matrix starts only after it passes.
- **Test installers for the requested published version (#491):** Installer-only jobs take an explicit release tag, verify that release's scripts and archives against its published checksums, and run the installed binaries without rebuilding or publishing. The recorded v0.18.0 results do not qualify this draft.
- **Keep current status separate from historical records (#492):** The development status page reports current facts, with older evidence in the history ledger.
- **Check visible behavior rather than implementation counts (#493, #494):** Tests check that a selected header and an open browser observe changes independently, and that catalogue navigation works without assuming a fixed number of entries.

## Upgrade notes

- **Backup and compatibility:** Back up the full data directory before starting a new owner. Upgrade owner clients together; use `shellboy shutdown --data-dir DIR` to stop the owner. The owner applies database migration 79 automatically. It moves saved raw-output deletion markers to their shell execution rows.
- **IPC and schema:** IPC protocol 61 and owner database schema 79, up from 58 and 78 in v0.18.0. [Protocol 59](design/protocol-versions/59.md) changes grouped usage pages and adds paired cache sums. [Protocol 60](design/protocol-versions/60.md) separates wait cursor families and enables filtered Thread lists in creation order. Protocol 61 adds `message.recipients`. Regenerate typed clients with `shellboy protocol schema` from the release you use. Use the same owner's cursors and check its `Welcome` rather than replaying work against a replacement owner.

| Surface | Before | After |
| --- | --- | --- |
| Change observations | `events wait --after`; IPC request `after`, result `cursor` | `events wait --change-cursor`; IPC request and result `change_cursor` |
| Thread settlement | `wait --after`; IPC request `after`, result `cursor` | `wait --settlement-cursor`; IPC request and result `settlement_cursor` |
| Shell output | Byte cursor in a `shell_output` condition | Unchanged; shell-only waits no longer echo a byte cursor at the top level |
| Awaiting Thread lists | Limited filter combinations; Thread-ID cursor | Awaiting combines with search, tags, and directory in creation order; restart old cursors |

## Verification

The readiness table records the status of this candidate. [Run 46266910652](https://github.com/tya5/shellboy/actions/runs/46266910652) passed on Linux, Windows and both macOS shards at the base `a5db41badee7ef7c14894dbf819aaabb9c1a9d91`, not on this candidate. Previous releases' install and real-host evidence does not carry forward.

| Check | Status | Where | Command or method | Result | Date (UTC) |
| --- | --- | --- | --- | --- | --- |
| Source candidate SHA | Identified, untagged | `task/core-release-v0.19.0-notes` | Resolve the commit containing this release preparation | This commit; IPC 61, schema 79. | 2026-11-29 |
| Hosted CI: Linux | Pending | GitHub-hosted Ubuntu | `Rust checks` on the exact candidate | No candidate result recorded. | - |
| Hosted CI: Windows | Pending | GitHub-hosted Windows | `Rust checks` on the exact candidate | No candidate result recorded. | - |
| Hosted CI: macOS | Pending | GitHub-hosted macOS (both shards) | `Rust checks` on the exact candidate | No candidate result recorded. | - |
| Real-host swap (clone, then real data) | Not verified | Real host | Verify archive, trial on a clone, then check backup, upgrade and recovery. | Not run for v0.19.0. | - |
| Installed binary: macOS | Not verified | Real macOS host | Verify the published archive and run `--version`, `serve`, `status`, and `thread list`. | Not run for v0.19.0. | - |
| Installed or packaged binary: Linux and Windows | Not verified | Hosted runners and physical devices | Verify and install the requested release, then check `--version`. Record real-device installs separately. | Not run for v0.19.0. | - |
| Live provider | Not verified | Upgraded owner on a real host | Record the outcome of a live request. | Not run for v0.19.0. | - |
| Real terminal: macOS | Not verified | Interactive macOS terminal | Attach, quit, close, and reopen; check owner continuity and restored draft/view. | Not run. | - |
| Real terminal: Linux | Not verified | Interactive Linux terminal | Attach, quit, close, and reopen; check owner continuity and restored draft/view. | Not run. | - |
| Real terminal: Windows | Not verified | Interactive Windows terminal | Attach, quit, close, and reopen; check owner continuity and restored draft/view. | Not run. | - |
| Physical device checklist | Not verified | Real devices | Record device, OS, terminal, and exact candidate SHA; check connection, input, scrolling, and selection. | Not run; synthetic checks do not count. | - |

## 日本語

### ターミナルUI

- **表示をキャッシュの上限内に維持 (#476):** ポップアップのレイアウトと描画済みの行は共通の容量上限を使います。表示中に必要な行は保持し、非表示の Watch の行は表示中の領域を占有しません。
- **シェルへの入力はCLIから (#494):** 操作一覧からシェル入力とEOFのフォームを削除しました。標準入力を開いた実行には `shell write` と `shell eof` を引き続き使えます。

### インターフェースの変更

- **待機の種類ごとにカーソルを指定 (#421):** `events wait` は `--change-cursor`、Threadの完了を待つ `wait` は `--settlement-cursor` を使います。旧 `--after` は使えません。シェル出力条件は引き続き `shell read` のバイト位置 `cursor` を使います。
- **使用量の集計を少ないページで取得 (#484):** `usage.get` のモデル試行の集計で `limit` を省略すると、各走査範囲で応答に収まるグループを返します。`next_cursor` をたどり、同じグループが再び現れる場合は、その加算可能な値を合計してください。キャッシュ比率は `cache.paired_input_tokens` と `cache.paired_cached_tokens` をそれぞれ正確な整数として合計してから計算します。
- **返信待ちと他のThreadフィルターを併用 (#489):** 検索、タグ、作業ディレクトリを組み合わせられます。返信待ちは作成順です。以前の返信待ちのカーソルは使わず、先頭から読み直してください。
- **入力を止めている理由を確認 (#495):** オーナーが一時的に参照処理中であることだけを理由に `unknown` を返さなくなりました。理由を特定できない場合は引き続き `unknown` です。
- **ガイドの同一セクション内で全検索語に一致 (#496):** `shellboy docs search` は語順や大文字・小文字に関係なく、同じセクション内で全検索語に一致します。引用符で囲んだ語句はひとまとまりとして扱います。上限は16語、4,096バイトです。一致なしと、検索できなかった内容がある場合を区別します。
- **返信待ちの名前付き宛先を確認 (#497):** `shellboy message recipients` は宛先を名前順に表示します。返信待ちの件数は16件まで正確に表示し、それを超えると17件以上と表示します。`--limit` で上限を指定し、`next_cursor` を `--cursor` に渡して次のページを取得できます。個別の宛先への依頼は `shellboy message list --awaiting --to NAME` で確認できます。Thread 宛ては含まれません。

### ガイドと信頼性

- **オーナー運用の説明と検証記録 (#463, #492):** 接続、終了、削除の説明を修正し、現状と過去の記録を分離しました。v0.18.0 の実機確認は一部のみです。
- **出力の保存管理とサービスの状態を整理 (#481):** 生出力の削除目印を対応する実行に保存します。サービス接続先は実行状態に従います。Docsの失敗理由を型で保持し、採用済みのソース設計も記録しました。
- **CIとインストーラー検証 (#485, #491):** フォーマットとClippyが通ってからOS別テストを開始します。インストーラー検証では指定タグの公開済みファイルを照合して使い、再ビルドや公開はしません。
- **画面で確認できる動作を検証 (#493, #494):** 独立した画面での変更反映や操作一覧の移動を、内部の読み取り回数や項目数に依存せず確かめます。

### アップグレード

データディレクトリ全体をバックアップし、オーナーと接続クライアントを同時に更新してください。このリリース候補はIPC 61（`message.recipients` を追加）、データベースのスキーマ79です。新しいリリースの `shellboy protocol schema` を使ってクライアントの型を再生成してください。

Linux、Windows、macOS のホスト CI は基準コミットで通過しています。このリリース候補自体の結果は未記録です。v0.19.0 の実機更新、インストール、プロバイダー、各OSの実端末、物理デバイスは未検証です。
