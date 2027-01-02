# CardWirthRE コマンド早見表

プロトコル v1 / 105 commands.
すべての要求に version と command が必要です。下記の引数にはこの2項目を除いて記載しています。
引数の型・追加条件や詳しい応答は [通信仕様](../client-api.md) と [JSON Schema](protocol-v1.schema.json) を参照してください。
掲載する要求例は通信仕様から取得しています。例だけで利用条件を判断しないでください。

## accept_defeat

全滅を受け入れ、宿に敗北結果を保存します。
- 区分: 必須 / シナリオ・冒険
- 利用条件: can_accept_defeat が true の敗北画面
- データへの影響: 全滅したパーティとその所持金・持ち物を失い、冒険者をアルバムに記録します。
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#戦闘)

```json
{"version":1,"command":"accept_defeat"}
```

## ack_capture

要求されたゲーム画面の画像データをエンジンに送ります。
- 区分: 試験的 / シナリオ・冒険
- 利用条件: ゲーム画面の取得を要求されたとき
- データへの影響: 画像を受け取り、イベント処理を続けます。
- 必須: `capture_id`, `width`, `height`, `rgba_b64`
- 任意（条件によって必要）: `effect_booster_live_overlay`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#jpdc-でゲーム画面の一部を使う)

```json
{"version":1,"command":"ack_capture","capture_id":12,"width":632,"height":420,"rgba_b64":"..."}
```

## ack_effect_booster_frame

EffectBoosterの一時描画を終え、次の処理へ進みます。
- 区分: 試験的 / シナリオ・冒険
- 利用条件: EffectBoosterの一時描画の完了待ち
- データへの影響: 次の描画またはイベント処理へ進みます。
- 必須: `effect_booster_frame_id`
- 任意（条件によって必要）: `effect_booster_clicked`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#jpy1-の一時描画待機)

```json
{"version":1,"command":"ack_effect_booster_frame","effect_booster_frame_id":21}
```

## ack_wait

シナリオが指定した待機時間を終え、イベントを進めます。
- 区分: 試験的 / シナリオ・冒険
- 利用条件: シナリオによる待機の完了待ち
- データへの影響: 待機後のイベント処理へ進みます。
- 必須: `wait_id`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#シナリオの待機を表示する)

```json
{"version":1,"command":"ack_wait","wait_id":12}
```

## adventure_inventory

冒険中の荷物袋と冒険者の所有カードを取得します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: Classic・WSNは操作待ちのエリア、NEXTはキャンプ中（荷物袋が禁止されていないとき）
- データへの影響: 読み取り専用
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#冒険中のキャンプ)

```json
{"version":1,"command":"adventure_inventory"}
```

```json
{"version":1,"command":"adventure_inventory"}
```

## adventure_rename_party

冒険中のパーティ名を変更します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: Classic・WSNは操作待ちのエリア、NEXTはキャンプ中
- データへの影響: 現在の冒険セッションに名前を反映します。通常の保存・中断・帰宿で宿に保存されます。
- 必須: `name`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#adventure_rename_party)

```json
{"version":1,"command":"adventure_rename_party","name":"リューンの風"}
```

## choose

直前に表示された選択肢から一つを選びます。
- 区分: 必須 / シナリオ・冒険
- 利用条件: 選択肢が表示されているとき
- データへの影響: イベントを進めます。帰宿時には宿の保存を行う場合があります。
- 必須: `id`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#choose)

```json
{"version":1,"command":"choose","id":1}
```

```json
{"version":1,"command":"choose","id":0}
```

## click

エリアに表示されたメニューカードをクリックします。
- 区分: 必須 / シナリオ・冒険
- 利用条件: 操作待ちのエリア
- データへの影響: カードに対応するイベントを進めます。帰宿時には宿の保存を行う場合があります。
- 必須: `id`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#click)

```json
{"version":1,"command":"click","id":1}
```

```json
{"version":1,"command":"click","id":0}
```

## close_camp

キャンプを閉じてテーブルに戻ります。
- 区分: 任意 / シナリオ・冒険
- 利用条件: キャンプを開いているとき
- データへの影響: キャンプを閉じます。
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#冒険中のキャンプ)

```json
{"version":1,"command":"close_camp"}
```

## debug_checkpoint

List, capture, restore, restart or delete a debug checkpoint.
- 区分: 試験的 / Scenario debug
- 利用条件: Dedicated debug connection
- データへの影響: Debug workspace only.
- 必須: `debug_action`, `environment_id`, `debug_generation`
- 任意（条件によって必要）: `name`, `checkpoint_id`, `variable_kind`, `value`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#debug_checkpoint)

```json
{"version":1,"command":"debug_checkpoint","debug_action":"save","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42,"name":"Before the chest"}
```

## debug_environment

Create, list or open an isolated debug environment.
- 区分: 試験的 / Scenario debug
- 利用条件: Dedicated debug connection
- データへの影響: Debug workspace only.
- 必須: `debug_action`
- 任意（条件によって必要）: `source_path`, `name`, `edit_id`, `environment_id`, `point_count`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#debug_environment)

```json
{"version":1,"command":"debug_environment","debug_action":"create","source_path":"C:/Inns/inn.json","name":"Chest test"}
```

## debug_step

Configure scenario stepping, inspect a paused event, or continue a one-use token.
- 区分: 試験的 / Scenario debug
- 利用条件: Dedicated debug connection
- データへの影響: Live debug trial only. Status is read-only; enabling stepping invalidates automatic case recording.
- 必須: `debug_action`, `environment_id`, `debug_generation`
- 任意（条件によって必要）: `enabled`, `pause`, `conditions`, `continuation_id`, `mode`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#debug_step)

```json
{"version":1,"command":"debug_step","debug_action":"configure","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42,"enabled":true,"pause":true,"conditions":[]}
```

```json
{"version":1,"command":"debug_step","debug_action":"continue","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42,"continuation_id":17,"mode":"in"}
```

## debug_trace_location

記録された実行位置を現在の定義と照合し、CWXPathを取得します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: デバッグ履歴
- データへの影響: ゲーム状態を変更しない
- 必須: `generation`, `seq`
- 任意（条件によって必要）: `detail`, `candidate`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#実行位置の照合)

```json
{"version":1,"command":"debug_trace_location","generation":1,"seq":5}
```

## debug_trace_read

記録済みのイベント実行履歴を読み取ります。
- 区分: 任意 / シナリオ・冒険
- 利用条件: デバッグ履歴
- データへの影響: ゲーム状態を変更しない
- 必須: なし
- 任意（条件によって必要）: `generation`, `after`, `limit`, `details`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#イベント実行履歴任意機能)

```json
{"version":1,"command":"debug_trace_read","generation":1,"after":0,"limit":200}
```

