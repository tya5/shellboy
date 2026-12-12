# Shellboy Core v0.27.0

Changes since the [v0.26.0 tag][previous], through Core main [`127a173`][source].
These notes cover Core only. Earlier changes carried over from the Unreleased
notes are listed separately and are not new in v0.27.0.

## 日本語

### スレッド一覧の行を変更通知から更新する（#638）

Core のネイティブ IPC で `events.thread_summary` を公開するオーナーは、
コミット時点で待機中の対象 `events.wait` に、完全な `ThreadSummary` を
`changes[].summary` として返すことがあります。1 件あたりの符号化サイズは
最大 4 KiB です。同じオーナーと対象範囲で、ID 指定の `thread.list` が返す
`change_cursor` から観測が継続している場合は、取得済みの行全体を置き換えられます。
スナップショットは再送されません。省略された場合は、削除ではなく再取得のヒントとして
扱います。
`has_children` は含まれますが、子スレッドの件数や履歴本文は別途取得します。

### ガイドとリリースノート（#636、#639）

エージェントガイドに変更通知と再取得の条件を追加し、ユーザーガイドの更新手順を
Core に合わせました。公開ノートの本文はタグが指すコミットの `docs/release-vX.Y.Z.md`
を使い、ビルドの来歴を追記します。本文がない、空である、または `Held:` により保留
されている場合は公開しません。

### 更新する前に

`shellboy shutdown --data-dir DIR` で旧オーナーを停止し、終了を確認してから、データ
ディレクトリ全体と別の場所にある設定をバックアップしてください。ネイティブ IPC は
**110 から 111** に変わります。オーナーと CLI を一緒に更新し、接続するクライアントは
IPC **111** に対応するビルドにそろえてください。CLI 契約は **1**、オーナー DB の
スキーマは **92** のままです。

## English

### Replace a loaded Thread row from a change notification (#638)

A Core owner advertising `events.thread_summary` can attach a complete
`ThreadSummary` as `changes[].summary` to an eligible native `events.wait`
that was pending at commit. Each encoded image is capped at 4 KiB. A consumer
can replace an already loaded row when it has uninterrupted coverage from an
exact-ID `thread.list` read's `change_cursor` in the same owner and scope.
Images are not replayed, and omission is a hint to reread, not evidence of
deletion. The row includes `has_children`; numeric child totals and History
bodies still require their own reads.

### Guides and tagged release notes (#636, #639)

The agent guide explains change notifications and when to reread; the user
guide aligns upgrade instructions with Core. Publication takes the authored
notes from `docs/release-vX.Y.Z.md` in the tagged commit and appends build
provenance. Missing, blank, or `Held:` notes block publication.

### Upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it exited,
and back up the entire data directory and any separately located configuration.
Native IPC moves from **110 to 111**. Update the owner and CLI together, and pair
native clients with builds that use IPC **111**. CLI contract **1** and owner DB
schema **92** are unchanged.

## Earlier changes recorded here / 以前の変更の補足

The following behavior was already present at v0.26.0. The entries are moved
from the Unreleased queue here so they are not presented as new in v0.27.0.
以下は v0.26.0 ですでに提供されていた変更であり、v0.27.0 の新機能ではありません。

### Headless startup identity (#556)

`serve` emits a flushed `starting` JSON line after acquiring the owner lock,
before publishing startup progress. Its instance ID matches the progress
record and the later `ready` line. Lock refusal emits no `starting` line.
Wait for `ready` before issuing requests. That startup change did not change IPC.

### Conversation retries (#315)

Conversations now retry strictly recognized untyped Responses SSE errors with
code 429 or 500-599 received before `[DONE]`, even after partial output, using the
existing retry budget and backoff. Partial output is kept for inspection but is
not replayed, unfinished tool calls are not executed, and upstream charges can
be duplicated. The conversation-only SSE exception does not apply to summaries.

**Configuration change:** Remove `response_retry_partial` from every connection
before upgrading. Both `true` and `false` are now rejected as unknown keys, with
no alias. Otherwise eligible conversation and summary failures no longer stop
solely because output was received. `response_max_retries = 0` still disables
automatic retries for the connection.

### Terminal held input and saved failure reasons (#311)

The TUI queue shows the owner's typed hold (#423) as the reason for held
input and no longer shows a "deliver now" mark, which Core removed. A recovery
event whose saved failure reason is longer than its 256-character excerpt
points at the F6 source node, whose original holds the full reason, instead of
promising the full reason in F6 itself.

TUI の保留中入力の理由は、所有プロセスの型付き保留情報（#423）で表示し、Core で
廃止した「すぐ渡す」表示はなくなりました。復旧イベントの保存済み失敗理由が
256 文字の抜粋より長い場合は、F6 で全文を示すとは表示せず、全文を持つ F6 の
失敗原文ノードを案内します。

### Terminal saved notices and preview (#311)

