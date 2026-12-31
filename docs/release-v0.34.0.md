# Shellboy Core v0.34.0

Changes since the v0.33.0 tag. This release shortens the way from installing to the first answer, keeps external agents quick to start in long conversations, and fixes searches of your own guides that stopped too early.

## English

### What you will notice

- `shellboy config init` now writes a file with ready-made connection blocks: OpenAI, Anthropic and OpenRouter with an API key, local model servers without one, and an agent handler you have already installed. Uncomment one block and fill in its placeholders. `shellboy config check` then reports a missing model ID or API key. For an agent handler it checks only the form of the settings; start Core and run `shellboy connection test --connection agent` to see whether the handler answers.
- While Core is running, you can also create a connection from the command line, with all its fields in one request: `shellboy config set --expected-hash HASH --set connections.new.base_url=https://x.example/v1 --set connections.new.api=responses`. `shellboy config get` gives the hash. If a required field is missing, the request is refused and the file stays as it was. To change single fields of a connection that is only in the file, you still have to adopt the file first with `shellboy config adopt --expected-hash HASH`, or replace the whole definition.
- If you set an API key after Core has started, the missing-key error now explains why Core cannot see it. It gives the command that shuts Core down so that you can start it again with the key, and the `credentials set` command that stores the key without a restart. `shellboy config check` tells you when Core is already running on the same data directory.
- When the install directory is not on your `PATH`, the installer prints the first setup commands with the full path, so you can run them as they are.
- `shellboy docs search` no longer gives up after a few dozen files in the folders you registered and answers as if nothing matched. One search now reads files up to 512 times. Whenever the answer has a `next_cursor`, repeat the same search with `--cursor` set to it to continue; if the search stopped before the page was full, `hint` says so.
- Starting a Turn with an external agent no longer takes longer as the conversation grows. Core reads only the new input for the agent, which keeps its own context. A very long conversation no longer prevents the agent's Turn from starting.
- Opening a conversation no longer reads the message records of every other Thread.
- `shellboy thread request --thread THREAD_ID --attempt ATTEMPT_ID` shows the input Core gave an external agent when that Turn started, without messages added later. Add `--body` to print it in full. If the Turn had attachments, `--body` prints no body and `unknown` names the parts that were not saved. Attempts an external agent made before this version cannot be shown.
- An external agent that starts on an imported conversation is now told that there is earlier History.
- If an agent's own request ends without an answer while the agent is following up on its background work, the agent now gets a Turn to deal with that result. After you stop the agent, or after Core restarts, the result waits for the agent's next Turn. Before, the result could be used up without the agent seeing it, and anyone waiting for that agent's own reply could be told that their request had been ignored. `shellboy message get --message MESSAGE_ID` shows the current state of a request.
- History now links a question to a person with its answer. `shellboy history read`, `list` and `window` show which question an answer belongs to and, for a question with choices or fields, whether it was answered or declined. This includes questions answered before the upgrade.
- The agent guide now tells agents to offer choices when a question has a fixed set of answers, so you can pick one instead of typing. It has an example to copy: `shellboy docs get --id shellboy/agent-guide --section ask-for-structured-answers`.

### Contracts that change

- **Native IPC moves from 147 to 148.** Update the owner, CLI, agent handlers, and native clients so their IPC versions match. A mismatch is refused with `protocol_mismatch`.
- In IPC 148, `provenance.message` in History can carry `reply_action` (`accept` or `decline`) on the answer to a typed question to a person. The question itself, an assistant row, now carries `expect_reply: true` and, for a typed question, `answer_schema`; its answer carries `reply_to`. Clients must accept this relation on assistant rows as well as user rows. The relation and its optional fields can be absent. `history export` is unchanged.
- For an external agent's attempt, `thread request --attempt` reports `form: "agent_input"`, and `--body` puts the input in `body.input`. When the Turn had attachments, `form` is `canonical` and there is no body.
- The file written by `config init` no longer selects a connection until you uncomment one. A script that edited the former `proxy` block must be changed. Existing configuration files are not touched.
- **The CLI contract stays at 2. Configuration keys and defaults are unchanged.**
- **The owner database schema stays at 108.** There is no migration from v0.33.0.

### Before you upgrade

