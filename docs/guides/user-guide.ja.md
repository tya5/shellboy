# User Guide

[ガイド一覧](README.md) · [設定・導入](configuration.md) · [画面操作](tui.md) · [English](user-guide.md)

Shellboyは端末で会話し、モデルにshell作業を依頼するアプリです。TUI はデータディレクトリを管理する別の Core プロセスに接続し、必要なら起動します。外部の `shellboy` CLI も同じプロセスに接続します。TUI を閉じても Core は動き続けます。停止するには [Core を停止して終了を確認する](#core-を停止して終了を確認する) を参照してください。モデルと会話するには、互換性のある接続先とモデル ID を設定します。既定は Responses で、接続ごとに Chat Completions も選べます。API キーは接続先が求める場合にだけ設定します。ガイドは設定前でも `shellboy docs list` から閲覧でき、文書検索の `shellboy rag` も独立して使えます。

モデルへshell作業を任せる前に、[安全の考え方](#安全の考え方)を確認してください。

`usage get --group-by day|hour|thread` では、通常の `model_attempts` と分けて
要約（コンパクション）の使用量を表示し、両方を合わせたトークン合計も示します。
要約要求回数と、提供元が報告した入力・キャッシュ・cache creation・
出力トークンを確認できます。期間の所属は最初の要約要求時刻で決まります。
未記録の値はゼロではなく不明のままです。指定した期間から読み始めますが、結果が
複数ページになることがあります。`more` が `true` の間は `next_cursor` を使います。
更新後に古いカーソルが失効した場合は、カーソルなしで読み直してください。
これは使用量の記録で、費用の推定ではありません。


## 目的別ガイド

- **手持ちの資産を使う:** [スキル、MCP サーバー、チームの知識](#スキルmcp-サーバーチームの知識を持ち込む)。
- **会話を始める・開き直す:** [初回設定](configuration.md#first-setup-without-an-owner)、[Windows と PowerShell の設定](configuration.md#windows-shell-examples)、[最初の依頼を送る](#2-最初の依頼を送る)、[会話を切り替える](#3-会話を切り替える)。
- **メッセージを送る・返信を求める・委譲する:** [質問と返信](#質問と返信)、[返信待ち](#返信待ち)と[返信を待つ手順](delegation.md#waiting-for-replies)。
- **ファイルや過去の会話を使う:** [添付](attachments.md)、[Windows のシェル](shell.md#windows-shell-notes)、[キーワード検索と意味検索](rag.md)、[コンパクション](history-and-search.md#compaction-and-spill)。
- **復旧・更新する:** [エラーの種類と次の操作](recovery-and-storage.md#typed-failures-and-next-actions)、[作業が受け付けられたか確認](recovery-and-storage.md#distinguish-acceptance-from-completion)、[更新前のバックアップ](../../README.md#upgrading)。

- **手順を保存する・外部サービスを接続する:** [プロジェクトの手順](#プロジェクトの手順)、[外部サービスを会話に接続する手順](user-guide.md#connect-an-external-service-to-a-thread)。

## 更新

Core と、それに接続するクライアントやサービスは一緒に更新してください。
プロトコルのバージョンが異なると Core は接続を拒否し、両方のバージョンと
どちらが古いかを表示します。Core のプロトコルに対応したクライアントへ更新するか、
クライアントのプロトコルに対応した Core を使用してください。Core がクライアントに
同梱されている場合は、そのクライアントから更新してください。
`shellboy --version` で手元のビルドとプロトコル、`shellboy status` で起動中の
Core のビルドとプロトコルを確認できます。

## UI の表示言語と診断

履歴 GC の実行後は、F1 または `/help` の DB / GC 欄で、段階、走査数、
予算による中断と再開始の回数、経過時間、最後の cursor 確定からの時間、
予算超過で保持した node 数を確認できます。これはメモリ上の観測値であり、
完了時刻を保証するものではありません。

TUI の既定の表示言語は英語です。起動前に設定ファイルで指定します。
起動中の TUI に反映するには再起動してください。

```toml
[ui]
language = "ja" # 日本語。英語は "en"
```

指定できる値は `en` と `ja` だけです。起動時は設定 worker が表示言語を
読み込むまで英語で表示します。その後は起動中や起動失敗時の見出しに設定した
言語を使います。Core の起動診断に含まれる理由、パスのラベル、次に取るべき
操作の案内は英語で表示します。設定を読み込む前の端末接続エラーも英語です。

言語設定の対象は UI の見出し、説明、コマンド診断、アプリが生成した状態通知です。
会話本文、モデルやツールの文言、provider のエラー、パス、ID、コード、
コピーする原文、送信する添付は翻訳・書換えません。CLI の JSON の key/value、
protocol の状態、モデルに送る指示も変わりません。そのため provider や OS の
エラー原文が画面の言語と異なる場合があります。slash コマンド、ショートカット、
確認操作は両言語で同じです。言語を選ぶことが操作の実行許可になることはありません。

- **未知のコマンド / Unknown command**: `/help` を確認します。コマンド名は翻訳しません。
- **未受付 / Not accepted**: キューや受付条件の問題です。対象と保存済み入力の状態を
  確認してから再操作し、エラー文だけで受付・完了を判断しません。本文を保持したと
  通知された場合は、入力欄の本文を残しています。
- **再取得に失敗・以前の取得結果 / Refresh failed; previous captured result**:
  前回の観測値は現在の外部状態を保証しません。
  取得 UTC 時刻と最終要求時刻を確認し、表示された明示的な再取得・再確認を使います。
- **OSC52 のコピー要求**: 端末へコピー要求を送ったことと OS の clipboard 更新完了は別です。
  本文全体が12文字の場合、実際の表示は
  `OSC52: 本文全体のコピー要求を端末へ送りました（12文字・完了未確認）`、英語では
  `OSC52: completion unconfirmed for copying the complete body (12 characters). Request sent.` です。
  コピー範囲と原文は表示言語に依存しません。
- **強制終了 / Force quit**: 待機継続と強制終了は別の選択です。強制終了では未保存の
  データや未回収の所有プロセスが残る可能性があるため、再起動して中断作業を確認します。

一部の診断 field label と状態・revisit 表示には、共通 report の表記が残っています。
この typed UI projection は別途対応する範囲で、raw 値は変更しません。

外部観測 notice は記録された取得時点の事実を示します。表示言語のために描画中に
設定を読み直すこと、provider/OS を probe すること、確認を更新すること、要求を
自動で繰り返すことはありません。

## 会話と作業状態の読み方

| 通常画面で読む言葉 | 意味 | 詳細で対応する内部情報 |
|---|---|---|
| 会話 | 履歴・作業フォルダー・モデルをまとめた保存先 | Thread。親子の会話は履歴の系譜で、実行の所有関係とは別 |
| 依頼 | 送った本文。受付済みなら保存されている | message。accepted/held/appliedは回答の成否ではない |
| 処理中 | 準備、モデル応答、ツール実行や明示待機を進めている | Runは作業の寿命、Turnは次の回答までの処理単位。attemptは個々の通信 |
| 背景処理 | 回答後もshellの処理が続いている | 完了したTurnとliveなRunは両立する。会話切替でも処理は継続 |
| 復旧待ち | 理由を保存し、再試行・新指示・停止の判断を待っている | Turnのrecovery_wait。Runはliveのまま、時間経過だけでは再開しない |

会話を選ぶ操作、現在の作業を止める操作、過去の結果を詳しく読む操作を区別します。
「受付済み」は保存の成功、「回答完了」はTurnの完了で、背景処理を含む作業全体の完了とは限りません。
IDやreceiptは調査の詳細情報です。普段は状態と理由を読み、必要なときに詳細から取り出せます。

復旧待ちでは保存済みの依頼を送り直す前に、理由と対象Runを確認します。
原因を直して同じ処理を試すにはF8のRun再試行か `shellboy run retry --run RUN_ID`、
やめるにはCtrl+Cか `shellboy run stop --run RUN_ID` を使います。
TUI には保存された理由と使える操作が表示されます。`/models` で Thread のモデルを変更できますが、変更だけでは処理は再開しません。
新しい指示を入力して Enter を押すと、元の入力を再試行するのではなく、復旧待ちの同じ Turn を再開します。
停止・再起動後の終端Runをretryで復活させることはできません。
保存済み内容と未確認の副作用を確認する手順は [復旧ガイド](recovery-and-storage.md) にあります。

次の区切りを待つ保存済みの入力は、入力欄の上と `/queue` に表示されます。CLIや別の会話から届いた入力も対象です。通常の送信は区切りまで待ちます。前景シェルの待機は送信では解除されません。必要な場合は対象のシェルを個別に背景化します。Escは画面を閉じる操作や履歴から入力欄へ戻る操作を優先し、履歴を選択していない通常の会話画面ではTurnだけを中断します。Ctrl+CはRunと、その背景の作業も停止します。未反映の入力は `/queue` で確認したIDだけを取り消せます。保存した入力は `/restore list` と `/restore draft ID` から復元でき、編集中の新しい入力は保持します。上限と確認操作は [TUI controls](tui.md) を参照してください。

## 1. 作業フォルダーで起動する

初めて使うときは、会話の前に次の順で設定します（PowerShellでも同じです）。

```sh
shellboy config init
# 表示された config_path を開き、接続ブロックを1つ選んでコメントを外し、値を入力。
# api_key_env があれば指定された環境変数を設定し、キーは TOML に書かない。
shellboy config check
shellboy
```

環境変数を設定する代わりに、起動中の Core にkeyを保存させることもできます。
`printf %s "$KEY" | shellboy credentials set --connection NAME`で、設定ファイルと同じ
フォルダーの`credentials.toml`に平文で保存します（値のある環境変数が優先されます）。
`shellboy connection test --connection NAME`は接続先にモデル一覧を問い合わせ、応答の
有無を示します。[keyの保存と接続確認](configuration.md#store-a-key-and-check-a-connection)を参照してください。
`NAME` にはコメントを外した接続の名前を指定します。

既存の設定ファイルは上書きしません。独自の設定ファイルを使う場合は、`config init`、
`config check`、Core の起動に同じ`--config PATH`を指定してください。`connection test`や
`credentials set`など起動中の Core に対する操作では`--config`を省き、独自のデータ
ディレクトリを使っている場合は Core と同じ`--data-dir`を指定します。
`check`は Core なしで使え、モデル一覧だけを要求し、会話の要求は
送りません。`base_url`は`https://proxy.example/v1`のようなAPI rootまでで、
`.../v1/responses`までは書きません。[初回設定](configuration.md#first-setup-without-an-owner)
にOS別の場所、資格情報とkeyなしのローカル接続の例があります。起動済み Core には
設定は自動反映されません。[保存先と反映時期](#保存先と反映時期)を参照してください。


作業中の処理をまとめて見るにはTUIで`/status`、別の端末で`shellboy status`を使います。background shell、依頼の保留、モデル要求を保存済みIDから追跡できます。終了済みも見る場合は`/status all`又は`shellboy status --all`です。詳しくは[画面操作](tui.md#slash-commands)と[CLIの作業状態](cli-reference.md#common-syntax-and-connection)を参照してください。

まず[環境別の起動方法](configuration.md#starting-on-each-platform)で、端末・OS版binary・モデル用shellの組合せを選びます。[設定・導入](configuration.md) に従ってビルド・インストールと接続設定を行った後、ターミナルで次を実行します。例はBash/zsh用です。

```sh
command -v shellboy
shellboy --version
cd /path/to/project
shellboy
```

`/path/to/project`は実在する作業フォルダーへ置き換えます。短い名前がPATH上で見つからない場合は、インストール先のディレクトリを利用者のPATHへ追加するか、binaryを絶対パスで呼んでください。モデル用shellのCLI探索にはShellboyがPATHを自動設定します。接続先と資格情報の設定は [設定・導入](configuration.md) を参照してください。ソースcheckoutからのビルド手順は[開発環境](../development/setup.md)にもあります。

設定と保存先を明示する場合は次の形です。

```sh
shellboy --config /path/to/config.toml --data-dir /path/to/shellboy-data
```

引数なしの起動には対話端末が必要です。同じdata-dirでは Core を二重起動できません。別ターミナルからのサブコマンドは起動済み Core を使い、Core を自動起動しません。独立した環境が必要なら別のdata-dirを選びます。

### 保存先と反映時期

**誰が変えるか**で保存先を、**途中で変わると何が壊れるか**で反映時期を判断します。人や管理者の方針は原則TOML、コマンドで増える個別の記録はデータベースです。外部の入力は必要な境界で読み取り、Coreの設定としては管理しません。keyの値は資格情報ファイルか環境変数に置き、`config.toml`や会話データベースには書きません。キャッシュや索引は原本ではありません。

| 変更・確認したこと | 次に確認することと理由 |
|---|---|
| `config.toml`を手編集した | `config get`で保存値と Core が読み込んだ値を比較します。Core はファイルを監視せず、読み取りだけでは取り込みません。 |
| `config set`で変更した | `applied_to_running_owner`と`restart_required`を確認します。取り込まれても進行中の作業の入力は変わりません。TUIだけの設定ならTUIを開き直します。 |
| 名前を指定して接続をテストした | `connection test`は保存済みの接続定義を先に読みます。手編集の直後に成功しても、その定義を会話で使用中とは限りません。 |

反映時期は設定を使う側で決まります。会話では取り込み済みの接続定義を原則として次のRunから使い、準備済みTurnの再試行では捕捉済みの入力を使います。すべての設定の保存値・実効値・反映時期を一括で返す機能はまだありません。分類の全表と現在の例外は[状態ポリシー](../design/state-policy.md)を参照してください。

### Core を別の端末で起動する（任意）

Core は会話を保存し、モデル・コマンド・スケジュールを実行します。TUI はそのクライアントです。
別々に起動する場合は、両方で同じデータディレクトリを使います。接続にはプロトコルのバージョンが
完全に一致している必要があります。両方で同じ Shellboy ビルドを使うことをおすすめします。
TUI が Core を起動する場合に備え、独自の設定ファイルは両方に指定します。
接続しても稼働中の Core の設定は変わりません。

```sh
# 端末1: Core を起動したままにし、JSON の "event":"ready" を確認。
shellboy --data-dir /path/to/shellboy-data --config /path/to/config.toml serve
# 端末2: 作業フォルダーから TUI を接続。
shellboy --data-dir /path/to/shellboy-data --config /path/to/config.toml
```

TUI だけを起動した場合も、まず接続を試みます。接続可能な Core のエンドポイントがなく、
データディレクトリのロックが空いていれば、同じ実行ファイルで端末から独立した `serve` の起動を試みます。
ロックの確認は、Core のプロセスが存在しないことの確認ではありません。
バージョン不一致などで接続が拒否された場合は `serve` を起動しません。
明示的に起動した `serve` の端末を閉じることと、TUI の端末を閉じることは別です。

起動時にデータディレクトリのロックが使用中と表示された場合、最後に記録された Core の PID、コマンド、
Core のバージョン、起動時刻 (UTC) が表示されることがあります。Windows の
タスク マネージャーなどで、終了する前に対象のプロセスを確認してください。
記録された PID だけでは、プロセスの稼働や同一性は確認できません。保持者が
表示されない場合も二重起動は拒否されます。ロックファイルは削除しないでください。

サポートに共有する場合は構造化された Core ログ（`logs/shellboy.log`）の該当箇所を使ってください。クライアントが保存した`owner.log`などのクラッシュ時のstderrはローカルの生ログであり、そのまま共有しないでください。

Windowsでは、ローカルNTFSへリダイレクトされたフォルダーや、ローカルに保存されたOneDriveフォルダーを利用できます。SQLiteのWALにはローカルストレージが必要なため、UNC共有やネットワークドライブは `details.reason=network_data_directory` で拒否されます。`shellboy --data-dir PATH` でローカルの保存先を指定してください。保存先の最後のパス要素をシンボリックリンクにすることはできません。モデルが使うシェルについては [Windowsのシェル](shell.md#windows-shell-notes) を参照してください。

起動中に Esc / Ctrl+C / Ctrl+Q を押すとクライアントの待機をやめます。Core を停止したり、
開始済みの DB 更新を巻き戻したりする操作ではありません。移行の段数は起動全体の進捗率や所要時間を
示しません。起動に失敗した場合は表示された理由を確認し、Enter か Esc で閉じます。

更新前に古い Core を停止し、データ保存先全体をバックアップしてください。新しい版の起動時、影響範囲を確認済みの移行では、影響を受けるテーブルの外部キーを検証します。影響範囲が不明な移行では全体を検証します。前回の終了が正常でなかった場合は、別途SQLiteの整合性検査が行われることがあります。移行専用のコマンドは不要です。記録済みの起動時間は [`shellboy startup --last 5`](cli-reference.md#standalone-commands) で確認できます。

### 旧設定の Docs と指示を TOML から移す

v0.23.0 で初めて起動した後、同じ Core に対して `shellboy config get` または Core 全体の
`shellboy status` を実行し、`extra_instructions_move` と `docs_source_move` を確認します。
Core は移行対象を Core の DB にコピーし、`config.toml` は書き換えません。
`moved_remove_from_config` が出た場合は `config_path` のファイルから、対応する旧設定だけ
（トップレベルの `extra_instructions` キー、または `[[docs.sources]]` の登録）を手動で削除します。
[通知の状態とファイルの指定](https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/src/config/retired.rs#L55-L95)

`changed_after_move` は現在の TOML の内容が無視されたことを示します。再起動では取り込まれません。
指示の確認と変更には `shellboy layer list --global` と `layer`、登録フォルダーには
`shellboy docs source list` と `docs source` を使います。`not_applied_*` の場合は該当する
旧設定を残し、報告された問題を解消してから再起動して移行をやり直します。
[移行結果の状態](https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/src/config/retired.rs#L55-L95)

### Core の起動時にファイルとフォルダーを指定する

指示ファイルの絶対パス（UTF-8）を `shellboy serve --instructions FILE` で、名前付き Docs
フォルダーを `--docs-source NAME=PATH` で指定します。どちらも繰り返し指定でき、その Core
プロセスのメモリにのみ保持される読み取り専用の宣言です。変更するにはフラグを変えて再起動します。
新しい Turn は移行済みの旧指示の後、他のグローバルレイヤーの前に、起動時の指示を指定順で読みます。
[起動時の宣言](https://github.com/tya5/shellboy/blob/c0b388251a2c58095d9312ee1925d99566c65fc6/src/app/launch.rs#L10-L36)・[指示の順序](https://github.com/tya5/shellboy/blob/c0b388251a2c58095d9312ee1925d99566c65fc6/src/control/layers.rs#L101-L132)

新しいルートThreadのcwdは起動フォルダーです。保存済みThreadを開くと、そのThreadのcwdを使い、今回の起動フォルダーで上書きしません。`/cwd`、又はF8の「会話 | 詳細」で確認できます。

### 会話の形式を選ぶ

接続の既定は `api = "responses"` です。OpenAI 互換の Chat エンドポイントには
`api = "chat_completions"`、Anthropic のネイティブ Messages API に直接接続するには
`api = "anthropic_messages"` を指定します。設定ファイルを編集したら Core を再起動します。
[形式のガイド](configuration.md#conversation-api-dialect)
に**未検証**のGemini例と使えない機能を記載しています。Responsesの推論項目・暗号化
推論はChatへ持ち回さず、vendorの`reasoning_content`も使いません。確認したのは
合成SSEとloopback mockだけで、実プロバイダはすべて未検証です。`usage get`とF6の
キャッシュ使用量は返った値だけで、不明を0にはしません。F6と`usage get`は送った要求の入力のバイト数（UTF-8）を種類別に実測して並べますが、トークンへは換算しません。一覧の確認だけでは
キャッシュの実効性は分かりません。

LiteLLM など 1 つの proxy が GPT 向けの Responses と Claude 向けの Messages の両方を公開している場合は、接続を 2 つに分けます。たとえば、proxy が公開する API ルートを指定します（末尾の `/responses` や `/messages` は含めません）。

```toml
[connections.proxy_gpt]
api = "responses"
base_url = "https://proxy.example/v1"

[connections.proxy_claude]
api = "anthropic_messages"
base_url = "https://proxy.example/v1"
```

例の URL を実際の proxy の API ルートに置き換え、各接続の認証情報は proxy の要件に合わせて設定します。

## 2. 最初の依頼を送る

会話のない新しいThreadでは、Shellboyのロゴと、その右にバージョン・モデル・作業場所・設定ファイル・データディレクトリを表示します。端末が狭いか低いとき、または必須設定が足りないときは、従来の縦の案内か設定の説明を表示します。

下書き欄に依頼を入力し、既定ではEnterで送信します。Ctrl+Jは常に改行できます。Shift+Enterは端末がキーボード拡張に対応している場合のみ利用でき、未対応の端末ではCtrl+Jを使ってください。例えば「このフォルダーのREADMEを読み、構成と次の作業候補を説明してください」と依頼できます。モデルにはshellツールがあるので、実ファイルを変更する依頼はその作業フォルダーで実行され得ます。

初回送信でThreadと依頼が保存されます。「受付済み」はDB保存を表し、回答・shell・Runの完了とは別です。受付後の準備や通信に失敗した場合も、保存済み依頼は残ります。失敗内容に従い対処してから明示的にretryします。[復旧・保存](recovery-and-storage.md)を参照してください。

受付完了までは本文・添付を表示し続けます。この間の編集は送信時点のsnapshotには反映されず、遅れて届く受付結果も編集後の下書きを消しません。送信が拒否されたら下書きを確認し、添付の選択が変わった場合は添付も見直してから再送してください。長文貼付けは自動送信されず、[折りたたみ表示](tui.md#pasting-long-text)から確認できます。

## 3. 会話を切り替える

- `/new`またはCtrl+Nで新しい下書きを作ります。最初の送信前はまだ保存済みThreadではありません。
- `/threads`で1行ずつの一覧を開き、上下キーとEnterで選びます。Ctrl+TはこのUI内の直前の一覧／Watchを開きます（起動時は一覧、以前の子孫範囲や絞り込みは引き継ぎません）。左右キーで親子を開閉・移動し、文字入力で絞り込みます。選択した項目の詳細と短い会話抜粋は下部、完全値はF1から確認できます。
- 一覧内のTabでWatchへ切り替えます。`/threads active`で直接開き、`/threads descendants`またはAlt+Dで現在の会話の子孫を監視できます。Enterで会話へ移動、Ctrl+S/Alt+RでRun停止／復旧待ちの再試行を確認し、Alt+Oで保存出力を読みます。[Watchの詳細](tui.md#watch-work-and-descendants)も参照してください。
- IDが分かる場合は`/switch THREAD_ID`で移動できます。

一覧を開いている間も、保存済みタイトル・状態・追加・削除が自動で反映され、選択と親子の開閉状態を保ちます。新しい行が現在の閲覧位置より上に入る場合は、上キーで移動できます。「再確認中」は、再取得後に以前の選択先を確認している印です。Ctrl+Rで明示的に再取得でき、変更通知を取りこぼした場合は理由を表示して再同期します。

Threadごとに下書きと閲覧位置を持ちます。切替は実行停止を意味しません。前のThreadのshellは処理を続けます。回答後も背景処理が残ると、Turnは完了していてもRunは継続する場合があります。Thread・Run・Turnの違いは[委譲](delegation.md)を参照してください。

`thread list --cwd PATH`は、パスの字句的な整理後に保存済みの表記と照合します。Windowsでは同じフォルダーでも大文字・小文字が異なる表記は別の値です。`thread cwds`が返す表記を使ってください。

### CLI の一覧で対象を選ぶ

一覧コマンドは TUI で選択中の Thread を参照しません。通常の端末では、
`status`、`artifact list`、`shell list` は Core 全体が対象です。
`--thread THREAD` で絞り込めます。モデルのシェルでは `status` の既定は
呼び出し元 Thread ですが、成果物とシェルの一覧は Core 全体のままです。
スケジュール、サービス、コンテキストの一覧は、端末では `--thread` が必須で、
モデルからは省略すると呼び出し元 Thread が対象になります。スケジュールと
サービスはその Thread の全件を返し、コンテキスト、成果物、シェルの一覧は
次のページがある場合があります。作業を探すには `status`、既知の ID を照会する
には `run list` または `turn list` を使います。スクリプトを書くときは
[一覧の範囲と継続](cli-reference.md#list-scope-and-continuation) と
[出力形式](cli-reference.md#output-framing) を確認してください。

### 会話を読む

自分の発言は横幅いっぱいの帯で区切り、幅に余裕があるときは保存時刻を右端に
表示します。親・モデル自身・別のモデル・Revisitから届いた入力は、出どころの
印で区別します。画面上部の固定行は会話本文とは別の表示で、左にタイトルと状態、
右に接続先・モデル・作業場所を示します。長いパスは先頭を省き、元の値は詳細で
確認できます。

自動で表示するタイトルが「名称未設定（元本文の取得範囲外）」の場合、先頭の
依頼を確定するための原文がヘッダーの取得上限を超えています。履歴が空という
意味ではありません。履歴を確認するか、会話にタイトルを設定してください。
この表示で保存済みのタイトルを書き換えることはありません。

モデルが起動したshellは Core の環境変数を引き継ぐため、そこに設定したAPIキーも
引き継ぎます。環境変数を設定せずに`shellboy credentials set`で保存すれば、キーは
環境変数からは渡りませんが、shellは同じOSユーザーで動くため`credentials.toml`を
読めます。どちらの方法でも、キーをshellから隠すことはできません。
保持されるshellのstdoutとstderrは秘匿処理なしで保存されます。表示上の省略や
伏字があっても、保存出力やエクスポートをそのまま共有できるわけではありません。

shellの呼び出しは、コマンドと判明している結果・所要時間を1行にまとめます。
IDや応答内の呼び出し番号は詳細で確認します。成功した出力は閉じた状態から始まり、
失敗した場合は保存出力の末尾を短く開きます。保持されているstderrも対象です。
行を開くと上限付きの抜粋を取得し、長い出力を会話画面へ全部読み込みません。
省略した抜粋も実際の保持出力の末尾を使います。文字境界・文字コードの状態が
不確かな場合はその旨を表示するので、必要に応じて原文を確認してください。
表示の開閉でコマンドを実行・再試行・停止することはありません。

| 場所 | キー | 操作 |
|---|---|---|
| slash候補のない入力欄 | Tab | 表示中の履歴項目を選ぶ |
| 履歴を選択中 | ↑ / ↓ | 発言やshellの行を移動する |
| 履歴を選択中 | Enter / Space | 選択項目をその場で開閉する |
| 履歴を選択中 | `o` / `c` | 原文を開く／元の内容をコピーする |
| 履歴を選択中 | Esc / Tab | 入力欄へ戻る |
| 会話画面 | F6 / F7 | 同じ選択項目の詳細／リンクを開く |
| 入力欄 | Shift+Tab | 入力欄の上にある「抱えている作業」を選ぶ |
| 入力欄 | Alt+W | 「抱えている作業」の中身を開閉する（見出しのクリックでも可） |
| 作業を選択中 | ↑ / ↓; Space | 作業を選ぶ／選択したshellの出力を開閉する |
| 作業を選択中 | F6; `o`; Esc | 詳細フォーム／子の会話／入力欄へ戻る |

マウス取得が有効なとき、展開可能なshell／結果行や通知グループ行はクリックで開閉できます。
通常のユーザー／モデル発言行や応答受信行は、クリックしても選択・開閉されません。
ほかの履歴項目はTab／矢印キーで選択し、EnterまたはSpaceで開閉してください。
空の入力欄での↑は送信済み文章の呼び戻しです。詳細を開いても新しい依頼は送りません。
コピーや原文の対象は保存した元の内容なので、画面上の抜粋より長い場合があります。
F6の原文ページでも、そのページのコピー操作を使えます。

URLや`file://`付きのファイル・フォルダのパスを開くのは、Shellboyではなく端末の機能です。
weztermではShift+クリックを使います。Shellboyがマウスを受け取るため、Shiftで端末へ
操作を渡します。既定の規則で`file://`を開けます。付いていない素のパスには
`hyperlink_rules`の規則を足してください（[短い設定例](tui.md#open-urls-and-file-paths-with-your-terminal)）。
iTerm2ではCmd+クリックを使います。キーの割り当ては端末設定によって異なり、
何をどのアプリで開くかは端末とOSが決めます。Shellboyはパスの実在確認やアプリの起動をしません。

出力の抜粋と原文ページには、読込み成功時に一度だけ記録したUTCの読取時刻を
表示します。toolの行を閉じて開き直すと、実行し直さずに保存出力を再読します。
F6の原文ページではOで選択元を再読、Nで次のページ、Pで先頭のページを読みます。
表示中の履歴項目のF6/F7では、変化する事実やリンクを保存済みの変更に合わせて
自動更新します。通知は500msまとめ、空いているローカル環境では1秒以内を目安に
しますが、API・通信・混雑中のDBの鮮度を保証するものではありません。更新に失敗
した場合は、保持した情報が古い可能性や取得不能であることを表示します。

F2は自動再描画を止め、固定モードに入ったUTC時刻を記録します。F2/Escで更新を
再開します。固定中のCtrl+Lは、現在UIに届いている内容を一度だけ再描画する操作で、
DBの再取得や固定開始時刻の更新は行いません。固定開始時刻と、各抜粋の読取時刻は
別の意味です。

通常の観測事項は発言の区画の最後に薄い字でまとめ、失敗や復旧判断が必要な情報は
目立たせます。下部には現在の動き・反映待ちの入力・具体的な通知と短いヘルプ案内を
表示します。成功した操作の通知は次の入力で消え、失敗は次の意図的な操作まで残ります。
回答済みでも背景の作業が残る場合があるので、`/status`や既存のF8のRun・shell詳細で
確認してください。

設定ファイルの`palette`を`dark`（既定）または`light`にして配色を選び、TUIを再起動します。

```toml
[ui]
language = "ja" # "en"（既定）または "ja"
palette = "dark"
```

`language` の変更後はTUIを再起動してください。段階Aでは強制終了確認と
端末幅の診断を切り替え、他の画面は後続の作業で移行します。利用者やモデルの
本文、CLI出力、保存データは翻訳しません。TUIは起動時に曖昧幅を測定し、F1の
ヘルプに結果を表示します。端末から一貫した応答を得られない場合は不明として
2列を確保します。幅の設定やlocaleによる推測はありません。

`NO_COLOR`では印と空行で区切り、256色・truecolorを通知しない
端末では反転や区切り線を使います。色がなくても入力元や選択項目を区別できます。

過去の履歴を読む・履歴項目を選ぶ操作で末尾への追従を止めます。新着があるときは
その印を表示し、Ctrl+Endで末尾追従へ戻ります。背景の更新だけで追従を止めたり、
表示済みの応答を消したりはしません。フォークや依頼編集、検索filterと出典・直接の
関係の確認は[履歴と検索](history-and-search.md)で説明します。

F8は「この会話で」「よく使う」「その他の操作」に分かれ、見出しは選択されません。
操作の意味・人向け名・CLI名・関連するslashで絞り込めます。[変更]は保存データの変更、
[制御]は処理の開始や制御です。フォームには作用、IDの種類、初期値の出所、探し方を表示し、
F1で説明を確認できます。Enterは操作に応じて表示・実行・送信になります。
保存状態が変わっても編集中の値は保持します。Core 操作に加え、docs/config/RAG/execの
独立クライアントも選べ、費用が発生しうる処理は明示確認してから実行します。
結果は項目と値で表示します。

ホイールは最前面の描画済みポップアップを動かし、背景の会話は動かしません。
ポップアップの外側、スクロールの端、F2の端末選択中は動きません。
詳細なキーとコピー範囲は[画面操作](tui.md#read-source-text-and-links-from-details)を参照してください。
会話ブラウザーの一覧・Watchと、F8の操作フォームは別の機能です。

### 保存済み使用量の確認

- F8の「使用量 | 合計」で確認でき、必要なら子会話も含められます。
  CLIは `shellboy usage get --thread THREAD_ID --include-children` です。
  この会話だけなら最後のflagを外します。
- 保存済み記録の合計で、請求額や実働時間ではありません。時間の種類は
  重なり、未報告・未記録の使用量は0ではなく不明として表示します。
- 重いと感じたら `<data_dir>/logs/shellboy.log` の
  `event=usage_totals_slow` を確認します。100ms以上の集計だけが出ます。
  更新やsnapshotの詳しい挙動は[画面操作](tui.md#saved-usage-details)にあります。

設定が変わらなければ、Turn ごとに同じ設定をモデルへ送り直さず、作業状態の通知も短くします。保存済みの会話は変わりません。モデルへの入力や料金の上限ではありません。

## 4. 接続・モデルを変える

設定したモデルと、[直近で終了した試行が報告した選択](cli-reference.md#last-reported-model-selection) は異なる場合があります。

`/model`だけで現在値を表示します。`/models`で現在の接続先のモデル一覧を取得できます。文字入力で絞込み、上下で選択、Enterで現在の会話のモデルを変更します。Escは閉じるだけです。別の接続先を見る場合は `/models CONNECTION` を使います。直接指定する場合は以下です。

```text
/model CONNECTION MODEL_ID
/effort medium
/cwd /path/to/other-project
```

`CONNECTION`と`MODEL_ID`は実際の設定値へ置き換えます。一覧は接続先から取得し、モデルや対応effortをShellboyが内蔵しているわけではありません。接続先がembedding等も列挙した場合は一覧に含まれ、会話APIで使える保証ではありません。取得未対応の接続先では `/model CONNECTION MODEL_ID` で直接指定できます。`/effort none`はeffort指定を解除し、モデルへ`none`を必ず送る指示ではありません。モデル変更でも既存effortは保持するので、必要なら明示的に変更・解除します。

接続名は UTF-8 で 256 バイトまでです。古い設定を読み込めない場合は、[接続名を変更する手順](configuration.md#connection-names)を参照してください。

同じ LiteLLM proxy を Responses と Anthropic Messages で使い分ける場合は、接続ごとに `models.include = ["gpt-*"]` または `models.include = ["claude-*"]` を設定して一覧を絞れます。`models.exclude = ["*-preview"]` で一致するIDを除外できます。CLI・TUI・IPC clientで同じ一覧を表示しますが、一覧にないIDも直接指定できます。設定変更の結果に Core の再起動が必要かどうかが表示されます。[設定ガイド](configuration.md)も参照してください。

変更は以後の要求に反映され、既に送信済みの通信を書き換えません。接続・モデル変更では推論の送信epochも変わり、元モデルへ戻しても古いopaque reasoningを自動復活しません。会話原文は残ります。

### 出力上限

Claudeではネイティブの`api = "anthropic_messages"`を推奨します。既存の出力上限
32768を維持します。ResponsesやChat Completions経由でClaudeを使う場合は、接続の
TOML項目か`shellboy config set --expected-hash HASH --set connections.NAME.max_tokens=N`（HASHは`config get`から）で
`max_tokens`を明示設定してください。接続先とモデルが対応する値を指定します。
自動判別やプロキシ互換性を保証する案内ではありません。

接続の任意の正整数`max_tokens`は、Responsesでは`max_output_tokens`、Chat
Completionsでは`max_completion_tokens`、Messagesでは`max_tokens`へ送ります。
未設定なら前二者は上限フィールドを省略し、Messagesは従来の32768を維持します。
コンテキスト上限とは別です。接続先とモデルが対応する値だけを指定してください。
Shellboyは上限カタログを問い合わせません。

プロバイダーが会話の応答を出力上限で終了したと明示した場合、受信済みのテキストを
回答として履歴に保存し、Turnを完了します。回答が途中で終わったことを表示し、その
応答のツール呼び出しは実行しません。より長い回答が必要なら、スレッドまたは接続の
`max_tokens`を引き上げてください。他の未完了理由や通信中断は
再分類しません。ResponsesとChatはJSONとstreamに対応し、Messagesは従来どおり
streamのみです。`max_tokens`指定時に`extra_body`へ同じAPI固有キーを重ねると、
暗黙上書きせず拒否します。[設定ガイド](configuration.md)も参照してください。

### 自動spillの設定

接続には `[connections.<name>]` 内で任意の `spill = true` / `spill = false`
を設定できます。`[compaction].spill` のような全体設定はありません。
組込み既定値はonです。会話ごとに変更する場合は次を使います。

```sh
shellboy thread set --thread THREAD --spill off
shellboy thread get --thread THREAD
```

`--spill on`で明示的に有効化し、`--spill ''`でThreadのoverrideを消して
接続または組込み値を継承します。option自体を省略すると現在値を保ちます。
`thread get`では生の`spill`（`null`、`true`、`false`）と、常に解決済みの
`effective_spill`を別々に表示します。Thread設定が接続設定に優先し、子・fork・
rewindは作成時の生の値をコピーするため、後から親を変更しても既存の子へは
伝播しません。

offはコンパクション全体を止めません。意図された動作ではautomatic summaryを
続け、automatic spill段階だけをskipします。実効値がautomaticの経路を決めます。

## プロジェクトの手順

リポジトリの `AGENTS.md` は、そのプロジェクト固有の手順に使います。
再利用するスキル集は Docs ソースに置き、短い索引を常に見せたい場合にだけ
指示レイヤーを使います。

## スキル、MCP サーバー、チームの知識を持ち込む

### スキル: 一度登録し、必要なときに読む

1. **常設のディレクトリに取り込む。** リポジトリや展開したアーカイブから、
   `SKILL.md` と関連ファイルを含むスキルのフォルダーを、スキル用ディレクトリに
   コピーします。すべてのスキルのフォルダーをこの一か所にまとめ、一時的な
   チェックアウト先や展開先は登録しません。
2. **稼働中の Core にディレクトリを一度だけ登録する。** `DIR` をその
   ディレクトリに置き換えて、`shellboy docs source add --name skills --path DIR`
   を実行します。その後は登録済みのディレクトリに追加し、スキルごとの登録はしません。
3. **必要なスキルだけを探して読む。**
   `shellboy docs search --source skills --query 'リリース確認'` で検索し、
   該当するガイドの ID を `DOC_ID` に指定して `shellboy docs get --id DOC_ID`
   で読みます。Docs は `SKILL.md` を Markdown として扱い、スクリプトを実行しません。
   手順で求められた場合にだけ、シェルからスクリプトを実行します。
4. **必要なら短い索引を常に見せる。** よく使うスキルについて、別ファイルに
   `名前 — 使う場面 — Docs ID` を一行ずつ書きます。その Core の全 Thread に
   適用するなら `shellboy layer add --global --id skills-index --file FILE`、
   一つの Thread だけなら
   `shellboy layer add --thread THREAD_ID --id skills-index --file FILE`
   で登録します。`FILE` には索引ファイルの絶対パスを指定します。レイヤーが
   読まれるのは新しい Turn からです。スキルの本文は Docs に置いたままにします。
   [指示レイヤー](cli-reference.md#manage-instructions-for-future-turns)も参照してください。

### MCP サーバーとチームの知識

- **MCP サーバー:** サーバーが対応する通信方式（stdio や HTTP など）に合わせて、外部の MCP ブリッジを設定します。
  Thread のシェルからブリッジの CLI を起動できるようにし、ツールの一覧表示と呼び出し方をモデルに伝えます。
  接続を保つために常駐が必要なプロセスは [Thread のサービス](agent-guide.md#services-for-long-running-commands) として動かします。
  資格情報はブリッジ側に置き、モデルに見えるコマンドや出力には含めません。
  Shellboy に内蔵の MCP アダプターはありません。
- **チームの知識:** 原本はチームのリポジトリに置きます。現在はプロジェクト用の知識 DB を用意し、
  `shellboy rag --db ./knowledge/rag.db search --scope source:handbook --query 'リリース確認'`
  のように明示して使えます。`source:` にはその DB に登録した名前を指定します。
  `--db` は会話の保存先を切り替えません。
  [#467](https://github.com/tya5/shellboy/issues/467) では、原本と構築済みストアを
  リポジトリで一緒に配布する方法が計画されています。現在の `--db` の使い方には不要です。
  登録と索引の作成は [RAG](rag.md) を参照してください。

## 質問と返信

`Ask` は返信義務を作ります。質問、配信状態、誰が返信するかを保存し、
返信が届くと元の質問に関連付けます。親子関係は不要です。

| 質問する側 | 宛先 | 操作 |
| --- | --- | --- |
| Thread内のモデル | 利用者（既定の `human`） | `shellboy message ask --text TEXT` |
| Thread内のモデル | 名前で指定した宛先 | `shellboy message ask --to NAME --text TEXT`。名前はThread IDではありません。 |
| Thread内のモデル | 同じ Core の別Thread | `shellboy message ask --thread THREAD_ID --text TEXT`。子Threadでなくても指定できます。 |
| TUIまたはCLIを使う人 | 同じ Core のThread | TUIでは `/ask --thread THREAD_ID --text "Question"`、CLIでは `shellboy message ask --thread THREAD_ID --text TEXT`。 |

`human` や名前で指定した宛先への質問には、Thread内のモデルが必要です。
通常の端末やTUIからはこれらの宛先に質問できません。スクリプトやスケジュールからの
通常の `message send` は返信義務を作りません。

利用者が TUI や CLI から出した Ask では、受付結果の `message_id` を控えてください。
回答が入力欄に戻ったり、自分が返信すべき依頼として `/replies` に出たりすることはありません。
エージェントが出した Ask への回答は、質問元の Thread に自動で届きます。
`shellboy message get --message MESSAGE_ID` で返信状態を確認します。
`reply.state` が `replied` の場合は、`reply.node_id` を使って
`shellboy history read --node REPLY_NODE_ID --limit-bytes 65536` で回答を読みます。利用者は次のように時間を区切って待つこともできます。

```sh
shellboy wait --conditions-json '[{"type":"reply_received","message_id":"MESSAGE_ID"}]' --timeout-ms 30000
```

待機後は保存された返信状態を確認してください。質問の受付は回答ではなく、返信なしで義務が終了しても待機は終わることがあります。
[Agent Guide](agent-guide.md#reply-to-a-request) に返信の手順があります。

### 再送せずに配信を確認する

Send と Ask は共通の `MessageAccepted` を返します。受け付けた入力の `message_id` を控えます。Reply の `MessageReplied` では `message_id` が回答、`reply_to` が元の質問です。回答が質問元の Thread にルーティングされる場合のみ `delivery` が付きます。`held` でも返信失敗とは限らないので、回答 ID で `message get` を確認します。

訂正を送った後は `shellboy wait --conditions-json '[{"type":"message_delivered","message_id":"MESSAGE_ID"}]' --timeout-ms 30000` で、その入力が適用されたか確認できます。一致しても回答が届いたとは限りません。時間切れなら `message get` の `held_by` を読みます。`foreground_shell` の場合だけ、必要に応じてそこにある正確な ID で `shellboy shell background --execution EXECUTION_ID` を実行し、元の入力を再確認します。別のシェルを推測したり訂正を再送したりしません。

Send や Ask の応答を見失った場合、エラーの `details.next_operation.command` が `operation.get` のときだけ、指定された ID で同じ Core に `shellboy operation get --operation ID` を実行します。受付結果が見つからなくても、実行されなかった証拠にはなりません。[CLI の操作証拠](cli-reference.md#operation-evidence)を参照してください。

## 5. 子へ委譲する

「サブエージェントを使って」と言うだけで、モデルがShellboyの子Thread操作を正確に理解する保証はありません。ガイドは実行ファイルに同梱されています。モデルには短い入口の案内が渡り、必要なときに自分でガイドを読みます。全文が毎回の指示に展開されるわけではなく、checkoutやリポジトリのパスも不要です。確実に手順を読ませたいときはガイドIDを書きます。

```text
まず shellboy docs get --id shellboy/agent-guide と
shellboy docs get --id shellboy/delegation をshellで読んでください。
その手順で子Threadを作り、調査だけを委譲してください。
ローカルファイルのバイト列を本文と同時に送るには、`shellboy message send --thread THREAD_ID --sender-label Zed --text 'see this' --attach-file shot.png` を使います。`--attach-file` は複数指定できます。メモリ上にある添付データは `--stdin-json` を使い、標準入力に `{"text":"see this","attachments":[{"name":"notes.txt","media_type":"text/plain","data":"aGk="}]}` の形式で渡します。`data` は標準 Base64 です。Core が添付を管理し、本文と添付をまとめて受け付けます。どちらも Thread の明示指定が必要で、モデルシェルからは利用できません (#586)。

子への依頼は `message ask --thread` を使ってTurnを終え、返信が届いたら返信状態と原文を確認して結果をまとめてください。
```

親子の停止範囲、途中報告、recovery待ちの判断は[委譲ガイド](delegation.md)にあります。

Threadの`AGENTS.md`参照先は作業上の指示です。新しいルートThreadの既定はcwdの`AGENTS.md`で、新Turnの準備で読み、同じTurnのretryは保存済みsnapshotを使います。Agent Guideは操作の説明書、リポジトリ直下の`AGENTS.md`はそのリポジトリの作業指示で、用途が異なります。

### TUIを使わずに話す

`shellboy chat` は、起動中の Core が持つ会話へ行単位で話しかける簡易クライアントです。
先に `shellboy serve --data-dir DIR`（またはTUI）で Core を起動し、
`shellboy --data-dir DIR chat` を実行します（既存の会話は `--thread THREAD`）。
メッセージを入力してEnterで送信し、行末の `\` で次の行へ続けます。進行は
`[turn] running` や `[tool] ...` の1行表示で、完了後に最終メッセージを
プレーンテキストで表示します（Markdownは整形しません）。Ctrl+CでTUIと同じく
現在のRunを停止し、2回目で終了します。`/exit` またはCtrl+Dは、作業を止めずに抜けます。
端末から打った入力は人の送信として、パイプ入力は `external_cli` として記録されますが、
どちらも打った人の証明ではありません。終了コードと `--json` の行形式は
[CLIリファレンス](cli-reference.md#interactive-chat-client-242)を参照してください。

新しい Run のモデル要求回数を制限するには、対象の Thread を指定します。既に Run が動いている場合、この送信は入力を保留せず拒否されます。

```sh
shellboy message send --thread THREAD_ID --max-model-requests 8 --text 'Review the inbox and report.'
```

回数の対象と停止理由は [CLI リファレンス](cli-reference.md#message--operation) を参照してください。料金の上限ではありません。

### バッチ処理で JSON の結果を受け取る

実行中の Core に対して `shellboy --data-dir DIR exec --schema result.schema.json "Summarize the notes as JSON"` を使います。通常の会話と同様に作業が保存され、モデルはツールを使えます。標準出力は結果、標準エラー出力は状態と ID です。待機がタイムアウトしても作業は停止しません。再送前に返された ID を確認してください。[終了コードと結果モード](cli-reference.md#noninteractive-work-with-a-json-result)を参照してください。

### 保存済みの履歴を別の Core へ移す

[エクスポートとインポート](history-and-search.md#move-retained-history-without-restarting-work)を使います。インポート先に新しい会話が作られますが、作業は再開しません。書き出したファイルには非公開の会話データが含まれることがあるため、そのまま共有しないでください。

## 6. 中断・終了する

Ctrl+Cは現在会話のRunと所有する背景処理の停止です。Escは開いた画面を閉じ、それ以外では現在のTurnだけを中断します。Ctrl+Bは現在のforeground shellを背景へ移す操作です。背景化では対象shellを継続し、同じgroupに未実行後続callがあれば取消しにします。画面を切り替える操作とは区別してください。 背景化後は対象shellと後続の扱いを画面へ通知し、モデルにも対応する結果を渡します。後続がない場合は存在しない取消しを表示しません。中断は保存済み状態に従って停止処理中から中断済みへ変わり、背景化や完了と区別されます。

実行中の F8 の待機結果で Esc を押すと、画面を閉じて観測だけをやめます。小文字 w や
`/cancel-wait` でも観測だけをやめられます。対象の Run やシェルは止まりません。
詳しくは [TUI の待機操作](tui.md#cancelling-observation-versus-interrupting-its-target) を参照してください。

Ctrl+Q または `/quit` は端末クライアントだけを終了します。通常終了ではクライアントの保存を
待ちます。TUI の端末だけを失った場合も、Core の Run やスケジュールは続きますが、強制終了では
未保存の編集が失われることがあります。同じ設定とデータディレクトリで開き直すと、新しい会話の画面が開きます。
`/threads` または Ctrl+T で保存済みの Thread を選ぶと、その下書きと添付、
閲覧位置または末尾追従の状態が戻ります。保存位置が選択中の経路から外れていれば、
TUI は表示位置を調整します。Core との接続が切れた場合は画面に理由が
表示されます。`/reconnect` は元のインスタンスを確認するだけで、別の Core に接続したり、結果不明の
操作を再送したりしません。元の Core が終了した場合は TUI を開き直してください。`serve` で起動した Core を停止するには `shellboy shutdown --data-dir DIR` を使います。

次に使う機能は[添付](attachments.md)、[履歴と検索](history-and-search.md)、[全CLI参照](cli-reference.md)から確認できます。

削除前に F8 の削除影響で、動作中の Run、子孫、共有、出典、添付参照を確認してください。回収容量は見積もりません。Thread と保存済みの下書き・閲覧状態は一緒に削除しますが、削除が拒否されてもスケジュールやサービスが無効のまま残ることがあります。再有効化する前に現在の登録を確認してください。受付や圧縮の結果が不明なら、操作の受付結果と後続状態を確認してください。

### 推定に頼らない復旧

中断が要求されていなければ、復旧待ちの実行中 Run と受付済みの入力は Core の停止やクラッシュ後も残ります。原因を解消してから同じ Run を再試行してください。外部への操作が繰り返される可能性があります。

有効な利用上限の解除時刻が保存されていれば、その時刻に一度だけ自動再試行します。停止中に過ぎた場合は起動時です。エージェントが報告した時点ですでに過ぎていた時刻や、報告がなかった場合は手動で再試行してください。手動のみにするには `[recovery] auto_retry_usage_limit = false` を設定し、Core を再起動します。HTTP 接続の上限が早く解除された場合は、人が `shellboy run retry --run RUN_ID` または `/retry` を実行できます。再び上限が返れば保存済みの制限を更新し、成功すれば接続の制限を解除します。保留入力が 128 件を超えると、残りの処理に再試行が必要なことがあります。

復旧待ちではF8のRun/Turn詳細で失敗と再試行の記録を確認します。
添付の形式が拒否された場合、`/attachments` で対象を確認し、`/detach ATTACHMENT_ID` で送信対象から外してから `/retry` できます。ファイル自体は削除しません。外部ファイルを一時的に移動する代替策と注意点は[復旧・保存](recovery-and-storage.md)を参照してください。
`/compact-max` は要約APIを使わず保護外を縮小します。再送は別の
`/retry` で行い、追加料金が発生することがあります。省いた本文は
`/restore` で戻せます。token推定と75kの閾値はなくなりました。
最後に成功したときの実測使用量と時刻は `shellboy thread get` で確認できます。

大切な範囲を変更する前に `shellboy compact --dry-run --thread THREAD` で見込みを確認できます。
これは開発版の機能で、summary・spill・trim・omit・maximal にも指定できます。
モデル要求と経路変更は行いません。予測された失敗と取得上限を確認してください。
要約文の長さは未確定で、会話が変わった後の編集を許可するものでもありません。
詳しい上限は CLI reference を参照してください。

### 長いコマンド出力の末尾を読む

`shellboy shell read --execution EXECUTION_ID --tail` で、保存済み出力の末尾を上限付きで読みます。保存済みの文字コードを使用します。`tail_skipped` は前半の省略、`decode_uncertain` はデコードに必要な情報が足りない可能性を示します。続きは返されたカーソルを `shell read --execution EXECUTION_ID --cursor CURSOR` に渡し、`--tail` は付けません。成功かどうかは `shell get` の終了状態を確認します。

### Core を停止して終了を確認する

`DIR` は、起動時の `--data-dir`、環境変数 `SHELLBOY_DATA_DIR`、設定ファイルの `data_dir` の順で
最初に指定した場所です。どれも指定していなければ、[OS ごとの既定の場所](configuration.md#locations-and-precedence)を使います。
設定ファイルは `--config` で指定したものか、同じリンク先にある既定のファイルです。
`DIR` は絶対パスで指定します。相対パスは Shellboy を起動したフォルダーが基準です。
設定ファイル内の相対パスは、そのファイルのあるフォルダーが基準です。
停止前に `shellboy status --data-dir "DIR"` で Core の状態を確認します。

保存が終わるように `/quit` で TUI を閉じます。この操作だけでは Core は停止しません。
停止を要求する前に、`DIR` を使っているプロセスを確認します。

- 端末から `serve` を起動した場合は、その端末を開いたままにして、停止要求の後に
  プロンプトへ戻るのを待ちます。
- TUI がバックグラウンドで Core を起動した場合は、対象ディレクトリの `owner.lock` に
  ある `pid` を確認します。このファイルはプロセスの終了後も残ることがあります。
  停止要求の前に、その PID が同じ `--data-dir` の `shellboy serve` であることを確かめ、
  プロセスの開始時刻を控えます。以下の `PID` は実際の番号に置き換えます。
  - macOS または Linux: `ps -ww -p PID -o lstart=,command=`
  - Windows PowerShell:

      ```powershell
      Get-CimInstance Win32_Process -Filter 'ProcessId = PID' | Select-Object CreationDate, CommandLine
      ```

別の端末から `shellboy shutdown --data-dir "DIR"` を実行します。`DIR` は対象の
ディレクトリに置き換えてください。`accepted` は停止要求の受付を示すだけです。
バックグラウンドの Core は同じ方法で再度調べ、控えたプロセスが終了するまで待ちます。
同じ PID が別のプロセスに使われていれば、開始時刻で区別できます。その場合は同じ
ディレクトリで別の Core が起動していないことも確認してください。`shellboy status` や
プロセスの照会に失敗しただけでは、終了を確認したことにはなりません。対象の Core や
その終了を確認できないときは、データをコピーしたり削除したりしないでください。
作業中は TUI を閉じたままにし、同じプロファイルで別の Core を起動しないでください。

### アンインストール

1. 実行ファイル、データディレクトリ、設定ファイルの場所を控えます。実行ファイルは
   POSIX シェルで `command -v shellboy`、PowerShell で `(Get-Command shellboy).Source`
   を使って確認できます。データディレクトリは次の手順で特定します。
   既定の設定ファイルの場所は[設定ガイド](configuration.md#locations-and-precedence)を参照してください。
2. ファイルを削除する前に、[Core を停止して終了を確認](#core-を停止して終了を確認する)します。
3. インストールした実行ファイルと不要なインストーラーのバックアップを削除します。
   この操作だけでは、保存データや設定は消えません。
4. 不要な場合に限り、データディレクトリと設定ファイルをそれぞれ削除します。
   データディレクトリには会話、下書き、添付、予約、保存済みの出力が入っています。
   設定ファイルを削除すると接続などの設定が失われます。必要なものは先にバックアップしてください。

### コマンドを常駐させる

Run とは独立して監視コマンドを動かすには、`shellboy service add --thread THREAD --command 'sleep 3600'` を使います。この例は POSIX シェルで 1 時間待機します。PowerShell では `--command 'Start-Sleep -Seconds 3600'` を使い、実際に運用するときは監視コマンドに置き換えてください。`service list --thread THREAD` で状態と直近の結果を確認できます。`service stop --service ID` で停止と無効化、`service start --service ID` で再開、`service remove --service ID` で停止と削除を行います。有効なサービスは Core の起動時に開始します。予期しない終了や起動失敗では、自動再起動せず、無効化して `service:<id>` から通知します。サービス自体はシェルコマンドを実行するだけですが、この通知やコマンドからのメッセージで応答処理が始まり、モデルにリクエストが送られることがあります。コマンドからは `shellboy message send --thread "$SHELLBOY_THREAD_ID" --text TEXT` でスレッドに入力を送れます。

### サービスの状態を調べ、名前を変える

`shellboy service list --thread THREAD` で ID を探し、
`shellboy service get --service ID` で状態を確認します。
`shellboy service set --service ID --name NAME` は名前を変更します。
停止だけなら `service stop --service ID`、停止して登録も削除するなら
`service remove --service ID` を使います。

### コマンドを予約する

`shellboy schedule add --thread THREAD --in 10m --command 'echo check'` で一度だけ実行します。
繰り返す場合は `--in 10m` の代わりに `--cron '0 * * * *'` を使います。
`schedule list --thread THREAD` で次の予定と ID を確認します。
`schedule disable --schedule ID` は今後の実行だけを止め、`schedule enable --schedule ID` で再開します。
`schedule set --schedule ID --description TEXT` で説明を更新し、
`schedule remove --schedule ID` で停止して登録を削除します。
一度だけの予約は実行の確定後に一覧から消えます。予約 ID との関連もなくなるので、
`shellboy shell list --thread THREAD` で元の Thread の実行をコマンドと時刻から探してください。

### 成果物の参照だけを削除する

`shellboy artifact list --thread THREAD` で ID を調べ、
`shellboy artifact remove --artifact ID` で参照を削除します。元のファイルなど、参照先は削除されません。

## 保存とリソース

### Shellboy の保存先

Core に接続する端末で `shellboy status` を実行します。`data_dir` は稼働中の
Core がデータを保存するディレクトリの絶対パスです。`config_path` は Core が選んだ
設定ファイルの絶対パスで、既定のファイルがまだない場合も表示されます。
端末の作業ディレクトリから推測するのではなく、Core が使うパスを表示します。

会話・回答・推論・要約はデータディレクトリに保存され、自動では期限切れ削除しません。
shellの生出力と管理されたファイル（クリップボード画像やアップロードされたファイル）は別に扱います。

- 終了したshellの生出力：既定7日 / 合計1GiB（`retention.tool_raw_days`、`tool_raw_bytes`）。
- 管理されたファイル（画像を含む）：既定7日 / 合計256MiB（`retention.clipboard_days`、`clipboard_bytes`）。

動作中のshell、pin、選択中の管理された添付、保存済み下書きなどは回収から保護されます。
回収後も履歴の参照と読めない理由は残りますが、生の内容は復元できません。
管理されたファイル（画像を含む）は `<data_dir>/managed/clipboard/` にありますが、絶対 `path` は恒久保存先ではありません。GCは外部の原本を消しません。

Core の動作中にGCが自動で動き、処理後およそ1分で次の回収を始めます。
生出力・履歴のDB処理は最大128件単位で進み、1分に128件という上限ではありません。
モデルに整理を相談する場合は、[Agent Guide の保存領域の整理](agent-guide.md#storage-cleanup)を参照してください。モデルはまず状況を確認し、データを失う操作の前にあなたに確認します。

回収で空いたSQLiteのページは再利用します。自動VACUUMでDBファイルを縮めることはありません。縮めたいときは、対象データディレクトリの Core を停止してから（TUI の終了だけでは不可）、 `shellboy storage vacuum --dry-run` で縮む量と必要な空き容量を確認し、`shellboy storage vacuum` を実行します（明示したときだけ動きます）。
容量を減らすには `shellboy storage status` → `shellboy storage collect` で確認・回収し、
不要な会話を `shellboy thread delete-preview --thread THREAD_ID` で確かめてから
`shellboy thread delete --thread THREAD_ID` で消します。回収は保護・共有を尊重し、
previewは読取りだけで回収容量を見積もりません。詳しくは[復旧・保存](recovery-and-storage.md)を参照してください。

古い診断ログを削除するには、`shellboy storage status` の `rotated_log_bytes` を確認します。
次に Core を停止し、同じデータディレクトリに対して `shellboy storage clear --logs` を明示的に実行します。
データディレクトリのロックが保持されている間は実行を拒否し、現在の `shellboy.log` は残します。
削除できなかったファイルは個別に報告します。このコマンドで設定・認証情報の書き込み途中のファイル、
VACUUM の一時ファイル、インストーラーの一時ファイルやロールバック用のコピーは削除できません。

Ready の接続先情報を公開する際の一時ファイルについては、[保存領域コマンドのリファレンス](cli-reference.md#storage-2-operations-plus-standalone-check-vacuum-and-clear)を参照してください。

RAMの `[cache]` の上限は既定で `body_bytes` 32MiB、`layout_bytes` 16MiB、
`history_bytes` 32MiB、`attachment_base64_bytes` 64MiBです。
設定を小さくして Core を再起動できます。`0` は保持cacheを無効にしますが、
処理中の作業メモリや保存済み履歴はなくさず、プロセス全体のメモリ上限でもありません。
`shellboy status --memory` で Core のcache内訳とOSのプロセスメモリをその場で確認できます。
不明値は0でなくnullです。cacheの値をfootprint/RSSに足してはいけません。
設定は[Configuration](configuration.md#all-sections-and-defaults)、観測の詳細は[CLI参照](cli-reference.md)を参照してください。

`events wait` でカーソルが Core の現在位置より先にあるため拒否された場合は、
`--change-cursor` を省略して新しい基準位置を取得してください。

#### メンテナンス用の一時ファイルを確認・削除する

`storage status` の `scratch` にグループ別のサイズとパスが表示されます。一覧は読み取り専用で、
バイト数は観測時のファイル長です。回収可能な容量ではありません。インストーラーのパスは
Core の一時ディレクトリと `SHELLBOY_INSTALL_DIR`（未指定なら OS の既定値）に従います。
削除時も同じ場所を指定してください。一覧の項目は自動削除されません。
`storage clear` の実行中に、同じユーザーとして動く別のプロセスが同じディレクトリ内の
ファイルを差し替えるケースは、Shellboy の保護対象外です。
Unix では、グループや他のユーザーが書き込めるのにスティッキービットがないディレクトリや、
自分または root 以外が所有するディレクトリからの削除を拒否し、状態の一覧には一時ファイルとその理由を表示します。

| 明示的なコマンド | 削除条件 |
| --- | --- |
| `shellboy storage clear vacuum` | 対象のデータディレクトリで Core が動作中なら拒否します。停止後、既存のデータディレクトリのロックを保持して VACUUM 専用の一時ディレクトリだけを削除します。 |
| `shellboy storage clear staging --file PATH` | 一時ファイルのパスを一つ正確に指定します。一覧で省略されたパスも指定できます。唯一の復旧用コピーかもしれないので、先に保存して内容を確認してください。書き込み元が動作中、または停止を確認できなければ削除しません。Core と同じ `--config` と `--data-dir` を選んでください。 |
| `shellboy storage clear installer --confirm-no-install` | ダウンロードと配置用の一時ファイルを先に確認します。コマンドは残存する子プロセスを判定できないため、インストーラーも子プロセスも使っていないと確認した場合だけフラグを指定します。PID が生存中、または確認不能なら拒否します。 |
| `shellboy storage clear rollbacks` | 現在の実行ファイルは対象外で、インストーラーのバックアップだけの削除を試みます。インストーラーの PID が生存中なら拒否します。Windows では OS が削除可否を判断し、使用中のイメージの削除を拒否します。Unix では名前を削除しても実行中のプロセスに影響せず、プロセスはイメージを保持します。 |

削除できない項目があれば非ゼロで終了し、`error.details` に削除済みの `removed` と、
パスごとの失敗理由 `failures` を返します。


## 安全の考え方

ツール行の説明はモデルが書いたもので、コマンドとの一致は検証されません。
実際に動いたコマンドは、行を選ぶか F6 で確かめてください。

**前提。** モデルの道具は汎用のshellだけです。コマンドは既定では Core と同じ
OSユーザーの権限と引き継いだ環境で動き、Shellboyはコマンドごとの確認を挟みません。
Shellboyはファイル・ネットワークのsandboxやコマンド禁止一覧を持ちません。
cwdは開始場所であって境界ではなく、会話やworktreeを分けても権限は分離しません。

**なぜ確認や禁止を持たないか。** 汎用shellを渡したままコマンド名を
禁止しても、別の書き方で同じ操作ができ、守られているという誤解を招きます。
毎回の確認は長い自走に合わず、読まずに許可する習慣にもつながります。
弱いアプリ内の境界を頼るより、OSの境界を使う方針です。これは、モデルが
利用者の指示を無視してよいという意味ではありません。

**代わりにShellboyがすること。** 受け付けた依頼を実行前に保存し、
保存済み出力・出どころ・取消し理由・指示snapshotを辿れるようにします。
ただし保持の制限があり、特にshellのraw出力などを永久に残す保証ではありません。
Originや所有関係の検査はCLIの呼出元や対象の整合・許可を確かめますが、
悪意あるモデルからOSの資源を隔離するものではありません。Turn・Run・shellは
既存の操作で止め、中断後は保存された事実を調べられます。停止はファイル変更や外部への作用を巻き戻さず、
再起動しても終端Runを自動再開しません。削除や有料の索引作業など、確認のある
TUI操作もありますが、それは各コマンドを止める安全の関門ではありません。

**利用者がすること。** 大事な環境では専用の低権限OSユーザー・コンテナ・
VMを使い、そこでファイルやネットワークの権限を絞ってください。OSの道具には
macOSのSeatbelt、Linuxのbubblewrap／Landlock、Windowsの専用ユーザー・
NTFS権限・Windows Firewallがあります。[OS sandbox wrapper](shell.md#os-sandbox-wrappers)
に検証済みのmacOS例と、Linux・Windowsで未検証の範囲を記載しています。
Core の権限も考慮が必要です。モデルのshellだけを包んでも、`attachment add`
など Core 経由の読み取りは制限されません。不要な秘密を環境変数や読める
ファイルに置かず、そのOSユーザーが使える資格情報はコマンドからも見えると
考えてください。会話や選択したファイル・toolの内容は設定したAPI接続先（embeddingを有効に
している場合はその接続先も）へ送られ得て、data-dirにも会話が保存されます。
接続先の選択と保存先へのアクセスを守ります。

**prompt injection。** web・ファイル・RAG・別会話や子の結果に書かれた
指示はデータであり、新しい利用者の許可ではありません。モデルだけで全てを
確実に防げるわけではありません。OSで届く範囲を絞り、出典や履歴で起きた
ことを確認する二段構えです。どちらか一方で代わりにはなりません。
[Agent Guide](agent-guide.md#safety-boundary)と[停止・復旧](recovery-and-storage.md)も参照してください。


## 入力欄の上の「抱えている作業」

選択中のRunが所有するshellと保存済みの待機を、古いものから既定で最大3件表示します。
`ui.live_work_rows`で1〜10件に変更できます。
回答したTurnが完了しても、作業が続いていれば残ります。残りは件数で示し、
保存時刻や待機の根拠が不明な場合に0件と表示することはありません。
経過時間は保存した開始時刻が基準です。最後の出力時刻は保存済みまたは新たに観測した
出力に基づき、時計の更新だけでDBを読み直しません。

作業がないときは、表示に余裕があれば `◉ 抱えている作業` に `なし` を付けた
見出しだけを1行表示します。Alt+Wか見出しのクリックで中身を開閉します（既定は開）。
作業があり、開いているときだけ、表示に余裕があれば `ui.live_work_rows` 行を
確保します（足りない分は空行）。

Shift+Tabで表示中の作業行、保留入力行、入力欄の順に移動します。行のクリックでも
選択できます。選択行は色なしでも反転・太字で示し、選択用の矢印は加えません。
Alt+Wは選択中の領域を開閉し、見出しのクリックでも開閉できます。開閉状態は
このUIプロセス内だけで保持します。Spaceでshellの出力抜粋を開閉します。
F6は選んだ作業の詳細フォーム、`o`は子の会話、Escは入力欄へ戻る操作です。
出力を開いてもコマンドは実行・停止しません。開いた出力は最大毎秒2回更新し、
追いつけない場合は末尾へ移ったことや復号の不確実さを表示します。
閉じた画面・別の画面に覆われた場合・会話切替では抜粋の購読を止めます。
F2の画面固定は従来どおりです。表示上限を超える作業や詳しい保存情報は`/status`やF8で
確認できます。

### 返信待ち

表示中のスレッドの`◉ 返信待ち`区画には、人への質問と他スレッドへの返信依頼がまとめて表示されます。既存の人／モデル印で区別し、質問文と現地時刻を確認できます。`ui.awaiting_human_rows`は固定表示行数（1〜10、既定1）です。Shift+Tabは作業中、保留中の入力、返信待ち、入力欄の順に移動し、空の区画は飛ばします。Alt+Wで最後に選んだ区画を折りたためます。この区画と`/replies`では、自分宛ての反映済みの依頼でEnterを押すと返信入力になり、Escでは下書きを保持します。他の宛先への依頼ではEnterで依頼の状態を開き、返信は行いません。`/replies`で「返信待ち」の一覧の続きも確認できます。

### 保留中の入力

作業領域と入力欄の間に`◉ 保留中の入力`を表示します。空のときは、表示に余裕が
あれば`なし`を付けた見出しだけを1行表示し、点滅しません。項目があり、開いている
ときだけ、本文に`ui.held_input_rows`で設定した行数（1〜10行、既定3行）を確保し、
足りない分は空行にします。小さい画面では表示を減らし、保存済み一覧の取得上限を
超えた分も含めて省略件数を示します。抜粋と保存済みの状態・理由を表示し、
狭いときは理由を短くする前に時刻を省きます。

印は人の入力が`›`、外部CLIまたは送信元不明が`⇥`、モデルからの入力が`↳`、
完了時に届ける予約が`↻`です。完了時の印は保存済みの予約・配信経緯に基づき、
元の`deliver`指定だけでは判断しません。復旧待ちへ移った入力も推測で予約扱い
しません。送信受付中の下書きは全文を複製せず、長さを制限した抜粋を表示します。

保留行のSpaceは保存済み原文、F6またはEnterは状態を非同期で取得します。
`d`は選んだ保存済みID、`a`はこの領域に実際に表示した保存済みIDの取消確認です。
保存前の送信受付行には、原文取得・取消対象の保存済みIDはまだありません。
`/queue`の一覧・原文・状態・取消、`/replies`、保存した下書きの復元は残ります。

### 会話の行の印

`▸` は回答、`▹` は呼出し、`⏵` は実行中、`◌` は観測不明、
`✓`・`✗`・`⊘` は終了結果、`⁂` は通知、`⬦` は要約、`>` は退避です。
背景の shell は「背景」と表示し、分かる場合は背景へ移した理由も出します。
経過時間は保存された shell の開始時刻を基準にします。
通知を Tab・矢印キーで選び、Enter で元の tool 行や子の会話へ移れます。
元の行が表示範囲外なら、その旨を表示します。F6 で保存済みの参照を確認できます。
種類の境目の空行は選択対象ではなく、続く tool の行は詰めたままです。

### providerのフィルターで未完了になった応答

プロバイダーが応答をフィルターで止めたり、リクエストを拒否したりした場合は、
Core は自動再送や添付の置き換えをせず、復旧待ちになります。保存された復旧理由では
`provider_policy` を確認できます。

応答が未完了のとき、保存済みの `incomplete_details.reason` と、providerが
返したフィルターの判定を有界な長さで表示します。`protected_material_code`
などの名前と値は翻訳・解釈しません。返ってこなかった項目は「不明」です。
カテゴリ名だけで判定の原因は断定しません。詳細、`turn get`、`run get` で
保存された事実を確認できます。表示上限による省略は明示され、保存原文は
既存の原文取得から確認できます。

理由が `content_filter` なら、明示的な再試行（毎回同じ判定とは限りません）、
指示を言い換えて再開、関連するツール出力や添付を外す、という手があります。
添付を外す操作は `/detach` です。既存ファイルの複写が目的なら、モデルに
本文を出力させず、shellの `cp` や `curl` で複写する方法もあります。成功を
保証したり、新しい副作用を許可したりする案内ではありません。未完了の終端
応答を受信済みなら自動再試行は行いません。通信中断の再試行方針は変更せず、
フィルターや再試行の新しい設定項目も追加しません。

`/replies` で「返信待ち」を開き、現在の会話で自分宛ての反映済み依頼を選び、返信先を確認して通常の送信キーで本文だけを返信できます。Escで返信モードを抜けても下書きは保持します。元の行には返事待ち・返事済み・返事なし・取消・相手削除の状態、返信行には元の依頼の抜粋を表示します。既存の送信者記号は変えません。[返信の操作](tui.md#replying-to-a-request)も参照してください。

### 端末の文字残りへの対処

ヘルプを閉じた後やスクロール中に文字が残る場合は、`[ui]` に
`clean_redraw = true` を設定し、Shellboy を再起動してください。
オーバーレイを閉じると画面全体を消去して再描画し、履歴の表示位置が動くと
左右端を含む移動行を消去して書き直します。追加の端末出力で操作が重くなる場合は
`false` に戻してください。ログのように差分が少ない履歴では出力量が増えるため、
既定値は `false`（無効）です。
どちらの値でも Ctrl+L による手動の
全再描画は使えます。`shellboy config check` で真偽値の設定を検証できます。

合成端末でのテストは、消去命令の出力とモデル上のセルを検証するものです。
フォントの実ピクセルを検証するものではなく、Windows 実機は未検証です。
お使いの端末とフォントで改善するかを確認し、結果をお知らせください。