```json
{"version":1,"command":"debug_trace_read","generation":1,"after":0,"limit":200,"details":true}
```

## debug_trace_set

イベント実行履歴の記録を切り替えます。
- 区分: 任意 / シナリオ・冒険
- 利用条件: デバッグ履歴
- データへの影響: ゲーム状態を変更しない
- 必須: `enabled`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#イベント実行履歴任意機能)

```json
{"version":1,"command":"debug_trace_set","enabled":true}
```

## discard_adventure

宿に保存されている冒険の中断データを削除します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 宿に冒険の中断データがあるとき
- データへの影響: 中断データを削除し、出発前の宿を保持します。
- 必須: `inn_path`, `revision`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#冒険の保存再開)

```json
{"version":1,"command":"discard_adventure","inn_path":"inn.json","revision":"0123456789abcdef"}
```

## effect_booster_image

EffectBoosterで生成した画像を取得します。
- 区分: 試験的 / シナリオ・冒険
- 利用条件: EffectBoosterの画像が用意されているとき
- データへの影響: 宿のデータは変更しません。
- 必須: `path`
- 任意（条件によって必要）: `mask`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#effectbooster-の静止画像)

```json
{"version":1,"command":"effect_booster_image","path":"back/map.jptx","mask":true}
```

## equip_item

冒険中に荷物袋のアイテムカードを冒険者に渡します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 冒険中に所有カードを移動できるとき
- データへの影響: 冒険中の荷物袋と所有カードを更新します。
- 必須: `member_slot`, `backpack_index`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#その他のコマンドの最小要求例)

```json
{"version":1,"command":"equip_item","member_slot":0,"backpack_index":0}
```

## equip_skill

冒険中に荷物袋の技能カードを冒険者に渡します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 冒険中に所有カードを移動できるとき
- データへの影響: 冒険中の荷物袋と所有カードを更新します。
- 必須: `member_slot`, `backpack_index`
- 任意（条件によって必要）: `camp_skill_transfer`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#冒険中のキャンプ)

```json
{"version":1,"command":"equip_skill","member_slot":1,"backpack_index":0,"camp_skill_transfer":true}
```

```json
{"version":1,"command":"equip_skill","member_slot":0,"backpack_index":0}
```

## escape_battle

戦闘からの逃走を試みます。
- 区分: 必須 / シナリオ・冒険
- 利用条件: can_escape が true の戦闘画面
- データへの影響: 逃走を試み、結果に応じて冒険を進めます。
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#戦闘)

```json
{"version":1,"command":"escape_battle"}
```

## export_next_transfer_inn

NEXTの宿選択画面で読み込めるClassic移行用フォルダーを作ります。
- 区分: 任意 / 移行・取り込み
- 利用条件: NEXTへの移行条件を満たす宿
- データへの影響: 新しい移行用フォルダーを作ります。元の宿は変更しません。
- 必須: `inn_path`, `revision`, `destination_path`
- 任意（条件によって必要）: `allow_py_omissions`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inspect_next_transfer_inn-と-export_next_transfer_inn)

```json
{"version":1,"command":"export_next_transfer_inn","inn_path":"C:/REIWA/Inn/a.json","revision":"…","destination_path":"C:/Transfer/風の宿"}
```

## export_py_inn

REの宿をPy形式で書き出します。
- 区分: 任意 / 移行・取り込み
- 利用条件: Py形式への書き出し条件を満たす宿
- データへの影響: 指定した出力先へ書き出します。元の宿は変更しません。
- 必須: `inn_path`, `revision`, `destination_path`
- 任意（条件によって必要）: `include_managed_portraits`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#export_py_inn)

```json
{"version":1,"command":"export_py_inn","inn_path":"C:/REIWA/Inn/a.json","revision":"…","destination_path":"C:/Transfer/風の宿","include_managed_portraits":true}
```

## finish_skill_moves

冒険中の技能カードの移動操作を確定します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 冒険中の技能カードの移動操作を終えるとき
- データへの影響: 冒険中のパーティを更新します。宿には保存しません。
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#冒険中のキャンプ)

```json
{"version":1,"command":"finish_skill_moves"}
```

```json
{"version":1,"command":"finish_skill_moves"}
```

## hello

双方が対応する通信バージョン、コマンド、描画機能を確認します。
- 区分: 必須 / 接続・互換性
- 利用条件: 子プロセスの起動直後、最初の要求として送信
- データへの影響: 宿や冒険の状態は変更しません。
- 必須: なし
- 任意（条件によって必要）: `supported_versions`, `client_capabilities`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#hello)

```json
{"version":1,"command":"hello","supported_versions":[1],"client_capabilities":["visual_playback","yield_waits"]}
```

## import_inn

確認済みのPy・Classic・NEXT形式の宿をRE形式の新しい宿に変換します。
- 区分: 任意 / 移行・取り込み
- 利用条件: 取り込み内容を確認し、必要な同意が済んだとき
- データへの影響: 新しいRE形式の宿を作ります。元の宿は変更しません。
- 必須: `source_path`, `inn_path`, `revision`
- 任意（条件によって必要）: `allow_partial`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inspect_inn_import-と-import_inn)

```json
{"version":1,"command":"import_inn","source_path":"C:/Py/Yado/風の宿","inn_path":"C:/Inns/new.json","revision":"…","allow_partial":true}
```

## import_scenario

確認済みのシナリオを指定先に取り込みます。
- 区分: 任意 / 移行・取り込み
- 利用条件: 取り込み内容を確認した後
- データへの影響: 指定した場所にシナリオを取り込みます。
- 必須: `path`, `source_revision`, `destination_directory`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#シナリオの取り込み)

```json
{"version":1,"command":"import_scenario","path":"C:/Incoming/scenario.zip","source_revision":"検査応答の値","destination_directory":"C:/CardWirth/Scenario"}
```

## import_scenario_archive

確認済みのシナリオ書庫を圧縮状態のまま指定先にコピーします。
- 区分: 任意 / 移行・取り込み
- 利用条件: 取り込み内容を確認した後
- データへの影響: 指定した場所に書庫を上書きせずコピーします。
- 必須: `path`, `source_revision`, `archive_source_revision`, `destination_directory`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#シナリオの取り込み)

```json
{"version":1,"command":"import_scenario_archive","path":"C:/Incoming/scenario.zip","source_revision":"検査応答の値","archive_source_revision":"検査応答の値","destination_directory":"C:/CardWirth/Scenario"}
```

## import_skin

確認済みのPyスキンを設定されたスキンフォルダーに導入します。
- 区分: 試験的 / 移行・取り込み
- 利用条件: 導入内容を確認した後
- データへの影響: スキンフォルダーに新しく導入します。同名のスキンは上書きしません。
- 必須: `path`, `source_revision`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inspect_skin_import--import_skin)

