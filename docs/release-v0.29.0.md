# Shellboy Core v0.29.0

Changes since the [v0.28.0 tag][previous], through Core main [`0d509ba`][source].

## 日本語

### 外部エージェントのスレッド

- エージェントのターン実行中に届いたメッセージは、そのターンには割り当てず保留します。ターンが終わると、保留したメッセージを送信順に次の 1 つのターンへまとめて渡します。
- エージェントが自分のバックグラウンド作業をきっかけにターンを開始できます。作業が残っている間は Run を継続します。このターンは失敗しても復旧待ちにはならず、失敗として終わります。
- スレッドはエージェント自身のセッションを保存して次のターンで継続します。保存済みのセッションを使えない場合は新しいセッションを開始し、スレッドの履歴を読むよう促す引き継ぎの一文を渡します。`shellboy thread set --thread THREAD_ID --agent-session-reset` で、履歴を消さずに保存済みのセッションの参照だけを消せます。セッションの再開に失敗した場合は、`session_resume_failed` として失敗を示し、別のセッションに切り替えません。
- エージェントに渡す指示文は Core が 1 つの文字列として組み立てます。順序はモデルへの入力と同じで、Core の前置き、追加レイヤー、プロジェクトの `AGENTS.md`、コンポーネントのレイヤー、必要に応じて引き継ぎの一文です。
- ターンの失敗理由として、入力を受け付けられない、出力トークン上限または 1 ターンのリクエスト上限での停止、エージェントによる続行の拒否、エラーコード付きのエラーを `run get` で区別できます。分類されない失敗は従来どおり汎用メッセージです。
- エージェントのシェルに渡す実行権限は、ターンの終了ではなくエージェントのプロセスの終了・退役・Core の再起動まで有効です。ターンの間は書き込みも受け付け、ターンとターンの間は読み取りだけを受け付けます。拒否する場合は理由を返します。
- 待機中のエージェントプロセスを退役させるかどうかは、そのプロセス自身が起動時に申告したセッション再開の可否で判断します。Core の起動後に接続テストを行う必要はありません。
- ターン中の返答テキストは、ターンの終了を待たずに履歴の位置とともに通知されます。ツール呼び出しの行には、説明と引数の抜粋（どちらも最大 80 文字）が付きます。以前に保存したターンにも付きます。
- 新しいセッションの開始後に同じターンを再試行しても、Core 自身の通知がエージェントへの入力として再送されなくなりました。使用量の `input_tokens` は、キャッシュの読み取りと作成を含む入力の合計です。

### 起動と保存

- インデックスの起動時の復旧中でも IPC と検索を受け付けます。`index status` は復旧中と復旧失敗を示します。
- 正常に終了しなかった後の通常の起動では、データベース全体ではなく、直前に変更した範囲だけを検査します。範囲の情報が不明な場合、更新や VACUUM の途中で止まった場合、破損の兆候がある場合は、従来どおり全体を検査します。`storage check` は `integrity_check` を使います。
- SQLite のディスク不足・ビジー・ロック・中断は、その操作だけの失敗として扱い、Core は動作を続けます。原因を解消したら、同じ操作 ID で再送してください。読み取りの失敗でスケジュールが消えることはありません。書き込みの結果が保存できなかった場合や、トランザクションの後始末に失敗した場合は、従来どおり Core が停止します。

### CLI と実行時の変更

- `layer update` に `--registration R` を指定できます。指定したレイヤーが置き換えや削除をされていた場合は、上書きせずに競合として失敗します。`layer remove` でも、登録が一致しない削除は `unchanged` ではなく競合になります。
- 受理したすべての呼び出しは、必ず結果を返します。呼び出し元が切断した場合、待機中や実行中の読み取りは中断され、作業枠を解放します。
- `serve` は、Unix で SIGTERM・SIGINT・SIGHUP を受けると後始末を始めます。後始末の完了前に 2 回目の明示的な停止（SIGTERM または SIGINT）を受けると、`stopped` 行を出さずに終了コード 1 で終了します。Windows では Ctrl+C と Ctrl+Break で後始末を始めます。`shutdown` の応答は停止要求の受理を表し、後始末の完了を表すものではありません。
- 下書きの管理対象の添付ファイルは、パスではなく ID で指定できます。送信時に Core が対象スレッドのファイルを解決します。
- `attachment list --cursor` の続きは、履歴が変わっても無効になりません。
- スレッドの作業フォルダーが変わると、スレッドの詳細の改訂番号が進みます。

### ネイティブ IPC

`events.wait` にスレッドを指定すると、成果物と添付ファイルの確定済みの追加・更新・削除を受け取れます。基準となる状態は、上限付きの `outputs.window` で取得します。継続性を失った場合は、表示を保ったまま `outputs.window` を 1 回読み直してください。リクエストの `operation_id` は最大 1,024 バイトです。

### エージェントガイド

返答の Markdown とファイルリンクの表示、文書を画像としてレビューする手順、成果物と添付ファイルの探し方、外部エージェントで長い単発コマンドを単発スケジュールとして実行する方法を追加しました。

### 更新する前に

