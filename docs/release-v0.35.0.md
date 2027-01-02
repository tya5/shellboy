# Shellboy Core v0.35.0

Changes since the v0.34.0 tag. This release lets clients show which calls an external agent is running, marks in History where an agent started a new session, and stops telling external agents to use a shell tool they do not have.

## English

### What you will notice

- `shellboy events wait --calls` lists the calls external agents are running now, each with its name, the time Core received it and, when its arguments have one, a short label. Before, a long command of an external agent appeared nowhere until it ended. The list is for display only: read History for what was saved. The TUI does not show it yet.
- History now names the point where an external agent started a new session. `shellboy history read`, `list` and `window` tell whether it was the first session of the conversation or a new one that does not hold what the agent knew before. This includes sessions started before the upgrade, except in imported copies. Some old records do not say which of the two it was.
- An external agent is no longer told to run commands with Shellboy's own shell tool, which it does not have. It still gets the rules for messages, schedules, guides and History, and your own instructions as before. An agent session that is already open keeps the text it started with; the new text comes with the next new session.
- `shellboy thread request --thread THREAD_ID` without `--attempt` now shows these instructions when the conversation uses an external agent, and no longer presents the next request as one to a model API.
- The README now leads in four steps from installing to the first answer, with an optional look around before you connect a model.
- The agent guide now explains how to find a conversation by name, what happens to a request when the work on it is stopped or cancelled, and that a layer of one conversation does not reach its children. The help of `shellboy thread list --query` says what it matches: one unbroken piece of the ID, title and working directory, not separate words.

### Contracts that change

- **Native IPC moves from 148 to 150.** Update the owner, CLI, agent handlers, and native clients so their IPC versions match. A mismatch is refused with `protocol_mismatch`. IPC 149 was never released on its own.
- `events.wait` takes `include_calls`, which is off by default. The reply then carries `open_calls`, the complete list for the Threads you asked about; replace the list you show each time. It is absent while `more` is true. `open_calls_incomplete` means that a Thread did not fit, and `omitted` counts calls left out of a listed Thread. A change of the list alone returns `status: "text"`. A call that leaves the list is not necessarily saved. A label can hold part of a command and can be seen before the call is saved, even if that save then fails.
- `provenance.notification` in History can be `{"kind":"agent_session_started_fresh","start":"fresh"}`, or with `"start":"handoff"`; `start` can be absent. With `items`, `history.window` returns an empty `items` list for such a row instead of one `unavailable` item. A client that does not know the kind can skip the row.
- The guides now give the right rule for live text; the replies themselves are unchanged. One attempt can write several replies. Match each entry of `attempt_ends` by Thread, `attempt_id` and, when present, `reply_id`. In a wait reply, only a matching `not_adopted` proves that a reply was not saved.
- This concerns only agent handlers that track background work through the task events of the Agent Client Protocol (ACP). The documented rule for ended `shell` and `monitor` tasks has changed: keep an ended task until the agent reports `idle` with no prompt or cycle open, then report that nothing is pending if no other task is left. Other handlers keep reporting as they do now. Core itself does not change here.
- **The CLI contract stays at 2. Configuration keys and defaults are unchanged.**
- **The owner database schema stays at 108.** There is no migration from v0.34.0.

### Before you upgrade

Stopping Core ends the work in progress, and the new version does not resume it. Let important work finish first.

- Running answers, their commands and the background work of external agents are stopped. What was already saved stays in History. To go on, send a new message in that conversation, and check first what an interrupted command had already done.
- Work that is waiting for you to retry it stays as it is. Retry it after the upgrade.
- Messages that had not been taken up yet stay saved. They go in when that conversation is resumed; if nothing is running there, your next message resumes it.
- A question to you stays open. A request to an agent whose work is stopped ends as `ignored`, unless that agent was itself waiting for an answer.
- Schedules and enabled services stay. When Core starts again, the services start, and a schedule whose time passed meanwhile runs once.