```json
{"version":1,"command":"import_skin","path":"C:/Skins/Example/Skin.xml","source_revision":"<inspection token>"}
```

## inn_add_member

名前を指定して冒険者をパーティの末尾に追加します。
- 区分: 必須 / 宿・編成
- 利用条件: 宿編成中（パーティに空きがあるとき）
- データへの影響: 宿に新しい冒険者を追加します。
- 必須: `inn_path`, `name`, `revision`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_add_member)

```json
{"version":1,"command":"inn_add_member","inn_path":"inn.json","name":"ニナ","revision":"d27e8719e9cbb536"}
```

```json
{"version":1,"command":"inn_add_member","inn_path":"inn.json","name":"ユイ","revision":"5c7ff9dfc988b7f7"}
```

## inn_album

宿のアルバムを取得します。
- 区分: 任意 / 宿・編成
- 利用条件: 対象の宿を指定
- データへの影響: 読み取り専用
- 必須: `inn_path`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#宿のアルバム)

```json
{"version":1,"command":"inn_album","inn_path":"inn.json"}
```

## inn_create

新しい宿を作ります。
- 区分: 必須 / 宿・編成
- 利用条件: 宿を作成するパスが未使用のとき
- データへの影響: 指定した場所に宿を作ります。
- 必須: `inn_path`, `name`
- 任意（条件によって必要）: `initial_shared_money`, `skin_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_create)

```json
{"version":1,"command":"inn_create","inn_path":"inn.json","name":"風待ち亭"}
```

## inn_delete

指定した宿を削除します。
- 区分: 任意 / 宿・編成
- 利用条件: 削除する宿を指定し、確認済みのとき
- データへの影響: 指定の宿を削除します。
- 必須: `inn_path`, `revision`
- 任意（条件によって必要）: `snapshot_revisions`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_delete)

```json
{"version":1,"command":"inn_delete","inn_path":"copy.json","revision":"303653db5ad62b90","snapshot_revisions":{}}
```

## inn_dismiss_adventurer

パーティの冒険者を宿の待機リストに戻します。
- 区分: 必須 / 宿・編成
- 利用条件: 対象の宿とパーティメンバーを指定
- データへの影響: 冒険者を待機リストへ移します。
- 必須: `inn_path`, `member_slot`, `revision`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_dismiss_adventurer)

```json
{"version":1,"command":"inn_dismiss_adventurer","inn_path":"inn.json","member_slot":0,"revision":"5c7ff9dfc988b7f7"}
```

## inn_dispose_card

宿で所有カード・荷物袋・カード置場のカードを1枚売却または破棄する。
- 区分: 任意 / 宿
- 利用条件: 宿で操作可能な状態。現在のリビジョンとカード位置を指定。
- データへの影響: 売却時は1枚分の価格を指定残高に加算しカードと共に保存。破棄は残高不変。
- 必須: `inn_path`, `revision`, `source`, `kind`, `card_index`, `action`
- 任意（条件によって必要）: `edit_id`, `member_slot`, `expected_amount`, `expected_account`, `allow_premium_discard`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_dispose_card)

```json
{"version":1,"command":"inn_dispose_card","inn_path":"inn.json","revision":"0123456789abcdef","source":"backpack","kind":"item","card_index":0,"action":"sell","expected_amount":50,"expected_account":"money"}
```

```json
{"version":1,"command":"inn_dispose_card","inn_path":"inn.json","revision":"0123456789abcdef","source":"backpack","kind":"item","card_index":0,"action":"discard","allow_premium_discard":true}
```

## inn_dissolve_party

パーティを解散して冒険者全員を待機リストに戻します。
- 区分: 任意 / 宿・編成
- 利用条件: 解散するパーティがあるとき
- データへの影響: パーティを解散し、冒険者を待機させます。
- 必須: `inn_path`, `revision`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_dissolve_party)

```json
{"version":1,"command":"inn_dissolve_party","inn_path":"inn.json","revision":"5c7ff9dfc988b7f7"}
```

## inn_duplicate

宿の複製を作ります。
- 区分: 任意 / 宿・編成
- 利用条件: 複製元の宿を指定
- データへの影響: 別の宿を作ります。
- 必須: `inn_path`, `destination`, `name`, `revision`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_duplicate)

```json
{"version":1,"command":"inn_duplicate","inn_path":"inn.json","destination":"copy.json","name":"風待ち亭の控え","revision":"64028987824b440c"}
```

## inn_edit_begin

宿の編集に使う作業ファイルを作ります。
- 区分: 任意 / 宿・編成
- 利用条件: 宿の編集を始めるとき
- データへの影響: 編集用ファイルを作ります。
- 必須: `inn_path`, `edit_id`, `revision`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#宿の手動編集セッション)

```json
{"version":1,"command":"inn_edit_begin","inn_path":"inn.json","edit_id":"8cc141fb19194d3ba423fb010df5d695","revision":"0123456789abcdef"}
```

## inn_edit_commit

作業ファイルの変更を宿に保存して編集を終えます。
- 区分: 任意 / 宿・編成
- 利用条件: 編集中で、元の宿と競合していないとき
- データへの影響: 作業内容を宿に保存して、編集を終えます。
- 必須: `inn_path`, `edit_id`, `revision`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#宿の手動編集セッション)

```json
{"version":1,"command":"inn_edit_commit","inn_path":"inn.json","edit_id":"8cc141fb19194d3ba423fb010df5d695","revision":"fedcba9876543210"}
```

## inn_edit_discard

作業ファイルの変更を宿へ保存せずに編集を終えます。
- 区分: 任意 / 宿・編成
- 利用条件: 編集中の変更を取り消すとき
- データへの影響: 作業ファイルを破棄します。元の宿は変更しません。
- 必須: `inn_path`, `edit_id`, `revision`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#宿の手動編集セッション)

```json
{"version":1,"command":"inn_edit_discard","inn_path":"inn.json","edit_id":"8cc141fb19194d3ba423fb010df5d695","revision":"fedcba9876543210"}
```

## inn_edit_status

宿の編集中の状態や、元の宿との競合の有無を取得します。
- 区分: 任意 / 宿・編成
- 利用条件: 対象の宿と編集IDを指定
- データへの影響: 読み取り専用
- 必須: `inn_path`, `edit_id`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#宿の手動編集セッション)

```json
{"version":1,"command":"inn_edit_status","inn_path":"inn.json","edit_id":"8cc141fb19194d3ba423fb010df5d695"}
```

## inn_enlist_adventurer

待機中の冒険者をパーティの末尾に加えます。
- 区分: 必須 / 宿・編成
- 利用条件: 待機冒険者がいてパーティに空きがあるとき
- データへの影響: 冒険者をパーティに加えます。
- 必須: `inn_path`, `adventurer_id`, `revision`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_enlist_adventurer)

```json
{"version":1,"command":"inn_enlist_adventurer","inn_path":"inn.json","adventurer_id":1,"revision":"bcd16cd087d9775d"}
```

## inn_get

宿の名前、冒険者、パーティなどの情報を取得します。
- 区分: 必須 / 宿・編成
- 利用条件: 対象の宿を指定
- データへの影響: 読み取り専用
- 必須: `inn_path`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_get)

```json
{"version":1,"command":"inn_get","inn_path":"inn.json"}
```

## inn_grow_adventurer

スキンの定義に従い、待機冒険者の年代を一つ進めるか永眠させます。
- 区分: 試験的 / 宿・編成
- 利用条件: スキンを選択した宿の、年代変更が可能な待機冒険者
- データへの影響: 年代を進めるか、永眠させます。
- 必須: `inn_path`, `adventurer_id`, `revision`
- 任意（条件によって必要）: `confirm_retire`, `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_grow_adventurer)

