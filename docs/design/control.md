# ControlのDB受付と操作receipt

採用設計。受付・履歴選択・実行所有・停止・late応答の確定境界を具体化する。初期詳細設計・CLI契約・引継ぎ資料は非同梱。現行の境界は本書と [境界対応表](control-boundary-map.md) に示す。

StoreはDB専用workerへ短いtransactionを渡す。mutationとoperation receiptを一括commitし、commit後にwake_threads/stop_runs/retry_runsをControlへ返す。Store内でAPI要求・shell起動・停止・ファイル読取りを実行しない。operation IDはinstance UUIDとnonceを分けた文字列。保存済みIDはrequest commandと検証済みoriginのSHA-256 fingerprintを照合し、同内容なら保存済み結果の照会のみ、異内容はoperation_conflict。旧instanceの未記録IDはoperation_expired。変更/waitのpendingと未反映参照は保護する。終端結果は24時間経過後の保守/圧迫時に本文だけを回収できるがID/hash等を残し、同ID再送はoperation_expiredで再実行を拒否する。対象を変えない観測はreceiptを作らず再計算する。詳細は [operation設計](operation-observability.md)。

message受付はnode本文・receipt・Run/Turn割当を保存する。要求進行中の採用経路を変更しないよう、受付nodeを即thread_pathへ追加せず、driverが安全な入力境界で採用する。receipt.message_node_idはそのnode IDである。受理時に決まったRun/Turn割当は変更しない。停止中はheld＋未割当、復旧待ちへの機械メッセージはheld＋同Turn。人間新指示は同Turnの明示再開にする。委譲先への通常メッセージをretryへ変換しない。

Threadの親子関係は整理のための系譜であり、実行の所有を表さない。Runが所有するのは同じThread内のforeground shellとbackground shellだけ。予定はThreadに属する。別Threadへの委譲は返事を求めるメッセージを使う（#276）。

Thread設定のcwdは字句的絶対化し、既存AGENTS参照はcwd変更に追従させない。子作成・forkはAGENTS参照を親から継承する。model/profile変更はreasoning epochとprofile revisionを更新し、旧opaque reasoningの自動復活を防ぐ。実要求への採用はdriverの安全境界。

Thread削除は生存Runなしを確認し、Thread tombstone・root revision・再開可能なGC job・未実行receiptのcancelledを同transactionで確定する。node本体を直ちに消さず、共有経路・出典の到達性GCへ委ねる。停止要求もstopping保存を先に行い、返信後の実resource回収はControlの責務である。

停止中に保存された未割当held指示は、人間の新しい送信など、既存の受付規則に従う送信を明示再開境界とする。新Run/Turnへ一度だけ割り当て、次の準備で新指示と併せて取り込む。既割当receiptは動かさない。live recovery_waitへの非人間メッセージはcaller originの有無によらず既定で割当済みheldとし、`message send --resume-recovery`だけが送信transaction内で明示再開する。再開context eventにはcaller actorを保存し、人間UIの入力と`message reply`は既存の明示再開を保つ。公開契約にmessage.retryがないため、これを「明示再開」の具体化として採用する（原文7節の停止時保留・4節割当不変と整合）。

接続またはmodelが設定にも明示引数にもなければ、新規Thread作成をconfig_invalidとして拒否する。設定読込みと既存履歴読取りは利用可能。初回送信はThread作成と受付を同transactionにして、設定不備や保存失敗で空Threadだけを残さず下書きを保持する。存在しないprofileや空の仮modelを補わない。

## 人間UIの編集分岐・管理結果・終了選択

フォーク・依頼差替え、索引管理、停止・アプリ終了の採用契約を具体化する。保存済みのuser nodeを編集する時は、DB/file処理をUIスレッドで行わず、adapter workerで原文全文とその依頼に由来するactive添付参照を取得する。世代・元下書きrevisionを返信へ付け、遅い読込みで現在の入力を置き換えない。編集用には別の未送信下書きを作り、元下書きと元nodeを維持する。

Edited requests are refused while the source Thread has a live or stopping Run; the backend checks again inside the fork transaction. It never stops the Run. The original draft and node remain unchanged on refusal. After completion, the edit forks the prefix before the source request and atomically sends the new request with its attachments and settings.

通常Commandの成功結果を無言で捨てず、管理overlayへ対象操作とJSONを返す。Indexのpreviewは正確なscopeをtyped返信へ付け、API呼出し前の対象数・文字数・segment数と料金注意を確認できるようにする。別scopeの遅いpreviewで現在scopeへの実行同意を成立させない。backfill/retry/rebuildは明示scopeと人間の確認を経て既存の公開操作へ渡す。 IndexStatusのUI結果には独立したreadonly管理snapshotを補い、旧space一覧、選択space、scope別の未索引／部分索引／索引済み／coverage未検証を表示する。管理表示のall既定を過去分の実行許可へ転用せず、full rawの終端を確認していない対象を索引完了と推定しない。CLIの既存IndexStatus型は変更しない。

Quit受付時に新規受付と取消しを開始し、受付済み送信worker、所有処理、DB、診断・ownerの終了順序を保つ。終了futureを待つ間もUI操作受付を続け、`io.shutdown_grace_ms` を超えたら経過と「待機継続／強制終了」を表示する。待機継続は停止・保存処理を再実行せず同じfutureを待つ。強制終了は猶予後の明示選択に限り、terminalを復元して未保存・配下未回収の可能性を示し、通常のjoin/runtime破棄待ちへ戻らない。正常終了と保存失敗は既存Resultで区別する。

UIのtool回数はtool_call受付数ではなく、実OS spawn後に保存した `shell_execution.shell_json.spawned` を数える。completed Turnとlive Runの所有背景処理を区別し、背景処理中・停止処理中を状態へ表示する。

検証: `cargo test --test frontend` の8件で、64 KiBを超える元依頼の全文取得、最初の依頼前へのfork、読込み後の新Runに対する再同意、管理結果、previewのtyped scope、猶予後の待機／強制選択、実spawn回数と背景表示を確認する。実端末での強制終了・全OS回収・性能判定はこのadapter局所試験から達成としない。

### 追加の状態観測と要求境界

Threadのcwd/connection/model/effortの実変更は、同じtransactionで`event(kind=context_changed)`へ変更前後と操作者IDを保存する。Originの認証tokenは含めない。Run開始、Turn開始/前回Turn終了、明示復旧再開、Turnごとの指示ファイル観測にも時刻とローカルtimezone offsetを保存する。固定system prefixへ時刻を追加しない。

context通知は、それ自体ではdeliveryを作らず、既に実行可能なTurnのモデル要求境界でのみ現在Runへ割り当てる。背景処理待ち/復旧待ちを解除せず、通信失敗では未処理を維持する。次Runでも未処理通知を引き継ぎ、正常completed応答の採用transactionでのみ処理済みにする。指示の差分通知はパス/hash/存在状態であり、ファイル監視はしない。通常shell結果は開始/終了時刻と経過msを含める。

### 実行所有に対する停止・stdin操作

原文Shellboy §10の「他者所有の独立チャットをエージェントが再試行・強制終了する権限は持たない」を、Run停止とshellの副作用操作にも適用する。originなしの人間は任意対象を操作できる。検証済みモデルoriginは、自Runと現在の所有辺で到達する子孫Runだけを停止し、その所有shellだけへwrite/EOF/stopを送れる。get/readは既存の履歴照会範囲を維持する。retryは復旧判断の規則どおり直属親または人間に限る。独立チャットへのmessage送信を停止権限へ転用しない。

正本DB保存失敗はUIの下書き保存workerからもControlへ伝える。表示キュー満杯や照会対象消滅を保存障害と混同しない。致命失敗の受付停止・index取消は最初のawait前に確定し、shell停止はobserverから独立したtaskが保持する。read observerの取消しで停止まで中断しない。index worker/collectorのjoinは通常終了の責務として残し、observer取消でjoin handleを失わない。

## 状態境界の規範表

採用状態: レビューW3/SP2/R1-2の実装照合基準（2026-10-25）。
[適用仕様](effective-spec.md) の受付・所有・遅着契約を具体化する。
この表は汎用遷移エンジンを追加する仕様ではない。既存のdomainごとの関数/DB transactionを対応させる。
[実装と代表回帰の対応表](control-boundary-map.md)で各境界の保存・所有入口を追跡する。
未修正の実装を表へ追認しない。特にTurn waitingの保存、通常終了の復旧待ち情報、重複kickの処置は
台帳C3/C5/C6とR1-2で実装/回帰の証拠を別途必要とする。

「保存→通知」はcommit成功後のみ通知/副作用開始という順序を表す。状態の前提検査と更新は同じControl順序/transactionに置く。
`UPDATE 0 rows` は一律エラーではない。対象不存在、世代不一致、既に同じ終端、取消し済みを再読して区別し、
不正入力は対象/状態の操作エラー、取消し/lateは不採用、保存障害だけをsave_failedにする。