The TUI now takes tool notices from newly observed saved results, rather than a
private feed. A bounded history read may not include every call in a group, so
the TUI no longer reports a group-wide cancellation count from that feed.
Asynchronous errors that were never saved no longer appear as transient TUI
notices (#431). Typed operation refusals and saved recovery remain visible.
The provisional answer clears when saved history advances or the Turn settles;
saved answers and received responses remain available in history. A live answer
can appear before the first saved read and is reconciled when saved state arrives.

TUI のツール通知は、非公開の通知経路ではなく、新たに確認した保存済み結果に
基づきます。上限付きの履歴取得ではグループ内の全呼出しを取得できるとは限らない
ため、旧通知経路によるグループ全体の取消件数は表示しません。保存されなかった
非同期エラーは一時通知に表示しません（#431）。型付きの操作拒否と保存済みの
復旧情報は引き続き表示します。保存済み履歴が進むか Turn が終了すると暫定回答を
消去します。保存済みの回答と受信内容は履歴で引き続き確認できます。最初の履歴取得
より前に届いた暫定回答も表示し、保存済み履歴を取得した時点で照合します。

### Terminal client cutover checklist (#311)

- Live previews show answer text only; saved reasoning stays available. Receive
  age is measured by the owner, including provider keepalives. A preview gap
  clears provisional text and timing; a later partial answer does not imply
  a complete prefix. A superseded history window does not change the preview.
- Recovery bells use newly saved transitions, including on other Threads.
  Opening the client or recovering from an event gap does not replay old bells.
- The DB/GC activity footer and private Help diagnostics are removed. The TUI
  cache contribution to `status --memory` is reported as unknown. Slow-job
  diagnostics remain on the owner.
- Submission reads the saved draft for the exact source revision. If the submit
  acknowledgement is lost, the TUI uses the exact operation ID to reconcile the
  saved receipt, including submissions outside the visible draft page. It does
  not resend the draft. Revisit submission keeps its source binding.

- ライブプレビューには回答本文のみを表示します。保存済みの推論は引き続き
  確認できます。受信からの経過時間にはプロバイダーのキープアライブも反映します。
  イベントに欠落がある場合は暫定本文と受信表示を消去し、後続の断片を完全な回答の
  先頭として扱いません。無効になった履歴ウィンドウはプレビューを変更しません。
- 復旧ベルは、他のスレッドも含め、新たに保存された復旧への遷移に基づきます。
  起動時やイベントの欠落からの復帰時に、過去のベルを鳴らし直しません。
- DB/GC のフッター表示とヘルプの内部診断を削除しました。`status --memory`
  では TUI キャッシュの使用量は不明になります。遅い処理の診断はオーナー側に残ります。
- 送信時は対象リビジョンの保存済み下書きを取得します。応答を受け取れなかった場合は、
  操作 ID で保存済みの結果を照合し、一覧の表示範囲外の送信も確認します。下書きは
  再送しません。Revisit 送信は元の入力との対応を維持します。

### ヘッドレス起動の識別と会話の再試行（#556、#315）

`serve` はオーナーロックを取得すると、進捗に先立って `starting` の JSON 行を出力
します。インスタンス ID は進捗と後続の `ready` と同じです。ロックを取得できなかった
場合は `starting` を出力しません。要求を送る前に `ready` を待ってください。

会話では、`[DONE]` より前に受け取った型なし Responses SSE エラーのうち、429 または
500～599 と判定できるものを、部分出力後でも既存の上限と待機時間で再試行します。
部分出力は確認用に残し、再送や未完了のツール呼び出しの実行はしません。上流で料金が
重複する場合があります。この SSE の例外は要約には適用されません。更新前にすべての
接続設定から `response_retry_partial` を削除してください。値にかかわらず未知のキー
として拒否されます。対象となる会話や要約の失敗は、出力を受けたことだけを理由に停止
しません。`response_max_retries = 0` で接続の自動再試行を停止できます。

## Verification / 検証

The connection probe fixture now starts on a timer boundary (#635); this does
not change Core's retry behavior. See the [validation record][acceptance] for
source-cut and release-candidate evidence. Archives must include `LICENSE` and
`THIRD-PARTY-NOTICES.html`. The [notice generator][notices] uses the locked
release checkout.

接続確認のテストはタイマーの境界で開始するようにしました（#635）。Core の再試行の
動作は変わりません。検証状況は[検証記録][acceptance]を参照してください。配布用
アーカイブには `LICENSE` と、依存関係を固定したリリースソースから生成する
`THIRD-PARTY-NOTICES.html` を同梱します。

[previous]: https://github.com/tya5/shellboy/releases/tag/v0.26.0
[source]: https://github.com/tya5/shellboy/commit/127a17376ecb82e7d7b8e9f1024722f67a7138b8
[acceptance]: validation/acceptance.md#core-v0270-release-readiness
[notices]: https://github.com/tya5/shellboy/blob/127a17376ecb82e7d7b8e9f1024722f67a7138b8/scripts/generate-third-party-notices.sh