```json
{"version":1,"command":"inn_grow_adventurer","inn_path":"inn.json","adventurer_id":1,"revision":"取得したrevision","confirm_retire":false}
```

## inn_inspect_member

宿にいる冒険者の詳細を取得します。
- 区分: 任意 / 宿・編成
- 利用条件: 対象の宿と冒険者を指定
- データへの影響: 読み取り専用
- 必須: `inn_path`
- 任意（条件によって必要）: `member_slot`, `adventurer_id`, `edit_id`
- いずれかの組み合わせが必要: `member_slot` / `adventurer_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#冒険者と所持札の詳細)

```json
{"version":1,"command":"inn_inspect_member","inn_path":"inn.json","member_slot":0,"numeric_display":"numeric"}
```

## inn_inventory

宿の荷物袋、所有カード、カード置場、所持金などを取得します。
- 区分: 任意 / 宿・編成
- 利用条件: 対象の宿を指定
- データへの影響: 読み取り専用
- 必須: `inn_path`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_inventory)

```json
{"version":1,"command":"inn_inventory","inn_path":"inn.json"}
```

## inn_move_card

共有荷物袋とパーティメンバーの所有カードの間でカードを一枚移します。
- 区分: 任意 / 宿・編成
- 利用条件: 対象の宿でカードを移動できるとき
- データへの影響: 指定したカードの移動を宿に反映します。
- 必須: `inn_path`, `revision`, `source`, `member_slot`, `kind`, `card_index`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_move_card)

```json
{"version":1,"command":"inn_move_card","inn_path":"inn.json","revision":"0123456789abcdef","source":"backpack","member_slot":0,"kind":"item","card_index":0}
```

## inn_move_cards

共有荷物袋と所有カードの間で複数のカードをまとめて移します。
- 区分: 任意 / 宿・編成
- 利用条件: 対象の宿でカードを移動できるとき
- データへの影響: 指定したカードの移動をまとめて宿に反映します。
- 必須: `inn_path`, `revision`, `source`, `moves`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_move_cards)

```json
{"version":1,"command":"inn_move_cards","inn_path":"inn.json","revision":"0123456789abcdef","source":"backpack","moves":[{"member_slot":0,"kind":"item","card_index":0,"quantity":2},{"member_slot":1,"kind":"skill","card_index":1,"quantity":1}]}
```

## inn_move_storage_cards

宿のカード置場と共有荷物袋の間でカードを移します。
- 区分: 任意 / 宿・編成
- 利用条件: パーティがいて、宿のカードを移動できるとき
- データへの影響: 荷物袋とカード置場を更新します。
- 必須: `inn_path`, `revision`, `source`, `moves`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_move_storage_cards)

```json
{"version":1,"command":"inn_move_storage_cards","inn_path":"inn.json","revision":"0123456789abcdef","source":"backpack","moves":[{"kind":"item","card_index":0,"quantity":2}]}
```

## inn_park_party

現在のパーティを待機させます。
- 区分: 任意 / 宿・編成
- 利用条件: 活動中のパーティがあるとき
- データへの影響: パーティを待機状態に移します。
- 必須: `inn_path`, `revision`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_park_party)

```json
{"version":1,"command":"inn_park_party","inn_path":"inn.json","revision":"5c7ff9dfc988b7f7"}
```

## inn_preflight

現在のエンジンで指定した宿や保存枠を読み取れるか、データを変更せずに確認します。
- 区分: 必須 / 接続・互換性
- 利用条件: 対象の宿があるとき
- データへの影響: 読み取り専用
- 必須: `inn_path`
- 任意（条件によって必要）: `edit_id`, `revision`, `slot`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_preflight)

```json
{"version":1,"command":"inn_preflight","inn_path":"inn.json"}
```

## inn_register_adventurer

プロフィールを指定して冒険者を宿帳に登録します。
- 区分: 必須 / 宿・編成
- 利用条件: 新しい冒険者を登録するとき
- データへの影響: 宿帳に冒険者を追加します。
- 必須: `inn_path`, `name`, `revision`, `profile`
- 任意（条件によって必要）: `father`, `mother`, `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_register_adventurer)

```json
{"version":1,"command":"inn_register_adventurer","inn_path":"inn.json","name":"レン","revision":"64028987824b440c","profile":{"sex":"男性","age":"若者","aptitude":"勇将型","traits":["秀麗","都会育ち"],"portrait":null}}
```

## inn_reorder

パーティの隊列を並べ替えます。
- 区分: 必須 / 宿・編成
- 利用条件: 隊列を並べ替えるとき
- データへの影響: 隊列の順序を更新します。
- 必須: `inn_path`, `order`, `revision`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_reorder)

```json
{"version":1,"command":"inn_reorder","inn_path":"inn.json","order":[1,0],"revision":"7b0b55ea29251e02"}
```

## inn_restore_snapshot

手動保存枠の内容を別の宿として復元します。
- 区分: 任意 / 宿・編成
- 利用条件: 指定の手動保存枠から復元するとき
- データへの影響: 別の宿を作ります。
- 必須: `inn_path`, `snapshot_revision`, `destination`, `name`
- 任意（条件によって必要）: `slot`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#宿の手動保存点)

```json
{"version":1,"command":"inn_restore_snapshot","inn_path":"inn.json","slot":2,"snapshot_revision":"0123456789abcdef","destination":"restored.json","name":"風待ち亭の復元"}
```

## inn_save_snapshot

宿のデータを指定した手動保存枠に保存します。
- 区分: 任意 / 宿・編成
- 利用条件: 宿を手動で保存する枠を指定
- データへの影響: 指定枠に現在の宿を保存します。
- 必須: `inn_path`, `revision`
- 任意（条件によって必要）: `slot`, `snapshot_revision`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#宿の手動保存点)

