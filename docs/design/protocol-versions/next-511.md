# Protocol next (#511)

## Ended Turns in a History window

`history.window` with `include_observation: true` returns
`observation.ended_turn_ids`. It contains the distinct IDs of completed,
stopped, or failed Turns represented by the returned rows' `provenance.turn_id`.
It is empty when none qualify. Rows requested only through `observe_node_ids`
do not extend this set. The owner reads terminal state in the same snapshot as
the selected History cut. A saved assistant response alone does not prove a
Turn ended. Clients can settle status for a matching Turn using this cut,
without joining it to a separately refreshed latest end marker. The default
window without observation is unchanged; no storage migration is needed.

`include_observation: true` を指定した `history.window` は、返された行の
`provenance.turn_id` に対応する完了・停止・失敗済みの Turn ID を、重複なしで
`observation.ended_turn_ids` に返します。該当しなければ空です。
`observe_node_ids` だけで指定した行は対象に含みません。履歴と終了状態は同じ
スナップショットで読み取られます。保存済みの応答だけでは Turn の終了を示しません。
別に取得した最新の終了マーカーを待たず、同じ履歴で該当 Turn の状態を確定できます。
観測を指定しない場合の応答は変わらず、ストレージの移行も不要です。
