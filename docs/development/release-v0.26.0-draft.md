# Shellboy Core v0.26.0 release draft

Held: notes only. This draft does not authorize CI, landing, a version bump,
release builds, a tag, or publication. It describes changes since the published
[v0.25.0 tag][previous], through Core main [`3878710`][source]. Pending items
below are not part of that source cut.

## 日本語

### 外部エージェントを使う（#612、#618、#620）

設定した外部エージェントに、スレッドのターンを一つずつ任せられます。スレッドと
履歴、返信の管理は引き続き Core が行います。外部エージェントだけを使う場合は、
モデル API 接続や `default_model` は不要です。失敗時には、サインインが必要、
モデルや推論設定が拒否された、エージェントが終了した、といった理由が分かります。
エージェントの生の出力はエラー理由として表示しません。

### ターミナルの回答を表示し続ける（#607、#621）

受信中の回答が保存済みの回答に切り替わる際、一時的に表示が消える問題を修正しました。
クライアント向けの完了通知も、回答が履歴に保存された後に、そのノード ID を返します。

### ファイルを読み取る、子スレッドを数える（#609、#619）

`file read` で、稼働中のオーナーが読める通常ファイルを分割して取得できます。
スレッドを指定した相対パスは、そのスレッドの作業ディレクトリを基準にします。
ファイルの変更を検出した場合は、途中まで取得した内容を破棄してやり直してください。
`thread list --parent ID --count-only` は条件に合う直下の子スレッドの正確な件数を
返します。`--state running` で稼働中の子だけを数えられます。

### 古い設定を前提とした操作を防ぐ（#614）

保存済み設定を読み取ったクライアントは、設定変更、名前を指定した接続確認、
認証情報の削除で、読み取った設定ファイルのハッシュを指定できます。ファイルが
変わっていれば、操作を実行せずに拒否します。設定を読み直して確認してください。
これは設定ファイルの確認であり、認証情報の変更履歴を示すものではありません。

### その他の修正

- 子スレッドの復旧時に、古い動作状況をもとに親の会話を再取得しないよう修正しました（#617）。
- 自動要約の読み戻し、インデックスの一時停止解除、macOS のテスト分割を検証する仕組みを改善しました（#615、#616、#623）。

### 更新する前に

`shellboy shutdown --data-dir DIR` で旧オーナーを停止し、終了を確認してから、
データディレクトリ全体と、別の場所にある設定ファイルをバックアップしてください。
このソース時点のネイティブ IPC は **100 から 106** に変わります。オーナーと
ネイティブクライアントは一緒に更新してください。CLI 契約番号は **1** のままです。
データベースは **90 から 91** に更新され、エージェントのセッション情報を保存する
列が追加されます。更新後のデータを旧版で開かないでください。旧版に戻す場合は、
新オーナーを停止し、更新前のデータと設定を復元してください。

## English

### Use an external agent for a Thread (#612, #618, #620)

A configured external agent can handle one Turn at a time. Core still manages
Threads, history, and replies. An agent-only configuration no longer needs a
model API connection or `default_model`. When a delegated Turn fails, Core can
report that the agent needs sign-in, refused a model or effort selection, or
exited, without passing through the agent's raw output. See the [CLI guide][cli].

### Keep answers visible as they finish (#607, #621)

The terminal no longer briefly clears the answer when switching from streaming
text to the saved answer. Clients also receive the adopted-attempt event only
after the answer is saved, with the response-node IDs they can read back.

### Read files and count child Threads (#609, #619)

Use `file read` to retrieve a regular file in bounded pages, under the running
owner's existing filesystem permissions. A Thread-relative path uses that
Thread's saved working directory. If the file changes during transfer and Core
reports a conflict, discard the partial download and start again.
`thread list --parent ID --count-only` returns the exact number of matching
direct children without loading their rows. Add `--state running` to count only
running children.

### Refuse settings actions based on an older file (#614)

Clients can supply the saved configuration hash when editing settings, testing
a named connection, or clearing credentials. If the file has changed, Core
refuses before making the change or contacting the provider. Read the settings
again before retrying. The hash checks the file, not a separate credential
version.

### Other fixes

- Scoped Watch no longer uses stale activity to schedule an extra parent
  conversation read during child recovery (#617).
- Qualification checks improve coverage for automatic-summary readback and
  clearing an indexing pause, and rebalance the macOS test shards
  (#615, #616, #623).

### Upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it has
exited, and back up the entire data directory and any separately located
configuration. Update the owner and native clients together: the source cut
moves native IPC from **100 to 106**, and native clients require an exact match.
The independent CLI contract stays at **1**.

The owner database moves from **90 to 91**. [Migration 91][migration] adds a
column for the external agent's session information. Do not open the upgraded
data directory with an older Core. To roll back, stop the new owner and restore
the pre-upgrade data and configuration before starting the older build.

## Pending / 未収録

These issues have not landed in the source described here. Recheck main and
refresh the compatibility numbers before including any of them.

| Issue | English | 日本語 |
| --- | --- | --- |
| #622 | Keep the same answer row as it streams and is saved. | 受信中から保存後まで同じ回答行を使う。 |
| #624 | Record which model and effort the agent says it used. | エージェントが使用したと報告したモデルと推論設定を記録する。 |
| #625 | Let an agent connection check return an optional authentication label. | 接続確認でエージェントの任意の認証ラベルを返す。 |
| #627 | Keep reply reconciliation correct when an attachment is removed. | 添付を削除したときも回答表示と履歴の対応を保つ。 |
| #578 | Keep startup recovery work proportional to unfinished work. | 起動時の復旧処理を未完了の作業量に応じた範囲に抑える。 |

## Verification and publication checklist

- **Source only:** [`3878710`][source] is not an approved release commit. No
  release-candidate, hardware, install, upgrade, rollback, or archive evidence
  is claimed for v0.26.0. Record those results separately against the exact
  selected source and artifacts. When publishing, use the peeled stable tag
  and record the build run and archive hashes; do not relabel other builds.
- **License and notices:** Core is MIT and archives must include `LICENSE` and
  `THIRD-PARTY-NOTICES.html`. The lockfile and notice inputs are unchanged at
  this draft source cut versus v0.25.0; that is not artifact evidence. Generate
  fresh notices for the exact selected release's locked target graph with the
  [release notice script][notices] (checksum-pinned `cargo-about` 0.9.3,
  frozen scan). Verify SPDX license grants and package/source attribution,
  including both pinned AWS-LC license-file checksums and the combined
  `aws-lc-sys` notice. Check the generated notice is in each release archive.
  No notice artifact was generated for this draft.

[previous]: https://github.com/tya5/shellboy/releases/tag/v0.25.0
[source]: https://github.com/tya5/shellboy/commit/387871038391bb36cfe849e1d7a35219b38706ae
[cli]: https://github.com/tya5/shellboy/blob/387871038391bb36cfe849e1d7a35219b38706ae/docs/guides/cli-reference.md
[migration]: https://github.com/tya5/shellboy/blob/387871038391bb36cfe849e1d7a35219b38706ae/migrations/0091_thread_backend_session.sql
[notices]: https://github.com/tya5/shellboy/blob/387871038391bb36cfe849e1d7a35219b38706ae/scripts/generate-third-party-notices.sh