```json
{"version":1,"command":"inn_save_snapshot","inn_path":"inn.json","revision":"0123456789abcdef","slot":2,"snapshot_revision":null}
```

## inn_coupon_list

編集可能な称号を取得します。
- 区分: 任意 / 宿・編成
- 利用条件: 冒険中・中断中を除く宿。adventurer_id と member_slot の一方を指定
- データへの影響: 読み取り専用
- 必須: `inn_path`, `revision`, `utility_mode`
- 任意（条件によって必要）: `adventurer_id`, `member_slot`, `edit_id`
- いずれかの組み合わせが必要: `adventurer_id` / `member_slot`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_coupon_list)

```json
{"version":1,"command":"inn_coupon_list","inn_path":"inn.json","member_slot":0,"revision":"bcd16cd087d9775d","utility_mode":true}
```

## inn_edit_coupon

ユーティリティモードの称号を追加・編集・削除します。
- 区分: 任意 / 宿・編成
- 利用条件: 冒険中・中断中を除く宿。adventurer_id と member_slot の一方を指定
- データへの影響: 指定した冒険者の称号を変更します。
- 必須: `inn_path`, `revision`, `utility_mode`, `coupon_action`, `coupon_name`
- 任意（条件によって必要）: `adventurer_id`, `member_slot`, `coupon_value`, `edit_id`
- いずれかの組み合わせが必要: `adventurer_id` / `member_slot`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_edit_coupon)

```json
{"version":1,"command":"inn_edit_coupon","inn_path":"inn.json","member_slot":0,"revision":"bcd16cd087d9775d","utility_mode":true,"coupon_action":"add","coupon_name":"街道の案内人","coupon_value":3}
```

```json
{"version":1,"command":"inn_edit_coupon","inn_path":"inn.json","adventurer_id":1,"revision":"bcd16cd087d9775d","utility_mode":true,"coupon_action":"set","coupon_name":"街道の案内人","coupon_value":2}
```

```json
{"version":1,"command":"inn_edit_coupon","inn_path":"inn.json","adventurer_id":1,"revision":"bcd16cd087d9775d","utility_mode":true,"coupon_action":"delete","coupon_name":"街道の案内人"}
```

## inn_adjust_level

冒険者のレベルを調節します。
- 区分: 任意 / 宿・編成
- 利用条件: 冒険中・中断中を除く宿。adventurer_id と member_slot の一方を指定
- データへの影響: 現在レベルを変更し、所持枠を超えたカードを荷物袋またはカード置場へ移します。
- 必須: `inn_path`, `revision`, `level`
- 任意（条件によって必要）: `adventurer_id`, `member_slot`, `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_adjust_level)

```json
{"version":1,"command":"inn_adjust_level","inn_path":"inn.json","revision":"0123456789abcdef","member_slot":0,"level":3}
```

## inn_set_description

冒険者の解説を変更します。
- 区分: 任意 / 宿・編成
- 利用条件: 冒険中・中断中を除く宿。adventurer_id と member_slot の一方を指定
- データへの影響: 指定した冒険者の解説を更新します。
- 必須: `inn_path`, `revision`, `description`
- 任意（条件によって必要）: `adventurer_id`, `member_slot`, `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_set_description)

```json
{"version":1,"command":"inn_set_description","inn_path":"inn.json","adventurer_id":1,"description":"北の街の出身。\n旅の剣士。","revision":"bcd16cd087d9775d"}
```

## inn_set_levelup_suspended

現在のパーティのレベルアップ停止を設定します。
- 区分: 任意 / 宿・編成
- 利用条件: 編成済みで冒険中・中断中ではない宿
- データへの影響: 現在のパーティの成長後の表示レベルを維持する設定だけを更新します。
- 必須: `inn_path`, `revision`, `suspended`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_set_levelup_suspended)

```json
{"version":1,"command":"inn_set_levelup_suspended","inn_path":"inn.json","revision":"0123456789abcdef","suspended":true}
```

## inn_set_party_money

宿の共有資金とパーティ所持金を振り分けます。
- 区分: 任意 / 宿・編成
- 利用条件: 対象の宿で資金を変更できるとき
- データへの影響: 共有資金とパーティ所持金を更新します。
- 必須: `inn_path`, `revision`, `money`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_set_party_money)

```json
{"version":1,"command":"inn_set_party_money","inn_path":"inn.json","revision":"0123456789abcdef","money":500}
```

## inn_set_skin

宿に使用する同じTypeのスキンを選び直します。
- 区分: 試験的 / 宿・編成
- 利用条件: 変更前後のスキンのTypeが同じで、冒険中・中断中でないとき
- データへの影響: 宿のスキン指定を更新します。資金や人物データは変更しません。
- 必須: `inn_path`, `skin_id`, `revision`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_set_skin)

```json
{"version":1,"command":"inn_set_skin","inn_path":"inn.json","skin_id":"BloodWirth","revision":"取得したrevision"}
```

## inn_snapshot_list

使用済みの手動保存枠を一覧取得します。
- 区分: 任意 / 宿・編成
- 利用条件: 対象の宿を指定
- データへの影響: 読み取り専用
- 必須: `inn_path`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#宿の手動保存点)

```json
{"version":1,"command":"inn_snapshot_list","inn_path":"inn.json"}
```

## inn_snapshot_status

宿の手動保存枠の状態を取得します。
- 区分: 任意 / 宿・編成
- 利用条件: 対象の宿を指定
- データへの影響: 読み取り専用
- 必須: `inn_path`
- 任意（条件によって必要）: `slot`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#宿の手動保存点)

```json
{"version":1,"command":"inn_snapshot_status","inn_path":"inn.json","slot":2}
```

## inn_switch_party

待機中のパーティを活動中のパーティとして選びます。
- 区分: 任意 / 宿・編成
- 利用条件: 待機しているパーティがあるとき
- データへの影響: 活動中のパーティを切り替えます。
- 必須: `inn_path`, `revision`, `party_index`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_switch_party)

```json
{"version":1,"command":"inn_switch_party","inn_path":"inn.json","revision":"0123456789abcdef","party_index":0}
```

## inn_utility_funds

ユーティリティモードで共有資金とパーティ所持金を個別に設定します。
- 区分: 任意 / 宿・編成
- 利用条件: ユーティリティまたはデバッグが有効で冒険中・中断中ではない宿
- データへの影響: 共有資金と現パーティ所持金を変更します。
- 必須: `inn_path`, `revision`, `utility_mode`, `shared_money`, `money`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_utility_funds)