`shellboy shutdown --data-dir DIR` で旧オーナーを停止し、終了を確認してから、データディレクトリ全体と別の場所にある設定をバックアップしてください。ネイティブ IPC は **123 から 131**、オーナー DB スキーマは **102 から 105** に変わります。オーナーと CLI は一緒に更新し、ネイティブクライアントは IPC **131** 対応のビルドにそろえてください。CLI 契約は **1** のままです。ダウングレードには更新前のバックアップを使用してください。

## English

### External agent Threads

- A message that arrives while an agent's Turn is open is held instead of being assigned to that Turn. When the Turn ends, the held messages go to one next Turn in send order.
- An agent can start a Turn for its own background work. Core keeps the Run live while the agent reports pending work. Such a Turn settles as failed rather than waiting for recovery.
- A Thread saves the agent's own session and continues it on the next Turn. When the saved session cannot be used, a new session starts with a handoff line that points the agent at the Thread's History. `shellboy thread set --thread THREAD_ID --agent-session-reset` clears the saved session reference without deleting History. A failed session resume shows as `session_resume_failed` and does not switch to another session.
- Core renders the agent's instructions as one string, in model input order: the Core preamble, extra layers, the project `AGENTS.md`, component layers, then the optional handoff line.
- `run get` can show that a failed Turn's input could not be accepted, that the agent stopped at its output token limit or its per-Turn request limit, that it refused to continue, or that it returned an error code. Unclassified failures keep the generic message.
- The execution credential in an agent's shell lasts for the life of the agent process: it is revoked on process exit, slot retirement, handler loss or owner restart, not at Turn end. During a Turn it can write; between Turns only reads are admitted. Each refusal names its cause.
- Whether an idle agent process retires is decided by the session-resume capability that process declared at startup, without a connection test after the owner starts.
- Reply text in an agent Turn is announced with its History placement while the Turn runs, not only after it ends. Tool call items carry a description and an argument excerpt, each up to 80 characters, including for Turns saved earlier.
- Retrying a Turn after a fresh agent session no longer grants Core's own History notice to the agent as input. Usage `input_tokens` is total input, including cache reads and cache creation.

### Startup and storage

- IPC and search start while index startup recovery runs. `index status` reports recovery as running or failed.
- Ordinary startup after an unclean stop verifies the recently modified units instead of scanning the whole database. Unknown recovery metadata, an interrupted upgrade or VACUUM, and corruption evidence still use the full scan. `storage check` uses `integrity_check`.
- A SQLite disk-full, busy, locked or interrupted failure fails only that operation, and Core keeps running. After fixing the cause, resend with the same operation ID. A failed read no longer removes a schedule. If a write's outcome could not be saved or transaction cleanup failed, Core still stops.

### CLI and runtime changes

- `layer update` accepts `--registration R`. If the layer was replaced or removed meanwhile, the command fails with a conflict instead of overwriting it. A `layer remove` whose registration matches nothing is now a conflict rather than `unchanged`.
- Every accepted call settles. When the caller disconnects, its queued or started reads are interrupted and release their work slot.
- On Unix, `serve` starts cleanup on SIGTERM, SIGINT or SIGHUP. A second explicit stop (SIGTERM or SIGINT) before cleanup completes forces exit 1 without a `stopped` line. On Windows, Ctrl+C and Ctrl+Break start cleanup. The `shutdown` reply acknowledges the request, not completed cleanup.
- Managed draft attachments can be named by ID instead of by path; Core resolves the file for the target Thread at submit.
- An `attachment list --cursor` continuation stays valid across History changes.
- A Thread's detail revision advances when its working folder changes.

### Native IPC

`events.wait` can carry committed artifact and attachment upserts and removals for selected Threads. Read the baseline with the bounded `outputs.window`. When coverage is lost, keep the current view and read one `outputs.window` again. A request `operation_id` is limited to 1,024 bytes.

### Agent Guide

New sections cover how replies display Markdown and file links, reviewing a document as images, discovering artifacts and attachments, and running a long one-shot command from an external agent as a one-shot schedule.

### Upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it exited, and back up the entire data directory and any separately located configuration. Native IPC moves from **123 to 131** and owner DB schema from **102 to 105**. Update the owner and CLI together and use native clients built for IPC **131**. The CLI contract remains **1**. To downgrade, restore the pre-upgrade backup rather than opening the upgraded database with the old binary.

## Verification / 検証

[Hosted checks][checks] passed on the source cut: quality including release dependency license generation, the native shards on Ubuntu, Windows, and macOS, and macOS database observation. This does not qualify a different release commit. Release archives must contain `LICENSE` and `THIRD-PARTY-NOTICES.html`; generate notices from the locked release checkout.

ソース時点の[ホスト検証][checks]では、依存ライセンスの生成を含む品質チェック、Ubuntu・Windows・macOS の各シャード、macOS の DB 観測が通過しました。別のリリースコミットにはこの結果を流用できません。配布アーカイブには `LICENSE` と、ロック済みのリリースソースから生成した `THIRD-PARTY-NOTICES.html` を同梱します。

[previous]: https://github.com/tya5/shellboy/tree/v0.28.0
[source]: https://github.com/tya5/shellboy/tree/0d509bac7eb5e07b07e45cab204ce1a44bd68af7
[checks]: https://github.com/tya5/shellboy/actions/runs/50412956940