| 対象・契機 | 前状態 → 後状態 / 保存点 | 禁止・重複・遅着 | 通知・UI / 終了・再起動 |
|---|---|---|---|
| message新規受付 | 宛先/所有を検査しnode・receipt・割当を一括保存→accepted、又はheld/pending | 削除との先後をDBで決定。同IDは照会だけ。割当済みRun/Turnを変更しない | 保存後に受付、必要なDriverだけwake。未保存ならdraft保持 |
| message反映 | accepted→appliedを正常なモデル入力反映境界で保存。heldは明示再受付でacceptedへ戻した後に反映 | 反映前の設定変更/通知で勝手にappliedへしない。取消しと二重反映を防ぐ | 回答の成功とは別。未反映は停止/再起動情報へ残す |
| message取消し | 未反映→cancelled。停止中の新規受付はheld/未割当 | 既にappliedな事実を書き換えない。割当の再利用禁止 | 理由と保全された本文を照会可能にする |
| Run開始 | 未実行→liveを割当/所有辺と保存 | stoppingの親へ子を増やさない。他者所有Runを奪わない | commit後Driverを一つだけ起動。Thread系譜と所有辺は別 |
| Run継続/正常終了 | live→live又はcompleted。未完Turn/所有実行/未処理指示通知がないことを同順序で確認 | 回答だけでRun完了にしない。完了直前の追加指示の先後を保存 | Turn completed＋Run liveなら背景処理中。終了資源は解放 |
| Run停止受付 | live→stoppingを保存し所有木の新規開始を禁止 | 重複stopは既存状態を返す。終端Runを復活させない | 受付後停止。self stopは返信/有限猶予を先に確保 |
| Run停止完了/致命失敗 | 停止はlive/stopping→stopped。配下の回収と結果保存後に終端。failedは既知終端として保持し、要求失敗を一律変換しない | 独立ThreadのRunを止めない。停止を最終回答で偽装しない | 上から停止要求、下から解放確認。未確認は理由付き |
| Turn開始/準備 | 新規又は明示retryのrecovery_wait→preparing、準備成立→running | prepare世代/選択/profile不一致は採用しない。API直前にも検査 | 準備中を表示。AGENTS snapshotは同Turn retryで維持 |
| Turn明示wait | running→waiting。モデル実行の成立待ちの登録境界で保存 | 外部人間の観測やbackground shellだけでTurn待機にしない | UIは対象の待機を表す。元Runはlive |
| Turn待機解除 | waiting→runningを成立/timeout/interrupted/取消しの確定に合わせ保存 | 一度だけ解除、待機辺除去。終端/世代不一致なら再開しない | 結果をモデルへ返す。timeoutは対象停止ではない |
| Turn復旧待ち | preparing/running/waiting→recovery_wait、原因と未確認情報を保存 | 設定変更/通常機械message/時間で再開しない | 原因・対象・保全・次の操作。直属親又は人間が判断 |
| Turn明示新指示 | recovery_wait→preparing。同Turnの人間新指示を保存し明示再開 | 普通の親messageをretryへ変換しない。既受付割当は不変 | 元message保持。新指示とretryの選択を区別 |
| Turn正常回答 | running→completed、回答node/attempt採用と保存 | 正常completedでtool callなし。phaseだけで復旧待ちへしない | Turn回答通知。背景所有があればRunはlive |
| Turn停止/終端失敗 | 進行状態→stopped、理由を保存。failedは既知終端として保持し、通常の準備/通信失敗はrecovery_wait | 終端から遅い回答を採用しない。根拠なしにfailedへ変換しない | 停止した子に架空回答を生成させない |
| attempt開始/終端 | preparing→inflight→completed/failed/incomplete/cancelled | 保存済み世代を検査。cancel/lateは最終回答へ混ぜない。未知失敗をcontext超過へしない | 試行失敗と操作受付の結果は別。中断情報は残す |
| tool group実行 | 全形式検証→call直列実行→全call result保存→次要求 | 後続取消しも対応result必須。1callの結果を次callの結果と混同しない | call/result対応で表示。重複kickで実行を増やさない |
| shell起動 | starting保存→spawn→running保存 | DB受付前spawn禁止、取消し後spawn禁止 | 実spawnを数える。cwdは起動snapshot |
| shell出力/終了 | running/stoppingでraw batch保存→drain→exited/failed/stoppedとoutput_complete保存 | process exitだけで出力完了としない。stream decoder/raw cursorは別 | 原文保存後に完了通知。observer取消しは回収taskを取消さない |
| shell背景化 | foreground表示/待機を解除しshellは生存、未実行callはcancelled結果 | 通常完了通知で勝手に背景化しない。後続callを実spawnしない | 対象継続と取消件数をUI/モデルへ通知 |
| receipt受付/結果 | 未記録→pending意図/受付結果を副作用前保存→結果確定 | 同ID同要求は共有/再生、異要求conflict。結果不明pendingで副作用を再実行しない | 受付とdownstreamを別表示。旧instanceは照会だけ |
| wait観測 | 登録/状態確認→satisfied/timeout/interrupted/recovery_wait/unavailableを一度確定 | 循環を先に拒否。通知は再読のきっかけ、timeout境界も最終確認 | observer終了で対象を止めない。辺/保留情報を解放。詳細はwait設計 |
| 添付受付/採用 | source nodeとref一括保存→安全境界で反映 | 人間messageへ付替えない。tool group全結果より前にモデル添付を入れない | 所属/選択/実体版を別表示。欠落時は元位置に実体を送らず、状態は末尾に通知 |
| 添付prepare | 選択/profile/sourceの世代検査→現在実体を準備→API直前再確認 | 更新/消失/取消しでstale bufferを送らない。既確定所属/順序は維持 | 送信pinは要求終了で解放。失敗は同messageを保持 |
| managed画像 | creating→ready/failed、ready→deleting→deletedを保存 | deletingへ入った後pin/再活性化禁止 | unlinkはfile worker。再起動で掃除継続、外部原本は削除しない |
| index job | pending→running→done/failed。共通障害ではspace pause | source版/space不一致のlate embedding不採用。過去全体を暗黙索引しない | 原文/vecを同transaction。失敗数/明示retryを表示 |
| summary/spill採用 | 対象snapshot→生成→世代/選択CAS→completed置換と出典/新経路を一括保存 | 取消し/停止後のlate要約を採用しない。通常keepと安全境界を混同しない | 原経路/出典へ到達可能。復旧待ちの手動compactは自動再開しない |
| GC batch | root snapshot/revision/pin確認→有限batchで回収/進捗保存 | 新root/共有/fork/未完了回答の保護を省略しない。revision変化は再評価 | 原文回収はtombstone理由。rawとcanonical索引の寿命を区別 |
| draft送信/返信 | 本文/添付/revision snapshot→commit成功で同revisionだけ解除 | 古い成功/拒否で次draftを消さない。queue拒否も元内容を保持 | 受付/準備/失敗を視覚識別。Thread切替も世代付き返信 |
| アプリ通常終了 | Quit受付成立→新規受付停止→所有回収→DB drain/close→lock解放 | queue拒否ならquitting表示へ進めない。終了処理を重ねない | 復旧待ちの原因/不確実情報を停止理由だけで上書きしない |
| アプリ保存障害 | 未決着の確定保存の失敗、またはcleanup `ROLLBACK` 失敗→受付停止/所有停止→可能な診断と終了 | 一般操作エラー/queue満杯/lateを正本保存障害に昇格しない。transactionがrollback済みで外部効果のない操作の `SQLITE_FULL/BUSY/LOCKED/INTERRUPT` はその操作の失敗に留める（[SQLite failure scope](storage.md#sqlite-failure-scope)） | 未保存本文と保存済み受付を区別。通常成功として終了しない |
| アプリ強制終了 | 猶予超過→F→Yの明示確定→端末復元/終了 | 通常Quitへ不要な同意を増やさない。古いPIDを停止しない | 未保存/配下未回収の可能性を通知。孤児完全回収は保証外 |
| 次回起動 | 所有lock取得→DB/版確認→旧未終端snapshot保存→中断/結果未確認の終端化 | 自動API/shell再実行なし。旧receiptの割当を書き換えない | 新指示時に新Run/Turn。旧子/待機/未反映/復旧理由は原文へ到達可能 |

境界試験は表の前後を入れ替える代表順序、保存失敗、取消し、late応答、重複操作を選ぶ。
全組合せを無差別生成せず、台帳の対象IDへ実装commitと試験を接続する。
表を書いただけではW3.4やC6を完了としない。本書の状態境界表、[wait](wait.md)、[runtime](runtime.md)、
[operation](operation-observability.md)、[添付](attachment-provenance.md)、[GC](gc.md) を併せて照合する。

## 復旧再試行とforeground解除

明示retryはTurnの世代更新をcommit後、対象Threadへ一度だけquiet wakeする。新しい人間入力による割込みではなく、重複kickやRun IDからの二重解決を行わない。

foreground解除は現在call専用の単一値watchで渡す。Run共通Notifyのpermitを再利用せず、完了／背景化／割込みのどの結果でもcall終了時にsenderを解除する。完了と重なった人間の背景化や古い割込みを後のcallへ配送しない。`background` は現在受信者へ配送できたときだけ成功する。 collector完了を選んだ時点でsenderを解除し、結果のexcerpt読取待ちをforeground実行と扱わない。追加指示の通知は合流し、人間の背景化が未消費の追加指示通知に拒否されたり、後着通知に上書きされたりしない。値はcall終了で破棄し、他callへ持ち越さない（PR1-14）。

追加指示は保存済みreceiptを正本とする。call専用受信者の登録後に同Turnの未反映accepted receiptを再確認し、モデル要求中〜call登録前の受付もforegroundを解除する。登録後の受付はそのcallのwatchへ通知し、受信時にもaccepted状態を再確認する。既反映入力の遅いkickは解除せず、同じcallの次の正当な通知を受け続ける。既にモデルへ反映したreceiptを後続callの割込みにせず、未実行callの取消結果は既存tool group境界で保存する。内部のrelease理由enumと単一値watchは既存DriverSlotの3つの通知／フラグを置換する局所同期であり、新しい業務event・表・worker・依存を追加しない。


### AGENTS snapshotのbyte数と再読込（P7）

各新Turnは有限control-file workerで現ファイルを8MiB上限付き読取・hashし、同Turnのretryは
保存済みsnapshotを再利用する。mtime/sizeだけでは同属性の内容差替えを検出できないため、
stat一致だけによるTurn間cache省略は採用しない。UI threadでの読取/hashや追加RAM cacheは置かない。
snapshot.sizeは読み取ったUTF-8本文の実byte数とし、読取前statの長さを本文の長さと偽らない。
modifiedは読取前に観測した属性であり、読取中の編集がない保証や原子ファイルsnapshotの証明ではない。
The in-memory field remains; new snapshots no longer persist it (#395).
stat後の増加でも実読取8MiB上限を適用し、元の本文/hashを変更しない。将来cacheを導入する場合は、
同size/mtimeの差替え検出を失わず、Turn固定snapshotと追加RAM予算を両立できることを再検証する。


### 通常終了前の中断context保全（C5）

通常終了も、既受付送信/下書きの保全後、Run停止・wait解除より先に既存interruption_contextを保存する。
再起動時と同じ有界projection/source nodeを使い、理由はapp_shutdown、actorはshutdownとして区別する。
これは停止開始前の保存事実であり、shellの最終終了codeや副作用の確定を捏造しない。元の復旧理由、
待機条件、shell/未反映messageへの参照を残し、次回の明示人間入力へ既存replayで渡す。

Controlの既存OnceCellを1 fieldだけ追加してcapture結果を共有し、Frontendとshutdown本体の二重保存を防ぐ。
保存成功/失敗のどちらでも停止とdrainは実施し、保全失敗は終了結果へ伝播する。同期begin_shutdownは
保存障害時の緊急停止として維持し、通常Frontendは非UI threadで保存付き停止経路を呼ぶ。
DB保存が詰まる間は所有処理が継続し得るが、UI/IPCの新規受付は既に閉じ、既存grace/forceはこの段階も観測する。
新しいworker/表/event/公開操作を追加しない。再起動時は既にstoppedのRunを自動再開せず、保存contextも重複生成しない。
drainで停止するRunにもapp_shutdownを保存し、人間のexplicit_stopを上書きしない。
shutdownの順序は、freezeでstart gateを閉じ、既受付処理の完了後に中断contextをcaptureし、`begin_shutdown`がstop tokenをcancelし、そのdrainがRunをstopped/app_shutdownで保存する、である。gateが閉じた後は、どのRunもcompletedにならず、captureより前にdrainもされない。handlerやshellの終了（shutdown自身が起こす）でも、idleのRunはtokenまたはnudgeを待ち（nudgeにも同じ答えを返す）、tokenの後にdrain（失敗時はfinish_drained_shutdown、crash後は起動時recovery）がstoppedを書く唯一の経路となる（#759）。

captureはUI/IPC入口を閉じ、既受付send workerとdraft保存workerを完了させた後に実行する。
前方保存やcaptureが詰まる間、既所有処理はまだ継続し得る。既存grace/forceがこの非UI async区間全体を観測し、
強制終了では保全・回収未完の可能性を明示する。保存失敗でもearly returnせず、既存storage failure経路で
停止して、wait解除・shell回収・owner closeまで進み、終了結果へ失敗を返す。
shutdownのsource projectionはstartup_stateをplanned_stateとして示し、停止前の観測と予定を最終結果から区別する。
保存済みexplicit_stopがあればRun/projectionとも上書きしない。


C5の受付境界は新規admission close→既受付のcontext mutation完了→snapshot→cancel/drainの順とする。
既存RequestGuardへ分類とcontext件数を追加し、通常のThread/Run/入力/添付/圧縮操作、UI送信・編集・再読込を数える。
file準備待ち中もguardを持ち、保存結果または失敗が確定してDropされるまでcaptureを待つ。
Waitと長時間runtime readはこの件数に含めず、snapshot後のcancel/drainで終える。
新しい並列registryやguardは作らず、既存active_requestsは全要求drain用のまま保つ。
追加は受付closeのatomic flagとcontext件数のatomic counter各一個で、件数は現存する既受付worker数だけ、
増減責任は既存guardの生成/Dropに限定し、既存Notifyで待機を解除する。close再確認により受付競合を拒否する。
この前段待機も既存grace/Forceの対象であり、Forceはsnapshot完了を保証せず上書きできる。
mutationの保存失敗は既存SaveFailed診断・停止責務を保ち、captureの成否にかかわらず最終drainを実施する。

受付closeとcontext counterの増減・capture側確認はSeqCstの一つの全順序に揃える。
先着guardはclose後の件数確認に含まれ、close後着のguardは二度目の受付確認で必ず拒否される。
線形化点は成功するguardの二度目close確認と、prepare側のclose store＋件数ゼロ確認であり、
別atomicのRelease/Acquireだけで双方が古い値を読むstore-buffering順序を許さない。


`RequestAdmission` (#411 candidate 2) owns Core's closed flag, both request
counts, and the guard. A guard retains only admission state; it does not retain
Control, the shell supervisor, or the database. Control still orders shell-gate
close, request close, capture, and cancellation. IPC slot admission is separate.
The drain registers its notification before checking for zero; the guard drops
the active and applicable context count before checking close and waking.

For this extraction, the published baseline is `b0f0679997` (2,265 lines in
`src/control.rs`), not the audit snapshot (2,219). The approved review basis is
one owner with unchanged ordering, not the earlier 2,175-line stop. On the
published baseline the file shrinks to 2,211 lines (-54); the mechanical change
grows by 67 lines overall. This supersedes the sizing stop in [#411's sizing
trace](https://github.com/tya5/shellboy/issues/411#issuecomment-7135742736);
unrelated code is not moved to meet the old estimate.

UI edits never stop the source Run; an active Run causes a retryable refusal. The existing admission guard and draft retention boundaries still apply.

## B06 状態遷移整理の順序（R1-2〜R1-6）

DBを唯一の状態正本として維持する。最初にmodel_attemptの既存終端UPDATEをcontrol::stateへ移し、SQL bytes/前状態predicate/引数順・呼出し側transaction・変更行数の扱いを保持する。failed/completed/incomplete/run取消し/前instance中断は別の意味を持つ関数とし、共通の汎用setterや別の状態engineは作らない。attempt INSERTはTurn snapshot/添付admissionの原子的境界に残し、driver phase抽出時に扱う。

前状態/CASと0行の意味はこの純構造変更に混ぜず、各確定境界で別に監査する。0行を一律InvalidState/SaveFailedにせず、冪等終端・generation失効・競合・未存在を区別する。C5の通常停止context保存と前instance復旧、C6 explicit waitのwaiting、C3 foreground token、既存overflow/添付/late-response修正は再実装しない。終了順序を整理目的で変えない。

context-limit時は、削減処理を始める前にattemptのfailed/rawを保存する。削減のno_target等で同じ失敗を復旧情報へ渡す既知のfailed→incomplete再分類を、一般的なlate応答と混同しない。最終分類を遅延して一度だけ保存する案は、削減中の障害/取消しで監査情報を失うおそれがあり採用しない。前状態制約を足す際はこの再分類を明示し、completed/cancelledの復活防止、generation/Turnの失効、正常停止/前instance中断の違いを別々に検証する。

## Driver要求ループの段階整理（R1-3）

OverflowBudgetは従来のTurn ID/generation/stageの3局所値を所有し、同じTurn/generation内のHTTP要求で予算を共有する。失敗/rawの永続保存後にold-groups段階を消費し、no_target又は2度目の超過でcurrent-suffix段階へ進む。最大二段階、明示context超過だけを削減し、同Turnの追加要求や正常stream開始で予算をリセットしない。Turn又はgenerationが変わった場合だけリセットする。これは既存Driverの一時的な再試行予算であり、Run/Turnの状態正本や新engine/workerではない。既存spill_and_summarizeのM7境界・進捗判断は再実装しない。

要求ごとの準備はrequest moduleへ分離する。Instructionsは従来のTurn ID/本文（不在も含む）の2局所値を所有し、初回観測の保存後にsnapshotを取り直してからHTTPへ進む。prepare_attemptは接続/添付/入力構築とadmissionを順に行い、既存4局所値をAdmittedRequestとして返す。Snapshot::admit_attempt_txは世代/selection/profileの照合、running遷移、attempt INSERT、添付admissionを同一transactionに保つ。競合は再snapshot、準備失敗は共通fail_turnで既存の復旧保存後に元errorを返す。DB障害時のerror優先順位を変えない。新しい業務状態・worker・公開型・個別依存注入は追加しない。

stream_responseは既存32件channelとdelta配送だけを所有し、終了したHTTP future/channelを戻る時点で解放する。既存AttemptFailureの有限partial/items/rawをそのまま返し、独自のerror箱やdecoderを追加しない。replay ReadPinの解放は呼出し側でHTTP終了直後、取消確認・削減・採用より前に保つ。添付のPreparedAttachmentsは準備失敗の復旧中も保持し、成功時は採用transactionのmark_successまで保持する。

adoption moduleはresponse/receipt/event/tool-group/添付成功を既存の一つのtransactionで確定し、その後にindex wake、Thread変更通知、owner通知を行う。tools moduleは全callのencoding/initial inputを最初の副作用より前に検証し、直列実行・残りの取消結果保存・group完了・添付配送を順に所有する。overflowのHTTP失敗出口も既存のraw保存→有限削減→再snapshot又はincomplete復旧にまとめる。drain/停止は呼出し側の既存境界に残す。driveは90行（元約350行）で、80行目標のための一回限りの引数包みや新TurnLoop engineを追加しない。

元レビューの物理行数目安（drive 80行、総行数+5%以内）は採用の絶対条件にしない。今回のdriveは90行で、元の巨大1行closureを分ける関数signature/展開によりmodule合計の物理行数は増える。SQL literalの集合・DB transaction数・HTTP要求数・永続/メモリ業務stateは増やさず、行数のためにSQLを再び1行へ圧縮したり一回限りの転送wrapperを置かない。recover(None)の共通出口はfail_turnに揃える一方、admit_attempt自身の直接利用時にも失敗を保存する既存C8境界は保持し、単なる呼出し数目標のために外さない。

## model_attempt終端のCAS（R1-2）

終端書込みはattemptの前状態と、attempt.generation＝所属Turn.generation、生存Run、対応するTurn状態を同じUPDATEで照合する。completeはinflightから、failはpreparing/inflightから、incompleteはpreparing/inflightに加え既知のcontext-limit failedから許可する。incompleteはrecover_turn_txの後に呼ぶためrecovery_waitも許可する。completed/cancelledの監査fieldsを遅着失敗で上書きせず、古いgenerationの応答を新しいTurnへ採用しない。

変更行数と保存状態から型付きのApplied/AlreadyApplied/Obsoleteを区別する。同じ終端への再保存は既存本文・時刻を保持し、終了済み又は世代/Run/Turn失効はObsoleteとする。未存在はTargetUnavailable、未知又は現在の遷移で許可しない前状態はInvalidState、現存する許可済み前状態なのに変更されない場合はOperationConflictとし、真のDB障害だけSaveFailedへ伝える。adoptはAppliedだけを新node/result採用へ進め、失効したoverflow失敗は削減しない。recoverは既存の遅着raw監査nodeとroot revision保全を維持し、attemptの終端不変性と監査の保持を分ける。追加の永続state/schema/workerは作らず、既存AttemptStateを分類に再利用する。

### 終端の保存責務と順序の集約

Turn復旧と親への単発通知、所有資源の回収後に行うRun群の停止確定、前instanceの中断確定、Control終了時の最終fallbackをcontrol::stateへ移す。それぞれの既存SQL・transaction・条件・呼出し順・各時刻採取箇所を保持する。停止確定は所有木の凍結/子driverとshellの取消し/生存handle消滅を待った後だけ呼ぶ。前instance中断はbounded context保存後、旧attemptをincompleteにし、自動再実行しない。通常終了のfallbackは既所有workerと受付をdrainした後に呼び、既存のstop reasonを保持する。

異なる終端を一つの理由flag付き万能関数へ統合せず、state module内で責務を揃えた別の境界関数にする。通常停止のcancelledと前instanceの結果不確実なincomplete、既受付receipt/添付のhold範囲を混同しない。ownerへの通知も同じcaller transaction内で行い、停止前snapshot、取消し、最終保存の前後を整理目的で動かさない。

状態集合の分岐は既存AttemptState/TurnState/RunStateと有限のACTIVE_ATTEMPTS/REQUEST_TURNSを再利用する。SQLの前状態は各境界のstatic文に明示し、型付き遷移行列で照合する。元レビューの「状態集合の文字列0件」を達成するための動的SQL組立てやSQL断片macro/汎用遷移DSLは採らない。実際の判定/保存責務とtransactionの見通しを優先する。

### 前状態backstopと再保存（R1-2）

同一transactionの既存witness検査を残し、attempt admissionのTurn-running、人間によるrecovery_wait再開、正常Run/Turn完了、tool-call起動/結果、tool-group完了、shell spawn失敗/collector完了にも前状態条件を置く。正常経路は既存の一回のUPDATEのままで、0件の場合だけ同じDB job内で保存状態を読み分ける。再保存したRun/Turnのended_atや回答nodeを変更しない。同じ回答は冪等、別回答はOperationConflict、停止/終端への遅い完了は失効、対象不在はTargetUnavailable、未知の保存状態はInvalidStateとする。admit/採用のgeneration/selection/profile検査は従来の同一transactionに残す。

既にrunning/completedのtool-callは新しいshell_execution INSERTをrollbackし、OS spawnへ進めない。正常な全call検証→直列実行→取消しを含む全result保存の順序は維持する。tool-groupの完了再保存は添付採用/通知を重複させない。collectorの完了再保存は確定済み終了情報・completion JSON・単発event/deliveryを保持する。spawn失敗はstartingに加え保存済stop intentのstoppingからも確定し、collectorのないstopping executionを残さない。既にexited/failed/stoppedならその事実を上書きしない。raw batchの保存/通知とdrain/output_completeの意味は変えない。公開型・永続形式・worker・再実行は追加しない。

## 生存handleの所有（R1-5）

LiveRegistryは既存のdriver/Shell登録mapを所有し、単一Runの取消し、凍結済み所有木の取消しと生存確認、全shellへの停止通知をまとめる。単なるfield束ではなく、停止をどのhandleへ配送し、現在のdriver自身を待機対象から除外するかをここで扱う。DBのRun/Turn状態を複製する状態engineは追加しない。通常の単一Run停止ではThread keyによるdriver検索を保ち、全driver走査へ変更しない。所有木は従来のHashSetを再利用する。

Controlの既存2登録mapを一つのArc<LiveRegistry>へ移す。保有要素は従来どおり現存する登録だけで、追加queue/cache/worker/Run上限を設けない。Unix shell起動のfd headroom（#450）はShellSupervisorの開始受付点で生存値を読む無状態検査で、Registryに上限・予約・queueを加えない。Registryはprivate map内で登録または既存slotへのnudge/interrupt、slot ID照合後の削除、foreground解除、shell handleの登録/削除/clone/停止を所有する。新規slotのUUID・child token・Notify・foregroundは未登録時だけ同じguard内で生成し、既存slotへのnudge/interruptもguard内で行う。Control/DriverはDB観測・spawn・既存changed通知・owner nudge・遅着work再確認を保持する。DB内の停止凍結→handle取消し→通知を先に登録した生存確認loop→終端保存の順序を変えない。2つのmap guardを同時に保持せず、通常停止とshutdownのlock順を保つ。UI側のbegin_shutdownはtry_lockだけで停止通知し、I/Oやlock待ちを置かない。

保存障害時の停止taskはRegistryのArcを所有し、読取observer取消しでshell停止を失わない既存C1境界を保持する。このArcはControlへの逆参照を持たず、新しい寿命cycleを作らない。maintenance/index workerをfield束にする抽出は行わない。

### runtime要求の所有と配送（R1-5）

runtime moduleは既存Control implの要求dedup、永続intent予約/結果確定、自己shell停止のreply graceと起動時intent再適用をまとめる。ModelListの接続解決/明示Thread検証/切断取消しと、Waitの観測/失敗時release reason保存は別の処理として読めるようにする。Stop/EOFは既存の保存後handle配送を共有し、各commandの認可、保存、通知、実副作用の順序を変えない。

RuntimeOperation mapは既存Controlに残す。別のRegistry classへControl/Store/stop/reply graceを再注入するとfield転送だけが増え、起動中shellとの必須lock順序（operation登録解除を保有したままshell handle照合）を隠すため採らない。既受付mutationを所有する既存workerとwatch結果共有を維持し、observer切断でworkerを取消さない。既保存の結果は新しい停止効果やgraceを作らず、成功した自己停止だけ結果公開→grace→登録解除/handle停止の順を守る。再適用は登録済みgrace ownerを一度だけsnapshotし、失敗ownerで別の成功ownerの猶予を失わせない。公開wire/永続形式、mapやworkerの数、取消し範囲は増やさない。

応答のJSON値化はencode_resultへまとめ、操作ごとの既存error codeと文言を引数で保持する。shellのIoFailedと管理系のInvalidStateを一律化しない。このhelperは値の直列化だけを所有し、receiptの有限frame検査/保存やHTTPエラー分類は別の既存境界に残す。

元レビューのfield数/参照数目安は絶対条件にしない。LiveRegistryの停止・生存確認は実際の重複責務を減らす一方、runtime map、maintenance、index workerの寿命を数字のために同じ箱へ入れない。関連するshutdownのdrain順序と実際のhandle所有が明示できる範囲を採用する。

### 受付済みIPC callの決着（#714）

受付済みcallは返信、型付き拒否、接続終了のいずれかで決着する。transportは要求frameをdispatchした後、返信とpeer読取を同時に待ち、peer EOFでcallを終える。このときdrop guardが`disconnected`を取消す。返信senderが失われたcallは`reply_sender_dropped`で返る。作業枠の不足は待ち行列を作らず、即時の`work_admission`拒否で返す。

receipt不要のread-only観測（Database/StatusProjection route）は、operation登録時に`disconnected`の子tokenを作る。この経路のinspection worker待ち、writer laneの観測受付、hold/wait待機、読取後のcontrol file worker待ちはすべてこのtokenを受け取る。caller切断で待機はcallと共に捨てられ、IPC作業枠が戻る。開始済みのinspection readではSQLiteをprogress hookで中断し、有限の後始末だけを待つ。file worker上で開始済みの有限な投影は、worker側で完了して枠を返す。このためinspection worker待ちはcallerのtokenを必須とし、tokenなしの観測待ちを作らない。

締切、timer、再試行、枠の拡大は決着の手段にしない。callerが残る限り、待機は作業完了の返信か型付き拒否で終わる。受付済みmutationとFinish分類のruntime観測（IndexStatus、attempt未指定のAgentTurnWait pull）は、observer切断で取消さない（R3-3、pullのreceipt）。これらは有限のread、又はそれぞれの待機期限で終わる。

## 送信の割当判断（R1-6）

assign_messageは送信transaction内のRun/Turn割当・明示再開・hold判断を所有し、MessageAssignmentとして従来の6局所結果を返す。停止中Runへの入力は未割当heldのまま、recovery_waitへの非人間入力は既定で割当済みheldのままとする。`message send --resume-recovery` だけが機械入力からの明示再開を許可する。`recovery_resumed` eventにはcaller originをactorとして保存する。外部CLIのcaller-less明示再開は`external_cli` actorとし、人間replyは`human`、model callerはshell actorとする。人間入力は従来どおり明示再開とする。この通常送信経路では人間入力またはopt-in機械入力だけが同Turnの世代を進め、また人間/生存する直接ownerの明示再始動だけが従来の未割当heldを新Run/Turnへ割り当てる。既に割当済みreceiptの帰属は変更しない。親owner認可、context記録、held receipt再受付、Run/Turn生成は元のSQL・時刻/ID採取順序で同一transactionに残し、user node/索引許可/receipt保存/Thread revision更新/wake効果の順序を変えない。

TxCtxは追加しない。既存Transactionの借用、caller、operation ID、時刻をまとめるだけでは新しい振る舞いの所有にならず、順序やerrorの意味が異なる呼出しへ汎用引数束を渡す層が増える。Run/Turn生成はcallerのclock回数と時刻を保持して共通保存境界だけをまとめ、明示の割当policyとdriverの自発イベント処理の境界を保つ。query/receiptは既採用P2のread-only境界を維持し、今回の整理で新しいreceiptや暗黙処理を追加しない。

### 中断snapshotの保存責務（R1-6）

起動/終了時のcapture_interrupted_contextをcontrol::interruptionへ移し、同じtransaction内で状態確定より先に呼ぶ境界を保つ。起動はprevious_instance_interrupted/startup、通常終了はapp_shutdown/shutdownのままとし、既存stop reasonとplanned_state/startup_stateの区別を維持する。Controlの受付drain→snapshot一度保存→取消し→所有資源drain→終端fallback、起動時のsnapshot→旧work中断→旧queue整理の順を変更しない。既存の失敗時rollback・再保存しないOnceCell契約も保持する。

SectionWriterはsection単位のpreview/count、原文chunkのflush、保存済みdetail参照を所有する。preview64件/detail参照64件/待機条件preview4件、原文chunkの32件又は元入力65536byte到達という既存しきい値を名前付き定数で保持する（1原文自体を切断するbyte上限へ変更しない）。stop reason/planned_stateの変換は原文chunk保存より先、previewの条件切詰めは原文複製より後とし、待機原本は個別interrupted_waitのまま二重保存しない。最後の未満chunkも同じtransactionでflushする。snapshot対象/並び順とcredentialsを含めないallowlistは不変で、新queue/schema/workerやsnapshot再要求は追加しない。

### 局所SQLの見通し（R1-4/R1-6）

中断対象の選定、各section、待機原本、context event保存の9 SQLは用途別のmodule内定数へ置き、列・join・前状態・順序を複数行で読めるようにする。quoted値を含むSQL token列とplaceholder位置は元の文に一致させ、query/transaction数や保存JSONを変えない。driverのprepare/admit/adopt/recoverなどの命名したtransaction責務と組み合わせ、保存順序を追える形を優先する。1回だけ使うqueryのための転送wrapperやrepository層は追加しない。

元レビュー時点の長行数（105→15未満）は現在の機能追加を含む全control moduleへ機械的に適用しない。今回変更した境界の長大closure/SQLを対象に整理し、独立した固有queryやtest fixtureの行を数字だけのために分割する変更を避ける。SQLの意味を隠す汎用query builderも採らない。

## foreground解除のUI/モデル通知（F14/A03）

採用: 人間操作による完了待ち解除を以下の契約とする。背景化と追加指示によるforeground待機解除は対象shellを停止せず、既存tool resultへreason/execution_idを保存し、同じgroupの未実行callにもcancelled結果を保存する。TUIは、受理した履歴ページで新たに確認した保存済みtool resultから通知を表示する。非公開のEngineEvent::Noticeを購読せず、ページから確認できないgroup全体の取消件数は表示しない。モデルへの次要求には保存済みのcall対応結果を渡す。明示background起動や通常完了、他callの古い通知を人間の背景化と表示しない。

追加の永続event/queue/worker/公開型は作らず、group処理中だけ既存ForegroundReleaseと対象IDの局所値を持つ。通知は解除時に観測した操作結果であり、以後のprocess生存や成功完了を保証しない。後続の実終了は既存shell completion保存/通知で区別する。保存失敗なら新しい保存済み結果として表示せず、従来の保存障害停止へ進む。未保存エラーの表示は #431 で扱う。元のユーザー発言やshell rawを通知のために生成/変更しない。

Ctrl+CのRun中断は背景化と分ける。stopping保存→Changedによる「停止処理中」投影→取消/回収→stopped投影という既存reactive経路を用い、停止受付を回収完了と表示しない。中断通知のために停止したモデルを新たに起こさず、既存のcall対応結果・保存された理由/所有終了情報を保持する。通常終了/再起動の詳細保全はinterruption_contextの既存境界による。

### 重複tool受付とincomplete再分類の保全（PR2-19）

run_shellのadmissionでOperationConflictとなった場合、run_tool_groupはその競合を上位へ返し、tool error結果の新規保存やcall/group完了へ変換しない。既存running callの実処理・operation ID、completed callの確定結果を維持する。保存障害も既存の停止通知後に直ちに返し、障害を説明する追加tool結果をDBへ書こうとしない。通常のtool検証・OS spawn失敗の結果保存契約は維持する。

model_attemptのpreparing/inflight→incompleteは既存通り。failed→incompleteは、保存済みerror_json内のModelErrorが既存のis_context_limitで明示context超過と判定できる場合に限る。保存済みJSONを分類し、読取ったerror_jsonとgeneration/Turn/Run前状態をUPDATE時にも照合する。入力引数だけをcontext超過に偽装して他原因の保存済み失敗を上書きしない。不明・不正・他原因のfailedはInvalidStateで原文・error・ended_atを保持し、旧generationや停止済みRunは従来通りObsoleteに分類する。新しいattempt状態・表・event・workerは加えない。

### Turn作成の共通保存境界（PR2-10・構造）

message割当、既存Runへのevent/添付到着、snapshot以前の準備失敗で必要なTurn作成は、state::create_turn_txへUUID発行・preparing INSERT・context::turn_startedをまとめる。作成するかの判定、Run/Threadの検証、transactionの開始/commit、wake/復旧方針は各callerに残す。helperはrusqlite::Resultを返し、DB受付の既存sql_errorとdriver側のStorageErrorへの変換を維持する。

created_atとturn_startedの時刻は別引数で受け取り、DB受付は従来のrequest時刻を両方に、driverは従来通り別々に採取した時刻を渡す。event actorは既存context::turn_started内部のshellboyを維持する。復旧の対象Turn/Runやreceiptの解放範囲はこの構造変更では変更せず、新しい状態・worker・transactionを加えない。

### 明示復旧の対象Turnとreceipt（PR2-10・挙動）

人間の新指示と明示Run retryは、認可後に解決した一つのrecovery_wait Turn ID/generationへ再開を束縛する。state::resume_recovery_turn_txがTurn/Run/Thread/generation/生存Runを同じUPDATEで照合し、成功した場合だけそのTurn/Run/Threadに割り当て済みのheld recovery_wait receiptを再受付する。過去の別Turnのheld receiptや別hold reasonをRun全体から解放しない。0件ならcallerの既存競合/状態エラーへ戻し、receipt・context eventを変更しない。

モデルの通常messageは引き続きheld、人間の新指示は通常wake、retryは人間または生存直接ownerの認可とquiet wakeを維持する。context actor/payloadはcallerの既存形式で同一transactionへ記録する。Turn再開・receipt再受付・eventはcommit/rollbackを共有し、途中状態は公開しない。新たな状態・receipt・queue・workerは追加しない。

### 生存mapの非公開化（PR2-11）

productionへdriver/shell mapやguardを公開せず、登録・比較後削除・停止配送という実際の所有責務をLiveRegistryのmethodへ集める。runtimeのself-stopはruntime_operations guardを保持したままRegistryのshell停止を呼び、従来のruntime_operations→shell lock順とstarterの再確認を維持する。EOF等はhandleをcloneしてguardを離してからawaitする。テストのfixture登録・競合gateだけcfg(test) accessorで既存mutexを参照できる。

cancel_runはThread keyのO(1) driver検索とdriver有無の戻り値、cancel_ownedは凍結済みRun集合の走査と現在driver除外という別契約を持つため統合しない。DB状態をRegistryへ複製せず、新queue・cache・worker・Run数上限を導入しない。shell同時数はfd headroomの開始拒否だけで制限され、Run数上限や待機列にはしない。

### Quit受理時の新規tool起動の閉鎖

production TUIは起動前に既存action mailboxへownerのtool-start gateをbindする。Quitをmailboxへ受理する同じ短いguard区間で共有AtomicBoolを一方向に閉じ、bindが遅れた場合も既に受理済みQuitを反映する。追加するのはowner/ShellSupervisorとmailboxで共有する一つの閉鎖factで、新しい業務状態・queue・worker・表は作らない。UIはatomic storeだけを加え、OS起動やDB/I/O、起動mutex待ちをしない。

各callと起動準備のawait後に閉鎖を検査し、Unix spawn/Windows CreateProcessW直前のSeqCst loadを開始受付の線形化点にする。Unixでは（soft `RLIMIT_NOFILE`の下限引上げは`ShellSupervisor`構築時に1回行う）同じ受付点（native ownership lock内、await無し）で生存fd数のheadroomも検査し、不足は`invalid_state`/`descriptor_budget`で拒否して実行をfailed・reason `descriptor_budget`として保存する（[shell設計](shell.md#descriptor-headroom-at-shell-start-450)）。Quit前にその点を通過済みの起動中処理は既存として扱い、それ以降の新しい起動は拒否する。検査からnative作成までawaitは置かない。予定・サービスの予約済み実行も同じ gate を使う。既存starting intentを持つ拒否はstopped_before_spawn/cancelledとして保存し、spawn失敗や再起動許可を捏造しない。

既に受け付けたSend/draft保存→C5中断context capture→取消し/drainの順序は維持する。Force確認の取消しや待機を選んでもgateを開き直さない。plain Tokio channelを使うRust embedderはfrontendがQuitを受信した時点で閉鎖し、production mailboxの受理時保証と区別する。

## 会話HTTPの有限再試行

未受信の一時失敗は [model HTTP](model-http.md#会話の連続一時失敗の再試行issue-711) の条件に限り既存Driverで再試行する。failed attempt保存後にThread境界を解放して取消し可能な待機を行い、次の通常受付でgeneration/選択/容量/添付を再検証する。context超過が明示されている場合は圧縮を優先する。既存の復旧待ちを時間だけで再開しない。

## Bounded shutdown-stage diagnostics (#32 review)

Reuse the existing DiagnosticEvent::Shutdown and 256-record nonblocking writer
queue. Each optional ShutdownTrace has fixed scope/stage/boundary enums and a
u64 elapsed millisecond value computed from a monotonic clock at the caller,
before enqueueing. It contains no path, raw error, message, provider text or
other unbounded data. Frontend and owner use independent start instants; elapsed
values are comparable only within their scope. Frontend trace stage pairs bracket draft enqueue/save, accepted-send joins,
task/read joins, image cleanup and worker joins. The embedded composition
still closes listener admission before the client drain and captures interrupted
work before the control-task join. The owner records DB close and endpoint cleanup.
Trace records are observations, not new Core states or completion guarantees.

Keep the diagnostic writer alive until endpoint metadata cleanup has finished,
then close it last within DataOwner::shutdown. Control drain still precedes DB
close, DB close precedes endpoint cleanup, and owner-lock release remains after
owned shutdown returns. Even a metadata worker error must still drain diagnostics.
This changes only the placement of cosmetic diagnostic-writer close; UI priority,
accepted-save ordering, shutdown grace and result precedence stay unchanged.
Owner diagnostics-begin intentionally has no after record: the writer is closed during that final await and cannot report its own
completion. Never synthesize an end after the writer has closed. All records use
existing best-effort overflow/drop accounting; missing stages alone are not proof
of a hang. In a non-overloaded synthetic shutdown, the IPC frontend regression
checks complete expected stage records, no drops and nondecreasing elapsed time
within each scope after the existing writer has drained.

## 起動中断snapshotのツール件数（Issue #37）

中断snapshotは修復前の状態を保存する。Run/Turnが既に終端でも、未完groupまたは未完call・欠落resultがあるThreadを対象に含める。`shells`は実在する未終端shell executionだけを数え、実行開始前のcallを架空のshellとして数えない。別の`tool_calls`節に修復対象groupのcall ID・group ID・Run/Turn ID・前状態・保存済result有無・実execution IDを保存し、保存済結果の維持、未開始、結果不確定を区別する。引数・command・資格情報は複製しない。既存と同じpreview/detail上限を使い、表示・原文のsection導線も同じ分類を使う。


## Interrupted tool-group reconciliation (#37)

Startup's existing transaction first captures pre-terminal interruption facts,
including bounded tool-call facts separately from actual OS shell executions.
Then it terminalizes old Turns and shell executions, and closes repairable
current-format tool groups before terminalizing old Runs and receipts. Selection is based on incomplete group /
call / missing-result invariants, even when the Turn is already terminal; it is
not release-version migration or an old-format compatibility reader.

Interruption staging grows with existing source rows of the interrupted Threads.
It serializes derived JSON, including saved recovery diagnostics and wait
conditions, not raw shell output, commands, or conversation bodies. Chunking
and preview limits bound individual views, not total staging. The final
payload appears in both the header and the final staged row. Staging does not
check `limits.data_max_bytes`. The header is written last in the capture
transaction, and an existing header prevents another capture for that Thread.
Normally shutdown consumes it after draining, in one transaction per Thread;
startup is the recovery path if shutdown did not finish. Consumption publishes
the snapshot and removes its staging rows and header atomically. See #364 for
staging left behind by a deleted Thread or an invalid path cursor.

Discovery reads the existing partial Run/Turn indexes, the tool-group recovery
candidate table, and the `wait.pending.` primary-key range. Waits with a caller
belong only to that Thread; callerless waits can name Threads or reference a
Run, Turn, or shell execution. Deduplicate candidates and look up non-deleted
Threads by ID. Existing staged headers are discovered separately for
consumption, including headers on deleted Threads.

Migration `0087_interruption_capture_headers` builds a partial index for capture
headers. The existing context index has a different predicate and includes
ordinary context changes, so it cannot supply this bounded read. Building the
index once scans the event table and evaluates the header predicate; only
matching headers occupy the index. Settlement and staging writes are unchanged.

Thread deletion removes that Thread's unpublished capture rows and header in
the deletion transaction, leaving published history alone. At recovery, a
deleted target's remaining staging is discarded without publication. A live
Thread whose cursor disagrees with its selected path keeps its single staged
capture until the cursor is valid and the existing shutdown or startup
consumption can append it. Other Threads' recovery proceeds independently.

Preserve every saved result node/ID/payload. Missing pending calls with no
admitted operation are `not_started`; admitted/running calls have an
`interrupted` result with result_uncertain=true. Synthetic results have
output_complete=false for the missing canonical tool result, while separately
reported saved_execution facts may show a known exit/raw-output state. No OS
inspection, command replay, success inference or raw-output reconstruction is
performed. Persist result, complete call/group, splice new nodes into live paths,
and advance selection/root revisions atomically. Only new result nodes are
inserted; existing DAG nodes/edges/results are not moved or rewritten. Repeating
startup creates no duplicates. A fixed group-local structural inconsistency rolls
back only that group through a savepoint, leaves it unresolved for the replay
guard, and records bounded Thread/group/reason diagnostics after commit. Other
groups continue. Actual SQL/storage failures, missing global root_revision,
snapshot/savepoint failures and later startup failures still roll back the whole
recovery transaction; fatal repair errors identify Thread/group.
Cancel unadopted shell-origin attachments from those groups before completion;
applied sources and file contents remain governed by their existing lifetimes.
No table, schema version, worker, queue, or engine event is added.

The model replay adapter emits a managed group's saved outputs immediately after
its saved response, using existing payload group_id metadata and immutable Arc
frames. This also handles results recorded after shutdown audit nodes: API order
may normalize these frames while selected history/DAG order remains unchanged.
Keep cache entries in source-path order for prefix reuse, account for group
metadata in frame bytes, preserve source IDs and non-result relative ordering,
and never pull unselected results from the database. Validate complete unique
call/output pairs before HTTP; malformed paths fail locally without fabricated
results or a paid provider rejection. All transient ordering structures are
bounded by the existing lease's frames/items and released with that request.

A delegated Turn's end node belongs to the attempt that completes it (#770).
Text closed at Finish wins even if queued pairs are saved after it; otherwise
use the last selected step owned by that attempt's `output_item` rows. An
attempt with neither completes without an end node. Older steps stay in History,
and previously saved end nodes are not changed on read.

A delegated (external agent) step's tool calls and results were never Core
function calls. The replay boundary (`control::replay`) sends each such pair as
one fixed tool pair, to every model backend
([#731](https://github.com/tya5/shellboy/issues/731)). The saved origin decides:
an `assistant_response` saved with `delegated_step: true`, a `tool_result` node
whose `group_id` belongs to such a step (the step precedes its results on the
selected path, since one transaction appends them), or a spill node that kept
the step's marker ([Compaction](compaction.md)). The conversion runs before the
native shell projection and the pairing check, so the pair is still checked. A
call becomes `function_call` with `name: "external_tool"` and `arguments` the
object `{"name": <saved name>, "arguments": <saved arguments>}`; its result
becomes `function_call_output` with the saved output unchanged. Both carry
`external_` plus the first 24 hex digits of the SHA-256 of the saved `call_id`
JSON value, so any agent's ID becomes a provider-safe ID with no table. A
spilled result keeps the omitted marker as its output and gains `output_read:
"shellboy history read --node <original_node_id>"`. The step's assistant text
replays unchanged. The output therefore stays in the tool-result place (Chat
`role: tool`, Messages `tool_result`), never in system, developer or user text:
it is outside content and must not gain instruction authority. `external_tool`
is not declared in `tools`; Core already replays undeclared history names, and
a model call to it gets the unknown-tool result. The conversion is a pure
function of the saved item, so the cached prefix stays byte-stable. Stored
History, `history.window` rows and tool tables keep the external names; there is
no sanitizer, name mapping, declared dummy tool or migration. Not proven: no
real request has shown that Messages and Chat accept a history call to an
undeclared tool; the first real switch on each format is that check.

## Preserving explicit stop at lifecycle boundaries (Issue #39)

Startup interruption, drained Run shutdown, and final drained shutdown preserve an already recorded Run stop reason with COALESCE. A crash while an explicit stop is draining must retain `explicit_stop`; only an unclassified live/stopping Run receives the application-exit reason. Thread-list markers derive from the latest Run rather than a new persistent state.


OS SIGTERM/SIGHUP and terminal loss use the existing shutdown path under the
[bounded termination contract](os-signal-shutdown.md). On Unix, a second
explicit stop signal (SIGTERM, or SIGINT for `serve`) or an expired cleanup
budget selects forced exit, not successful drain. SIGHUP never escalates;
Windows `serve` retains its separate console-signal policy.

## Explicit instruction references (#51)

The [per-Thread instruction reference contract](agents-reference.md) supersedes
previous fixed-reference wording: explicit create/set/fork selection is allowed,
while cwd changes alone never rediscover instructions and same-Turn retry
continues using its durable snapshot.

## Working-instruction provenance header (#48)

The actual AGENTS developer message begins with exactly one metadata line:
`Working instructions from <JSON-quoted snapshot path> (user-editable; Shellboy loads the file at the start of each new Turn, so the text below is current for this Turn and its retries):`
followed by one LF and the captured original body unchanged. Quote the path as
JSON and escape remaining control characters and Unicode line separators so a
path cannot introduce another physical header line. The source is the current
Turn's fixed snapshot source path, not the Thread's subsequently configured
reference or cwd. The same-Turn body/path pair remains fixed on later requests
and explicit retry; a new Turn observes the then-selected source again.

This is outbound presentation only. Snapshot body, byte count, hash, storage,
message role, instruction precedence and permissions are unchanged. A present
empty file still has a snapshot and a developer message with an empty body after
the header. A missing file still has no instruction developer message; unreadable,
invalid UTF-8 or oversized content retains existing preparation recovery.
No new snapshot, permission engine, table, worker, queue or dependency is added.
Mock requests establish factual transmission, not improved model/user behavior.


## Interrupted input and cancelled tool prerequisites

Adopt [message recovery](message-recovery.md) for the distinction between receipt
acknowledgement and selected-path admission, shared terminal repair and explicit
resume provenance. Adopt [tool cancellation reasons](tool-cancel-reasons.md) for
saved causes and observed prerequisites; neither change authorizes replay of
OS side effects or a new automatic foreground timeout.


An explicit Stop of a live or stopping Run settles the [manual compaction
queue](compaction.md#stop-and-the-manual-queue) covered by that admission. After
reply grace, Control compares the captured in-flight operation list, cancels
only the matching batch, then drains the exact Run. A Stop of an ended Run does
not touch compaction.

## Pending Input And Human Turn Interruption (#52)

Follow [pending messages](pending-messages.md) for receipt-backed cancellation,
frozen send correlation and paired reactive history/queue reads. Ordinary sends
quietly nudge existing drivers; explicit now releases only an unadmitted pending
foreground wait. Cancellation never wakes a model.

Human Turn interruption targets an exact saved Turn. The existing registry lock,
Turn binding and native-start gate fence publication/creation with intent commit;
DB callbacks never acquire those locks. Run stop/shutdown retain priority. The
Turn stays active until adopted tool/result pairs are complete, then ends through
normal next() completion with owned background work preserved. One existing
context_changed marker describes interruption and bounded carried provenance
before new input. No independent job engine, poller, worker or queue is added.

### Tool-result publication (#58)

Publish the existing coalesced Thread Changed only after a tool-result node,
its tool_result relation and call completion transaction commit successfully.
The earlier shell-collection notification cannot substitute for this edge:
a concurrent frontend read may occur before the canonical result exists. No
rollback publishes this notification, and no new business event/state is added.


## Unix startup shell uncertainty (#82)

The previous-instance snapshot still precedes startup state repair in the same
transaction. On Unix only, active shell records are failed with reason
previous_instance_interrupted_os_state_unverified and recovery.os_state=unverified;
the snapshot reports the same planned state and uncertainty. This is an owner
interruption, not an observed OS exit. Real terminal records are not rewritten,
no stored PIDs are signaled, and Run/Turn/receipt/tool repair and normal shutdown
ordering are unchanged. Native lifetime ownership is specified in shell.md.

## CI observation boundaries (#89)

A successful starting-shell stop acknowledges durable intent, not live handle
publication. Test both orders explicitly with a test-only registration gate,
then subscribe before checking the live registry and await registration changes.
Keep self-reply grace and shutdown-drain assertions unchanged. The Unix lifeline
can widen the pre-publication interval; acknowledgment never promised otherwise.

Index-preview non-mutation checks must first observe the runnable driver's saved
`index.observed.THREAD` context fact. Its independent transaction may otherwise
land between the before/after samples. Use saved facts plus engine notifications,
not a delay or an exclusion from the metadata accounting.

Shutdown diagnostics use finite best-effort admission. Validate records that are
present, but establish native shutdown through durable Run/shell/tool outcomes,
exit status and native process disappearance. For ordered repeated OS signals,
listener endpoint removal acknowledges that the frontend began shutdown without
depending on diagnostic admission, including while the database writer is held.

## Known reset facts (#76)

An explicit future usage-limit fact is ineligible for automatic resend before
partial-output/overflow retry decisions. Preserve existing saved-failure and
recovery adoption boundaries. The recovery reason retains the UTC reset and
optional window, with choices to wait or select another connection/model.
Unknown 429 follows #50 unchanged. The configured shared HTTP clients each own
one in-memory reset slot; details and exclusions are in [model HTTP](model-http.md).
No automatic connection switch or resume, durable cooldown state, queue or
worker is introduced. The short TUI status rendering belongs to #85.

## Shared owner bootstrap (#5 stage 1)

`owner_session` owns the existing DataOwner/Control/IPC assembly and partial-
startup cleanup, independent of the TUI frontend. The TUI calls the same watch-
reporting adapter and one-result handoff; cancellation, cleanup ordering and
in-process Control routing are unchanged. This structural move adds no serve
command, shutdown request, signal behavior, worker, queue or persistent state.

## Foreground publication and closing projections (#96)

For a foreground shell, the collector must own the native process and its
call-specific foreground receiver must be registered before the running-state
commit can be observed. Native starting alone is not a reusable background
intent. A failed running-state write clears that receiver; explicit background
launches do not register one. Completion still clears it before result reads,
and a release never carries over into another call.

Frontend send workers retain admission through durable submission/acceptance.
Their optional saved-history projection observes the existing frontend cancel
token: Quit cancels only this presentation read, not the accepted send or its
receipt. The existing receiver is already dropped on Quit, so post-close result
sends remain unobserved as before. This prevents the 32 send permits from being
held behind the shared two-slot presentation admission while queued closing
sends still need to commit. No worker, queue, capacity, timer or durable format
is added; ordinary nonclosing projection and receipt delivery are unchanged.

## Headless owner shutdown

Only a serve adapter enables its fixed optional shutdown signal. owner.shutdown
is a receipt-bearing mutation bound to the expected owner instance; TUI rejects
it before receipt creation. It uses existing reserved stop admission. Acceptance
commits before new Core/tool admission closes; acceptance is not completion.
The transport settles the shutdown invocation on reply-write completion or
observer disconnect. Its handler releases both admissions before signalling
the session, never awaiting shutdown in its own active-request scope. Replayed
receipts have no new effect; old-instance requests cannot stop a new owner.

The adapter owns transport close, existing snapshot/cancel/drain and DataOwner
close. Unix `serve` uses the shared [termination observer](os-signal-shutdown.md#headless-unix-owners-702).
Startup cancellation before readiness cleans up without a `ready` record. A
failed `ready` write drains the prepared owner and returns a startup error.
After readiness, normal final output records completion or failure; Unix force
exits without a final `stopped` record.
SQLite transactions and existing startup repair preserve committed facts; no
shutdown intent is replayed at next startup. No handover or automatic resume is
introduced and no completion duration is promised.

## Attempt admission observation

Attempt admission publishes the existing Changed observation only after the
running/inflight transaction commits, before HTTP can supply a receive event.
Observers that consumed preparing must not depend on response headers, a selected-
view timer or another operation to see running. Rejected/conflicting/uncommitted
admissions publish no success change. This is commit observability, not a new
Run/Turn transition, request order or periodic notification (#85 CI follow-up).

## Serve signals and nested ownership

See the [OS signal shutdown design](os-signal-shutdown.md#headless-unix-owners-702)
for headless owner signal handling. TUI keyboard behavior is unchanged.
Background `serve` remains a normal owned shell descendant; its tools keep
their ordinary lifeline/Job ownership.

## Context-edit boundary wait observation (#102)

Explicit summary/context-edit work retains the existing per-Thread safe-boundary
mutex across its API work; the driver must not prepare a competing request from
the changing selected path. Shell completion persistence remains independent;
events enter replay at the next runnable request boundary, not their OS finish.
Expose this wait from the existing protected compact.inflight metadata and its
receipt, only for the exact live Run with a preparing/running Turn. It is a
read-only saved-fact projection, not a new lifecycle state, timeout, background-
shell wait policy or worker. Run get and selected activity share one projection;
operation identity/action/accepted time are facts, not elapsed lock-acquisition
measurements. Completion/cancellation removes the same saved inflight witness,
so stale reasons cannot outlive it. Missing or invalid queue/receipt/action facts
omit the auxiliary reason without failing Run get or selected activity; SQL errors
still propagate. Invalid facts must not be presented as a known reason.
Queue admission wakes the existing selected
read; clock ticks do not issue extra DB work. Detailed reproduction is in#102.

## Driver retirement and accepted stops

Driver slot removal precedes the final check for a committed stopping Run. A
stop that already found the old slot must not be abandoned when the driver had
chosen its exit before cancellation; a later stop sees the absent slot itself.
The absent-driver path uses the existing Thread boundary and rechecks canonical
Run state before drain, so concurrent stop/retirement cannot repeat terminal
mutation. Primary-key lookups are bounded. Terminal facts commit before Changed
is published; live/recovery/completed Runs are not stopped merely by retirement.

## Proactive compaction activity witness (#165)

At the proven provider-reported threshold boundary, the driver commits one
per-Thread active witness to existing `app_meta` before spill/summary and emits
Changed plus a bounded diagnostic start event. The witness records Run, Turn,
trigger input, threshold and the actual start time. On all normal, error and
cancellation returns the same owner removes it, emits Changed and a bounded
finish event; an interrupted instance removes leftover witnesses during recovery.
Selected-view activity reads validate ownership against the latest live Run and
preparing/running Turn. This is not the receipt-backed explicit context-edit
wait, and does not add a table, queue, worker, setting or new lifecycle phase.

## Explicit replies at Run completion and deletion (#194 step 3, #197)

The idle completion transaction checks unfinished Turns, owned work, pending
notices, then --deliver complete messages before applied pending replies. Each
previously reminded duty becomes ignored; each remaining unreminded duty gets
one reminder, atomically creating a continuation Turn with a reply_reminder
notice listing message IDs and verified sender facts. A second normal completion
without a reply terminalizes it; no response text is guessed. Esc follows normal
completion. Recovery wait and shutdown preserve pending duties; a stopped or
failed recipient Run settles its unanswered applied duties as `ignored` and
notifies the sender.

A `reply_reminder` wakes its existing Run. A `reply_outcome` offered to a live
Run stays pending through an unprompted agent wake. It opens a prompted Turn
after the wake finishes or is refused with the Run still live. Only preparation
for a prompted Turn claims the reopened duty. An outcome arriving after the Run
ends starts a prompted Turn by normal activation. An outcome not admitted before
Stop or owner restart does not start a Turn on its own; the next prompted Turn
can take it. External senders observe terminal receipt facts with `message get`
and `wait reply_received`, not an inbox.

Thread deletion transitions at most 16 pending recipient duties synchronously
across the entire cascade. Remaining legacy duties are durable in the existing
history-GC job: its receipt phase examines at most 128 candidates per transaction,
records recipient_deleted plus any stable-ID sender outcome/delivery before it
can collect the receipt, and advances the rowid cursor in that same commit.
Each pass yields after one batch; the existing History work is re-marked for a
later pass. A crash resumes from the committed cursor, and retrying a row before
cursor commit is idempotent. Deletion success means the Thread and GC job were
committed, not that all legacy reply outcomes were already delivered. Their
sender notifications are dispatched after the corresponding GC batch commits;
there is no deadline guarantee. Recipient deletion takes precedence when both
ends are deleted. The normal GC retention policy may later collect terminal
receipts after the outcome event/delivery is durable. See gc.md and storage.md.

## Shell argument policy

The model response envelope is validated before any call runs: duplicate or missing call IDs, disabled tools, malformed envelopes and the argument byte limit reject the group. Duplicate shell parameter names, including unknown names, reject the affected call rather than choosing a value. Shell argument, encoding and initial-stdin errors instead produce a result for that call; other valid calls continue in order. Preflight reports detected encoding and initial-stdin failures. Unknown keys are always ignored with a result warning; the removed `[shell] unknown_arguments` setting is not accepted. The warning and existing bounded diagnostic record name keys and accepted parameters, never values. NUL and size checks remain in effect.

## Adopted revision: independent Runs (#276, post-v0.11.0)

This revision supersedes Run-to-Run ownership, parent admission/child limits, foreign-owner rejection, descendant
stop propagation and child-based Run retention described earlier. A new Run is independent regardless of the
request sender or Thread parentage. `parent_thread_id` remains organizational. Stopping a Run stops that Run's
shells only; application shutdown independently visits every live Run. A completed Turn keeps a Run alive only
for its own shell work or ordinary current-Run completion conditions, never for another Run or pending child reply.
Recovery and replay do not adopt, stop, or replay other Runs. Exact shell ownership, operation receipts, generation
fences and explicit recovery decisions remain. There is no compatibility ownership graph or replacement queue.

An explicit provider output-limit stop in a Conversation uses the ordinary
answer-adoption transaction and generation fence. The attempt stays incomplete
with its error and usage, gets the normal adoption disposition, and is not a
compaction trigger sample. The Turn completes and the Run follows ordinary
idle completion and reply-duty handling. No separate incomplete-response audit
node is made for an adopted cut.

## Per-Run model request ceiling (#399)

An optional positive `message.send.max_model_requests` is accepted only when
that transaction creates a Run. The Run row is the sole owner of the ceiling
and consumed count. A live or stopping Run causes an atomic refusal, not a
queued message or a change to that Run. Schedules use the same command in their
shell text; there is no schedule policy or environment inheritance.

The common provider dispatch path charges an admitted, locally valid request
before sending it, in the same transaction as attempt admission. The count
includes subsequent dispatches for retries and automatic summaries owned by
that exact Run. Manual compaction and RAG/index work are excluded. A charged
reservation is never refunded, even if a crash or concurrent cancellation
prevents sending; it is not proof of provider receipt. A further request at
the ceiling fences the Run through normal stop admission and the Driver drains
it. `run.get` reads the saved ceiling, count and typed stop reason. Existing
recovery never resets the count or starts a Run merely because it had a ceiling.

### Request recovery notices

The recovery-wait write stages one `reply_recovery_wait` context notice per
live model asker of a pending request admitted to the parking Run, whether its
delivery is accepted or applied, unless Core can resume the wait itself. Normal
completion and terminal settlement still consider only applied requests. If
consuming a usage-limit reset leaves held
input beyond the one-batch admission limit, the same transition stages the
notice for the new, manual-wait generation. It saves idle asker activation in
the transaction, wakes after commit, and never resumes parked or stopping askers. A Turn's selected input is its own input nodes, messages carried forward after
interruption, and the original selected nodes of its pending recovery notices,
in path order without duplicates. Delegated grants, attempt linking and notice
settlement use this membership. A carried message protects the new Turn's
recovery without changing the receipt's original assignment.

A wake refused before its first attempt leaves the notice pending, whether it
was linked before refusal or arrived later. It can drive the next ordinary Turn,
which reuses the linked node. A failure after preparation with only recovery
notices ends that Turn and settles those notices; it cannot drive another one.
A preparation failure still parks normally and Retry can admit pending notices.
Restart preserves the notices and links for the next admitted Turn but does not
start a Run for them.