```json
{"version":1,"command":"inn_utility_funds","inn_path":"inn.json","revision":"0123456789abcdef","utility_mode":true,"shared_money":1500,"money":2500}
```

## inn_utility_stamp_set

ユーティリティモードで指定作品名の済印を付与・削除します。
- 区分: 任意 / 宿・編成
- 利用条件: ユーティリティまたはデバッグが有効で冒険中・中断中ではない宿
- データへの影響: 指定した名前の済印だけを変更します。
- 必須: `inn_path`, `revision`, `utility_mode`, `title`, `present`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_utility_stamp_set)

```json
{"version":1,"command":"inn_utility_stamp_set","inn_path":"inn.json","revision":"0123456789abcdef","utility_mode":true,"title":"街道の冒険","present":true}
```

## inn_utility_stamp_status

指定作品名の済印の有無を確認します。
- 区分: 任意 / 宿・編成
- 利用条件: ユーティリティまたはデバッグが有効で冒険中・中断中ではない宿
- データへの影響: なし。
- 必須: `inn_path`, `revision`, `utility_mode`, `title`
- 任意（条件によって必要）: `edit_id`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inn_utility_stamp_status)

```json
{"version":1,"command":"inn_utility_stamp_status","inn_path":"inn.json","revision":"0123456789abcdef","utility_mode":true,"title":"街道の冒険"}
```

## inspect_inn_import

Py・Classic・NEXT形式の宿を取り込めるか確認します。
- 区分: 任意 / 移行・取り込み
- 利用条件: 宿を取り込む前
- データへの影響: 読み取り専用
- 必須: `source_path`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inspect_inn_import-と-import_inn)

```json
{"version":1,"command":"inspect_inn_import","source_path":"C:/Py/Yado/風の宿"}
```

## inspect_member

冒険中の冒険者の詳細を取得します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 冒険中の対象の冒険者を指定
- データへの影響: 読み取り専用
- 必須: `member_slot`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#冒険者と所持札の詳細)

```json
{"version":1,"command":"inspect_member","member_slot":0}
```

## inspect_next_transfer_inn

宿をNEXT向けに書き出す前に、移行できる内容を確認します。
- 区分: 任意 / 移行・取り込み
- 利用条件: NEXT向けに書き出す前
- データへの影響: 読み取り専用
- 必須: `inn_path`, `revision`, `destination_path`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inspect_next_transfer_inn-と-export_next_transfer_inn)

```json
{"version":1,"command":"inspect_next_transfer_inn","inn_path":"C:/REIWA/Inn/a.json","revision":"…","destination_path":"C:/Transfer/風の宿"}
```

## inspect_scenario_import

シナリオの取り込み内容と重複の有無を確認します。
- 区分: 任意 / 移行・取り込み
- 利用条件: 取り込み前のシナリオを指定
- データへの影響: 読み取り専用
- 必須: `path`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#シナリオの取り込み)

```json
{"version":1,"command":"inspect_scenario_import","path":"C:/Incoming/scenario.zip"}
```

## inspect_skin_import

ローカルにあるPyスキンの定義と導入できる内容を確認します。
- 区分: 試験的 / 移行・取り込み
- 利用条件: 導入前のスキンを指定
- データへの影響: 読み取り専用
- 必須: `path`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#inspect_skin_import--import_skin)

```json
{"version":1,"command":"inspect_skin_import","path":"C:/Skins/Example/Skin.xml"}
```

## list

シナリオを一覧取得します。宿を指定した場合は受注条件も確認します。
- 区分: 必須 / シナリオ・冒険
- 利用条件: シナリオの一覧を取得するとき
- データへの影響: 読み取り専用
- 必須: なし
- 任意（条件によって必要）: `directory`, `inn_path`, `edit_id`, `additional_paths`, `content_access`
- いずれかの組み合わせが必要: `directory` / `additional_paths`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#list)

```json
{"version":1,"command":"list","directory":"Scenario"}
```

## scenario_scan_begin

貼紙のキャッシュ済み一覧を返し、差分走査を開始します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 貼紙を開く時または再検査時
- データへの影響: 再生成可能なキャッシュの更新
- 必須: なし
- 任意（条件によって必要）: `directory`, `inn_path`, `edit_id`, `additional_paths`, `force`, `changed_paths`, `cache_kinds`, `priority_kind`, `list_first`, `candidate_works`, `content_access`
- いずれかの組み合わせが必要: `directory` / `additional_paths`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#scenario_scan_begin)

```json
{"version":1,"command":"scenario_scan_begin","directory":"C:/Scenario","inn_path":"C:/Inns/inn.json","force":false}
```

```json
{"version":1,"command":"scenario_scan_begin","directory":"C:/Scenario","inn_path":"C:/Inns/inn.json","cache_kinds":["poster","definitions","terms"],"priority_kind":"definitions"}
```

## scenario_scan_poll

走査IDの準備済みの差分、進捗と完了状態を返します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 走査中
- データへの影響: 読み取り専用
- 必須: `scan_id`
- 任意（条件によって必要）: `cursor`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#scenario_scan_poll)

```json
{"version":1,"command":"scenario_scan_poll","scan_id":1}
```

## scenario_scan_cancel

走査を中止します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 貼紙を閉じる時
- データへの影響: 走査のみ中止
- 必須: `scan_id`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#scenario_scan_cancel)

```json
{"version":1,"command":"scenario_scan_cancel","scan_id":1}
```

## numeric_snapshot

冒険中の数値表示に使用する情報を取得します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 冒険中の数値表示に必要な情報を取得するとき
- データへの影響: 読み取り専用
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#数値表示任意のクライアント表示設定)

```json
{"version":1,"command":"numeric_snapshot","numeric_display":"debug"}
```

## open_camp

冒険中にキャンプを開きます。
- 区分: 任意 / シナリオ・冒険
- 利用条件: キャンプが禁止されていない操作待ちのエリア
- データへの影響: キャンプを開きます。
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#冒険中のキャンプ)

```json
{"version":1,"command":"open_camp"}
```

## preview

宿を使わず検証用の冒険を開始します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 宿を指定しない検証用の開始
- データへの影響: 冒険の状態をプロセス内に作ります。宿には保存しません。
- 必須: `path`
- 任意（条件によって必要）: `party_size`, `member_names`, `member_levels`, `visual_playback`, `yield_waits`, `capture_stage`, `effect_booster_playback`, `effect_booster_blend_capture`, `effect_booster_checkpoint`, `effect_booster_screen_overlay`, `archive_member`, `archive_revision`, `scenario_version`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#その他のコマンドの最小要求例)

```json
{"version":1,"command":"preview","path":"Scenario/Example/Summary.wsm"}
```

## resume

