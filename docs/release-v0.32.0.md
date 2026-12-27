# Shellboy Core v0.32.0

Changes since the v0.31.0 tag. This release makes pending replies, recovery waits and first use clearer in the terminal, and changes the contracts a native client or an agent handler relies on (see "Contracts that change").

## 日本語

### 気づく変更

- ターミナルの **返信待ち** に、自分宛ての質問に加えて、ほかのスレッドや名前付きの宛先への未回答の依頼も並びます。`/replies` で宛先、時刻、依頼文の抜粋を確認できます。届いている自分宛ての依頼なら Enter で返信に進み、ほかの宛先なら **依頼の状態** を開きます。
- 入力できる状態になると、ターミナルに **入力できます** と表示されます。設定の案内は、起動する場面と再起動する場面を分けて示します。インストーラーの案内も、初回の設定と更新の手順を分けました。
- Core が自動で再試行しているときは、そのことを表示し、二重に課金される可能性があれば警告します。
- 復旧待ちのランは、中断を要求していなければ、Core が停止や異常終了をしても、受け付け済みの入力と待機状態を保ちます。利用上限の解除時刻が Core の停止中に過ぎていた場合は、対象のランを自動再試行が有効なら起動時に 1 回だけ再試行します。
- 一時停止中の検索インデックスを再開する前に、再開され得る処理と課金の可能性を確認できます。CLI では `index retry` の前に `index preview` を実行してください。
- 残してある検索インデックスに戻すときは、`index shrink --revert --dry-run` で再登録の方針を確認し、`index shrink --revert --requeue VALUE` で指定します。課金が発生する可能性があるのは `automatic` だけです。
- スレッドの削除が拒否されても、定義が無効になっている場合があります。報告がない、一部しか載っていない、または結果が不明な場合は、`schedule list` と `service list` で現在の状態を確認してください。
- 送信の計画後に添付の選択条件が変わった場合、Core は何も反映せずに拒否することがあります。下書きは残るので、確認して送り直せます。
- 保存した閲覧位置が現在の履歴にない会話も、現在の履歴内に表示位置を移して開きます。
- `thread get` で、直近に終わった試行が報告したモデル ID・表示名・effort を、設定とは別に確認できます。
- 外部エージェントが再試行して完了したターンの終了メッセージとして、以前の試行のメッセージを示すことがなくなりました。

### 変わる契約

- **ネイティブ IPC は 136 から 142 になります。** 版は完全一致で、違う版の要求は `protocol_mismatch` で拒否されます。オーナー、CLI、エージェントのハンドラー、ネイティブクライアントは一緒に更新してください。
  - 137・138: `thread.get` に、直近に終わった試行が報告した選択 `last_reported_selection` を追加（137 は公開していない途中の形）。
  - 139: 停止中のオーナーと、`serve` で起動していないオーナーが、拒否の理由を区別して返す。
  - 140: 削除を拒否した際に無効にした定義の報告を追加（返らない場合あり）。
  - 141: インデックスの復元方針と一時停止中の再開プレビュー。
  - 142: 自動再試行の二重課金の可能性と理由を報告。
- **CLI 契約は 2 のままです。** ただし、`index shrink --revert` で実際に戻すときは `--requeue VALUE` が必要になりました。
- **設定項目と既定値は変わりません。**
- **オーナー DB スキーマは 105 から 106 になります。** 起動時に移行します。更新前に記録された「インデックスを戻す」操作は、更新後の再登録への同意とは扱いません。

### 更新する前に

`shellboy shutdown --data-dir DIR` で旧オーナーを停止し、終了を確認してから、データディレクトリ全体と別の場所にある設定をバックアップしてください。`serve` のないオーナーは、そのプロセスを終了してください。移行後のデータベースは旧版では使えません。旧版に戻すときは、更新前のバックアップを復元してください。

## English

### What you will notice

- **Pending replies** in the terminal lists open requests to other Threads and named recipients as well as questions for you. `/replies` shows the recipient, time and an excerpt of the request. Enter starts a reply to a request that has reached you, and opens **Request status** for another recipient.
- The terminal says **Ready for input** when you can start typing. Setup guidance says when to start and when to restart Shellboy, and the installers separate first-time setup from an upgrade.
- When Core retries automatically, the terminal says so, and warns if the retry could be charged twice.
- A Run waiting for recovery keeps its accepted input and its wait when Core stops or crashes, unless an interruption was requested. If a usage-limit reset passed while Core was stopped, an eligible Run is retried once at startup if automatic retry is enabled.
- Before a paused search index resumes, you can see the work that may resume and whether it may be charged. From the CLI, run `index preview` before `index retry`.
- To switch back to a retained search index, review the requeue policy with `index shrink --revert --dry-run` and pass it with `index shrink --revert --requeue VALUE`. Only `automatic` can incur charges.
- A refused Thread deletion may already have disabled definitions. If the report is missing or truncated, or the outcome is uncertain, check `schedule list` and `service list` for the current state.
- If attachment selection changed after a send was planned, Core can refuse it without applying anything. The draft stays, so you can check it and send again.
- A conversation whose saved reading position is no longer in its history opens at a position in the current history.
- `thread get` shows the model ID, display name, and effort the latest finished attempt reported, separately from the configured ones.
- A Turn completed by an external agent retry no longer shows an earlier attempt's message as its end message.

### Contracts that change

- **Native IPC moves from 136 to 142.** Versions must match exactly; another version is refused with `protocol_mismatch`. Update the owner, the CLI, agent handlers and native clients together.
  - 137, 138: `thread.get` gains `last_reported_selection`, what the latest finished attempt reported (137 was an unreleased intermediate form).
  - 139: Refusal reasons for a stopping owner or one without a serve loop.
  - 140: Optional report of definitions disabled before a Thread deletion was refused.
  - 141: Reviewed index revert policy and paused-resume preview.
  - 142: Automatic retry reports possible duplicate charges and the retry reason.
- **The CLI contract stays at 2.** An actual `index shrink --revert` now needs `--requeue VALUE`.
- **Configuration keys and defaults are unchanged.**
- **The owner database schema moves from 105 to 106**, migrated at startup. An index revert recorded before the upgrade does not count as consent to requeue after it.

### Before you upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it has exited, and back up the whole data directory and any configuration kept elsewhere. For an owner without a serve loop, close its process instead. The old version cannot use a migrated database; to go back, restore the backup made before the upgrade.