Quit the TUI with `/quit`. If Core was started with `serve`, run `shutdown --data-dir "DIR"` with the old `shellboy` binary, using the full path to its data directory. `accepted` only acknowledges the request. Follow the [stop guide](https://github.com/tya5/shellboy/blob/v0.34.0/docs/guides/user-guide.md#stop-core-and-confirm-it-exited) to confirm Core has exited, then back up the entire data directory and any configuration stored elsewhere. Before running the old version again, restore the pre-upgrade backup.

## 日本語

### 気づく変更

- `shellboy config init` が作る設定ファイルに、接続先ごとの記入例が入りました。API キーを使う OpenAI・Anthropic・OpenRouter、キーの要らないローカルのモデルサーバー、インストール済みのエージェント用ハンドラーがあります。1つ選んでコメントを外し、値を埋めてください。モデル ID や API キーが足りなければ `shellboy config check` でわかります。エージェント用ハンドラーについて調べるのは設定の形式だけです。応答するかどうかは、Core を起動してから `shellboy connection test --connection agent` で確かめてください。
- Core の起動中は、接続をコマンドでも作れます。必要な項目を1回の `config set` にまとめて指定します。例: `shellboy config set --expected-hash HASH --set connections.new.base_url=https://x.example/v1 --set connections.new.api=responses`。`HASH` は `shellboy config get` で確認できます。必須の項目が足りなければ拒否され、ファイルは変わりません。ファイルにだけ書かれている接続の項目を個別に変えるには、これまでどおり、先に `shellboy config adopt --expected-hash HASH` で取り込むか、定義全体を置き換えてください。
- Core を起動した後で API キーを設定した場合、キーがないというエラーに、Core からそのキーが見えない理由が表示されます。Core を終了してキーのある端末から起動し直すためのコマンドと、再起動せずにキーを保存する `credentials set` のコマンドも示します。同じデータディレクトリで Core がすでに動いている場合は、`shellboy config check` がそのことを知らせます。
- インストール先が `PATH` にないとき、インストーラーは初期設定のコマンドをフルパスで表示します。そのまま実行できます。
- 登録したフォルダーを `shellboy docs search` で探すと、数十ファイルで打ち切られ、該当なしに見えることがありました。1回の検索でファイルを読む回数の上限を 512 回に広げました。結果に `next_cursor` があれば、その値を `--cursor` に指定して同じ検索を続けられます。表示件数に達する前に上限で止まったときは、`hint` でも知らせます。
- 会話が長くなっても、外部エージェントのターンの開始が遅くならなくなりました。文脈はエージェント自身が持っているため、Core は新しい入力だけを読みます。会話が長すぎてエージェントのターンを始められないこともなくなりました。
- 会話を開くときに、ほかのすべてのスレッドのメッセージ記録まで読むことがなくなりました。
- `shellboy thread request --thread THREAD_ID --attempt ATTEMPT_ID` で、ターンの開始時に外部エージェントへ渡した入力を確認できます。途中で加わったメッセージは含みません。`--body` を付けると全文を表示します。添付ファイルがあったターンでは全文は表示されず、保存されていない部分を `unknown` に示します。以前の版で外部エージェントが実行した分は表示できません。
- 取り込んだ会話で外部エージェントを使い始めると、それより前の履歴があることがエージェントに伝わるようになりました。
- エージェントがバックグラウンド作業の続きをしている間に、そのエージェントが出した依頼が回答なしで終わった場合、結果に対応するためのターンが始まるようになりました。エージェントを停止した後や Core を再起動した後は、次のターンで伝わります。以前は、エージェントが結果を見ないまま処理済みになり、そのエージェントの返信を待つ側に「無視された」と伝わることがありました。依頼の現在の状態は `shellboy message get --message MESSAGE_ID` で確認できます。
- 人への質問とその回答が、履歴の上で結び付くようになりました。`shellboy history read`・`list`・`window` で、どの質問への回答かを確認できます。選択肢や入力欄のある質問では、回答したのか辞退したのかもわかります。更新前に答えた質問も対象です。
- 答えの候補が決まっている質問は選択肢で尋ねるよう、エージェント向けガイドで案内するようになりました。文章を入力せずに選んで答えられます。そのまま使える例もあります。`shellboy docs get --id shellboy/agent-guide --section ask-for-structured-answers` で読めます。

### 変わる契約

- **ネイティブ IPC は 147 から 148 になります。** オーナー、CLI、エージェントのハンドラー、ネイティブクライアントは、IPC の版が一致するように更新してください。一致しないと `protocol_mismatch` で拒否されます。
- 148 では、回答の形式を指定して人に尋ねた質問の場合、その回答の履歴の `provenance.message` に `reply_action`（`accept` または `decline`）が付くことがあります。質問側はアシスタントの行で、`expect_reply: true` と、形式を指定した場合は `answer_schema` が付きます。回答側には `reply_to` が付きます。クライアントは、ユーザーの行だけでなくアシスタントの行でもこの関係を受け付けてください。この関係や任意の項目は省かれることがあります。`history export` は変わりません。
- 外部エージェントの実行では、`thread request --attempt` の `form` が `agent_input` になり、`--body` の入力は `body.input` に入ります。添付があったターンでは `form` は `canonical` で、本文は出ません。
- `config init` が作るファイルは、コメントを外すまでどの接続も選びません。以前の `proxy` の欄を書き換えていたスクリプトは修正が必要です。既存の設定ファイルは変更されません。
- **CLI 契約は 2 のままです。設定項目と既定値も変わりません。**
- **オーナー DB スキーマは 108 のままです。** v0.33.0 からの移行はありません。

### 更新する前に

TUI は `/quit` で閉じます。`serve` で起動した Core は、旧版の `shellboy` で `shutdown --data-dir "DIR"` を実行します。`DIR` には対象データディレクトリの絶対パスを指定してください。`accepted` は受付を示すだけです。[停止ガイド](https://github.com/tya5/shellboy/blob/v0.34.0/docs/guides/user-guide.ja.md#core-を停止して終了を確認する)に従って Core の終了を確認し、データディレクトリ全体と別の場所にある設定をバックアップしてください。旧版に戻す場合は、起動前に更新前のバックアップを復元してください。
