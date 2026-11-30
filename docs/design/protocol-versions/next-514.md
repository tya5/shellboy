# Protocol next (#514)

## Named recipient on an exact message read

`message.get` and `message get --message ID` include an optional string
`named_recipient`. For a named ask it is the exact admitted name, including
`human` for the human inbox, regardless of reply state. It is omitted when
there is no named recipient. Clients can check the immutable recipient and
current reply state together without using a discovery page. There is no
change to `message.list`, `message.reply`, or storage.

`message.get` と `message get --message ID` は、名前宛ての依頼に対して
文字列 `named_recipient` を返します。返信状態にかかわらず、受理時の名前を
そのまま返し、人間の受信箱は `human` です。名前宛てでなければ省略します。
一覧を読み直さず、変更されない宛先と現在の返信状態を一緒に確認できます。
`message.list`、`message.reply`、保存形式は変更しません。
