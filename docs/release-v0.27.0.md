# Shellboy Core v0.27.0

Changes since the [v0.26.0 tag][previous], through Core main [`127a173`][source].
These notes cover Core only.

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
[acceptance]: https://github.com/tya5/shellboy/blob/v0.27.0/docs/validation/acceptance.md#core-v0270-release-readiness
[notices]: https://github.com/tya5/shellboy/blob/127a17376ecb82e7d7b8e9f1024722f67a7138b8/scripts/generate-third-party-notices.sh