宿に残っている中断データから冒険を再開します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 宿に冒険の中断データがあるとき
- データへの影響: 中断データを読み込んで冒険の状態を復元します。
- 必須: `inn_path`
- 任意（条件によって必要）: `edit_id`, `visual_playback`, `yield_waits`, `capture_stage`, `effect_booster_playback`, `effect_booster_blend_capture`, `effect_booster_checkpoint`, `effect_booster_screen_overlay`, `debug_trace`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#冒険の保存再開)

```json
{"version":1,"command":"resume","inn_path":"inn.json"}
```

## save_adventure

冒険の現在の状態を中断データに保存します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 最新の応答で can_save が true のとき
- データへの影響: 冒険の状態を保存します。プレイは続けられます。
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#冒険の保存再開)

```json
{"version":1,"command":"save_adventure"}
```

## scenario_document

作品の添付文書を取得します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 出発前
- データへの影響: 読み取り専用
- 必須: `path`, `document`
- 任意（条件によって必要）: `archive_member`, `archive_revision`, `scenario_version`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#scenario_documents--scenario_document)

```json
{"version":1,"command":"scenario_document","path":"C:/Scenario/Quest.wsn","document":"readme.txt"}
```

## scenario_documents

作品の添付文書の名前一覧を取得します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 出発前
- データへの影響: 読み取り専用
- 必須: `path`
- 任意（条件によって必要）: `archive_member`, `archive_revision`, `scenario_version`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#scenario_documents--scenario_document)

```json
{"version":1,"command":"scenario_documents","path":"C:/Scenario/Quest.wsn"}
```

```json
{"version":1,"command":"scenario_documents","path":"C:/Scenario/collection.zip","archive_member":"Quest/Summary.xml","archive_revision":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}
```

## scenario_card_definitions

作品に収録されたカードの定義を取得します。
- 区分: 試験的 / シナリオ・冒険
- 利用条件: 出発前
- データへの影響: 読み取り専用
- 必須: `path`
- 任意（条件によって必要）: `archive_member`, `archive_revision`, `definition_id`, `inn_path`, `edit_id`, `scenario_version`, `content_access`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#scenario_card_definitions)

```json
{"version":1,"command":"scenario_card_definitions","path":"C:/Scenario/Quest.wsn"}
```

## scenario_search_terms

作品内の検索用テキストを取得します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 出発前
- データへの影響: 読み取り専用
- 必須: `path`
- 任意（条件によって必要）: `archive_member`, `archive_revision`, `scenario_version`, `inn_path`, `edit_id`, `content_access`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#scenario_search_terms)

```json
{"version":1,"command":"scenario_search_terms","path":"C:/Scenario/Quest.wsn"}
```

## scenario_image

シナリオの貼紙に使われる挿絵を取得します。
- 区分: 必須 / シナリオ・冒険
- 利用条件: 通常は list の has_image が true の作品
- データへの影響: 読み取り専用
- 必須: `path`
- 任意（条件によって必要）: `archive_member`, `archive_revision`, `scenario_version`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#scenario_image)

```json
{"version":1,"command":"scenario_image","path":"Scenario\\NEXT技能使用\\Summary.wsm"}
```

## scenario_material

シナリオの画像や音声などの素材を取得します。
- 区分: 必須 / シナリオ・冒険
- 利用条件: 対象の素材を取得する必要があるとき
- データへの影響: 宿のデータは変更しません。
- 必須: `path`
- 任意（条件によって必要）: `kind`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#scenario_material)

```json
{"version":1,"command":"scenario_material","kind":"image","path":"AdventurersFrame.bmp"}
```

```json
{"version":1,"command":"scenario_material","kind":"music","path":"DefInn.mid"}
```

## set_battle_action

戦闘中に使用する手札と対象を選びます。
- 区分: 必須 / シナリオ・冒険
- 利用条件: 戦闘の行動選択中
- データへの影響: 選択した手札と対象を更新します。
- 必須: `member_slot`, `hand_index`
- 任意（条件によって必要）: `enemy_id`, `target_member_slot`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#戦闘)

```json
{"version":1,"command":"set_battle_action","member_slot":0,"hand_index":1,"enemy_id":0}
```

## skin_list

導入済みのPyスキンと、その定義を一覧取得します。
- 区分: 試験的 / スキン
- 利用条件: スキンの一覧を取得するとき
- データへの影響: 読み取り専用
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#skin_list)

```json
{"version":1,"command":"skin_list"}
```

## skin_background

スキンの宿画面で背景を操作したときのイベントを進めます。
- 区分: 試験的 / スキン
- 利用条件: 背景操作が可能な宿画面（skin_background:true）
- データへの影響: 宿のイベントを進めます。画面を閉じるまでは保存しません。
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#skin_background)

```json
{"version":1,"command":"skin_background"}
```

## skin_system_cancel

スキンの宿画面で行った変更を保存せずに閉じます。
- 区分: 試験的 / スキン
- 利用条件: スキン専用の宿画面の操作を取り消すとき
- データへの影響: 宿の変更を保存せずに専用画面を閉じます。
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#skin_system_open--skin_system_close--skin_system_cancel)

```json
{"version":1,"command":"skin_system_cancel"}
```

## skin_system_close

スキンの宿画面を閉じて、完了したイベントの変更を宿に保存します。
- 区分: 試験的 / スキン
- 利用条件: スキン専用の宿画面の操作を終えるとき
- データへの影響: 完了したイベントの変更を宿に保存し、専用画面を閉じます。
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#skin_system_open--skin_system_close--skin_system_cancel)

```json
{"version":1,"command":"skin_system_close"}
```

## skin_system_open

選択中のスキンに固有の宿画面を開きます。
- 区分: 試験的 / スキン
- 利用条件: スキンを選択した宿で、冒険中・中断中でないとき
- データへの影響: 専用の宿画面の操作状態を作ります。宿にはまだ保存しません。
- 必須: `inn_path`
- 任意（条件によって必要）: `edit_id`, `area_id`, `visual_playback`, `yield_waits`, `capture_stage`, `effect_booster_playback`, `effect_booster_blend_capture`, `effect_booster_checkpoint`, `effect_booster_screen_overlay`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#skin_system_open--skin_system_close--skin_system_cancel)

```json
{"version":1,"command":"skin_system_open","inn_path":"inn.json","area_id":1}
```

## start

指定したシナリオのプレイを開始します。
- 区分: 必須 / シナリオ・冒険
- 利用条件: シナリオを開始できるとき
- データへの影響: 冒険を開始します。帰宿時には宿を保存する場合があります。
- 必須: `path`
- 任意（条件によって必要）: `inn_path`, `edit_id`, `party_size`, `member_names`, `member_levels`, `money`, `classic_party_profiles_path`, `visual_playback`, `yield_waits`, `capture_stage`, `effect_booster_playback`, `effect_booster_blend_capture`, `effect_booster_checkpoint`, `effect_booster_screen_overlay`, `archive_member`, `archive_revision`, `scenario_version`, `debug_trace`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#start)