Before you stop anything, open the [stop guide](https://github.com/tya5/shellboy/blob/v0.35.0/docs/guides/user-guide.md#stop-core-and-confirm-it-exited) and follow it in order, with the old `shellboy` binary. It has you note which process is Core before you send `shutdown`; you need that to confirm afterwards that Core has exited. Quitting the TUI alone does not stop Core, and `accepted` only acknowledges the request. Once Core has exited, back up the entire data directory and any configuration stored elsewhere. Before running the old version again, restore the pre-upgrade backup.

## 日本語

### 気づく変更

- `shellboy events wait --calls` で、外部エージェントが今実行している呼び出しを一覧できるようになりました。それぞれに名前と Core が受け取った時刻が付き、引数に説明やコマンドがあれば短い見出しも付きます。以前は、外部エージェントの長いコマンドは終わるまでどこにも出ませんでした。この一覧は表示用です。保存された内容は履歴で確認してください。TUI にはまだ表示されません。
- 外部エージェントが新しいセッションを始めた箇所が、履歴でわかるようになりました。`shellboy history read`・`list`・`window` で、その会話の最初のセッションか、それまでの内容を知らない新しいセッションかを確認できます。更新前に始まったセッションも対象ですが、取り込んだ会話の記録は対象外です。古い記録では、どちらなのかわからないことがあります。
- 外部エージェントに、使えない Shellboy のシェルツールでコマンドを実行するよう伝えることがなくなりました。メッセージ、スケジュール、ガイド、履歴の使い方と、あなたが書いた指示は、これまでどおり伝わります。すでに開いているエージェントのセッションは、開始時の文面のままです。新しい文面は、次に新しいセッションが始まるときから使われます。
- 外部エージェントを使う会話で `shellboy thread request --thread THREAD_ID` を `--attempt` なしで実行すると、この指示が表示されます。次の依頼を、モデル API へのリクエストとして表示することはなくなりました。
- README を、インストールから最初の回答までの4つの手順に書き直しました。モデルを接続する前に画面を見てみる手順もあります（省略できます）。
- エージェント向けガイドに、会話を名前で探す方法、依頼先の作業を止めたり依頼を取り消したりしたときの扱い、ある会話の指示レイヤーが子の会話には適用されないことを加えました。`shellboy thread list --query` のヘルプには、何と照合するかを書きました。ID・タイトル・作業ディレクトリに含まれるひと続きの文字列を探し、単語ごとには探しません。

### 変わる契約

- **ネイティブ IPC は 148 から 150 になります。** オーナー、CLI、エージェントのハンドラー、ネイティブクライアントは、IPC の版が一致するように更新してください。一致しないと `protocol_mismatch` で拒否されます。IPC 149 だけの公開版はありません。
- `events.wait` に `include_calls` が加わりました。既定では無効です。指定すると、応答の `open_calls` に、対象のスレッドの完全な一覧が入ります。受け取るたびに、表示中の一覧を置き換えてください。`more` が true の間は付きません。`open_calls_incomplete` は入りきらなかったスレッドがあることを、`omitted` はそのスレッドで省いた呼び出しの数を示します。一覧だけが変わったときは `status: "text"` が返ります。一覧から消えた呼び出しが保存されたとは限りません。見出しにはコマンドの一部が含まれることがあり、呼び出しが保存される前や、保存に失敗した場合にも見えます。
- 履歴の `provenance.notification` に `{"kind":"agent_session_started_fresh","start":"fresh"}` が入ることがあります。`start` は `handoff` の場合や、省かれる場合もあります。`history.window` で `items` を指定すると、この行の `items` は `unavailable` 1件ではなく空の一覧になります。この種類を知らないクライアントは、行を読み飛ばせます。
- 生成中の文章の扱いについて、ガイドの説明を正しました。応答そのものは変わりません。1回の実行で複数の返信が書かれることがあります。`attempt_ends` の各項目は、スレッドと `attempt_id`、あれば `reply_id` も使って対応付けてください。待機の応答で返信が保存されなかったと言い切れるのは、対応する `not_adopted` があるときだけです。
- Agent Client Protocol（ACP）のタスクイベントでバックグラウンド作業を追跡するハンドラーだけに関わる変更です。終わった `shell` と `monitor` のタスクについて、文書の規則が変わりました。プロンプトも実行中のサイクルもない状態でエージェントが `idle` を知らせるまで、終わったタスクを残してください。そのとき、ほかにタスクがなければ、残りなしと報告します。それ以外のハンドラーは、これまでどおりの報告で構いません。Core 自体の動作は変わりません。
- **CLI 契約は 2 のままです。設定項目と既定値も変わりません。**
- **オーナー DB スキーマは 108 のままです。** v0.34.0 からの移行はありません。

### 更新する前に

Core を止めると進行中の作業は終わり、新しい版でも自動では再開しません。大事な作業は、先に終わらせてください。

- 生成中の回答、そこから実行したコマンド、外部エージェントのバックグラウンド作業は止まります。保存済みの内容は履歴に残ります。続けるには、その会話で新しいメッセージを送ってください。その前に、途中で止まったコマンドがどこまで進んだかを確認してください。
- 再試行を待っている作業は、そのまま残ります。更新後に再試行してください。
- まだ取り込まれていないメッセージは、保存されたまま残り、その会話を再開するときに渡されます。その会話で何も動いていなければ、あなたが次に送るメッセージで再開します。
- あなたへの質問は、開いたまま残ります。作業が止まったエージェントへの依頼は `ignored` で終わります。ただし、そのエージェント自身が回答を待っていた場合は残ります。
- スケジュールと有効なサービスは残ります。Core を起動し直すとサービスが始まり、止まっている間に時刻を過ぎたスケジュールは1回だけ実行されます。

止める操作を始める前に[停止ガイド](https://github.com/tya5/shellboy/blob/v0.35.0/docs/guides/user-guide.ja.md#core-を停止して終了を確認する)を開き、旧版の `shellboy` で上から順に進めてください。`shutdown` を送る前に、Core のプロセスを控える手順があります。後で終了を確かめるために必要です。TUI を閉じるだけでは Core は止まりません。`accepted` は受付を示すだけです。Core の終了を確認したら、データディレクトリ全体と別の場所にある設定をバックアップしてください。旧版に戻す場合は、起動前に更新前のバックアップを復元してください。