```json
{"version":1,"command":"start","path":"Scenario\\NEXT技能使用\\Summary.wsm","party_size":1}
```

```json
{"version":1,"command":"start","path":"Scenario\\風待ちの塔.wsn"}
```

## start_battle_round

選択した行動で戦闘のラウンドを開始します。
- 区分: 必須 / シナリオ・冒険
- 利用条件: 戦闘の行動選択中
- データへの影響: 現在の選択でラウンドを進めます。
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#戦闘)

```json
{"version":1,"command":"start_battle_round"}
```

```json
{"version":1,"command":"start_battle_round","experimental_auto_selection":"reboot"}
```

## suspend

冒険の状態を保存して中断します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 最新の応答で can_save が true のとき
- データへの影響: 冒険を中断データに保存し、セッションを閉じます。
- 必須: なし
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#冒険の保存再開)

```json
{"version":1,"command":"suspend"}
```

## unequip_item

冒険者のアイテムカードを冒険中の荷物袋に戻します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 冒険中に所有カードを移動できるとき
- データへの影響: 冒険中の荷物袋と所有カードを更新します。
- 必須: `member_slot`, `item_index`
- 任意（条件によって必要）: なし
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#その他のコマンドの最小要求例)

```json
{"version":1,"command":"unequip_item","member_slot":0,"item_index":0}
```

## unequip_skill

冒険者の技能カードを冒険中の荷物袋に戻します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 冒険中に所有カードを移動できるとき
- データへの影響: 冒険中の荷物袋と所有カードを更新します。
- 必須: `member_slot`, `skill_index`
- 任意（条件によって必要）: `camp_skill_transfer`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#冒険中のキャンプ)

```json
{"version":1,"command":"unequip_skill","member_slot":0,"skill_index":0,"camp_skill_transfer":true}
```

```json
{"version":1,"command":"unequip_skill","member_slot":0,"skill_index":0}
```

## use_item

冒険中にアイテムカードを使用します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 冒険中にアイテムカードを使用できるとき
- データへの影響: カードの効果を適用し、イベントを進めます。
- 必須: `member_slot`, `item_index`
- 任意（条件によって必要）: `enemy_id`, `target_member_slot`, `target_menu_id`, `spend_noeffect_card`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#探索中のカード使用と無効果時の消費)

```json
{"version":1,"command":"use_item","member_slot":0,"item_index":0,"target_menu_id":0,"spend_noeffect_card":false}
```

```json
{"version":1,"command":"use_item","member_slot":0,"item_index":0}
```

## use_skill

冒険中に技能カードを使用します。
- 区分: 任意 / シナリオ・冒険
- 利用条件: 冒険中に技能カードを使用できるとき
- データへの影響: カードの効果を適用し、イベントを進めます。
- 必須: `member_slot`, `skill_index`
- 任意（条件によって必要）: `enemy_id`, `target_member_slot`, `target_menu_id`, `spend_noeffect_card`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#探索中のカード使用と無効果時の消費)

```json
{"version":1,"command":"use_skill","member_slot":0,"skill_index":0,"target_menu_id":0,"spend_noeffect_card":false}
```

```json
{"version":1,"command":"use_skill","member_slot":0,"skill_index":0}
```

## debug_diagnostics

Read isolated trial battle, reward and checkpoint diagnostics or a redacted report.
- 区分: 試験的 / Scenario debug
- 利用条件: Dedicated debug connection
- データへの影響: Read only.
- 必須: `debug_action`, `environment_id`, `debug_generation`
- 任意（条件によって必要）: `after`, `limit`, `kind`, `battle_instance`, `round`, `actor`, `reward_offset`, `sections`, `diagnostic_seq`, `include_origins`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#debug_diagnostics)

```json
{"version":1,"command":"debug_diagnostics","debug_action":"read","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42,"after":0,"limit":64}
```

```json
{"version":1,"command":"debug_diagnostics","debug_action":"report","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42,"sections":["battle","reward","comparison","warning"]}
```

## debug_battle

Inspect dealt cast hands and reserve one validated next action on the verification connection.
- 区分: 試験的 / Scenario debug
- 利用条件: Battle input boundary in dedicated debug connection
- データへの影響: Set saves pre-intervention point and reserves one cast action.
- 必須: `debug_action`, `environment_id`, `debug_generation`
- 任意（条件によって必要）: `battle_instance`, `battle_id`, `round`, `actor`, `hand_index`, `card`, `target`, `order_generation`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#debug_battle)

```json
{"version":1,"command":"debug_battle","debug_action":"read","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42}
```

## debug_case

Record, save and manage local scenario test cases.
- 区分: 試験的 / Scenario debug
- 利用条件: Local debug case or dedicated replay connection
- データへの影響: Writes local test files only; never the normal inn.
- 必須: `debug_action`
- 任意（条件によって必要）: `environment_id`, `debug_generation`, `case_id`, `name`, `step`, `field`, `previous`, `value`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#debug_case)

```json
{"version":1,"command":"debug_case","debug_action":"list"}
```

```json
{"version":1,"command":"debug_case","debug_action":"save","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42,"name":"Chest"}
```

## debug_run

Start and advance an isolated test replay or sample.
- 区分: 試験的 / Scenario debug
- 利用条件: Local debug case or dedicated replay connection
- データへの影響: Writes local test files only; never the normal inn.
- 必須: `debug_action`
- 任意（条件によって必要）: `case_id`, `run_id`, `mode`, `condition_case_id`, `sample_run_id`, `all`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#debug_run)

```json
{"version":1,"command":"debug_run","debug_action":"start","case_id":"0123456789abcdef0123456789abcdef","mode":"replay"}
```

```json
{"version":1,"command":"debug_run","debug_action":"step","run_id":"abcdef0123456789abcdef0123456789"}
```

```json
{"version":1,"command":"debug_run","debug_action":"delete","case_id":"0123456789abcdef0123456789abcdef","run_id":"abcdef0123456789abcdef0123456789"}
```

```json
{"version":1,"command":"debug_run","debug_action":"delete_all","all":true}
```

## debug_coverage

Read version-specific coverage counts.
- 区分: 試験的 / Scenario debug
- 利用条件: Local debug case or dedicated replay connection
- データへの影響: Read only.
- 必須: `case_id`
- 任意（条件によって必要）: `fingerprint`, `offset`, `limit`
- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#debug_coverage)

```json
{"version":1,"command":"debug_coverage","case_id":"0123456789abcdef0123456789abcdef","offset":0,"limit":100}
```
