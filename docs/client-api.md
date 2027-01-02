# CardWirthRE クライアントAPI

IWAや独自UIからCardWirthREを呼び出すための通信リファレンスです。対応する通信プロトコルのバージョンは `1` です。エンジンがゲームの進行、判定、保存を担当します。クライアントはエンジンから受け取った情報を画面に表示し、プレイヤーの操作をエンジンに伝えます。

[検索できるAPIリファレンス](https://kintsuba.github.io/CardWirthRE/api/) · [JSON Schema](api/protocol-v1.schema.json) · [互換性について](client-api-compatibility.md)

## コマンド一覧

| 分類 | コマンド | 用途 |
| --- | --- | --- |
| シナリオ | [`list`](#list) | シナリオの一覧を取得する |
| シナリオ | [`start`](#start) | シナリオのプレイを開始する |
| シナリオ | [`choose`](#choose) | 直前の応答の選択肢を選ぶ |
| シナリオ | [`click`](#click) | エリア上のカードをクリックする |
| シナリオ | [キャンプ](#冒険中のキャンプ) | キャンプの切り替え・荷物袋の確認・パーティ名の変更 |
| シナリオ | [戦闘](#戦闘) | 手札と対象を選び、ラウンド開始や逃走を指示する |
| シナリオ | [冒険の保存・再開](#冒険の保存再開) | NEXTの冒険を保存し、後から再開する |
| 宿 | [`skin_list`](#skin_list) | Pyスキンの定義を一覧表示する |
| 宿 | [`inn_set_skin`](#inn_set_skin) | 宿のスキンを指定する |
| 宿 | [`inn_create`](#inn_create) | 宿を作る |
| 宿 | [`inn_get`](#inn_get) | 宿の情報を取得する |
| 宿 | [`inn_inventory`](#inn_inventory) | 共有荷物袋と所有カードを取得する |
| 宿 | [`inn_snapshot_status`](#宿の手動保存点) | 宿の手動保存点の状態を取得する |
| 宿 | [`inn_snapshot_list`](#宿の手動保存点) | 宿の使用済み保存枠を一覧する |
| 宿 | [`inn_save_snapshot`](#宿の手動保存点) | 宿を手動保存点に保存する |
| 宿 | [`inn_restore_snapshot`](#宿の手動保存点) | 手動保存点を別の宿として復元する |
| 宿 | [`inn_edit_begin`](#宿の手動編集セッション) / [`inn_edit_status`](#宿の手動編集セッション) | 確定済みの宿とは別に作業を始め、未保存状態を確認する |
| 宿 | [`inn_edit_commit`](#宿の手動編集セッション) / [`inn_edit_discard`](#宿の手動編集セッション) | 作業を確定、または破棄して閉じる |
| 宿 | [`inn_move_storage_cards`](#inn_move_storage_cards) | 荷物袋とカード置場の間で札を移す |
| 宿 | [`inn_dispose_card`](#inn_dispose_card) | カードを1枚売却または破棄する |
| 宿 | [`inn_set_party_money`](#inn_set_party_money) | 共有資金とパーティ所持金を振り分ける |
| 宿 | [`inn_utility_funds`](#inn_utility_funds) | ユーティリティモードで残高を個別に設定する |
| 宿 | [`inn_utility_stamp_status`](#inn_utility_stamp_status) / [`inn_utility_stamp_set`](#inn_utility_stamp_set) | ユーティリティモードで指定作品の済印を確認・変更する |
| 宿 | [`inn_adjust_level`](#inn_adjust_level) | 冒険者のレベルを調節 |
| 宿 | [`inn_set_levelup_suspended`](#inn_set_levelup_suspended) | パーティのレベルアップ停止を設定 |
| 宿 | [`inn_move_card`](#inn_move_card) / [`inn_move_cards`](#inn_move_cards) | カードを共有荷物袋と所有カードの間で移す |
| 宿 | [`inn_add_member`](#inn_add_member) | 名前付きの冒険者を隊列に直接追加する |
| 宿 | [`inn_set_description`](#inn_set_description) | 冒険者の解説を変更する |
| 宿 | [`inn_coupon_list`](#inn_coupon_list) / [`inn_edit_coupon`](#inn_edit_coupon) | ユーティリティモードで冒険者の称号を編集する |
| 宿 | [`inn_register_adventurer`](#inn_register_adventurer) | 冒険者を宿帳に登録する |
| 宿 | [`inn_enlist_adventurer`](#inn_enlist_adventurer) | 待機中の冒険者を隊列に編入する |
| 宿 | [`inn_dismiss_adventurer`](#inn_dismiss_adventurer) | 隊列の冒険者を宿の待機リストへ戻す |
| 宿 | [`inn_park_party` / `inn_switch_party`](#inn_park_party) | パーティを待機させる・切り替える |
| 宿 | [`inn_dissolve_party`](#inn_dissolve_party) | パーティ全員を待機に戻す |
| 宿 | [`inn_reorder`](#inn_reorder) | 隊列を並べ替える |
| 宿 | [`inn_duplicate`](#inn_duplicate) | 宿を複製する |
| 宿 | [`inn_delete`](#inn_delete) | 宿を削除する |

[通信の共通ルール](#通信の共通ルール) · [応答と画面の対応](#応答と画面の対応) · [通信例を再現する](#通信例を再現する)

このページはシナリオ一覧・基本プレイ・戦闘・宿の管理を扱います。戦闘以外でのカード使用と、描画・音声の詳細は今後追加します。

## 通信の共通ルール

- `cardwirth-engine`（Windowsでは `cardwirth-engine.exe`）を子プロセスとして起動し、標準入力と標準出力をリダイレクトします。相対パスは子プロセスの作業ディレクトリを基準に解決されます。
- UTF-8（BOMなし）でJSONオブジェクトを1行にして書き、改行を付けてフラッシュします。標準出力から応答を1行読み取ってから、次の要求を送ります。下の応答は読みやすいように整形しています。
- すべての要求に整数の `version: 1` と文字列の `command` を指定します。成功時は `result`、失敗時は文字列の `error` がトップレベルに入ります。どちらにも `version` が付きます。
- `start` で始めた冒険は子プロセス内に保持されます。続く `choose` や `click` には同じプロセスを使います。終了するときは標準入力を閉じて子プロセスの終了を待ちます。

- 失敗時は診断用の `error` を維持し、表示用の識別子 `error_code` と引数オブジェクト `error_args` を追加します。旧版では両方とも省略されます。未分類は `engine.unknown` です。未認識のコードでも失敗として扱い、クライアントで操作に応じた文言を表示してください。作品一覧や手動保存点の各要素にある `error` にも同じ項目が付きます。
- `scenario.missing_resource` と `scenario.unsupported_content` は `error_args.name` にファイル名または命令名を文字列で返します。他のコードは空オブジェクトです。例として壊れた ZIP の検査結果を示します。

```json
{"version":1,"error":"input is not a supported ZIP or WSN archive","error_code":"scenario.invalid_archive","error_args":{}}
```

| 分類 | error_code |
| --- | --- |
| engine | `engine.unknown`、`engine.unknown_command`、`engine.version` |
| scenario | `scenario.invalid_archive`、`scenario.invalid_cab`、`scenario.invalid_lzh`、`scenario.invalid_7z`、`scenario.unsupported_compression`、`scenario.unsupported_input`、`scenario.archive_limit`、`scenario.expanded_limit`、`scenario.entry_limit`、`scenario.archive_contents`、`scenario.unsafe_entry`、`scenario.long_path`、`scenario.empty`、`scenario.source_changed`、`scenario.destination_changed`、`scenario.destination_missing`、`scenario.nested_destination`、`scenario.duplicates`、`scenario.missing_resource`、`scenario.unsupported_content`、`scenario.invalid` |
| inn | `inn.exists`、`inn.missing`、`inn.conflict`、`inn.committed_conflict`、`inn.invalid`、`inn.unsupported`、`inn.edit_missing`、`inn.edit_exists` |
| snapshot | `snapshot.conflict`、`snapshot.name`、`snapshot.missing`、`snapshot.suspended` |
| party | `party.full`、`party.empty`、`party.member`、`party.money`、`party.name` |
| inventory | `inventory.skill_full`、`inventory.item_full`、`inventory.beast_full`、`inventory.bound`、`inventory.learned`、`inventory.missing` |
| adventure | `adventure.no_save`、`adventure.save_version`、`adventure.save_invalid`、`adventure.inactive`、`adventure.not_in_area` |
| battle | `battle.target` |

### hello

接続時に最初に送る読み取り専用の要求です。既存のv1クライアントは省略して従来どおり操作できます。要求のトップレベルの `version:1` は将来のバージョンでも使う接続時の共通形式です。対応していないバージョンしか提示されない場合は `engine.version`、helloが存在しない旧REでは `engine.unknown_command` を返します。いずれの場合も宿や冒険の状態は変えません。

```json
{"version":1,"command":"hello","supported_versions":[1],"client_capabilities":["visual_playback","yield_waits"]}
```

実際の応答例

```json
{"result":{"capabilities":["visual_playback","yield_waits","capture_stage","scenario_catalog","scenario_cache_pages","scenario_list_rows","scenario_content_access","effect_booster_playback","effect_booster_blend_capture","effect_booster_checkpoint","effect_booster_live_overlay","effect_booster_screen_overlay","numeric_display","experimental_auto_selection","field_card_menu_target","spend_noeffect_card","debug_trace","debug_trace_decisions","debug_checkpoints","debug_stepping","debug_diagnostics","debug_cases"],"commands":["accept_defeat","ack_capture","ack_effect_booster_frame","ack_wait","adventure_inventory","adventure_rename_party","choose","click","close_camp","debug_checkpoint","debug_environment","debug_step","debug_diagnostics","debug_battle","debug_case","debug_run","debug_coverage","debug_trace_location","debug_trace_read","debug_trace_set","discard_adventure","effect_booster_image","equip_item","equip_skill","escape_battle","export_next_transfer_inn","export_py_inn","finish_skill_moves","hello","import_inn","import_scenario","import_scenario_archive","import_skin","inn_add_member","inn_adjust_level","inn_album","inn_coupon_list","inn_create","inn_delete","inn_dismiss_adventurer","inn_dispose_card","inn_dissolve_party","inn_duplicate","inn_edit_begin","inn_edit_commit","inn_edit_coupon","inn_edit_discard","inn_edit_status","inn_enlist_adventurer","inn_get","inn_grow_adventurer","inn_inspect_member","inn_inventory","inn_move_card","inn_move_cards","inn_move_storage_cards","inn_park_party","inn_preflight","inn_register_adventurer","inn_reorder","inn_restore_snapshot","inn_save_snapshot","inn_set_description","inn_set_levelup_suspended","inn_set_party_money","inn_set_skin","inn_snapshot_list","inn_snapshot_status","inn_switch_party","inn_utility_funds","inn_utility_stamp_set","inn_utility_stamp_status","inspect_inn_import","inspect_member","inspect_next_transfer_inn","inspect_scenario_import","inspect_skin_import","list","numeric_snapshot","open_camp","preview","resume","save_adventure","scenario_card_definitions","scenario_document","scenario_documents","scenario_image","scenario_material","scenario_scan_begin","scenario_scan_cancel","scenario_scan_poll","scenario_search_terms","set_battle_action","skin_background","skin_list","skin_system_cancel","skin_system_close","skin_system_open","start","start_battle_round","suspend","unequip_item","unequip_skill","use_item","use_skill"],"engine_version":"0.1.0","protocol_versions":[1],"scenario_formats":["Classic","NEXT","WSN"],"selected_capabilities":["visual_playback","yield_waits"],"selected_version":1},"version":1}
```

応答の `result` には `protocol_versions`（整数配列）、`selected_version`（整数）、`engine_version`（文字列）、`commands`（文字列の配列）、`scenario_formats`、`capabilities`（エンジンが対応する機能）、`selected_capabilities`（クライアントが提示し、エンジンが対応している機能のうち、依存条件を満たすもの）が入る。コマンド一覧は [コマンド一覧のJSONファイル](client-api-manifest.json) と一致します。シナリオ一覧の検索機能は `scenario_catalog`、保存済み一覧・定義・検索語のページ取得は `scenario_cache_pages` です。描画などに関わる機能は `visual_playback`、`yield_waits`、`capture_stage`、`effect_booster_playback`、`effect_booster_blend_capture`、`effect_booster_checkpoint`、`effect_booster_live_overlay`、`effect_booster_screen_overlay`、`numeric_display`。試験的な戦闘自動選択は `experimental_auto_selection`、探索中のメニューカードへの使用と無効果時の消費設定は `field_card_menu_target`、`spend_noeffect_card` です。blend captureを使うにはcaptureとplaybackの両方に対応している必要があります。クライアントは `selected_capabilities` に含まれる機能についてのみ、開始時のフラグを送ってください。Classic/NEXT/WSNの個々のイベントへの対応は、これらの機能に対応しているかどうかとは別です。

IWAはhelloに対応していない旧REとの接続を拒否します。通信バージョンがv1で一致しているだけでは互換性があるとは判断しません。新しいREでも既存のv1コマンドは引き続き使えます。任意のコマンドが使えない場合、IWAは対応する操作を無効にします。進行に必要なコマンドが使えない場合は開始できません。

## シナリオを開いて遊ぶ

クラシック、NEXT、WSNで共通の呼び出し方です。応答例はNEXTの検証用シナリオから採取しました。パスや表示内容、応答に現れる項目はシナリオと進行状況に応じて変わります。各形式で利用できるイベント命令や効果の範囲は異なります。

### list

`directory`（文字列）の配下から `Summary.wsm`、`Summary.xml`、ZIP形式の `.wsn` を再帰的に検索します。`result.scenarios` の各要素には `path`、`title`、`start_area`、`format`（`"Classic"`、`"NEXT"`、`"WSN"`）が入ります。貼紙を読めない作品の要素は `path` と `error` を返します。

`inn_path` を指定すると、その宿で活動中のパーティが必要称号を満たすかを `requirements_met`（真偽値）で返します。必要称号の文言そのものは返しません。`requires_coupons` は必要称号条件の有無です。称号は参加メンバー全員を対象とし、各条件行ごとに同じ称号の所持人数・得点にかかわらず最大1として数えます。クライアントは出発可能な作品だけを貼紙として表示します。`edit_id` があるときは宿の編集用データを参照します。`additional_paths`（パス文字列の配列）で別フォルダーのお気に入り・履歴なども同時に検査できます。`additional_paths` があるときは `directory` を省略できます。宿を指定しない従来の一覧では `requirements_met` と `requires_coupons` は省略されます。

成功した要素には貼紙の `description` と `author`（文字列）、対象レベルの `level_min` と `level_max`（整数、範囲を取得できない場合は両方 `null`）、挿絵の有無を示す `has_image`（真偽値）も入ります。旧エンジンではこれらの項目は省略されます。

送信

```json
{"version":1,"command":"list","directory":"Scenario"}
```

応答

```json
{
  "version": 1,
  "result": {
    "scenarios": [{"format":"NEXT","path":"Scenario\\NEXT技能使用\\Summary.wsm","start_area":1,"title":"NEXT技能使用",
                   "description":"","author":"","level_min":null,"level_max":null,"has_image":false}]
  }
}
```

### scenario_scan_begin

接続確認の `scenario_catalog` capability を選択し、`scenario_scan_begin` / `scenario_scan_poll` / `scenario_scan_cancel` が利用可能な場合の任意機能です。`list` と同じ `directory`、`additional_paths`、`inn_path`、`edit_id` を指定します。`force: true` なら不変と見なされる作品も再解析します。`changed_paths` の絶対パス文字列配列は変更通知のあった実ファイルのみを強制再解析します（走査範囲は拡張しません）。`result.scenarios` は保存済みの候補（初回は空）で、必要称号は現在の宿のパーティから判定し条件の文言は返しません。以後の走査はバックグラウンドで行います。走査IDは同じプロセス内のみ有効で、新規開始は前回を中止します。走査は最大20,000実ファイル・20,000作品・50,000ディレクトリを処理し、再解析用SQLiteは利用者別キャッシュに保管します。環境変数 `CARDWIRTHRE_CATALOG_CACHE` はテスト時のDBパスを指定します。書き込み不可の場合はキャッシュを使わず動作します。

```json
{"version":1,"command":"scenario_scan_begin","directory":"C:/Scenario","inn_path":"C:/Inns/inn.json","force":false}
{"version":1,"result":{"scan_id":1,"scenarios":[],"complete":false}}
```

#### 保存済みページと差分（scenario_cache_pages）

hello で `scenario_cache_pages` を選択したクライアントは `cache_kinds` を指定できます。配列中の `poster` は一覧、`definitions` はカードと人物の定義、`terms` は作品内検索語です。一覧は常に含みます。通常の貼紙は `["poster"]`、情報屋は3種類、貼紙の作品内検索は `directory` を省き `additional_paths` に候補実ファイルだけを指定します。任意の `priority_kind` は優先する種類です。指定を省いた場合の従来の応答は変わりません。

`scan_id` と `generation` は接続内の走査を識別し、`sequence` は応答ごとに増加します。`snapshot_done: false` の間は保存済みページを読んでいるため、応答にある次の `cursor`（不透明な整数）をそのまま poll に送ります。`snapshot_done: true` になったら cursor を省いて差分を読みます。保存済みページを受け取り終えるまで差分を返しません。空のページは待機を表し、`complete: true` はすべての要求種類の検査と差分配送が終わった状態です。キャッシュの有無によらず開始後に現在のファイルとの照合を行います。旧走査のIDや順序の違うカーソルはエラーです。

`records` の各行は作品キー `path` と任意の `archive_member`、任意の `archive_revision`、不透明な `version` と `poster_version`、従来の一覧行 `poster` を含みます。定義と検索語はそれぞれ従来の単作品応答と同じ形の `definitions` と `terms` を持ちます。保存済みデータは同じ版のものだけを結合します。差分では未変更の種類は省略し、版の変化や `invalidated`（種類名の配列）で以前の情報を失効させます。欠落した種類は検索不能・未確認であり空結果ではありません。行の `errors` は個別の解析・検査エラー、`denied: true` は現在の宿が必要称号・スキンの条件を満たさないため内部情報を返さない作品です。宿・編集IDは走査開始時に一度解決し、本文をキャッシュした後で現在のパーティに対する適性・所有情報を付加します。宿や編成が変わったときは新たな走査を開始します。

ページは最大32作品および約1 MiB（UTF-8）を目安とします。巨大な行は `fragments` に `{"id":"1","index":0,"count":2,"data":"..."}` のような断片を返します。`id` ごとに `index` 順で連結した文字列が1作品の JSON 行です。最後の断片まで揃う前は検索対象にしてはいけません。`remove` は従来と同じ作品キー一覧、`processed`・`parsed`・`reused` は累計実ファイル数、`indexed`・`index_reused` は内部情報の再解析・再利用作品数、`unconfirmed` は未確認作品数、`persistent` は今回の永続保存が継続可能かを示します。応答の旧 `scenarios` と `upsert` は空配列です。内部情報の処理が一つの実ファイルで64 MiBを超えた場合は残りを未確認とし、検索結果0件とは区別します。走査が完了前に途絶えた場合はエラーです。

`start` / `preview` / `scenario_image` / `scenario_documents` / `scenario_document` / `scenario_card_definitions` / `scenario_search_terms` に選んだ行の `scenario_version`（不透明な版文字列）を任意で渡せます。現在の実ファイルの版が一致しない、または確認できなければ `scenario.source_changed` です。版付きの定義・検索語要求は `inn_path` と任意の `edit_id` で閲覧条件も再確認します。宿がない場合は必要称号のない作品だけを返します。冒険開始時は従来どおり現物・書庫版・必要称号・宿を再確認します。古い保存行を出発の許可として使いません。

環境変数 `CARDWIRTHRE_CACHE_VALIDATE_DELAY_MS` は検証用で、保存済みページ配送後の検査を最大30秒遅延させます。通常利用では設定不要です。

```json
{"version":1,"command":"scenario_scan_begin","directory":"C:/Scenario","inn_path":"C:/Inns/inn.json","cache_kinds":["poster","definitions","terms"],"priority_kind":"definitions"}
{"version":1,"result":{"scan_id":2,"generation":2,"sequence":0,"snapshot_done":true,"complete":false,"records":[],"fragments":[],"scenarios":[],"upsert":[],"remove":[],"processed":0,"parsed":0,"reused":0,"indexed":0,"index_reused":0,"unconfirmed":0,"persistent":true,"errors":[]}}
```

接続確認で `scenario_list_rows` と `scenario_cache_pages` の両方が選択された場合、通常の情報屋は `cache_kinds: ["poster","list_rows"]`、貼紙は `cache_kinds: ["poster"]` と `list_first: true` を要求できます。`priority_kind: "list_rows"` で一覧を先に読み出します。`records[].list_rows` は `cards` と `people` の配列、`partial` からなります。各行は `id`（既存の定義ID）、`kind`（skill/item/beast/person）、`name`、`level`、人物のみ `cast_id`（null可）を保持します。解説、効果、キーコード、所持称号、適性、所有状態、画像、会話検索語は含みません。閲覧条件を満たさない作品の内部行も返しません。0件の完全な配列と未取得（一覧フィールドがない状態）、部分失敗（`partial: true`）を区別します。

追加フィールドは `list_done`（保存済みページの配送終了）、`list_complete`（以前の完全なルート走査の所属情報が保存済みで、今回の保存済み全作品を読み出せ、要求された一覧の不足がない場合のみ true）、`list_missing`（保存時点で不足・読取不能な作品数）、`list_works`（閲覧可能な作品数）、`list_cards`、`list_people`（保存分の定義数）です。各件数は保存済みページ配送終了時に確定し、その後は不変です。`list_complete: true` は現物照合が成功した意味ではありません。照合結果の差分・失敗・削除・更新は従来の `records`、`remove`、`errors`、`unconfirmed` と `complete` を確認します。初回・旧DB移行・中断復帰では `list_complete: false` があり得ます。旧完全定義からの一覧生成は一度だけ保存形式を移行し、通常の再表示では `definitions`/`terms` の本文を読みません。`list_reads`、`list_migrated`、`list_parsed`、`detail_reads`、`detail_parsed` はこの走査におけるそれぞれの読出・移行・解析回数です（取得できた保存済み行の読出回数）。軽量要求のページは最大256レコード、最大バイト数と巨大レコードの断片化は従来と同じです。

選択した行の詳細・画像は `scenario_card_definitions` に `definition_id`、`scenario_version`、`inn_path` と必要な `edit_id` を指定して取得します。検索の候補を絞った追加の別接続では `additional_paths` と、必要に応じ `candidate_works: [{"path":"...","archive_member":"..."}]` を指定できます。展開済み作品では `archive_member` を省きます。`candidate_works` は `directory` と併用できず、`additional_paths` に含まれる指定された作品キーのみを索引・配送します。`cache_kinds` は必要な `definitions` または `terms` と `poster` です。別接続は一覧走査を中止しません。版が変わった場合はクライアントで現在の軽量行と照合し、古い詳細を適用しません。選択時の現物検査・必要称号確認は既存の版付き要求で行います。

### scenario_scan_poll

`scan_id` を指定します。準備済みの差分のみを受け取り、走査完了を待ちません。`upsert` は `list` と同じ作品行、`remove` は作品を特定する `path`（書庫対応時は `archive_member` も含む）です。`processed`、`parsed`、`reused` は累計実ファイル数。`errors` は個別エラーの説明です。`complete` が true のとき走査終了。権限エラー・中断で未確認の範囲を削除しません。走査中の0件は確定結果ではありません。

```json
{"version":1,"command":"scenario_scan_poll","scan_id":1}
{"version":1,"result":{"scan_id":1,"upsert":[],"remove":[],"processed":0,"parsed":0,"reused":0,"complete":false,"errors":[]}}
```

### scenario_scan_cancel

`scan_id` の走査を中止します。未知または既に終了したIDへの中止は成功します。通信の受信途中を切断する必要はありません。

```json
{"version":1,"command":"scenario_scan_cancel","scan_id":1}
{"version":1,"result":{"scan_id":1,"cancelled":true}}
```

### scenario_card_definitions

試験的機能。作品内の技能・アイテム・召喚獣を `cards`、人物定義を `people` に定義単位で返します。人物には名前、解説、レベル、所持称号を含みますが、加入できることは保証しません。検索結果は収録の証拠であり、入手できることを保証しません。書庫では一覧から得た版と収録パスを指定します。`definition_id` を指定すると、その定義のみの画像（バイト配列）を追加して返します。定義の内容が変わった場合はエラーです。画像が欠けていれば空配列です。宿を `inn_path`（任意で `edit_id`）で指定すると、各定義に編成順の `members` が付き、現在の能力に基づく `aptitude` と技能の習得時最大回数 `max_uses` を返します。算出不能・対象外は null です。所持カードと出典・定義データの両方が一致した場合のみ `owned` は true になります。照合不能な場合は null です。一部の解析が失敗した場合は `partial` が true になります。

```json
{"version":1,"command":"scenario_card_definitions","path":"C:/Scenario/Quest.wsn"}
{"version":1,"result":{"cards":[],"people":[],"partial":false}}
```

### scenario_search_terms

任意機能。作品を実行せず、作品単位の部分一致検索に使う文字列を返します。書庫内の作品には一覧の `archive_member` と `archive_revision` も指定します。カードは定義の有無を示し、入手可能性やイベントの到達可能性を保証しません。展開前の会話や称号にはネタバレが含まれます。

```json
{"version":1,"command":"scenario_search_terms","path":"C:/Scenario/Quest.wsn"}
{"version":1,"result":{"fields":{"skill":"癒身の法","keycode":"回復","coupon":"救護者","dialogue":"お帰りなさい。"},"partial":false}}
```

`fields` は `skill`、`item`、`beast`（カード名）、`keycode`、`coupon`（必要称号を含む）、`dialogue`（メッセージ・台詞・選択肢）を改行区切りで返し、空の項目は省略します。パスの欠落・不正、書庫の変更、概要の読み取り失敗はエラーです。個別リソースの解析失敗や上限超過（1作品につき対象ファイル1万件、WIDは各16 MiB、リソース読み込み合計128 MiB、検索文字列2 MiB）では取得できた範囲と `partial: true` を返します。動的な文字列や埋め込みカードなど、全ての記述の抽出は保証しません。対応するエンジンでは `relations` に判別可能な記述を `required_coupon`、`acquired_coupon`、`judged_coupon`、`possessed_coupon`、`card_keycode`、`react_keycode`、`join_cast_id`（加入命令が参照する人物ID）の分類別に追加します。種類が確定しない記述は従来の `fields` を参照します。定義と作品内の文字列は再生成可能な索引に保存され、`cached` が true の応答は変更のない索引を再利用しています。宿ごとの比較値と画像は索引に保存しません。

### scenario_image

`path`（文字列）に `list` が返したパスを渡します。`result.image` は貼紙の挿絵を構成するバイト値（0〜255）の配列です。空の挿絵は空配列を返します。ヘッダーが壊れている場合や挿絵が2 MiBを超える場合はエラーになります。通常は `list` の `has_image` が `true` のときにだけ呼び出します。ZIP 形式の WSN では UTF-8 と CP932 で収録された画像名を読み取れます。

```json
{"version":1,"command":"scenario_image","path":"Scenario\\NEXT技能使用\\Summary.wsm"}
{"version":1,"result":{"image":[]}}
```

### scenario_documents / scenario_document

`scenario_documents` は指定された作品の Summary と同じ階層の `.txt`、`.md` を列挙します。単体 WSN や一般書庫では作品内の文書だけが対象で、書庫の外にある文書は読みません。`scenario_document` は一覧の `documents` の値を `document` に渡し、UTF-8 または Windows-31J から変換した `text` を取得します。1文書は 2 MiB 以内です。ディレクトリを含む文書名は指定できません。

```json
{"version":1,"command":"scenario_documents","path":"C:/Scenario/Quest.wsn"}
{"version":1,"result":{"documents":["readme.txt"]}}
{"version":1,"command":"scenario_document","path":"C:/Scenario/Quest.wsn","document":"readme.txt"}
{"version":1,"result":{"text":"作品の説明"}}
```

一般書庫に含まれる作品については、`path` に原本の絶対パス、`archive_member` に書庫内の `/` 区切り相対 Summary または内包 WSN のパス、`archive_revision` に一覧で得た原本 SHA-256（小文字16進64桁）を指定します。不正な Summary を含む書庫でも、書庫自体の安全条件を満たす場合は、正常な別の作品を利用できます。この2項目は `scenario_image`、`preview`、`start` にも共通です。片方だけ、相対パス、対象外の書庫名、異なる内容の版を指定した要求は拒否されます。開始・再開の応答では `scenario_path`、`archive_member`、`archive_revision` に元の作品参照を返します。素材は通常どおり実行中に `scenario_material` で取得します。

```json
{"version":1,"command":"scenario_documents","path":"C:/Scenario/collection.zip","archive_member":"Quest/Summary.xml","archive_revision":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}
```

ZIP の挿絵・添付文書は必要なエントリだけを読み、内包 WSN はそのファイルだけを一時展開します。原本を読み取り専用で扱い、開始時には宣言展開量・ファイル数・パスの衝突と実際の展開量、圧縮データの整合性を検証します。中断データは原本参照と版を保存し、一時展開先には依存しません。一時領域は使用中の排他ロックで保護し、次に利用するときは異常終了で残った専用の一時領域だけを回収します。中断した版の原本が見つからない、または版が異なるときは、宿データを保持したまま再開エラーを返します。

### start

`path`（文字列）に `list` が返したパスを渡します。必要称号条件を満たさないパーティの開始は `scenario.requirements_unmet` で拒否します（中断済みの冒険の `resume` および検証用の `preview` にこの出発時の制限は適用しません）。成功するとプレイセッションが開き、最初の画面の応答を返します。Classic・NEXT・WSN のイベント実行には共通の安全制限を適用します。連続実行は 131,072 命令、作者指定の待機をまたぐ累計は 1,048,576 命令、実際の呼び出し深度は 256 段（ルートを除く）、連続場面移動は 256 回を上限とします。明示的な入力待ちで新しい処理を始め、待機 ACK や自動継続は累計命令数をリセットしません。上限超過はエラーです。これらは作品の仕様ではなく、無限実行を防ぐエンジンの制限です。素材・カード複製数・ファイル解析、および実装内部の再帰的な効果／場面復帰処理の安全制限は別に維持します。Classic・NEXT のバイナリイベント解析の作業量上限も 65,536 に揃えています（Classic は埋め込みイベント等も計上）。

WSNで未対応の命令に達すると、たとえば `unsupported WSN content Effect (効果)` や `unsupported WSN event content: Branch/Status` のように命令名を含むエラーを返します。

| 主な任意項目 | 型 | 意味 |
| --- | --- | --- |
| `inn_path` | 文字列 | 使用する宿のJSONファイル。既存の宿では保存済みの編成を使用できる |
| `classic_party_profiles_path` | 文字列 | Classicの検証用に帰宿済みの1.28～1.50の .wpt から能力値・最大生命力・身体特性・回避／抵抗／防御の補正・付帯召喚獣を読み込む。既存隊列とは名前・順序・レベルの一致が必要。宿全体の移行には使えない |
| `party_size` | 整数（1〜6） | NEXTで使用する編成人数。下の例は宿ファイルを使わずに1人で開始する |
| `member_levels` | 整数の配列 | 隊列順のレベル。1〜6人でレベルは各1〜255。保存済みの編成があれば一致させる |
| `money` | 整数（0〜9999999） | 新規の所持金。既存の宿を開く際は省略する。NEXTで指定する場合は `inn_path` が必要 |

送信

```json
{"version":1,"command":"start","path":"Scenario\\NEXT技能使用\\Summary.wsm","party_size":1}
```

応答

```json
{
  "version": 1,
  "result": {
    "background": {"height":420,"image_path":"Black.bmp","width":632,"x":0,"y":0},
    "background_layers": [{"foreground":false,"height":420,"image_path":"Black.bmp","mask":false,"width":632,"x":0,"y":0}],
    "bgm": [],
    "choices": [{"id":0,"label":"OK"}],
    "finished": false,
    "message": "「旅の手当て」で、軽傷を負った冒険者を回復できます。",
    "party_visible": true,
    "phase": "message",
    "portrait": "",
    "restrictions": {"backpack":false,"camp":false,"save":false},
    "selection_columns": 1,
    "sounds": [],
    "spans": [{"color":"white","text":"「旅の手当て」で、軽傷を負った冒険者を回復できます。"}],
    "title": "NEXT技能使用"
  }
}
```

WSNの開始要求

```json
{"version":1,"command":"start","path":"Scenario\\風待ちの塔.wsn"}
```

`phase: "message"` で `auto_advance_choice`（数値）があるときだけ、明示的に選択へフォーカスしていない状態の Enter や本文クリックを、その `id` の `choose` として扱えます。この項目は、エンジンが順送りのために合成した選択肢にだけ付きます。作者が作成した選択肢は、1件だけで表示名が `OK` でも対象外です。省略時は自動で選ばず、明示的な選択を待ちます。この項目は描画や演出の完了を表すものではないため、クライアントは処理中に入力を通さないでください。

WSN の `phase: "message"` では、`selection_columns` が `Talk/Message` と `Talk/Dialog` の選択肢の列数を表します。省略時や1未満の値は1列として扱います。配列順に左から右へ並べ、行が埋まったら次の行へ進みます。条件で表示されない選択肢がある場合は、`id` が飛ぶことがあります。選択時は表示位置から番号を作らず、応答の `id` を使います。この項目を省略するエンジンの応答にも対応できます。

検証用シナリオ「WSN 会話の列数」の開始応答から表示に必要な項目を抜粋します。「先へ」を選ぶと3列の台詞へ進みます。

```json
{"version":1,"result":{"phase":"message","message":"2列のメッセージ","selection_columns":2,
 "choices":[{"id":1,"label":"先へ"},{"id":2,"label":"やめる"},{"id":3,"label":"閉じる"}]}}
{"version":1,"command":"choose","id":1}
```

### choose

選択肢が提示されたら、選んだ要素の `choices[].id` を整数の `id` として渡します。以下は `message` の「OK」を選ぶ例です。応答はその選択の結果なので、次に描画する画面は新しい応答を見て決めます。

送信

```json
{"version":1,"command":"choose","id":0}
```

応答

```json
{
  "version": 1,
  "result": {
    "background": {"height":420,"image_path":"Black.bmp","width":632,"x":0,"y":0},
    "background_layers": [{"foreground":false,"height":420,"image_path":"Black.bmp","mask":false,"width":632,"x":0,"y":0}],
    "bgm": [],
    "cards": [
      {"description":"","id":0,"image_path":"","label":"軽傷を負う","layer":100,"scale":100,"x":191,"y":85},
      {"description":"","id":1,"image_path":"","label":"宿へ戻る","layer":100,"scale":100,"x":276,"y":85},
      {"description":"","id":2,"image_path":"","label":"技能の使用回数を回復","layer":100,"scale":100,"x":361,"y":85}
    ],
    "finished": false,
    "party_visible": true,
    "phase": "area",
    "restrictions": {"backpack":false,"camp":false,"save":false},
    "skill_members": [{"active":true,"hp":17,"level":1,"max_hp":17,"name":null,"skills":[]}],
    "sounds": [],
    "title": "NEXT技能使用"
  }
}
```

### click

`phase` が `"area"` のとき、クリックしたカードの `cards[].id` を整数の `id` として渡します。以下は「宿へ戻る」カードを押す例です。終了応答では `phase` が省略される場合があります。

送信

```json
{"version":1,"command":"click","id":1}
```

応答

```json
{
  "version": 1,
  "result": {
    "background": {"height":420,"image_path":"Black.bmp","width":632,"x":0,"y":0},
    "background_layers": [{"foreground":false,"height":420,"image_path":"Black.bmp","mask":false,"width":632,"x":0,"y":0}],
    "bgm": [],
    "finished": true,
    "party_visible": true,
    "sounds": [],
    "title": "NEXT技能使用"
  }
}
```

### 応答と画面の対応

| 応答の条件 | クライアントの動作 |
| --- | --- |
| トップレベルに `error` がある | エラーを知らせる。画面遷移の判定は成功した応答に対して行う |
| `result.finished` が `true` | 冒険が終了したので冒険中の操作を閉じる |
| `phase` が `"message"` | 本文と `choices` を表示し、選択時に `choose` を送る。色付き表示には `spans` の `text` と `color` を使う。`&L` / `&D` に対応する色は `light_gray` / `dark_gray` |
| `phase` が `"member_selection"` または `"skill_learning"` | `choices` を表示し、選択時に `choose` を送る |
| `phase` が `"area"` | `cards` に含まれるカードを表示し、操作時に `click` を送る |
| その他の `phase` | その状態に対応するUIを表示する。未実装ならユーザーに知らせる |

メニュー札に `x`・`y`・`scale` があれば、シナリオ画面の左上を原点とする座標と倍率（100が等倍）です。座標は負になることがあり、札の画面外に出る部分は切り取ります。Classic・WSN の自動配置ではこれらの項目を返しません。

会話表示の追加仕様：
- `spans` の `text` は表示・読み上げ用です。シナリオやスキンの画像文字には `glyph_image`（BMPまたはPNGのバイト配列）を任意で添えます。未対応クライアントや画像が壊れている場合は `text`（代替記号または元の記法）を表示できます。内蔵文字の代替記号はそのまま `text` に入ります。
- 画像文字に `glyph_scale: 2` があれば、画像は2倍解像度です。描画寸法は画像のピクセル寸法をこの値で割ります。省略時は1倍として扱います。大きなユーザー文字も1文字分だけ進み、絵は会話の表示範囲で切り取ります。
- 画像文字は作品の同梱画像を優先し、なければ実行ファイル横の `ClassicFont` または `CARDWIRTH_CLASSIC_FONT` で指定したフォルダーから標準ファイル名（例：`#F` → `FLY.png`、なければ `FLY.bmp`）を探します。外部素材は利用者が置くもので、この機能では配布しません。
- 選択肢の `label` には、対応するメンバ名・宿名・パーティ名・変数値を展開します。選択肢には会話の色指定を適用しません。選択肢IDは変更されません。
- 会話本文では、作品同梱の `font_*.bmp` が同じ名前用コード（例：`font_y.bmp` と `#Y`）より優先されます。選択肢では従来の名前展開を使い、画像文字を適用しません。
- Pyのステップ・フラグは `spchars` が有効なときのみ値を一段展開します。無効な値の `&` と `#` は普通の文字です。従来の `message` は互換用、表示には `spans` を優先してください。
- NEXTとPyの会話・選択肢では、同名の実ステップがなければ `$??Player1$`〜`$??Player6$` をパーティ枠の名前、`$??SelectedPlayer$` を選択中のパーティ枠番号（1〜6、該当なしは0）に展開します。欠員枠の名前は空文字です。

`id` には直前の応答に入っていた値を使います。配列中の順番や表示ラベルからIDを算出すると、非表示カードや選択肢の出入りがある場合に違う項目を選ぶ可能性があります。

エリアの `cards` は表示順です。WSN ではカード名に `spchars="true"` が指定されていれば、現在のステップとフラグの表示名を `label` に展開します。各要素の `label` と `description` はカードの名前と説明です。`image_path` が空文字列でない場合は、シナリオフォルダーからの相対パスです。Classic・NEXT の埋め込み画像は `image` にバイト値（0〜255）の配列として入り、そのカードの `image_path` は空文字列です。NEXT では外部画像・冒険者画像の指定を優先し、埋め込み画像は2 MiBまで返します。BMP の場合、`image` の先頭2要素は `66` と `77` です。外部画像や画像のないカードでは `image` を省略します。

Py (WSN) のカードに複数の画像、または明示した画像配置がある場合、メニュー札・キャスト札・所持札の応答に任意の `image_layers` 配列を返します。配列を先頭から順に重ねて描画します。各要素の `path` は原指定、`image` は画像バイトの配列（欠落時は空配列）、`position` は `default` / `top_left` / `center`、`density` は論理1ピクセル当たりの画像ピクセル数（通常は1、旧保存データでは2の場合があります）、任意の `pc_number` は1始まりの冒険者番号です。移行した冒険者の画像が展開されているレイヤーには任意の `party_portrait: true` を返します。顔画像専用の透過規則を適用し、他の素材の透過規則は変更しません。通常カードは80×110論理ピクセル、キャスト札は95×130を基準とし、既定配置は通常札左上・キャスト札中央です。各レイヤーの透過を個別に適用してください。最大16レイヤー、合計2 MiBまで。高解像度指定（scaledimage）の差分がある単一カードもこの配列を返します。各要素の任意の variants は density（2 / 4 / 8 / 16）と image（差分の画像バイト）を持ち、論理描画倍率を超えない最大の差分を選択し、復号できなければ小さい倍率へ戻ります。シナリオ内の元画像を優先し、共有素材の差分は解決済みの元画像と同じ場所からのみ読みます。基準画像を含め合計2 MiB以内に収め、差分の欠落やサイズ超過で基準画像を失わないようにします。通常は従来の単一画像を既存の `image` / `image_path` で返します。 `image_layers` がある場合はそちらを優先してください。


WSN の背景 `PCCell` は既存の `kind: "party_portrait"` とゼロ始まりの `member_slot` で返します。無効な番号は `null` です。
WSN では `expand` も返します。`false`（既定）は画像を元の大きさでセルの左上から描画し、セル外を切ります。`true` は画像をまず 74×94 の透明な領域に配置してから、指定のセル寸法へ拡大縮小します。`smoothing` はシナリオが補間を明示したときの真偽値で、省略時はクライアントの既定値を使用します。補間指定は `expand: true` の拡大縮小にだけ適用されます。`member_slot` の冒険者に画像がない場合は何も描画しません。宿内の画像パスや画像データは返しません。NEXT の同種の背景応答には `expand` と `smoothing` は追加しません。

背景の画像セルでは `mask: true` が透過色の指定です。`kind: "embedded_image"` の場合は `image_bytes`（画像ファイルのバイト列を表す整数配列）を使います。`image_path` は省略される場合があります。

`background_layers` は描画順のレイヤー、`party_visible` は冒険者カードの表示状態です。`bgm` と `sounds` はその入力に対して発生した音声指定です。ひとつの応答で受け取った音声指定は一度再生し、画面の再描画時は再生済みの指定を使い回さないようにします。

通常モードの背景と固定座標カードが途中で拡縮しないよう、冒険画面の応答と `visual_events[].scene` は必要に応じて `scene_frame_required` を真偽値で返します。未表示の札・背景セルも含む定義に、固定座標のメニューカード（NEXTでは自動配置を含む）、部分画像・マスク・前景・文字・冒険者画像・EffectBooster などの背景があれば `true` です。札の名前・位置や未表示セルの内容は追加で開示しません。`true` のときは632×420の作者座標を保つように背景と固定座標札を同じ倍率で全体表示し、通常の全面背景のみの場面は `false` のときに画面いっぱいに表示できます。描画やクリックの可否、原作モードへの切替とは独立した表示上のヒントです。

メニューカード（`cards`・`scene_cards`）と戦闘の `enemies` は描画順を整数 `layer` で返します。小さい値から描画し、同値では定義順（`id` の昇順）に重ねます。冒険者は 200 で、同値のメニューカード・敵より手前です。クリックは手前のカードを優先します。通常は 100、Classic の `mode.ini` で `[Compatibility]` の `engine` が 1.20 以下なら 300、WSN の明示的な `Property/Layer` はその指定を優先します。旧応答で省略された場合は 100 として扱えます。配列順や入力の ID は変わりません。

NEXT のメニューカードは、表示フラグが未定義でも通常どおり `cards` に含まれます。定義済みのオフは非表示のままです。この規則はカードの表示とクリック可否にだけ適用し、イベント命令が未定義フラグに書き込めるようにするものではありません。

背景変更とエリア移動では、継承したセルの後ろに新しいセルが並びます。先頭が原点にある 632×420 の名前なし画像の場合は、Classic と WSN ではマスクなし、NEXT では背景レイヤーの画像で旧セルを破棄します。この画像の表示フラグは無視し、NEXT ではマスク指定も無視します。全面カラーセルや部分画像を先頭にした場合は旧セルを保持します。

WSN では、パスで指定された音声操作を発生順に `audio` に入れます。操作がない応答では省略します。各項目は `kind`（`bgm` または `sound`）、`path`、`volume`（音量の百分率）、`loopcount`（再生回数。0 は無限）、`channel`（0 は主音声、1 は副音声）、`fadein`（ミリ秒）を持ちます。省略時の `volume / loopcount / channel / fadein` は BGM が `100 / 0 / 0 / 0`、効果音が `100 / 1 / 0 / 0` です。

```json
{
  "audio": [
    {"kind":"bgm","path":"Material/main.wav","volume":100,"loopcount":0,"channel":0,"fadein":0},
    {"kind":"bgm","path":"Material/sub.wav","volume":65,"loopcount":3,"channel":1,"fadein":240},
    {"kind":"sound","path":"Material/sub-effect.wav","volume":35,"loopcount":2,"channel":1,"fadein":80}
  ],
  "bgm": ["Material/main.wav"],
  "sounds": []
}
```

範囲外のチャンネル指定は無視します。BGM と効果音はそれぞれのチャンネルで独立して再生します。同じチャンネルに別の音声が指定されたら、先に流れている音声を置き換えます。`volume` はクライアントの音量設定に対する割合です。BGM の `path` が空なら指定チャンネルを停止し、`fadein` を停止時のフェード時間として使います。空パスの効果音は省略します。戦闘の `MusicPath continue="True"` は開始時の BGM を発行しません。戦闘用に切り替えた BGM は、戦闘終了時に同じチャンネルの元のパス・音量・再生回数へ戻します。戦闘中にイベントがそのチャンネルの BGM を明示的に変更・停止した場合は、イベントの指定が戦闘後も続きます。

パス指定の再生には、`audio` がある応答では `audio`、従来の応答では `bgm` と `sounds` を使えます。WSN の `bgm` と `sounds` には、互換用にチャンネル0のパスだけが入ります。埋め込みの効果音は従来どおり `embedded_sounds` から取得します。

WSN の `background_layers` の各セルには作者指定の数値 `layer`（省略時は 0）が入ります。メニューカード・敵カードの `layer`（通常 100）と冒険者（200）と同じ座標上の重なり順を示し、同じ番号では背景セルを先に描画します。従来の `foreground`（200 より大きい場合は true）も互換用に残します。Classic/NEXT や旧中断データでは `layer` を省略し、従来どおり `foreground` で描画します。WSN では 0 以外の全面画像は下の背景セルを消去しません。

色セルは `kind: "color"` のレイヤーです。位置・寸法に加え、`rgba`（RGBA 各成分は 0〜255）、`blend`（0 通常、2 加算、3 減算、4 乗算）、`gradient`（0 なし、1 左から右、2 上から下）を返します。グラデーションがある場合は `end_rgba` に終点の色を返します。

文字セルは `kind: "text"` のレイヤーです。位置・寸法に加え、本文の `text`、書体名の `font`、大きさの `font_size`、文字色の `rgba`、書式の `style` を返します。`style` は太字 1、斜体 2、下線 4、取り消し線 8、縁取り 16、縦書き 32 のビットの組み合わせです。縁取りがあれば `border` に `kind`（0 外側、1 内側）、`rgba`、`width` が入ります。WSN でアンチエイリアスの指定が有効なら `antialias: true` が入ります。

NEXT の文字セルの `text` は、応答時点のステップ（`$名前$`）とフラグ（`%名前%`）を展開した表示用の本文です。数値ステップは数値、ラベル付きステップとフラグは現在のラベルを返します。たとえば `$通貨\一桁$` の値が 3 なら `{"kind":"text","text":"3","x":521,"y":264,…}` になります。未定義の参照は原文を残します。

WSN の文字セルの `text` にはコモン変数（`@名前@`）、フラグ（`%名前%`）、ステップ（`$名前$`）を展開した本文が入ります。更新方法が `Variables`（省略時も同じ）または `All` の場合は応答時点の変数値を使い、`Fixed` の場合はセルの初回表示時に展開した本文を保持します。たとえばコモン変数 `info` が `Progress:[...]0/3` のとき、`@info@` を参照するセルは `{"kind":"text","text":"Progress:[...]0/3",…}` を返します。

```json
{"kind":"text","text":"ﾉ","font":"游明朝 Demibold","font_size":999,"rgba":[255,255,255,255],"style":1,"x":55,"y":-417,"width":890,"height":813,"mask":false,"foreground":false}
```

WSNの会話でシナリオ内の画像を表示する場合、`portrait` に相対パスを、`portrait_image` に画像のバイト値（0〜255）の配列を返します。画像がないときは `portrait_image` を省略します。冒険者の台詞には `speaker_slot` が入ります。Classic のエリア会話でも画像指定の末尾が `??Selected`（選択中、未選択なら選んで保持）、`??Random`（ランダム）、`??Unselected`（選択外）のときは `portrait` が空になり、話者のパーティ内の位置を 0 始まりで `speaker_slot` に返します。選択外の候補がいない場合、その台詞を飛ばします。WSN の会話で画像指定が `??Random` で終わる場合も、行動可能な冒険者を優先して話者を選びます。話者を選べたときは `portrait` が空になり、`spans` の `#I` は話者名に展開されます。

台詞コンテントで「選択中」の話者が敵や同行キャストなら、本人の称号で台詞を選び、`speaker_slot` の代わりに `speaker_enemy_id`（戦闘中の敵ID）または `speaker_companion_id`（同行キャストID）を返します。表示する顔は `battle.enemies` または `companions` の同じIDから取得できます。

WSN の会話でカードを選択しているとき、`spans` の `#c` はそのカードの名前に展開されます。

WSN の `Talk/Message` の画像指定が `??Card` で終わる場合は、選択されたカード自体の画像を `portrait_image` に、カード名を `speaker_card_name` に返します。`#i` もそのカードの名前になります。選択カードがなく、ほかに有効な話者がいない場合は会話を飛ばします。

複数の画像や位置指定を持つ WSN のメッセージでは、`portrait_layers` を返します。配列の先頭から順に合成してください。一層の要素は `path`（作者指定のパス）、`image`（画像バイト値の配列、画像がない場合は空）、`pc_number`（冒険者の顔を表示する場合は1始まりのパーティ番号、それ以外は `null`）、`position`（`default`、`top_left`、`center`）、`density`（原寸との倍率）、`base_card_type`（冒険者・選択カードなどの配置基準なら `large`、直接指定画像なら `null`）を持ちます。移行した冒険者の画像が展開されたレイヤーには任意の `party_portrait: true` を返します。画像のない要素の次に画像があっても処理を続け、会話中にランダム指定を再抽選しないでください。

選択札、冒険者、キャストの画像が複数ある場合は、元の画像の順序・位置・倍率差分を展開します。`source_path` は展開元の実画像パスで、会話中の話者・選択札は変更しません。戦闘カードの `ImagePaths override` は表示だけを差し替え、会話のキャスト画像は元のキャスト定義を参照します。`PCNumber` は取り込み済みの複数顔画像があればその層を展開します。

`portrait_layers` がある場合は `portrait_image` と `portrait` より優先し、`speaker_slot` 等は画像の再配置ではなく話者情報として扱います。通常の1枚画像の会話では従来のフィールドを返します。ただし高解像度差分があるときは1要素の portrait_layers を返します。配置基準のない静的な center はメッセージウィンドウ全体を基準とします。 各層の variants の形式・選び方はカードと同じです。背景セルは image_bytes に基準画像、任意の image_variants に同じ差分配列が入ります。scenario_image は image が基準画像で、差分があれば任意の image_variants を返します。

Classic と WSN の会話では、`message` と `spans` の `#m` および `#M` を選択中のキャラクター名に展開します。選択中のキャラクターがいないときは、その箇所が空になり、会話の表示だけでメンバが選ばれることはありません。

WSN の会話では、`%フラグ名%` と `$ステップ名$` を発話時の表示名に展開してから、`message` と `spans` を生成します。フラグの表示名が空の場合は、その箇所に文字が入りません。

WSN の `<Substitute type="Flag" from="..." to="..."/>` では、フラグの真偽値をコピーします。`from` が未定義の `??Random` なら真偽をランダムに選び、それ以外の未定義名（コピー先を含む）は無操作です。カード内変数を優先し、別作品のカードから場面の同名フラグを読み書きすることはありません。従来の会話・描画・カード表示の応答に変更後の値が反映されます。

```json
{"version":1,"result":{"title":"風待ちの塔","phase":"message","finished":false,"message":"#I、冒険者達が来ました。","spans":[{"color":"white","text":"レン、冒険者達が来ました。"}],"choices":[{"id":0,"label":"OK"}],"portrait":"","speaker_slot":0}}
```

WSN の `Talk/Message` と `Talk/Dialog` では、水平中央寄せ（`centeringx`）、垂直中央寄せ（`centeringy`）、禁則処理（`boundarycheck`）、等幅表示（`monospace`）のいずれかが有効な場合に `message_layout` を返します。本文の各行を中央寄せするかは `centering_x`、本文全体を縦に中央寄せするかは `centering_y`、折り返し時に行頭・行末の禁則を適用するかは `boundary_check` の真偽値で指定します。各項目の既定値は `false` です。オブジェクトの省略時は左上揃えで、禁則処理の指定なしとして表示します。会話ごとの指定で、選択肢の配置には影響しません。

REIWA 独自拡張として、作者は WSN の `<Talk type="Message" monospace="True">` または `<Talk type="Dialog" monospace="True">` で、その会話の本文に等幅表示を指定できます。台詞は `Talk` 内のどの `Dialog` が選ばれても同じ指定を使います。属性は大文字・小文字を区別せず、省略、空文字、`False` は無効です。それ以外の値は不正です。既存エンジン向けには通常の WSN 本文としても読めるように記述してください。Py Reboot の会話表示ではこの属性は参照されません。

指定が有効な会話では `message_layout.monospace` を `true` で返します。ほかの配置指定が無効でもオブジェクトを返し、この項目の省略は等幅表示の作者指定なしを表します。等幅表示では全角2：半角1の送り幅を想定します。書体名と実際の表示方針はクライアント側のユーザー設定に従います。指定は次の会話へ持ち越しません。

`spans` がある場合、各要素の `text` を順に表示します。エンジンが解決した名前や特殊文字（例として NEXT の `#d` は `♦`）が入るため、クライアントで再置換しません。ログにも各 `text` を連結したものを使えます。`spans` が省略された場合は `message` を使います。

等幅表示を指定した WSN の会話応答例です。各行の罫線は全角2文字分と半角4文字分の同じ桁に並びます。

```json
{"version":1,"result":{"title":"風待ちの塔","phase":"message","finished":false,"message":"漢字│\nAB12│\nｱｲｳｴ│\n　　│\n    │","spans":[{"color":"white","text":"漢字│\nAB12│\nｱｲｳｴ│\n　　│\n    │"}],"portrait":"","choices":[{"id":0,"label":"OK"}],"message_layout":{"centering_x":false,"centering_y":false,"boundary_check":false,"monospace":true}}}
```

画像付きの WSN の会話応答例です。

```json
{"version":1,"result":{"title":"風待ちの塔","phase":"message","finished":false,"message":"門番です。","choices":[{"id":0,"label":"OK"}],"portrait":"Material/奥.bmp","portrait_image":[66,77,58,0,0,0,0,0,0,0,54,0,0,0,40,0,0,0,1,0,0,0,1,0,0,0,1,0,24,0,0,0,0,0,4,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,131,68,102,0]}}
```

会話中に `click` を送った場合の例です。この例ではエラーのあとに元の選択肢から `choose` で進めます。

送信

```json
{"version":1,"command":"click","id":0}
```

応答

```json
{"error":"not in area","error_code":"adventure.not_in_area","error_args":{},"version":1}
```

### 戦闘

Classic、NEXT、対応するWSN戦闘で共通です。 `phase: "battle"` は戦闘の行動を入力できる場面です。戦闘中のイベントで別の `phase` が返ったら、その場面の `choices` などに従います。戦闘が継続中ならイベント中も `battle` が入ります。

- `battle.name` は戦闘名、`battle.enemies` は表示中の敵です。敵の `id` は配列内での位置と一致するとは限りません。通常のアクションカードの対象にできる敵は `targetable: true` です。 `reversed: true` の敵は対象外です。負傷段階 `injury` は常に `healthy`、`injured`、`heavy`、`unconscious` のいずれかです。暴露中の例は `{"id":0,"name":"番兵","injury":"injured","face_up_turns":3,"hp":12,"max_hp":16,"level":1}` です。暴露中に限り `hp` と `max_hp` が入ります。対応する画像がある場合は `image` に埋め込み画像のバイト配列が入ります。 `portrait_slot` が整数の場合は隊列の顔画像を使います。
- 表示中かつ反転していない暴露中の敵に限り、`battle.enemies[].owned_cards` から技能・道具・召喚獣の所有カードを閲覧できます。所有カードがなければ空配列、暴露されていない場合はキー自体がありません。各札には `kind`（`skill`、`item`、`beast`）、その種類内での `index`、`name`、`description` があり、回数・出典などは判明するものだけを使えます。配られた手札や選択中の行動ではなく、行動選択には使用できません。
- `skill_members` と `battle_hands`、 `battle_orders` の添字は、いずれも0始まりの隊列位置です。 `skill_members` には味方の `name`、 `hp`、 `max_hp`、 `active` が入ります。消滅した冒険者は `vanished: true` です。行動できない冒険者の手札は空です。
- `battle.enemies[]` と `skill_members[]` に状態があるとき、`status_effects` に公開用の識別子を配列で返します。省略時は空として扱います。例として、暴露されていない敵にも `{"id":0,"name":"番兵","injury":"injured","status_effects":["sleep","poison","defense_down"]}` のように状態の種類を表示できます。強度や残りターン、HP はこの配列に含めません。
  - 中毒は `poison`、麻痺と石化は排他的に `paralysis` または `petrified`。精神状態は `sleep`、`confuse`、`overheat`、`brave`、`panic` のいずれかです。
  - 呪縛・沈黙・暴露・魔法無効は `bind`、`silence`、`face_up`、`antimagic` です。行動力・回避力・抵抗力・防御力の一時的な上昇と低下は `action`、`avoidance`、`resistance`、`defense` に `_up` または `_down` を付けます。
- `battle_hands` のカードは `name` と `kind`（`action`、`skill`、`item`）を持ちます。 `action` の `id` はアクションカードの種類、技能カード・アイテムカードの `slot` は装備位置です。選択にはそのどちらでもなく、現在の手札内の位置を使います。アイテムの `remaining_uses`、技能に対応する `skill_members[member_slot].skills[slot].remaining_uses` は残り回数です。手札の技能カードには上限を取得できれば `max_uses` が付きます（例 `{"kind":"skill","slot":0,"name":"旅の手当て","target":"none","max_uses":5}`）。リサイクル可能なアイテムカードには `recycle: true` が付きます。
- `battle_orders` は各人の現在の選択です。自動選択も含まれます。未選択は `null` で、選択済みなら `hand_index` と、対象に応じて `enemy_id` または `target_member_slot` が入ります。

`set_battle_action` は `member_slot` と `hand_index` で選択を更新します。カードの `target` が `enemy` なら `enemy_id`、 `ally` なら `target_member_slot`、 `either` ならどちらか一方を渡します。 `none` の場合は対象キーを省略します。 `target` がないカードは選択できません。技能カード・アイテムカードの対象には、消滅・反転していない気絶者を指定できます。無効な対象、位置、場面ではエラーを返し、前の入力待ちが維持されます。

`start_battle_round` は現在の選択でラウンドを進めます。次の入力待ちでは `battle_round` と手札・選択を読み直します。 `can_escape: true` なら `escape_battle` を送れます。WSN では、戦闘の `RunAway`（省略時は `True`）とシナリオの `PartyEnvironment/RunAway` の両方が逃走を許可する場合に `true` になります。禁止中の要求は `battle escape is disabled` を返し、入力待ちを維持します。

```json
{"version":1,"command":"set_battle_action","member_slot":0,"hand_index":1,"enemy_id":0}
{"version":1,"command":"start_battle_round"}
{"version":1,"command":"escape_battle"}
```

#### 試験的なReboot式の自動選択（WSN）

`hello` で `experimental_auto_selection` を提示し、同機能が選択された場合のみ使用してください。戦闘進行に関わる各要求（`start`、`resume`、`click`、`choose`、`start_battle_round`、演出の応答など）に `"experimental_auto_selection":"reboot"` を追加すると、WSNの冒険者の初期行動、敵・同行者の自動行動、召喚獣の対象選択に試験的なReboot式を使います。省略または `"legacy"` はこれまでの選択方法です。Classic・NEXTには適用しません。その他の値は `invalid experimental_auto_selection` エラーです。

WSNの試験的な戦闘中、予定した回復などの対象を途中加入の自動選択に引き継ぎます。実行済みの行動もラウンド終了までは残り、取消済みの行動は除きます。これらの履歴を持つ中断データはエリアチェックポイント版9です。版8以前のデータも読み込めますが、既に実行された行動の履歴は復元できません。旧版REは版9を安全に拒否します。

```json
{"version":1,"command":"start_battle_round","experimental_auto_selection":"reboot"}
```

この項目は要求ごとに指定します。設定自体は宿に保存しませんが、決定済みの行動と対象は従来どおり中断データに保存されます。再開時に同じ設定を指定してください。手動で決めた行動を自動で変更したり、倒れた対象を別の対象に変更したりする機能ではありません。

候補の適性、1d6、対象の優先度を使い、同点の通常札は手札の先の札を優先し、交換は最後に評価します。回復予定の重複は冒険者・同行キャスト・敵ごとに別に数え、召喚獣の回復予定も分けます。混乱・激昂・勇敢・恐慌に応じた手札配布と、明示的なカード配布効果の優先にも対応します。カード単位のHold（Classic由来の札を含む）、技能／アイテム全体のHold（Pyから新たに取り込んだ冒険者・WSNキャスト）、ペナルティ札の例外（スキンのキーコードを参照）、沈黙、魔法無効、残数、主な効果の有効性を考慮します。WSNの敵のescape属性・Actions指定に従い、許可された敵だけが逃走カードを選択でき、スキン未設定の場合も標準の敵逃走を処理します。未設定または禁止の逃走は選びません。

まだ原版との完全互換ではありません。細かな特殊効果や手札再構成、途中加入時の実行済み行動を含む重複補正、以前に取り込んだ冒険者の失われたHold設定は未対応または近似です。IWAの設定では「Py式の自動選択（試験的）」から有効にでき、初期値はオフです。切り替えは次の自動選択に適用され、決定済みの手札・行動・対象は変更しません。

進行に応じて `battle_actions` に実行したカードの `card` と、 `side`（`party`、`enemy`、`companion`）・`id` を持つ `actor` が入ります。 `battle_result` は `victory` または `defeat`、 `battle_escape` は `success` または `failure` です。結果は戦闘画面以外の応答にも入ります。終端の `battle_defeat` や `game_over` が表示された時点では宿に書き込みません。物理的な全滅で保存済みのパーティがあると、終端応答に `can_accept_defeat: true` が入ります。確認後に同じ接続へ `{"version":1,"command":"accept_defeat"}` を送ると、アルバムに対象の冒険者を記録し、パーティと所持金・持ち物を失います。金庫・待機中の冒険者・手動セーブ枠には移しません。成功応答は `{"finished":true,"phase":"defeat_accepted","inn_saved":true}` です。同じ接続で開始・再開した宿だけを対象とし、他の書き込みがあれば拒否します。手動編集モードでは作業中の宿にのみ保存します。結果を受け入れず接続を閉じた場合、従来どおり宿は変わりません。

戦闘や探索中のカード使用結果（`battle_actions[]`、`item_used`、`skill_used`）では、通常の効果処理を行った `targets[]` に任意の `outcome` が入ります。`applied` は適用あり、`avoided` は回避扱い、`resisted` は抵抗（軽減されたダメージを含む）、`no_effect` はそれ以外の効果なしです。回避扱いの無効は理由を区別せず `avoided` として通知します。状態変化にはHPの増減がないことがあります。効果を適用する前に対象から外れたカードは報告されません。古いエンジンではこの値がありません。視覚効果の作者指定は、次の再生用通知に含まれます。

開始時に `visual_playback: true` を指定すると、`visual_events[]` に `{"kind":"card_effect","style":"reverse","outcome":"applied","target":{"side":"party","id":0}}` のような通知が入ります。対象の `id` はパーティなら枠番号、敵なら配置番号、同行キャストならキャストIDです。作者が指定した `reverse`（反転）、`horizontal`（横揺れ）、`vertical`（縦揺れ）のみを通知し、演出なし・未対応値・回避した場合の通知はありません。 NEXT の効果コンテントは効果モーションが0件でも実行し、対象や回避・抵抗、音声・演出の設定に従います。モーションがないこと自体でHPや状態は変化しません。状態変化がなくても、抵抗や効果なしのときに演出することがあります。開始時のオプションは中断後も引き継ぎます。以前の保存データも `resume` に `visual_playback: true` を指定すると、再開後に発生する演出を通知します。再生済みの通知は保存・再送しません。この通知にはシーンのスナップショットを含まないため、クライアントは表示中の対象札で再生します。

**カードの使用・結果を表示する通知**

`visual_playback: true` のときは、使用時と各対象への効果適用時にも次の通知を実行順に返します。カードの使用時イベントが会話を挟む場合、使用通知と結果通知が別の応答に分かれることがあります。

```json
{"kind":"card_use","battle_id":1,"actor":{"side":"party","id":0},"card":{"kind":"item","name":"傷薬"}}
{"kind":"card_result","battle_id":1,"round":2,"name":"冒険者","target":{"side":"party","id":1},"outcome":"applied","life":"heal","visual":"reverse","card_status":{"hp_segments":5,"injury":"healthy","status_effects":[]},"status_before":[]}
```

- `battle_id` は戦闘のID（探索中は `null`）。描画済みの戦闘・対象かを確認するために使います。
- `card.kind` は `action`、`item`、`skill`、`beast` のいずれかです。使用したカードの小さな画像を取得できる場合は `card.image_base64`（Base64、復号後48KiB以下、応答全体の符号化画像は512KiB以下）を返します。複数レイヤーの画像などを省略する場合があります。
- `outcome` は `applied`、`avoided`、`resisted`、`no_effect`。回避扱いの無効は `avoided` のままです。`life` は実際の生命力の増減があった場合のみ `damage`、`heal`、吸収した使用者の `absorb` のいずれかです。数値の増減は従来の `life_change` 通知（数値表示時のみ）を参照します。
- `round` は処理時点のラウンド番号（探索中は0）、`name` はその時点で表示可能な使用者・対象名です。`reason: "immune"` は属性による無効を示し、従来の `outcome` を変更しません。単に変化がない場合には付けません。
- `card_status` は各対象の効果処理直後の公開状態です。通常表示では生命力は5段階、未看破の敵ではHP・段階とも省略し、負傷区分と状態アイコンだけを返します。数値表示では公開対象に限り `hp` / `max_hp`、デバッグ表示では未看破の敵にも値を返します。`status_before` は効果直前の公開状態アイコンの配列です。吸収で使用者が実際に回復し、吸収元も表示されていた時は `source` に対象の識別子を返します。
- `card_result` の `visual` は作者指定の `reverse` / `horizontal` / `vertical` または `none`。`none` では追加の動き・光を描画せずログと公開状態だけを更新します。旧エンジンでこのフィールドがない場合も新しい演出は推測しません。作者指定の `card_effect` は引き続き別に通知します。対象が未表示・反転している場合は表示しません。直前の画面に対象がなければ後の場面を先に表示せず、通知を見送ります。
- 過去の通知は中断保存・再開・状態取得では再送しません。古いエンジンではこの2種類の通知はありません。サウンドの配列と各通知との厳密な対応付けはありません。

WSN の `Move/Card` では、非表示の対象札も含めて移動先・倍率・レイヤーを更新します。最終値は通常の `cards` / `scene_cards` または `battle.enemies` の `x`、`y`、`scale`、`layer` に反映されます。自動配置で再配置が指定された場合も作者座標を使うため、探索では `scene_frame_required: true`、戦闘では `battle.auto_arrange: false` になります。WSN の割合移動は元の Py と Reboot の挙動に従い、移動後の x から y を計算します。例：座標 (100,200) に (50%,25%) を指定すると (50,12) になります。NEXT の移動計算は変わりません。

WSN の自動整列戦闘では、敵の表示フラグが変わって表示数が増減した時点、または対象消去などで表示数が変わった次のラウンド開始時に、移動先と倍率を自動整列の値に戻します。レイヤーは維持され、`battle.auto_arrange` は `true` に戻ります。 戦闘前のエリアから引き継いだ移動記録も消去します。表示数が変わらない場合や作者が固定配置を指定した戦闘では、移動先・倍率・レイヤーを維持します。中断・再開してもこれらの状態は引き継がれます。

`visual_playback: true` の場合、WSN の表示札だけが、作者指定の退場・再登場を表す次の通知に含まれます。通知の `scene` には操作直後の表示札と描画の情報が入ります。移動時に隠れていた札の通知はなく、後から表示された場合は更新済みの座標で描きます。

```json
{"kind":"menu_cards","wsn":true,"animation":"flip","cards":[{"id":0,"from":{"x":100,"y":200,"scale":100,"layer":100},"to":{"x":50,"y":12,"scale":80,"layer":120},"speed":5}],"scene":{"scene_frame_required":true,"cards":[{"id":0,"label":"例","x":50,"y":12,"scale":80,"layer":120}]}}
```

戦闘では `kind: "wsn_enemy_cards"`、 `scene.battle.enemies` を使います。各 `id` は配置番号です。`speed` は作者の有効な速度指定（0～10、大きいほどゆっくり）または `null`（通常の設定）で、0 はアニメーションを待たずに移動先を反映します。札自体の指定よりイベント側の強制指定を優先します。中断は移動先の状態を保存し、過去の通知を再送しません。

### シナリオの待機を表示する

`start` または `resume` に `yield_waits: true` を付けると、Classic・NEXT・Py の正の待機時間で進行がいったん止まります。選択肢や次のイベントはまだ実行しません。指定のない接続では従来どおり `waits_ms` をまとめて返し、待機の前後もまとめて処理します。

```json
{"phase":"wait","finished":false,"can_save":false,"wait_id":12,"wait_ms":300}
```

背景や札は応答時点の状態です。探索中の `scene_cards` は表示専用です。クライアントが画面を表示してから `wait_ms` ミリ秒待ち、同じ接続に次を送ると続きが進みます。

```json
{"version":1,"command":"ack_wait","wait_id":12}
```

次の応答がまた `wait` なら、その新しい ID に対して同じ手順を繰り返します。ID が違う場合、またはすでに進めた ID ならエラーになり、進行しません。待機中は選択・セーブ・中断保存できません。保存せずに接続を閉じると、冒険を通常どおり破棄して宿に戻れます。既存の中断データは変更しません。NEXT の負の Wait 値は従来どおり絶対値のミリ秒です。クリック待ちや EffectBooster の待機指定はこの機能の対象外です。

### EffectBooster の静止画像

冒険を開始・再開した接続で、背景レイヤーの `image_path` が `.jptx` または `.jpy1` のときに使います。

```json
{"version":1,"command":"effect_booster_image","path":"back/map.jptx","mask":true}
```

成功時の `result` は `{"width":80,"height":16,"png":[137,80,78,71,...]}` です。`png` は PNG を構成するバイトの配列、幅と高さは生成画像のピクセル数です。描画位置と表示サイズは背景レイヤーに従ってください。`mask` の既定値は `false` です。画像は必要になった時だけ取得し、同じ冒険内ではパスとマスク指定ごとに結果を再利用できます。この命令で冒険は進まず、ファイルの作成・書き換えや画面の撮影は行いません。

日本語の JPTX と、静止画像を重ねる JPY1 に対応します（画像素材のデコード・JPTX の描画は Windows）。参照先は開始したシナリオの素材、選択したスキン・共通素材、または同梱された `ClassicTable` です。この画像取得命令自体は待機や一時描画を進めません。画像加工と演出の対応範囲は後述のとおりです。対応外の設定や復元できない素材は通常の `error` 応答となります。成功時の PNG はおよそ 2 MiB までで、入力・ピクセル・入れ子にも上限があります。

JPY1 の実使用範囲（[調査一覧](https://github.com/kintsuba/CardWirthRE/issues/101#issuecomment-7795709465)）では以下を扱います。すべての版の原作と画素単位で一致するという意味ではありません。

- 背景・部品の寸法、位置・切り抜き、色、`visible`、`transparent`、`alpha`、`paintmode=0/1/2/3/4`、`mask=1/2/3`。
- `filter=1/2/4/8/9`、`colormap=1/2/4/6/10`、`noise=1/3/5`、`noisepoint`、`flip/mirror`、`turn=1/2`。これらの加工には `effect_booster_playback: true` を指定します。乱数を含む加工は同じ入力から同じ結果を生成します。
- `loadcache/savecache=1–8`、画像・JPY1・JPTX・JPDC の参照、素材ディレクトリの指定（`dirtype=1/2/3/4/6`、WAV は `5` も）、`dirdepth`。素材は許可されたルート内に限ります。JPDCの撮影レシピはシナリオ内の素材が対象です。ローカル素材が存在しない場合は指定されたキャッシュや寸法・色を使えるときだけ補い、循環参照や不正なパスはエラーにします。
- 色チャンネル交換、スムーズ拡大、完成背景への反転・回転・切り抜きの一部は未対応です。外部BMPの書き出しも行いません。

### JPY1 の一時描画・待機

`start` / `resume` に `effect_booster_playback: true` を指定すると、対応するイベントの背景変更を JPY1 の描画順に停止・再開できます。`yield_waits` と `capture_stage` はそれぞれ独立した設定です。従来クライアントはこの指定なしで従来の挙動を維持します。

```json
{"phase":"effect_booster_playback","finished":false,"can_save":false,"effect_booster_frame_id":21,"effect_booster_wait_ms":1000,"effect_booster_wait_requires_click":false,"effect_booster_overlay":{"x":0,"y":0,"width":74,"height":94,"png_b64":"..."}}
```

既存の背景・カード状態の上に、透過 PNG を 632 × 420 の論理座標で表示します。PNG はその時点の一時描画全体です（前フレームに加算しません）。`effect_booster_clear_overlay: true` は一時描画を消します。描画と待機が終わったら以下を送ります。クリック待ちでは実際のプレイヤー入力を待ち、`effect_booster_clicked: true` も送ってください。時間待ちはクライアントで待ち、ゼロの場合は描画後にすぐ通知できます。

```json
{"version":1,"command":"ack_effect_booster_frame","effect_booster_frame_id":21}
```

ID は一回限りです。`choose` や `ack_wait` では進みません。最後の通知後に背景を確定し、後続のシナリオ処理に進みます。次に JPDC が来る場合は、この確定済み背景をキャプチャしてください。後述の `effect_booster_checkpoint` を宣言したクライアントでは、各描画・撮影の応答を待つ時点で中断・再開できます。WSN の名前付き背景セルの置換も対象とし、置換するセルだけを処理した後に新しい背景を確定します。置換対象がない場合や `ignoreeffectbooster=True` で除外される素材は再生・撮影しません。エリアに入ったときの背景にJPY1・JPDCがある場合も、背景を処理してから入場イベントに進みます。メニューカードと冒険者の表示は背景読み込み後に切り替えます。移動時は直前の背景を下地にし、冒険開始時は空の論理ゲーム領域が下地です。

`animespeed` が正なら移動先までの途中位置も、この同じ描画フレームとして順に返します。速度は 1 ステップあたりの論理座標の距離です。1–7ms の短い待機はまとめ、8ms 以上は各ステップ、負数は各表示ステップでクリックを待ちます。描画上限は背景変更あたり512フレーム、差分圧縮済みの画素データ合計24 MiB、一時描画の合計64 Miピクセル、1回の待機60秒です。前のフレームとの差分を可逆圧縮して蓄え、応答が必要になったフレームだけPNGへ変換します。時間付きの描画を含む背景変更には、別途96 Miピクセルの画像処理枠があります。素材の読み込み・入れ子・画像寸法にも別の上限があります。

シナリオ内（アーカイブを含む）の対応 WAV（モノラル／ステレオ PCM・32bit float）は、読み込み位置に音声専用フレームを返します。1音 1MiB、背景変更あたり合計 4MiB を上限とし、外部 URL や任意パスは渡しません。`dirtype=5` は選択した共通素材のWaveまたは実行ファイル脇の `ClassicAudio` に同名 WAV がある場合に限ります。欠けている素材や OGG の代替を勝手に補いません。

```json
{"phase":"effect_booster_playback","finished":false,"can_save":false,"effect_booster_frame_id":22,"effect_booster_wait_ms":0,"effect_booster_wait_requires_click":false,"effect_booster_sound":{"wav_b64":"..."}}
```

音声専用フレームに描画や消去の指定がなければ、直前の一時描画を残します。音声は同じ ID で一度だけ再生開始し、再生完了を待たずに ACK します（後続の作者指定の待機は別に処理します）。

### JPY1 の暫定合成（暗く／加算）

`effect_booster_playback: true` に加え、`start` / `resume` で `effect_booster_blend_capture: true` を指定すると、背景変更内の一時描画で `paintmode=1`（画素ごとの最小値）・`paintmode=2`（飽和加算）に対応します。背景が必要なときだけ、一度 `phase: "capture_stage"`、`capture_kind: "effect_booster_backdrop"`、`capture_mode: 1`、`capture_paths: []` を返します。元の背景とカードが置かれたゲーム領域の 632 × 420 不透明 RGBA を、既存の `ack_capture` で返してください。ダイアログや UI、前の一時描画は含めません。旧クライアントには追加のキャプチャ要求を送りません。

取得後は通常の `effect_booster_playback` と同じです。ただし、音声専用や待機のみの応答にも `effect_booster_backdrop: true` を付けます。この間だけ取得したゲーム領域を下地にし、元の画面は変えず、現在の一時描画との差分のみを不透明ピクセルで重ねます。フラグのない応答に切り替わったら下地を破棄します。音の順序・待機・クリップは維持し、完了後は通常の背景へ戻ります。下地の取得は背景変更ごとに一度だけです。下地取得だけなら JPDC の別名・エポック・保存内容は作られません。`capture_stage: true` を併用すると、背景変更前の画面を取得する JPDC と、`animation=1/2/3` の描画を挟む複数の JPDC を、同じ下地から順番に処理します。同じ JPDC ファイルを繰り返し参照しても、その都度、取得位置の画面から切り抜きます。モード 2 は、その時点の一時描画を含みます。1.30 未満のモード 1 は下地だけ、モード 3 は白を使用します。追加の画面取得通信はなく、生成画像・別名は演出完了時にまとめて反映されます。同じ名前には最後の画像を反映し、レシピ内の画像キャッシュはそれぞれの取得時点の画像を保持します。同じ背景変更に含まれる後続の JPY1 と、そこから参照される子 JPY1 も処理します。子レシピは親の一時描画とキャッシュを共有し、取得の既定モードは子レシピ内で判定します。画像の参照順ごとの取得結果を内部に保ち、演出完了後の描画や別プロセスでの再開でも、それぞれの位置に同じ画像を使います。この情報を保存する場合だけ中断データは v4 になり、旧エンジンは元の中断データを変えずに再開を拒否します。従来の v2・v3 データは読み込めます。直接指定のJPDC、静止JPY1、一時描画付きJPY1が混在する場合も、セルの順序で処理します。同じJPDCを複数の直接背景セルとして、または直接背景セルとJPY1の両方で取り込む場合、各直接セルへ別の取得画像を割り当てます。背景レイヤーの `image_path` は生成された仮のJPDC画像名となり、通常の `effect_booster_image` で取得できます。作者の元のパスと別名は最後の取得画像を指します。取得・再生の最中の中断は、後述の互換性を宣言したクライアントでのみ可能です。一時表示だけに使う、保存先を持たない拡大画像は 2048 px/辺、合計 2 Mi ピクセルまでです。素材のデコードと永続画像の上限は変更していません。
Classic の再描画命令では、フラグが変わって初めて表示される演出素材だけを処理します。すでに見えている演出は再生しません。素材が対応外の場合は従来の再描画とし、取得画像は保存しません。

### 通常レイアウトを維持する一時描画（試験的）

`hello` で `effect_booster_live_overlay` が選択された場合、クライアントは `capture_kind: "effect_booster_backdrop"` に対する `ack_capture` に `effect_booster_live_overlay: true` を指定できます。メニューカード・敵・前景のカードなど、撮影位置と表示位置の違いが問題になる場合は指定しません。撮影元と取得画像は従来どおり632×420の論理画面です。

REは背景を使う演出全体について、通常合成で、実際の描画範囲が論理画面上端から270px以内のときだけ、表示用の透過画像を別に用意します。合成方法や範囲、追加圧縮データ4 MiBの上限を満たさない場合、従来方式のままです。カードを個別に描く効果はこの試験対応に含みません。全画面の一様な演出は次項の機能で扱います。

該当プランの全フレームには `effect_booster_live_display` が入り、内容は `{"image":{"x":5,"y":8,"width":1,"height":1,"png_b64":"..."}}`、`{"clear":true}`、または前の描画を残す `{}` のいずれかです。この場合だけ下地の画像でライブ画面を置き換えず、表示用の画像を通常のゲーム画面に重ねます。通常の `effect_booster_overlay` は論理撮影用・従来表示用のまま残るため、モード2の再撮影には表示用画像を使いません。演出途中で表示方式は変わりません。

中断を保存する際は、従来フレームと表示用フレームを独立して保存します。再開時に任意機能に対応しないクライアントは従来フレームと下地を使えます。新しい表示属性のない従来のセーブも引き続き再開できます。

### 全画面の一様な暗転・閃光（試験的）

`hello` で `effect_booster_screen_overlay` が選択された場合、`start` / `resume` に `effect_booster_screen_overlay: true` と `effect_booster_playback: true` を指定できます。一時描画がすべて、論理画面全体（632×420）を覆う一様なRGBAで、通常合成（paintmode 0/3）、黒のMIN、または白のADDの場合のみ、通常の画面配置での表示を選べます。部分描画、模様、通常合成と等価でない特殊合成が1コマでも含まれる場合は、演出全体を従来の方式で処理します。

選択できる演出の全コマに `effect_booster_screen_display` があり、`{"rgba":[0,0,0,128]}` は現在のゲーム領域全体（カードを含む）への色と透明度、`{"clear":true}` は消去、`{}` は保持を表します。下部バーや会話、操作ボタンには重ねません。従来の論理描画とJPDC取得結果は変更しません。中断データには従来描画と全画面表示を保持し、旧クライアントでも従来描画で復帰できます。


### JPDC でゲーム画面の一部を使う

`start` または `resume` に `capture_stage: true` を指定すると、イベント命令による背景変更で使用する JPDC を処理します。静止 JPY1 内の JPDC も対象です。クライアントは背景変更**前**の応答を使い、ゲーム領域だけを 632 × 420 の RGBA に描画します。ダイアログ、ウィンドウ枠、他のアプリやデスクトップを含めてはいけません。

```json
{"phase":"capture_stage","finished":false,"can_save":false,"capture_id":12,"capture_mode":2,"capture_paths":["Material/1.jpdc","Material/2.jpdc"]}
```

同じ背景変更にある複数の切り抜きは、一度の応答で処理されます。`capture_mode` は使用する画面レイヤーの指定です。1 は選択表示を外した通常のゲーム画面、2 は対応している一時描画も含む画面です。一時描画を含むJPY1内での取得は、前述の順序付き描画と下地取得を併用します。3 は白一色で、RE 内で生成します。省略時は直接と JPY1 の `[init]` で 2、静止 JPY1 の名前付き部分で 1 です。1.30 未満の互換モードと明示されない限り、作者が明示した 1 は 2 として処理します。

```json
{"version":1,"command":"ack_capture","capture_id":12,"width":632,"height":420,"rgba_b64":"..."}
```

`rgba_b64` は左上から行順に並べた、事前乗算していない RGBA 4 バイトの標準 Base64 です。古い ID、不正なサイズ・形式は拒否し、シナリオを進めません。応答後の `effect_booster_epoch` が変われば、キャッシュ済みの JPDC・JPY1 と `effect_booster_aliases` の画像を作り直してください。JPDC のパスと `effect_booster_aliases` の素材は `effect_booster_image` で取得します。大文字小文字を区別しない相対パスです。画像が同名の配布素材として存在していても、一時素材を優先します。

元のシナリオや BMP ファイルには書き込みません。画面取得や一時描画を処理中、または処理が完了した会話・行動選択などの保存可能な場面では、取得済みの画像と別名を中断データに含めます。保存せずに終了すれば仮の画像は失われます。

仮の画像を含む冒険中断データは v3 以降になり、再開には `capture_stage: true` が必要です。EffectBooster の一時描画を有効にした冒険では `effect_booster_playback: true` も必要です。古いエンジンや機能を宣言しないクライアント、元のシナリオのイベント・演出データが変更された場合は再開を拒否し、中断データを上書きしません。再開時は新しいセッションとして画像キャッシュを空にして、応答の `effect_booster_aliases` から取り直してください。エリアに入ったときの初期背景でも同じ取得・再生通知を使います。

### EffectBooster の演出途中の中断・再開

`hello` に `effect_booster_checkpoint` を提示し、選択されたクライアントは `start` / `resume` にその値と `capture_stage`、`effect_booster_playback`、`effect_booster_blend_capture` をすべて `true` で指定できます。これにより、対応するイベント命令の撮影待ち・一時描画の応答で `can_save: true` のときだけ、通常の `save_adventure` / `suspend` を使用できます。一般のWait命令やシナリオの中断禁止指定は対象外です。

演出の途中から再開する場合、REは元のイベント位置、確定済み・未公開の取得画像、現在の描画画像、残りのコマ、必要な下地を保存します。取得前に中断した場合は、新しい `capture_id` で取得を求めます。再開直後の一時描画には、新しいフレームIDと、下地が必要な場合は `effect_booster_resume_backdrop_png_b64`（632×420の不透明PNG）を返します。表示用の `effect_booster_live_display` を使用しないクライアントはその画像を下地として表示し、通常の一時描画と合成してください。新たな撮影で代用しません。再開時点のコマの音声は再送せず、後続の音声だけを順に再生します。表示中だった時間待ちは再開後にそのコマの指定時間で待ち直し、クリック待ちは実際の操作を待ちます。

演出途中の中断、または同じJPDCを複数の直接セルで取り込んだ画像を含む中断データはClassic・WSNでv6、NEXTでv5です。旧エンジンはこの版を、また演出途中の中断については必要な機能を宣言しないクライアントも再開を拒否し、元の保存に書き込みません。未確定のカード消費を同時に含むWSNはv7になります。それ以外の安定した場面の保存形式は従来どおりです。

### 冒険中のキャンプ

操作待ちのエリアで利用できます。NEXTでは同じプロセスに `open_camp` と `close_camp` を送り、応答の `camp_open` に従います。キャンプ中にエリアのメニューカードの `click` を送るとエラーになります。`restrictions.camp` が `true` のときはキャンプを開けません。Classicのキャンプ表示の切り替えはクライアントが管理します。

```json
{"version":1,"command":"open_camp"}
{"version":1,"command":"adventure_inventory"}
{"version":1,"result":{"backpack":[],"pockets":[[]],"supports_skill_moves":true}}
{"version":1,"command":"close_camp"}
```

`adventure_inventory` は、現在の冒険にあるカードを、[`inn_inventory`](#inn_inventory) と同じ `backpack` と `pockets` の形式で返します。宿のファイルにはアクセスしません。ClassicとWSNでは操作待ちのエリア、NEXTではキャンプを開いているときに利用できます。いずれも `restrictions.backpack` が `true` のときは荷物袋を開くことや所有カードの荷物袋との移動を拒否します。WSNではシナリオの初期設定やイベントによってこの値が変わり、中断・再開後にも保持されます。セッションがない場合や条件を満たさない場合はエラーです。

`supports_skill_moves: true` がある場合、キャンプの技能整理には以下の要求を使えます。`index` は直近の一覧にある値で、画面の並び順ではありません。技能だけを対象とし、移動後は必ず一覧を再取得してください。`movable: false` のカードは移動できません。NEXT はキャンプ中に限り、Classic・WSN はクライアントがキャンプを管理します。旧クライアントの互換性のため `camp_skill_transfer` を省略した要求では従来の未使用回数の扱いが残ります。

```json
{"version":1,"command":"unequip_skill","member_slot":0,"skill_index":0,"camp_skill_transfer":true}
{"version":1,"command":"equip_skill","member_slot":1,"backpack_index":0,"camp_skill_transfer":true}
{"version":1,"command":"adventure_inventory"}
{"version":1,"command":"finish_skill_moves"}
```

整理中に荷物袋へ戻した技能は残り回数が0になります。別の冒険者に渡したり、荷物袋に元からある技能を装備したりしても回数は0のままです。同じ整理中に元の本人に戻したときだけ、退避していた回数を上限以内で復元します。`finish_skill_moves` は整理を閉じるときに送り、NEXT の `close_camp` でも復元情報を消します。途中の詳細表示や所有者の切り替えでは送らないでください。成功時はエリアの状態が返ります。通信に失敗した場合は取り直した一覧から操作し直し、移動要求を自動で再送しないでください。



### adventure_rename_party

冒険中のパーティ名を変更します。Classic・WSNは操作待ちのエリア、NEXTはキャンプ中のみ利用できます。パーティ名を変更した後のエリア応答が返り、`party_name` に新しい名前、`camp_open` に `true` が入ります。台詞の `#T` やWSNの `PARTYNAME()` は変更後の名前を参照します。`name` はUTF-16で18コード単位まで（空文字も指定可能）、制御文字は不可です。不正な名前は `party.name` を返し、状態を変更しません。

この操作自体では宿ファイルに書き込みません。通常の帰宿、冒険保存、中断の処理で保存されます。`party_name` は対応エンジンの冒険応答にも含まれ、旧エンジンでは省略されます。`hello` の `commands` に `adventure_rename_party` がある場合だけ変更を提供してください。

```json
{"version":1,"command":"adventure_rename_party","name":"リューンの風"}
{"version":1,"result":{"phase":"area","finished":false,"party_name":"リューンの風","camp_open":true,"cards":[]}}
```


### 冒険の保存・再開

Classic・NEXT・WSNで、現在の応答の `can_save` が `true` なら、`save_adventure` は冒険を宿に保存してプレイを続け、`suspend` は保存して接続中のセッションを閉じます。操作待ちのエリアだけでなく、対応する会話・対象選択・戦闘の選択画面からも使えます。戦闘では配られた手札、選択したカード・対象・ラウンドを保持します。

WSNでは、効果コンテント（`ignite=True`）が発火させたエリア・戦闘・対象のイベントで、会話や選択入力を待っているときも中断できます。効果の適用前後、残りの対象と除外対象、入れ子になった効果、カード使用中の状態を保持し、再開時に済んだ効果やイベントを繰り返しません。この継続情報を含む中断データはWSNのv5になります。旧エンジンでは読み込めません。

WSNの戦闘で敵・同行者の技能・アイテム、または召喚獣の使用イベント中に中断し、使用回数の消費がまだ確定していない場合は、保存版がv7になります。再開後に消費を一度だけ確定します。この版に未対応のREでは再開できません。消費確定後や、使用したカードが既に失われた場面では、その他の継続情報に応じた従来の保存版になります。

保存を禁止するシナリオ指定、宿のないセッション、完了済みの冒険、まだ復元を保証できないカードイベントや処理中の演出などでは `can_save` が `false` または省略されます。クライアントはエリアやシナリオ形式だけで判断せず、最新の応答を使用してください。中断できないときは別の場所へ巻き戻して保存せず、次の操作待ちまで進めてもらってください。

```json
{"version":1,"command":"save_adventure"}
{"version":1,"result":{"adventure_saved":true}}
{"version":1,"command":"suspend"}
{"version":1,"result":{"adventure_saved":true,"finished":true,"phase":"suspended"}}
{"version":1,"command":"resume","inn_path":"inn.json"}
```

`resume` は中断データからセッションを再構築し、続きのエリア・会話・戦闘などの状態を返します。`scenario_format` は `"Classic"`、`"NEXT"`、`"WSN"` のいずれかです。素材の基準になる `scenario_path` はClassic・NEXTでは `Summary.wsm`、WSNでは `.wsn` または `Summary.xml` の絶対パスです。NEXTのキャンプ中に保存していれば `camp_open` は `true` です。従来のNEXT・WSNの中断データも読み込めます。破損や参照先の変更で復元できない場合はエラーを返し、中断データは変更しません。

確認した中断を安全に破棄するには、確認前に同じ宿の `inn_get` で取得した `revision` を `discard_adventure` に渡します（手動編集モードでは同じ `edit_id` と作業側の `revision` を指定）。その間に中断が更新されていれば別セッションによる変更として拒否します。破棄に成功すると出発前の宿を保持し、その中断だけを取り除きます。対応エンジンは宿管理応答に `supports_revisioned_discard: true` を含めます。`revision` を省略した従来の要求も使えます。

```json
{"version":1,"command":"discard_adventure","inn_path":"inn.json","revision":"0123456789abcdef"}
```

WSNの中断・再開では、カードごとのフラグ、ステップ、コモン変数と使用回数、プレイ中のシナリオ変数を保存時点から引き継ぎます。シナリオを終了して帰宿すると、カード内変数は各定義の `initialize` に従って保存または初期化されます。


正常終了時に残っている同行キャストは、済印の登録有無にかかわらず宿の待機中冒険者になります。名前・レベル・能力・称号・顔画像・所有カードを引き継ぎ、戦闘敗北や冒険中断では登録しません。元のキャストに性別や年代の指定がない場合、推測による補完はしません。帰宿後の `inn_get` で新しい冒険者を確認できます。

### シナリオの取り込み

`inspect_scenario_import` で、ローカルのフォルダ、`Summary.wsm` / `Summary.xml`、`.wsn`、`.zip`、`.7z`、`.cab`、`.lzh`、`.lha` を検査します。Summaryファイルを指定したときは、その親フォルダが取り込み元になります。応答の `scenarios` には読み込めた全シナリオのタイトルと形式、`source_revision` には展開後の内容を照合するトークンが入ります。検査だけではシナリオ置き場は変更しません。

`import_scenario` には同じ絶対パス、確認した `source_revision`、既存のシナリオ置き場の絶対パス `destination_directory` を渡します。変更・破損・非対応形式なら失敗し、再検査が必要です。検証できたファイル一式を新しいサブフォルダにまとめて配置し、`installed_path` と各シナリオの `path` を返します。同名のフォルダや取り込み元のデータは上書きしません。WSNは展開して入れ替えず、そのままコピーします。

`hello.commands` に `import_scenario_archive` があるエンジンでは、書庫の検査応答に原本のバイト列を検証した `archive_source_revision` (SHA-256、小文字16進64桁) が追加されます。`import_scenario_archive` に `path`、`source_revision`、`archive_source_revision`、`destination_directory` を渡すと、確認した書庫を展開せずそのままコピーします。展開済みフォルダーには利用できません。検証を隔離した原本コピーに対して行い、バイト列と展開内容の両方が確認結果と一致しなければ拒否します。元のファイルと既存の配置は変更しません。同名は連番で別ファイルとして配置し、成功時に書庫自体の `installed_path` を返します。`scenarios` の各 `path` はコピーした書庫のパスであり、一般書庫には `archive_member` と `archive_revision` も含まれます。旧エンジンにはこの操作を送らず、従来の `import_scenario` を利用してください。

元データの読み出しと一時フォルダでの展開には上限があり、リンク、Windowsで衝突する名前、暗号化ZIP・7z、分割CAB・7zなどは取り込めません。ZIP・7z・CAB・LZHに入っている別のZIPなどは再帰展開しません（既存の読み込み形式であるWSNは対象）。RAR・自己解凍書庫の展開には対応していません。7zはCopy（無圧縮）・LZMA・LZMA2の単一コーダーで、ソリッド・非ソリッドに対応します。圧縮目録は展開後16MiB、復号辞書は128MiBを上限とし、暗号化や追加フィルターなどの未対応圧縮方式、外部ストリームを含む書庫はエラーにします。7zの `source_kind` は `7z` です。成功はSummaryと開始エリアが読めることを示し、全イベントの互換性を保証するものではありません。

```json
{"version":1,"command":"inspect_scenario_import","path":"C:/Incoming/scenario.zip"}
{"version":1,"command":"import_scenario","path":"C:/Incoming/scenario.zip","source_revision":"検査応答の値","destination_directory":"C:/CardWirth/Scenario"}
{"version":1,"command":"import_scenario_archive","path":"C:/Incoming/scenario.zip","source_revision":"検査応答の値","archive_source_revision":"検査応答の値","destination_directory":"C:/CardWirth/Scenario"}
```

## 宿と編成

宿のパスはすべての宿管理コマンドで文字列の `inn_path` に渡します。応答には宿名 `name`、パーティの所持金 `money`、宿の共有資金 `shared_money`（新規作成と旧セーブでは 0 SP）、隊列順の `members`、登録順の待機冒険者 `adventurers`、中断データの有無 `has_checkpoint`、保存内容に対応する文字列 `revision` が入ります。旧データでは宿や冒険者の名前が `null` の場合があります。

登録コマンドで作った冒険者には `id` と `profile` が付き、編入後も `members` に引き継がれます。IDは宿内で一意の正の64ビット符号なし整数です。登録を経ていない隊列のメンバーにも、待機に戻すとIDが付きます。その場合の `profile` は `null` です。

更新、複製、削除の際は対象の宿から最後に取得した `revision` をそのまま渡します。例中の値はその通信時点での実測値です。他の操作で宿の内容が変わっていた場合は `inn_get` で読み直してください。中断データがある場合は、冒険を再開して帰宿するか中断データを破棄すると、宿帳の新規登録と編成の変更ができます。

更新競合時の `error` は `inn was changed by another session` です。先頭に対象パスと `: ` が付く場合もあります。隊列の位置で対象を指定する操作は、読み直した情報を表示してから改めて操作してください。


### skin_list

導入済みのPyスキンを一覧表示します。エンジンの環境変数 `CARDWIRTH_SKIN_ROOT` に絶対パスでスキン格納フォルダー（直下に各スキンフォルダー、その中にSkin.xml）を指定します。dataVersion 10～12の定義・登録・称号・素材・アクションカードおよび独立したシステムエリア・状態変数を部分的に扱います。対応するスキンの定義や画面に制限があるため `support_level` は `partial` です。スキン定義ファイルを変更しません。

```json
{"version":1,"command":"skin_list"}
```
応答の `skins` は id/type/name/author/description/data_version/initial_cash/cw120_vocation_level/variables_key、registration（races/sexes/periods/natures/makings/sample_types）、messages、sounds、system_coupons を持つ配列、`errors` は読み込めない定義の id/error を持つ配列です。フォルダー未指定でもClassicの既定定義が返ります。

### inn_set_skin

宿が使用するスキンのIDを変更します。現在のスキンと同じTypeのスキンだけを指定できます。冒険中や中断中、古いrevisionを指定した場合は変更できません。元の資金・人物データは変更しません。

```json
{"version":1,"command":"inn_set_skin","inn_path":"inn.json","skin_id":"BloodWirth","revision":"取得したrevision"}
```

宿を新しく作るときは `inn_create` に任意の項目 `skin_id` を渡せます。その場合はスキンのInitialCashが既定の共有資金になります。未指定なら以前の挙動を維持します。明示した `initial_shared_money` を優先します。
選択済みの宿の `inn_get` には `skin`（selection.id/type、available、definitionまたはerror、support_level）を追加します。未指定の古い宿は従来形式・既定のMedievalFantasyです。選択情報は宿に保存され、Py形式への書き出しや取り込みでも引き継ぎます。

スキンを選択した宿で冒険者を登録するときは、profile.sex/age/aptitude/traits に定義名を送り、必要なら profile.race に種族名を指定します。スキンを選択した宿では、`inn_get.skin.parent_candidates.fathers/mothers` に待機冒険者とアルバムから条件を満たす親の候補（`reference`、`name`、`level`、`ep`、`cost`）を返します。`inn_register_adventurer` のトップレベル `father` / `mother` は省略するか、nullまたは候補のreference（`{ "kind":"adventurer", "id":1 }` / `{ "kind":"album", "index":0 }`）を指定します。親のEP・性別・年代と宿revisionを検証し、遺伝子の回転・XOR・特殊型判定と親のEP/子数更新を同一保存操作内で行います。特殊型を直接profileで指定することはできません。IWAの冒険者登録画面で父親・母親を選択できます。待機中の冒険者の年代変更・永眠については以下の `inn_grow_adventurer` を参照してください。

選択したスキンのCW120VocationLevelはカード効果の継続時間に反映します。種族のCoefficient（level/ep）を冒険者に保存します。Py形式の宿を取り込むときも、書き出すときも成長係数を引き継ぎます。スキンを選択した宿や、通常と異なる成長係数を持つ移行済みの冒険者では、正常に帰宿したときに経験点とレベル上限からレベル上昇とEPの獲得量を計算します（レベルは下がりません）。既定の旧RE宿の通常レベルアップはこの対応範囲外です。成長係数を表現できないNEXTへの書き出しは拒否します。不明な定義名を指定した場合はエラーになります。

冒険の開始時には、選択したスキンのMessagesのnumber_1_coupon / number_1_coupon_2を使います。番号称号の取得と剥奪、中断からの再開にも反映します。SkinBase/Skin.xmlがスキン格納フォルダーと同階層に存在するときはMessages/Soundsをキー単位で補い、選択スキンの明示値を優先します。Skin.xmlで定義するSystemCouponsの通常リテラル・対応可能な正規表現はWSNの称号所持分岐でのみ有効です。互換性のない正規表現は読み込みエラーとします。SkinVariables.xmlは原文を保持してPyに書き出し、スキン専用画面の実行時に現在値を読み書きします。

選択スキンのResource/Xml/ActionCardの-1〜7をIDで読み、山札数・対象・実際の効果・キーコード・使用時イベントを反映します。独自のArea/Packageと限定システム命令は `skin_system_open` で部分対応します。スキン独自のアクションカードが手札にある場合、応答にskin_action:true、descriptionと、取得できる場合は画像（skin_image_base64、256KiB以下）を追加します。通常の数値詳細も定義から取得します。

Pyから宿を取り込むときは、指定されているSkin/Type（Classic/MedievalFantasyを含む）を引き継ぎます。旧来のスキン未指定RE宿をPyへ書き出す場合だけ、Skin要素に互換用の属性 `reiwaImplicit="True"` を付けます。再取り込みでClassic/MedievalFantasyの組み合わせが維持されている場合に限り、未指定状態へ戻します。

冒険開始時に選択スキンの定義（Skin.xml、SkinBaseのSkin.xml、有効なActionCard XML）のSHA-256ハッシュ値を記録し、冒険中や再開時に照合します。実行中の変更および変更後の中断再開は `scenario.skin_changed`、スキン欠損は `scenario.skin_missing` で拒否し、冒険状態・保存データを更新しません。元の定義を戻すと続行できます。古い中断データを初めて再開するときは現在の定義を使い、その後に中断保存したときにハッシュ値を記録します。画像や音声素材の内容はハッシュ値による確認の対象外です。

WSNのSummary.xml に Type / skinname が指定されていれば、`list` で `skin_type` / `skin_name` として返します。スキンを選択した宿と作品のTypeが一致しない場合は `skin_type_matches:false` / `requirements_met:false` を返し、直接startを送っても開始できません。skinnameは参考情報であり、同じTypeの別スキンでは遊べないという意味ではありません。Typeが未指定の作品や、スキンが未指定の旧形式の宿の動作は変わりません。RebootのフォルダーごとにTypeを割り当てる機能はまだ再現していません。

### inn_grow_adventurer

スキンを選択した宿の待機中の冒険者についてのみ、`adventurers[].age_progression`（current_age、next_ageまたはnull、retiring）を返します。対応する年代称号と能力値があることが条件です。宿revisionと待機冒険者IDを指定し、次の年代へ進めます（身体能力のみ補正、種族上限・生命点係数を維持、年代称号のみ置換）。最終年代なら `confirm_retire:true` の明示確認で永眠し、カード置場に所持カードを移し、消滅予約を除きアルバムに記録します。移動できない習得技能等があれば操作全体を拒否します。冒険中・中断中・古いrevisionは拒否します。

```json
{"version":1,"command":"inn_grow_adventurer","inn_path":"inn.json","adventurer_id":1,"revision":"取得したrevision","confirm_retire":false}
```

### inspect_skin_import / import_skin

ローカルフォルダー、Skin.xml、ZIPからPyスキンを一つ導入します。`inspect_skin_import` に絶対パス `path` を送ると、`source_revision`、`skin_id`、`definition`、`source_kind` を返します。プレビューでは導入先や元ファイルを変更しません。`import_skin` は同じ `path` とプレビューの `source_revision` を受け取り、設定済み `CARDWIRTH_SKIN_ROOT` 内へ新規導入して `installed_path` を返します。他の導入先は指定できません。ZIP内に複数のSkin.xmlやスキンフォルダー以外のファイルがある場合は、展開済みの単一フォルダーを指定してください。SkinBaseは利用者が別途導入します。

導入前の一時展開と検証にはシナリオ導入と同じ上限を使います（最大8192エントリ、24階層、1ファイル128MiB、展開合計768MiB、ZIP入力512MiB）。パストラバーサル、リンク、Windowsの予約名、大文字小文字だけが異なるファイル名の衝突は拒否します。実行可能ファイルやスクリプトも拒否し、Skin.xmlとActionCardの定義を検証します。プレビュー後に内容が変更された場合や同名のスキンが既にある場合は書き込みません。既存の音源などは利用者が指定したローカル素材だけをコピーします。

### skin_background

```json
{"version":1,"command":"skin_background"}
```

スキン専用の宿画面で背景を操作したときのイベントを進めます。試験的な機能です。待機中のareaで `skin_background:true` が返った場合にのみ送ります。通常宿1・3のタイトル復帰確認、2のパーティ操作、特殊エリア -1〜-3 の帰還とカスタムエリアのBackgroundAction（ChangeArea、CallPackage、ReturnSystemArea、ReturnTitle、Close）を処理し、通常のarea/messageまたはskin_commandを返します。通常の冒険中は利用できません。システムの大型メニューカードは `large_menu:true`、debugOnlyカードは非表示です。

スキンを選択した宿で `start` を呼び出すと、YadoのID 4（04_StartScenario）があれば先に実行します。このイベントが終わっていない間は `skin_departure:true`、`can_save:false` を返します。Post/EventのStartScenarioで本編に移り、このフラグは消えます。開始前の取消（skin_system_cancel）は宿の変更を保存しません。本編前の演出や全システムイベントの完全再現は対象外です。

### skin_system_open / skin_system_close / skin_system_cancel

導入して選択したスキン専用の宿画面を開きます。試験的な機能です。`skin_system_open` に `inn_path` と任意の `area_id`（既定1）を渡します。中断データがある宿や、その宿で冒険中の場合は開けません。Resource/Xml/Yado、Area、Packageは選択したスキンを優先し、なければSkinBaseから読み込みます。通常のシナリオの素材や変数は参照しません。応答はWSNのarea/messageなどと同じ形式で、`skin_system:true` と `system_area_id` が含まれます。`click` / `choose` でイベントやエリア移動を進めます。`skin_system_close` が完了したイベントの宿のデータとVariablesKey別SkinVariablesを保存してセッションを終了します。`skin_system_cancel` は変更を反映せずに終了します。通常の冒険のように中断したり戦闘を始めたりすることはできません。

`Post type="Event"` とシステムMenuCardの `command/arg` は、許可されたクライアント操作のみ `skin_command: {command, arg}` として返します。REは任意のクライアントメソッドを呼び出しません。クライアントは `skin_system_close` 後に対応する画面操作を行います。通常のシナリオからはクライアント操作を要求できません。未対応のクライアント操作は実行しません。IWAでは通常宿から「スキンの宿画面」を開き、応答の `skin_command` に応じ、既存の画面を開きます（宿帳、パーティ編成、荷物袋、カード置場、アルバム、保存枠、貼紙など）。未対応の操作は通知して通常宿へ戻ります。

`inn_get.skin.system_variables` に現在値（`key`、`values.flags/steps/variants`）を表示します。キーのないスキンは変数を持ちません。同じキーのスキンは宿内で状態を共有し、異なるキーの定義とは分けます。未知のキーや未定義データも保持し、Py形式への出力には同じSkinVariables.xmlを使います。

### inn_create

未使用のパスに宿を作ります。`name` は空白を除いて1文字以上の文字列です。
`initial_shared_money` は新規作成時だけ指定できる任意項目です。0以上 `max_money` 以下の整数を渡すと、宿側の共有資金をその額で始めます。省略時は従来どおり0です。IWAで新しい宿を作る場合は4000 SPを指定します。既存の宿に加算されることはありません。

送信

```json
{"version":1,"command":"inn_create","inn_path":"inn.json","name":"風待ち亭"}
```

応答

```json
{
  "version": 1,
  "result": {
    "adventurers": [],
    "has_checkpoint": false,
    "members": [],
    "money": 0,
    "shared_money": 0,
    "name": "風待ち亭",
    "revision": "d27e8719e9cbb536"
  }
}
```

### inn_preflight

現在のエンジンで既存の宿を読み込めるか、保存データを変更せずに確認します。初めて宿を開くときやエンジンを差し替えた直後、編集セッションを始める前に使います。`inn_path` は必須です。`edit_id` を指定すると確定済みの宿と編集中の宿を読み込み、編集中の状態を確認します。任意の `revision` には、現在の宿のリビジョンとして想定する値を指定します（edit_idを指定したときは編集中の宿の値です）。`slot` (1〜100) を指定すると確定済みの宿のその手動保存枠も確認します。

```json
{"version":1,"command":"inn_preflight","inn_path":"inn.json"}
```

実際の応答例

```json
{"result":{"checkpoint":null,"compatible":true,"editing":false,"inn_format":"reiwa-cardwirth-inn","max_read_version":15,"revision":"e0ba20ca38ccb194","save_version":7},"version":1}
```

成功時の `result` には `compatible:true`、`inn_format`、`save_version`（宿の版）、`max_read_version`、`revision`、`checkpoint`（なしならnull、あればformat/version）、`editing`、slot指定時は `snapshot`（slot/save_version）が含まれます。未知の宿形式や中断データのバージョン、破損データ、存在しない宿・編集中の宿・保存枠、revisionの不一致にはerrorを返します。保存、スキンの読み込み、シナリオの開始や移行は行いません。保存データの構造とバージョンを読み取れるかどうかを確認するものであり、シナリオ変更後の冒険の再開、別の旧エンジンでの書き込み互換性、競合が起きないことまでは保証しません。

IWAの起動中はエンジンを差し替えません。帰宿するか冒険を中断し、編集中の変更があれば確定するか破棄して、IWAを終了してください。その後エンジンを選び直して起動します。新しい接続では宿を読み込めるか事前に確認し、宿の状態を読み直します。保存に成功したかどうか分からない要求は自動で再送しません。

### inn_get

`inn_path` の宿を読み込みます。宿一覧や編成画面の初期表示、更新の競合後の読み直しに使えます。`supports_dismiss_adventurer` が `true` の場合、待機に戻す操作が使えます。

送信

```json
{"version":1,"command":"inn_get","inn_path":"inn.json"}
```

応答

```json
{
  "version": 1,
  "result": {
    "adventurers": [],
    "has_checkpoint": false,
    "members": [],
    "money": 0,
    "shared_money": 0,
    "name": "風待ち亭",
    "supports_dismiss_adventurer": true,
    "revision": "d27e8719e9cbb536"
  }
}
```

### inn_add_member

`name` と `revision` を渡し、冒険者をレベル1で隊列の末尾に登録します。隊列は最大6人です。

送信

```json
{"version":1,"command":"inn_add_member","inn_path":"inn.json","name":"ニナ","revision":"d27e8719e9cbb536"}
```

応答

```json
{
  "version": 1,
  "result": {
    "adventurers": [],
    "has_checkpoint": false,
    "members": [{"level":1,"name":"ニナ"}],
    "money": 0,
    "shared_money": 0,
    "name": "風待ち亭",
    "revision": "5c7ff9dfc988b7f7"
  }
}
```

続けてもう1人を追加します。直前の応答から `revision` を引き継ぎます。

送信

```json
{"version":1,"command":"inn_add_member","inn_path":"inn.json","name":"ユイ","revision":"5c7ff9dfc988b7f7"}
```

応答

```json
{
  "version": 1,
  "result": {
    "adventurers": [],
    "has_checkpoint": false,
    "members": [
      {"level":1,"name":"ニナ"},
      {"level":1,"name":"ユイ"}
    ],
    "money": 0,
    "shared_money": 0,
    "name": "風待ち亭",
    "revision": "7b0b55ea29251e02"
  }
}
```

### inn_register_adventurer

`name`、`revision` と以下の `profile` を渡し、冒険者を宿帳に登録します。同名で登録した冒険者は、それぞれ別のIDで扱います。

| 項目 | 値 |
| --- | --- |
| `sex` | `男性`、`女性` |
| `age` | `子供`、`若者`、`大人`、`老人` |
| `aptitude` | `標準型`、`万能型`、`勇将型`、`豪傑型`、`知将型`、`策士型` |
| `traits` | 下記の対から各1つまで選んだ文字列の配列。すべて未選択なら `[]` |
| `portrait` | クライアントが扱う顔画像の参照文字列、または `null`。省略時は `null` |

特性の対は以下のとおりです。

| 特性 | 特性 | 特性 |
| --- | --- | --- |
| 秀麗／醜悪 | 冷静沈着／猪突猛進 | 好奇心旺盛／無頓着 |
| 高貴の出／下賎の出 | 貪欲／無欲 | 過激／穏健 |
| 都会育ち／田舎育ち | 献身的／利己的 | 楽観的／悲観的 |
| 裕福／貧乏 | 秩序派／混沌派 | 勤勉／遊び人 |
| 厚き信仰／不心得者 | 進取派／保守派 | 陽気／内気 |
| 誠実／不実 | 神経質／鈍感 | 派手／地味 |
| 高慢／謙虚 | 武骨／繊細 | お人好し／ひねくれ者 |
| 上品／粗野 | 硬派／軟派 | 名誉こそ命／愛に生きる |

名前が空白だけの場合、プロフィールに不明な値、同じ対の重複、空白だけの画像参照がある場合はエラーです。登録時に選択内容から能力値と称号を設定します。確定した素質と特性（3列）から初期解説を生成します。解説のない旧登録データにも同じ形式で初期値を表示します。移行済みや編集済みの解説は空文字でも優先します。初期レベルは子供と若者が1、大人と老人が2です。

以下の例は、後述の `inn_reorder` の実行後に続けて送信できます。

送信

```json
{"version":1,"command":"inn_register_adventurer","inn_path":"inn.json","name":"レン","revision":"64028987824b440c","profile":{"sex":"男性","age":"若者","aptitude":"勇将型","traits":["秀麗","都会育ち"],"portrait":null}}
```

応答

```json
{
  "version": 1,
  "result": {
    "adventurers": [
      {
        "id": 1,
        "name": "レン",
        "level": 1,
        "description": "　　　　　　　　勇将型\n\n秀麗　　　　　都会育ち",
        "profile": {"sex":"男性","age":"若者","aptitude":"勇将型","traits":["秀麗","都会育ち"],"portrait":null}
      }
    ],
    "has_checkpoint": false,
    "members": [{"level":1,"name":"ユイ"},{"level":1,"name":"ニナ"}],
    "money": 0,
    "shared_money": 0,
    "name": "風待ち亭",
    "revision": "bcd16cd087d9775d"
  }
}
```

### inn_set_description

宿の待機中の冒険者は `adventurer_id`、現在のパーティのメンバーは0始まりの `member_slot` で指定します。どちらか一方が必要です。`description` は改行を含められる文字列で、空文字で消去できます。改行は LF に統一します。称号や能力値は変更しません。

```json
{"version":1,"command":"inn_set_description","inn_path":"inn.json","adventurer_id":1,"description":"北の街の出身。\n旅の剣士。","revision":"bcd16cd087d9775d"}
```

応答は `inn_get` と同じです。対応する宿管理応答は `supports_set_description: true` を返します。解説は `members` と `adventurers` の `description` および人物詳細の `details.description` で取得できます。手動編集中は `edit_id` を指定します。対象の不一致、不正な型、古い revision、冒険中・中断中はエラーです。

### inn_coupon_list

ユーティリティまたはデバッグモード中のクライアントから、編集用の称号一覧を要求します。`utility_mode: true`、`revision` が必要です。宿の待機中の冒険者は `adventurer_id`、現在のパーティは 0 始まりの `member_slot` のいずれか一つを指定します。手動編集中は `edit_id` を指定します。冒険中・中断中、対象不一致、古い revision、モード指定なしはエラーです。通常の人物詳細にはこの一覧を返しません。

```json
{"version":1,"command":"inn_coupon_list","inn_path":"inn.json","member_slot":0,"revision":"bcd16cd087d9775d","utility_mode":true}
{"version":1,"result":{"name":"冒険者","revision":"bcd16cd087d9775d","coupons":[{"name":"街道の案内人","value":3,"hidden":false,"count":1},{"name":"＿口調：丁寧","value":0,"hidden":true,"count":1}]}}
```

応答の `coupons` は編集可能な称号を保存順で返します。隠し称号にも普通のシナリオ用のものが含まれます。同名の重複はエンジンの既存保存形式で得点を共有するため一項目にまとめて `count` に件数を返します。システム称号（全角/半角＠）、時限称号（全角/半角：・；）、隊列番号、死亡・消滅予約、性別・年代・素質・特性、スキンの登録定義とシステム称号は編集一覧から除きます。

### inn_edit_coupon

`inn_coupon_list` と同じ対象、revision、`utility_mode: true` が必要です。`coupon_action` は `add`、`set`、`delete`。`coupon_name` に名称を指定し、追加・得点変更には整数 `coupon_value`（-9999〜9999）を指定します。新規追加は同名が未登録の場合のみ、得点変更・削除は同名が登録されている場合のみです。空白だけ、制御文字、256 UTF-8 バイト超の名前、保護称号は認めません。追加は末尾、得点変更は元の順序を保持し、削除は同名の全件を削除します。レベル、EP、能力値、所持カードはこの操作では変更しません。次回の通常成長計算は更新された称号得点を使用します。

```json
{"version":1,"command":"inn_edit_coupon","inn_path":"inn.json","member_slot":0,"revision":"bcd16cd087d9775d","utility_mode":true,"coupon_action":"add","coupon_name":"街道の案内人","coupon_value":3}
{"version":1,"command":"inn_edit_coupon","inn_path":"inn.json","adventurer_id":1,"revision":"bcd16cd087d9775d","utility_mode":true,"coupon_action":"set","coupon_name":"街道の案内人","coupon_value":2}
{"version":1,"command":"inn_edit_coupon","inn_path":"inn.json","adventurer_id":1,"revision":"bcd16cd087d9775d","utility_mode":true,"coupon_action":"delete","coupon_name":"街道の案内人"}
```

応答は `inn_get` と同じです。対応する宿管理応答は `supports_coupon_editor: true` を返します。クライアントはモードと確認時の対象・revision を再検証して変更を実行してください。通常の数値表示では許可されません。失敗時は宿データを変更しません。

### inn_enlist_adventurer

`adventurers` の対象の `id` を `adventurer_id` に指定し、`revision` を添えて渡します。冒険者は待機リストから隊列の末尾に移ります。隊列が6人の場合や対象が待機していない場合はエラーです。

送信

```json
{"version":1,"command":"inn_enlist_adventurer","inn_path":"inn.json","adventurer_id":1,"revision":"bcd16cd087d9775d"}
```

応答

```json
{
  "version": 1,
  "result": {
    "adventurers": [],
    "has_checkpoint": false,
    "members": [
      {"level":1,"name":"ユイ"},
      {"level":1,"name":"ニナ"},
      {
        "id": 1,
        "name": "レン",
        "level": 1,
        "profile": {"sex":"男性","age":"若者","aptitude":"勇将型","traits":["秀麗","都会育ち"],"portrait":null}
      }
    ],
    "money": 0,
    "shared_money": 0,
    "name": "風待ち亭",
    "revision": "b99f820341f27579"
  }
}
```

### inn_dismiss_adventurer

現在の隊列位置を0始まりの `member_slot` で指定し、`revision` を添えて渡します。対象の冒険者は所有カード、レベル、クーポンを持ったまま待機リストに戻ります。待機リストは登録ID順です。宿帳登録を経由せず作成した冒険者にはIDが付き、`profile` は `null` になります。空の隊列、範囲外の位置、中断中の冒険、更新済みのリビジョンはエラーになります。

送信

```json
{"version":1,"command":"inn_dismiss_adventurer","inn_path":"inn.json","member_slot":0,"revision":"5c7ff9dfc988b7f7"}
```

応答は `inn_get` と同じ形式です。この操作に対応したエンジンは宿の管理情報に `supports_dismiss_adventurer: true` を含めます。

```json
{
  "version": 1,
  "result": {
    "adventurers": [{"id":1,"name":"ニナ","level":1,"profile":null}],
    "members": [],
    "has_checkpoint": false,
    "supports_dismiss_adventurer": true,
    "money": 0,
    "shared_money": 0,
    "name": "風待ち亭",
    "revision": "ec05b050dfb68cbd"
  }
}
```

### inn_reorder

`order` と `revision` を渡します。`order` には変更前の隊列位置を0始まりで、全員分ちょうど1回ずつ並べます。

送信

```json
{"version":1,"command":"inn_reorder","inn_path":"inn.json","order":[1,0],"revision":"7b0b55ea29251e02"}
```

応答

```json
{
  "version": 1,
  "result": {
    "adventurers": [],
    "has_checkpoint": false,
    "members": [
      {"level":1,"name":"ユイ"},
      {"level":1,"name":"ニナ"}
    ],
    "money": 0,
    "shared_money": 0,
    "name": "風待ち亭",
    "revision": "64028987824b440c"
  }
}
```

### inn_duplicate

元の宿の `inn_path` と `revision` に加え、複製先の未使用のパス `destination` と、複製先で使う宿名 `name` を渡します。中断データがあれば一緒に複製します。応答は複製先のものです。

送信

```json
{"version":1,"command":"inn_duplicate","inn_path":"inn.json","destination":"copy.json","name":"風待ち亭の控え","revision":"64028987824b440c"}
```

応答

```json
{
  "version": 1,
  "result": {
    "adventurers": [],
    "has_checkpoint": false,
    "members": [
      {"level":1,"name":"ユイ"},
      {"level":1,"name":"ニナ"}
    ],
    "money": 0,
    "shared_money": 0,
    "name": "風待ち亭の控え",
    "revision": "303653db5ad62b90"
  }
}
```

### inn_delete

削除する宿の `inn_path` と `revision` を渡します。`supports_snapshot_delete: true` の宿では、手動セーブも削除する場合に `inn_snapshot_list` の全使用枠を枠番号から `snapshot_revision` へのオブジェクト `snapshot_revisions` として渡します（空なら `{}`）。省略時は従来どおり宿本体だけを削除します。枠の増減・更新、読み取り不能、宿の更新があれば削除前に拒否します。破損していても版を取得できる枠は削除対象です。成功応答には削除前の宿情報が入ります。

送信

```json
{"version":1,"command":"inn_delete","inn_path":"copy.json","revision":"303653db5ad62b90","snapshot_revisions":{}}
```

応答

```json
{
  "version": 1,
  "result": {
    "adventurers": [],
    "has_checkpoint": false,
    "members": [
      {"level":1,"name":"ユイ"},
      {"level":1,"name":"ニナ"}
    ],
    "money": 0,
    "shared_money": 0,
    "name": "風待ち亭の控え",
    "revision": "303653db5ad62b90"
  }
}
```

### inn_park_party

### inn_switch_party

`inn_get` と編成操作の応答に `waiting_parties` があれば切り替えに対応しています。各要素は `{"name":null,"money":500,"members":["ナナ","キイ"]}` の形式で、名前のないメンバーは null です。待機中の組がなければ空配列です。

```json
{"version":1,"command":"inn_park_party","inn_path":"inn.json","revision":"5c7ff9dfc988b7f7"}
{"version":1,"command":"inn_switch_party","inn_path":"inn.json","revision":"0123456789abcdef","party_index":0}
```

前者は現在の組を待機させ、未編成に戻します。後者は直前の応答の待機一覧から0始まりの位置で選びます。どちらも現在の組は隊列・名前・所持金・荷物袋ごと一覧末尾に移り、共有資金の振り分けは行いません。応答は inn_get と同じです。手動編集中は edit_id を付けます。冒険中・中断中・古い revision・空の組の待機・不正な位置・未編成のまま資金や荷物が残る状態での切り替えはエラーです。

### inn_dissolve_party

パーティを解散し、全員を一度の更新で宿帳の待機リストに戻します。登録済みの冒険者はID・プロフィール・持ち札を保持し、未登録の冒険者には新しいIDを割り当てます。パーティ所持金は宿の共有資金へ戻し、上限を超える分だけ切り捨てます。荷物袋のカードは順序と残数を保って宿のカード置場の末尾に移し、パーティ名を解除します。最後の1人を待機に戻すときも同様です。

```json
{"version":1,"command":"inn_dissolve_party","inn_path":"inn.json","revision":"5c7ff9dfc988b7f7"}
```

成功時は更新後の `inn_get` と同じ形式です。対応エンジンの宿管理応答には `supports_dissolve_party: true` が含まれます。編成が空、古いリビジョン、中断データがある、または同じ接続でその宿を使って冒険中の場合は更新しません。

### 宿のアルバム

対応エンジンの宿管理応答には `supports_inn_album: true` が含まれます。元データに能力値がある記録には、任意の `aptitudes`（`physical` 6項目・`mental` 5項目・`enhance` 3項目）が含まれます。順序はPyのAbilityと同じで、能力値がない旧記録にはこの項目を返しません。

```json
{"version":1,"command":"inn_album","inn_path":"inn.json"}
```

読み取り専用で、`entries`（保存順）と宿の `revision` を返します。
各記録は `name`、`level`、`coupons`（名前から点数への写像）、任意の `profile`（宿管理と同じ顔・性別・年代・素質・特徴）を含みます。移行元の記録があれば `source_profile` に顔画像のバイト配列の一覧 `portraits`、解説 `description`、元の称号と点数の組の一覧 `original_coupons` が入ります。空の項目は省略します。手札や荷物は含みません。`edit_id` を指定すると作業中の宿を読みます。

冒険を終えて宿の進行を保存するとき、取り消されていない恒久的な対象消去を宿からの削除と同じ保存で記録します。`＿消滅予約` のある冒険者、単なる戦闘不能、取り消された消去、冒険の中断・破棄、現役から待機への移動は記録しません。全滅を明示的に受け入れたときも記録します。加齢による永眠は対象外です。

### export_py_inn

保存済みの宿を試験的にPy-Reboot形式（dataVersion 1）で新しいフォルダーに書き出します。inn_get の revision と既存の親フォルダーを指定します。元の宿と手動セーブは変更しません。

```json
{"version":1,"command":"export_py_inn","inn_path":"C:/REIWA/Inn/a.json","revision":"…","destination_path":"C:/Transfer/風の宿","include_managed_portraits":true}
{"version":1,"result":{"format":"CardWirthPy","adventurers":2,"cards":0,"files":6}}
```

adventurers は全パーティと待機中の合計、cards は所有カード・荷物袋・カード置場の合計、files は画像を含む出力数です。宿名、資金、済印、ゴシップ、対応する保存変数、アルバム、冒険者、パーティとXML形式のカードが対象です。アルバムの身体・精神・修正能力は元データにある場合だけPyのAbilityに出力し、既に欠落した値は補いません。Pyのアルバムにある小数の精神能力値は丸めずに保持します。手動セーブは含みません。カードの並び順やREIWAの内部IDは保持しません。任意の include_managed_portraits は既定 false。true のとき、IWAが管理フォルダーに取り込んだ、内容のハッシュで識別される顔画像を出力先にコピーします。管理フォルダーはエンジン起動時の環境変数 `CARDWIRTH_MANAGED_PORTRAITS` が絶対パスならその場所、未指定または相対パスなら宿フォルダーの隣の `Portraits` です。外部の任意パスや付属素材の参照は解決しません。冒険中、更新競合、既存の出力先、未対応・欠落した顔画像、取り込み時の保留データ、変換できないカード、カード固有の保存変数、再読込時の警告や不一致などはエラーです。inn.export_portrait、inn.export_card、inn.export_archive、inn.export_destination はそれぞれ顔画像、カード、保留データ、出力先のエラーです。

Classic・NEXTの技能カード、アイテムカード、召喚獣カードも、対応する効果をPyのXMLに変換します。所有カード、荷物袋、カード置場が対象です。アイテムは宿で記録した残り回数を優先し、技能は保存データ内の回数を出力します。Classicの宿から取り込んだ技能は荷物袋にも置けます。通常の習得技能は所有先を変更できます。NEXTのバックパック対応の値が0の技能（定義末尾0）は実機比較が済むまで従来の固定制限を維持します。

絵柄、キーコード、使用時の能力値・対象・効果・持続時間、付帯召喚、召喚するカードを変換します。ファイル名だけの効果音はスキン側での解決に任せ、NEXTに内蔵されたWAV・OggはMaterialに保存します。カード内イベント、フォルダーを含む効果音の参照、未対応の形式や効果を検出すると宿全体の出力を中止します。カード名が判明しているバイナリカードの変換エラーでは、`inn.export_card` の `error_args.name` に名前を返します。

### inspect_next_transfer_inn と export_next_transfer_inn

保存済みで冒険中ではない宿から、CardWirthNext 1.60の宿選択画面で読み込めるClassic移行用フォルダーを作ります。出力はNEXT独自形式ではありません。作成した宿フォルダーをNEXTの `Yado` にコピーして開くと、NEXT本体が変換します。出力先は未作成で、末尾のフォルダー名は宿と同じ名前にしてください。元の宿や既存フォルダーは上書きしません。

```json
{"version":1,"command":"inspect_next_transfer_inn","inn_path":"C:/REIWA/Inn/a.json","revision":"…","destination_path":"C:/Transfer/風の宿"}
{"version":1,"command":"export_next_transfer_inn","inn_path":"C:/REIWA/Inn/a.json","revision":"…","destination_path":"C:/Transfer/風の宿"}
```

成功時は `format: "ClassicTransfer"`、`target: "CardWirthNext"`、Classicの `version: 10`、`files`（出力ファイル数）、`omissions`（引き継げないと確認したPy固有データの一覧。なければ空配列）を返します。対象は、移行元の冒険者情報を持つカードなしの宿です。パーティ・待機中の冒険者・アルバム、単一の埋め込み非圧縮24ビットBMP顔画像、資金、ゴシップ、済印を扱います。

`inspect_next_transfer_inn` は同じ宿リビジョン・出力先名で確認し、出力先には書き込みません。旧エンジンはこのコマンドを受理しないため、失敗時に書き出しコマンドへ切り替えないでください。旧クライアント用の `preview_only: true` は引き続き現行エンジンで受理しますが、新規クライアントは使わないでください。`omissions` は `kind`（`py_saved_variables` / `py_archived_variables` / `py_party_records`）、`count`（記録の件数）、`detail`（表示名）を含みます。書き出し時は、除外項目が空でない場合のみ確認後に `allow_py_omissions: true` を指定してください。`allow_py_omissions` の省略時は `false` です。カード・種類を特定できない保留記録・小数のアルバム精神能力値など、Classic形式への変換で差異が出る記録があれば、同意ありでも出力しません。元データの変更はありません。出力制限に当たる場合は `inn.next_transfer_blocked` と `error_args.name` の理由を返します。

### inspect_inn_import と import_inn

冒険中のパーティを検出した場合は、事前確認・取り込みともに `error_code: "inn.import_in_progress"` を返します。元のエンジンで全パーティを帰宿させて保存するよう案内してください。

```json
{"version":1,"error":"元のエンジンで冒険を終えて保存してください。","error_code":"inn.import_in_progress","error_args":{}}
```

Py-Reboot（Environment.xml の dataVersion が1）、Classic（Environment.wyd の DATAVERSION_10・11）、NEXT（DATAVERSION_13）の宿フォルダーを事前確認します。Classic対応は検証用データで確認した試験機能です。NEXTは1.60-15で確認した待機冒険者・パーティ・共有資金・所有カード・荷物袋・カード置場・済印・ゴシップ・アルバムに試験対応します。アルバムは顔画像・説明・称号・保存された能力値も引き継ぎます。未対応の記録がある宿は拒否します。元の宿と出力先には書き込みません。

```json
{"version":1,"command":"inspect_inn_import","source_path":"C:/Py/Yado/風の宿"}
{"version":1,"result":{"format":"CardWirthPy","version":1,"name":"風の宿","revision":"…","adventurers":4,"parties":1,"album":1,"cards":9,"skipped_cards":1,"warnings":[{"target":"SkillCard/例.xml 例","reason":"カードを除外します。…"}]}}
```

Classicの場合、format は Classic、version は10または11です。NEXTの場合は format が NEXT、version が13です。adventurers は待機と全パーティを合わせた人数、cards は取り込めるカード枚数です。NEXTの個人用バックパックは所属パーティの共有荷物袋の末尾に冒険者順で統合します。待機中の冒険者の分は宿のカード置場に移し、同じ kind で target に冒険者名と「（待機中）」を、reason に枚数と移動先を表示します。例として warnings に `{"kind":"merge_personal_backpack","target":"東の一行","reason":"個人用バックパックのカード1枚を、このパーティの共有荷物袋に移します。"}` が入ります。統合分は cards に含め、skipped_cards には含めません。warnings の全項目を提示し、警告がある場合は利用者が同意したときだけ allow_partial を true にします。出力先は元の宿の外にある既存フォルダー内の新しい .json ファイルです。

```json
{"version":1,"command":"import_inn","source_path":"C:/Py/Yado/風の宿","inn_path":"C:/Inns/new.json","revision":"…","allow_partial":true}
```

応答は inn_get と同じです。移行した冒険者の members と adventurers には任意の description（解説）と portrait_image（先頭の顔画像のバイト配列）があります。除外したカードなどの元XML、Classicの除外した個別ファイルのデータと残数は import_archive に保存します。元の素材すべてを再現するバックアップではありません。

Classicでは全組の .wpl と .wpt を確認します。冒険中のフラグ、区切りを判別できない所有カード、必要なファイルの欠落はエラーです。Classicの宿名はフォルダー名から取得します。Classic 1.20の宿は未対応です。

冒険中の .wsl、未知の版、破損した宿、重複所属、リンク、確認後の読み込み対象の変更、同意不足、出力先の重複はエラーです。XMLとMaterialの合計上限は128 MiB、5万ファイルです。Yado.dbの並び順には依存せず、各組の隊列はParty.xmlの順、宿や荷物袋のカードはファイル名順です。

### 宿の保存形式と移行元の情報

保存に必要な最小の版を使います。通常は7、共有カード置場があれば8、アルバムがあれば9、待機パーティがあれば10、移行元のプロフィール・最大生命力の補正・身体特性や戦闘補正があれば11、未移行のXMLを保管する場合は12です。複数条件に当てはまる場合は最も大きい版を使います。

以下は保存項目の対応表です。`classic_party_profiles_path` は検証用の部分読み込みで、宿全体は上記の専用コマンドで移行します。

NEXT 1.60-15 で Classic の宿を変換すると、選択中のパーティだけが NEXT 形式になり、待機冒険者・他のパーティ・カードが Classic 形式で残る場合があります。宿全体は NEXT として扱い、各記録の先頭で形式を判別します。移行した済印と NEXT 側の済印は重複を除いて合わせ、ゴシップとは分けて保存します。未選択のパーティも含めて冒険中の宿は拒否します。

| 項目 | Py-RebootのXML | Classic 1.28～1.50の冒険者 | REでの保持と制限 |
| --- | --- | --- | --- |
| 顔・解説 | ImagePaths、Description | 長さ付き画像、説明文 | source_profile に画像本体と解説を保存。Classicの検証用読み込みは画像末尾のゼロも残す。Pyの画像はMaterialから取り込む。複数画像の配置は未対応 |
| 称号 | Couponsの各Couponとvalue | 名前と点数の列 | original_coupons に元の順序と重複を保持。シナリオ判定は現在の coupons を使う。Classicの新規隊列では同名の最後の値を採用し、時限・隊列番号は通常の称号に加えない。既存隊列への適用時は現在の称号を維持 |
| 生命力 | Lifeのmax、coefficient | 現在値と最大値 | 帰宿後の最大値を使用。係数がなければ最大値を通常の計算値で割る。同じレベルでは元の最大値、変更後は通常値に係数を掛けて最も近い整数に丸める。中間なら偶数、最小1。Classicの最大値0は通常計算 |
| 能力と身体特性 | Ability、Feature | 身体6種・精神5種、10フラグ、回避・抵抗・防御 | aptitudes に保存。身体特性・耐性・弱点と各補正を戦闘判定に使う |
| 技能・アイテム | SkillCards、ItemCards | 種類別のカード列 | skills、items に形式別のカード情報を持つ。アイテムの残数は保存し、技能の残数は冒険開始時に回復する。検証用のClassic読み込みではこの2種類を取り込まない |
| 召喚獣 | BeastCards | 付帯区分と残数を含むカード列 | 形式別の付帯召喚獣を保持。Classicの検証用読み込みでは一時召喚を除外する |

冒険途中の中断データは移行対象外です。

### 宿の手動保存点

対応するエンジンは宿管理応答に `supports_inn_snapshot_slots: true` を含めます。手動保存点は宿ごとに01〜100の任意の枠に保存できます。空枠のためのファイルは作りません。宿操作や通常帰宿の自動保存、冒険中断、[手動編集セッション](#宿の手動編集セッション)の確定だけでは更新しません。同一環境での復元用で、外部素材やシナリオのコピーは含みません。

```json
{"version":1,"command":"inn_snapshot_list","inn_path":"inn.json"}
{"version":1,"command":"inn_snapshot_status","inn_path":"inn.json","slot":2}
{"version":1,"command":"inn_save_snapshot","inn_path":"inn.json","revision":"0123456789abcdef","slot":2,"snapshot_revision":null}
```

`inn_snapshot_list` は使用済みの枠だけを `slots` に、枠番号の昇順で返します。各枠には `slot`、`exists`、記録日時 `saved_at_unix`（Unix秒）、`snapshot_revision`、`valid`、`member_names`（パーティ内の名前）が含まれます。破損等の枠は `valid: false` と `error` で示し、他の枠は読み込めます。枠を指定した状態取得・保存も同じ形です。

保存には現在の宿の `revision` と、選んだ枠の `snapshot_revision`（空枠なら `null`）の両方が必要です。確認後に別の操作で枠が更新された場合は拒否します。読める破損ファイルは明示確認後に上書きできますが、読めず枠の改訂を取得できない場合は空枠とは扱いません。冒険中の接続や中断データがある宿からは作成できません。

```json
{"version":1,"command":"inn_restore_snapshot","inn_path":"inn.json","slot":2,"snapshot_revision":"0123456789abcdef","destination":"restored.json","name":"風待ち亭の復元"}
```

保存点から別名・未使用先に新しい宿を作り、その `inn_get` 相当の情報を返します。元の宿と保存点は変えません。改訂の不一致、破損、非対応形式、使用済みの復元先では拒否します。元の宿への上書き復元はありません。

従来の一枠用APIは `slot` の省略で引き続き使えます。このときの保存先は01、物理ファイルは従来の `.<宿ファイル名>.manual-save` です。省略APIと枠指定APIの `snapshot_revision` は互換ではありません。新規クライアントは一覧または枠指定の状態取得で得た改訂と枠番号を組で使います。

### 宿の手動編集セッション

対応するエンジンは宿管理応答に `supports_inn_edit_sessions: true` を含めます。既定は従来どおり即時保存です。手動モードを使う場合のみ、クライアントが新しいランダムなUUIDをハイフンなし・小文字16進32文字の `edit_id` として生成します。閉じたIDは使い回しません。

```json
{"version":1,"command":"inn_edit_begin","inn_path":"inn.json","edit_id":"8cc141fb19194d3ba423fb010df5d695","revision":"0123456789abcdef"}
{"version":1,"command":"inn_edit_status","inn_path":"inn.json","edit_id":"8cc141fb19194d3ba423fb010df5d695"}
```

開始には確定済みの宿の `revision` を渡します。応答は宿管理情報に `dirty`（作業ファイルが開始時点と異なる）、`conflict`（確定済みの宿が開始時点と異なる）、`base_revision` を加えた形です。`revision` は以後、作業中の宿の改訂です。作業ファイルはプロセスを閉じても残りますが、同じ宿とIDで明示的にアクセスしない限り通常の起動には入りません。確定済みの宿と作業ファイル、#88の手動保存点は別です。

`inn_get`、`inn_inventory`、編成・登録・資金・カード操作、`start`、`resume`、`discard_adventure` に元の `inn_path` と `edit_id` を渡すと、作業中の宿だけを扱います。`edit_id` を省略した要求は確定済みの宿を扱います。冒険を開始・再開した接続の `save_adventure` / `suspend` ではIDを渡さず、開いた作業中の宿が使われます。その接続の帰宿応答で `inn_saved` が `true` でも、保存先は作業ファイルです。中断できるかどうかは最新の `can_save` に従います。

```json
{"version":1,"command":"inn_edit_commit","inn_path":"inn.json","edit_id":"8cc141fb19194d3ba423fb010df5d695","revision":"fedcba9876543210"}
{"version":1,"command":"inn_edit_discard","inn_path":"inn.json","edit_id":"8cc141fb19194d3ba423fb010df5d695","revision":"fedcba9876543210"}
```

確定と破棄には作業中の `revision` を使います。確定は開始時点の確定済みデータと現時点の内容が完全に一致する場合だけ許可し、作業状態を原子的に反映します。結果は最新の宿管理情報と `committed: true`、`closed` です。破棄は確定済みの宿を変更せずに作業を閉じ、`closed` を返します。作業を閉じた後も続けたい場合は新しい `edit_id` で始めます。作業ファイルの掃除だけに失敗した場合は `cleanup_error` が返り、`committed` と `closed` はそれぞれの実際の結果を示します。

この接続で対象宿の冒険中は確定・破棄できません。作業中の宿に中断データがある状態からは確定できません。冒険を再開して帰宿するか、作業中の宿の中断データだけを破棄してから確定します。作業全体を破棄した場合は中断データも一緒に処分します。古いリビジョンや競合、書き込み失敗により確定済みの宿を上書きすることはありません。

このAPIは#88の保存点を作成・更新しません。確定した時点を別枠にも残したい場合は、確定後の `revision` を使い、`edit_id` なしで `inn_save_snapshot` を呼びます。編集中のデータから直接#88の保存点を作ることはできません。

## 荷物袋

### inn_inventory

宿の共有荷物袋と隊列の所有カードを取得します。`pockets` は `inn_get` の `members` と同じ隊列順の配列です。`kind` は `skill`、`item`、`beast` のいずれかです。`index` は共有荷物袋では全カードを通じた位置、所有カードではその種類の中での位置で、いずれも0始まりです。`quantity` は同じ山の枚数、`remaining_uses` の `null` は回数表示なしを表します。絵がある場合は `image` にバイト配列が入ります。`movable` が `false` のカードは移動できません。中断中は一覧を取得できますが、移動できません。

隊列の名前と所有カードを対応させて表示するときは、`inn_get` とこの応答の `revision` が一致していることを確認してください。

ClassicとNEXTで共通して、判明したレア度を `rarity` の `normal`、`rare`、`premium` で返します。判明しないときは `null` です。リサイクル可能なアイテムと召喚獣には `recycle: true` が付きます。所有カードのうち技能カードは上限が判明すれば `max_uses` を返します。技能に限り `skill_level` を返し、レベルを読み取れないときは `null` です。古いエンジンはこれらの項目を返さない場合があります。`adventure_inventory` も同じ項目を返します。

共有荷物袋・所有カード・カード置場の各カードには、定義を読み取れたときのみ省略可能な `keycodes` （文字列配列）を返します。カードに設定されたキーコードだけを含み、カード名は含みません。空配列はキーコードが設定されていないことを表し、項目の省略は旧エンジンまたは判明しない定義を表します。クライアントはユーティリティ・デバッグモード中だけ所有カードの検索対象に追加し、標準時はカード名だけで検索します。`adventure_inventory` と移動・処分後の一覧も同じ項目を返します。

カード要素の例です。

```json
{"kind":"skill","index":0,"name":"傷の手当て","quantity":1,"description":"自分の体力を回復する技能。","remaining_uses":3,"max_uses":5,"movable":true,"skill_level":1,"rarity":"normal","keycodes":["治療"]}
```

```json
{"version":1,"command":"inn_inventory","inn_path":"inn.json"}
```

```json
{"version":1,"result":{"revision":"d27e8719e9cbb536","has_checkpoint":false,"backpack":[],"pockets":[],"storage":[],"money":0,"shared_money":0,"max_money":9999999,"has_party":false,"supports_shared_storage":true}}
```

`storage` は宿のカード置場で、各札は `backpack` と同じ形式です。`has_party` は編成済みの冒険者がいるかどうかを表します。`money` はパーティ所持金、`shared_money` は宿の共有資金、`max_money` は各残高の上限です。`supports_shared_storage: true` はカード置場と資金振り分けに対応するエンジンに限り、`inn_get` と `inn_inventory` の両方に含まれます。`adventure_inventory` には宿のカード置場や共有資金は出ません。

### 進行の追加通知

要求に `"progress_events":true` を付けた場合、成功応答の `result.progress_events` に、その要求の処理中に実際に入ったエリアを時系列で返します。未指定では応答は変わりません。エンジンが一度の要求で複数のエリアを経由したときも各遷移が残ります。開始時点のエリア、会話や選択肢、戦闘結果の重複記録は含みません。HP、ダメージ、使用回数も含みません。現時点の通知種別は `{"kind":"area_entered","area_id":2}` のみです。

### inn_move_cards

`inn_inventory` で取得した `revision` と、その時点のカード番号を使います。すべて同じ移動元を指定し、同じ元カードを複数回指定しません。荷物袋のアイテムカードの山は枚数を指定できます。それ以外の個別カードは1枚ずつ指定します。

```json
{"version":1,"command":"inn_move_cards","inn_path":"inn.json","revision":"0123456789abcdef","source":"backpack","moves":[{"member_slot":0,"kind":"item","card_index":0,"quantity":2},{"member_slot":1,"kind":"skill","card_index":1,"quantity":1}]}
```

成功時は更新後の `inn_inventory` 相当の応答です。1件でも失敗した場合は宿を変更せず、行単位のエラーは `move 0:` のように元の配列のゼロ始まり番号を付けます。古いリビジョン、中断中の宿、および同じ接続で対象の宿を使って冒険中の場合は拒否します。

### inn_move_card

`source` に `backpack` を指定すると共有荷物袋から `member_slot` の隊列メンバーへ渡します。`member` を指定すると同じメンバーの所有カードから共有荷物袋へ戻します。同じカードが複数枚ある場合も1回の要求で1枚だけ移します。`card_index` と `revision` は直前の一覧から取得してください。

```json
{"version":1,"command":"inn_move_card","inn_path":"inn.json","revision":"0123456789abcdef","source":"backpack","member_slot":0,"kind":"item","card_index":0}
```

成功時は `inn_inventory` と同じ形で更新後の一覧とリビジョンを返します。リビジョンの不一致、中断中、空き枠不足、無効な位置や種類、移動できないカードはエラーになり、保存内容は更新されません。旧宿で習得した通常技能も所持枠に数え、荷物袋へ戻せます。通常技能は戻すと旧固定フラグと一時的な使用回数を消し、次の冒険で所持者に応じて回数を計算します。旧固定フラグにより従来の枠を超える宿はそのまま読めますが、空き枠を作るまで追加できません。NEXTでバックパック非対応（定義末尾0）の技能は従来どおり固定し、一時召喚獣も宿で冒険者に渡せません。


### inn_move_storage_cards

宿全体のカード置場と、現在のパーティの共有荷物袋の間でカードを移動します。冒険者の持ち札への直接移動は行いません。パーティがいない宿でも `inn_inventory.storage` は取得できますが、移動はできません。

```json
{"version":1,"command":"inn_move_storage_cards","inn_path":"inn.json","revision":"0123456789abcdef","source":"backpack","moves":[{"kind":"item","card_index":0,"quantity":2}]}
```

`source` は `backpack`（荷物袋から置場へ）または `storage`（置場から荷物袋へ）です。直前の `inn_inventory` の `revision` と移動元の `index`・`kind` を渡し、同じ元の札を重複指定しないでください。道具の山は一部だけ移せます。技能・召喚獣は1枚ずつです。札の元データ・残り回数・移動元での順序を保ったまま、移動先の末尾に加えます（既存の山とは自動で合流しません）。成功時は更新後の `inn_inventory` と同じ形式です。古いリビジョン、無効な移動、冒険中の同じ宿、および中断データのある宿では更新しません。

カード置場に札がある宿は保存形式8になります。従来の形式1〜7はそのまま読めますが、古いエンジンは形式8を開けません。置場を空にした後の保存は形式7に戻ります。

### inn_dispose_card

宿の所有カード・荷物袋・カード置場のカードを1枚だけ売却・破棄します。`inn_inventory` および宿内カード移動後の応答に、カードごとの任意の `disposal` が追加されます。冒険中の `adventure_inventory` や戦闘のカードには付けません。非対応エンジンで項目がない場合は操作を出さないでください。

```json
{"version":1,"command":"inn_dispose_card","inn_path":"inn.json","revision":"0123456789abcdef","source":"backpack","kind":"item","card_index":0,"action":"sell","expected_amount":50,"expected_account":"money"}
{"version":1,"result":{"revision":"fedcba9876543210","has_checkpoint":false,"backpack":[{"kind":"item","index":0,"name":"薬草","quantity":2,"description":"","remaining_uses":null,"movable":true,"rarity":"normal","disposal":{"sell":{"allowed":true,"amount":50,"account":"money"},"discard":{"allowed":true}}}],"pockets":[[]],"storage":[],"money":170,"shared_money":200,"max_money":9999999,"has_party":true,"supports_shared_storage":true}}
```

`source` は `backpack`、`member`、`storage`。所有カードの場合のみ `member_slot` を指定。`kind` は `skill`、`item`、`beast`。`card_index` は取得時の保存上の位置（所有カードは種類ごと）です。複数枚の山は1枚減らし、最後の1枚だけ行を除きます。数量指定、複数指定、不正な位置・種類・所有者は拒否します。

`action:"sell"` は一覧の `sell.allowed:true` のときに示された金額 `expected_amount` と入金先 `expected_account` を確認値として指定します。金額はサーバー側で再計算し、一致しない場合は変更しません。編成済みパーティがいれば `money`（パーティ所持金）、いなければカード置場から `shared_money`（共有資金）を用います。残高が上限を超える場合は売却できません。0 SP の売却は許可されます。`action:"discard"` では金額・入金先を指定しません。両残高が変わりません。成功時は更新後の `inn_inventory` 形式です。

ユーティリティモードまたはデバッグモードで、通常は破棄できないプレミアカードを破棄する場合、一覧の `disposal.utility_discard:true` を確認し、確認後に `action:"discard"` と `allow_premium_discard:true` を指定します。この項目はクライアント側でのモード確認を明示する操作指定であり、表示設定 `numeric_display` とは独立です。未指定または false なら通常の判定です。bool 以外の値、売却と同時の指定は不正な要求です。サーバー側はプレミア以外の保護条件（スター、習得技能、定義不明、中断中、対象不正等）を再確認します。売却は両モードでも不可です。旧エンジン・対象外カードは `utility_discard` を返さないので、通常の破棄判定を維持してください。モード解除・変更や対象更新後は古い確認を無効にし、自動再送しないでください。

```json
{"version":1,"command":"inn_dispose_card","inn_path":"inn.json","revision":"0123456789abcdef","source":"backpack","kind":"item","card_index":0,"action":"discard","allow_premium_discard":true}
```

不可の場合の `allowed:false` と `reason` は次のとおり。売却額がわかっていて残高の条件を満たさない場合は金額と入金先も返します。

| 理由 | 売却 | 破棄 |
|---|---|---|
| premium（プレミア） | 不可 | 通常時は不可。上記の明示指定と他の保護条件がない場合のみ可 |
| starred（保存XMLに保護スターが明示） | 不可 | 不可 |
| learned（移動制限を維持するNEXT技能、旧データの固定プレミア技能） | 不可 | 不可 |
| temporary_beast（一時召喚獣） | 不可 | 可（保護条件なしの場合） |
| unknown_metadata（定義または希少度を確認できない） | 不可 | 不可 |
| unknown_price（価格を確認できない） | 不可 | 可 |
| money_limit（残高上限） | 不可 | 可 |
| suspended（中断中）・no_party（未編成でカード置場以外を指定） | 不可 | 不可 |

価格は [Py-Reboot 9bb61f1 cw/header.py:223,1035](https://github.com/k4nagatsuki/CardWirthPy-Reboot/blob/9bb61f1afaf7ffe2dd3d1a7a1dffd6a4d71ddced/cw/header.py#L1035) に合わせます。技能は400+レベル×200、召喚獣は1000、アイテムは保存定義の価格。通常は半額・レアは4分の3を先に切り捨て、その後アイテムの場合のみ残り回数÷最大回数で減額し再度切り捨てます（最大回数0は減額しない）。例：価格102・レア・残り2/3は50 SP。保存XMLに `versionHint` が明示され1.30以下のときは通常/レアとも半額。Classic・NEXTバイナリ保存札では価格互換のシナリオ版情報を復元できないため、Pyの版不明時と同じ通常の希少度別計算を使います。希少度・価格・回数は保存された定義から読み、元シナリオの存在を要求しません。Pyのスター保護を可変にする設定とNEXTの習得技能を任意に失う実機挙動は今回未対応（後者は譲渡不能の明示フラグに限り安全側で保護）。一時召喚獣の破棄のみの扱いは [Py-Reboot cw/dialog/cardcontrol.py:1678](https://github.com/k4nagatsuki/CardWirthPy-Reboot/blob/9bb61f1afaf7ffe2dd3d1a7a1dffd6a4d71ddced/cw/dialog/cardcontrol.py#L1678) を参照。入金先は [cw/thread.py:5751](https://github.com/k4nagatsuki/CardWirthPy-Reboot/blob/9bb61f1afaf7ffe2dd3d1a7a1dffd6a4d71ddced/cw/thread.py#L5751)。NEXTバイナリの売値実機比較と旧保存データに失われた版情報の復元は未検証です。

`revision` と宿の内容は保存時に排他照合し、カードと残高を一度に更新します。保護等は `inventory.disposal_blocked`（`error_args.reason`）、確認額/入金先の不一致は `inventory.disposal_quote_changed`、不正な要求は `inventory.disposal_invalid`、同じ接続での冒険中操作は `inventory.disposal_active`、書込失敗は `inventory.disposal_write`、リビジョン競合は `inn.conflict`。編集セッションには既存の `edit_id` を付け、確定/取消まで確定済み宿を変更しません。応答が途絶した場合は自動再送せず、一覧を取得し直してください。

### inn_adjust_level

宿で冒険者の現在レベルを調節します。inn_get の members / adventurers に整数 level_limit がある場合に対応。member_slot（0始まり）または adventurer_id（待機中）の一方を指定し、level は1から level_limit（レベル原点と現在値の大きい方、最大255）までの整数。対象不明・範囲外・冒険中・中断中・revision 不一致はエラー。編集用の宿は edit_id を指定します。応答は inn_get と同じです。

経験点・EP・成長済みのレベル原点・パーティの停止設定は変えません。原点が未設定または現在値未満なら変更前のレベルを原点として保持します。所持枠を超えた所有カードは末尾から荷物袋（待機中はカード置場）へ移します。レベルを上げると、調節時に手放したカードを荷物袋、カード置場の順（待機中はカード置場のみ）に探し、同じ内容のカードがあれば空いた枠に戻します。停止を解除しても調節は残り、原点まで戻すと次の成長から通常どおりレベルが上がります。

```json
{"version":1,"command":"inn_adjust_level","inn_path":"inn.json","revision":"0123456789abcdef","member_slot":0,"level":3}
```

### inn_set_levelup_suspended

パーティのレベルアップ停止設定を変更します。宿にパーティが存在し、冒険・中断中でない場合のみ使用できます。編集用の宿では edit_id を付け、他の宿更新と同様に revision を照合します。応答は inn_get と同じ形です。`supports_levelup_suspend: true` が対応宣言、`levelup_suspended` が現在値で、未対応の旧エンジンでは省略されます。停止中も原点・EP は成長し、実際のレベルだけ維持されます。Py の SuspendLevelUp と往復でき、true のある宿保存は旧エンジンによる設定消失を防ぐため版14にします。

```json
{"version":1,"command":"inn_set_levelup_suspended","inn_path":"inn.json","revision":"0123456789abcdef","suspended":true}
```

### inn_set_party_money

最初の1人を `inn_add_member` または `inn_enlist_adventurer` で編成すると、宿の共有資金から最大4000 SPをパーティへ移します。共有資金が少ない場合や、既存のパーティ所持金により上限の空きが少ない場合はその範囲内です。最後の1人を `inn_dismiss_adventurer` で外す際は、所持金を宿へ戻し、共有資金上限の超過分だけを切り捨てます。途中の編入や離脱では資金を移しません。

宿の共有資金とパーティ所持金の合計を変えずに、パーティが持つ金額を設定します。`money` は増減量ではなく、変更後のパーティ所持金です。

```json
{"version":1,"command":"inn_set_party_money","inn_path":"inn.json","revision":"0123456789abcdef","money":500}
```

`inn_get` または `inn_inventory` の `revision` を渡します。両方の残高は0以上かつ `max_money`（現在9,999,999）以下です。パーティがいない場合、現在の残高や上限で設定できない金額、古いリビジョン、冒険中の同じ宿、および中断データのある宿では更新しません。成功時は更新後の `inn_get` と同じ形式です。

### inn_utility_funds

宿でユーティリティモードまたはデバッグモードを使うクライアント向けに、共有資金とパーティ所持金を独立して設定します。合計を維持する通常の `inn_set_party_money` は変更しません。応答の `supports_utility_records: true` を対応宣言に使い、旧エンジンでは操作を表示しないでください。

```json
{"version":1,"command":"inn_utility_funds","inn_path":"inn.json","revision":"0123456789abcdef","utility_mode":true,"shared_money":1500,"money":2500}
```

`shared_money` と `money` は変更後の残高で、両方とも0以上 `max_money` 以下の整数です。パーティがいないときは `money=0` だけを認めます。パーティ名・所持品・待機中の別パーティなどは変更しません。成功時は更新後の `inn_get` と同じ形式です。現状と同額の場合は保存し直しません。

`utility_mode: true` の明示、現在のリビジョン、宿が冒険中・中断中でないことが必要です。通常画面からの呼び出しを防ぐための宣言であり、クライアント側も操作の確認から実行までモードと対象が変わっていないことを確認してください。手動保存の宿では `edit_id` を渡し、編集中の作業データだけを更新します。条件が満たされない場合は残高を変更しません。

### inn_utility_stamp_status

指定作品名に対応する済印の有無と現在のリビジョンだけを返します。宿の全済印は返しません。

```json
{"version":1,"command":"inn_utility_stamp_status","inn_path":"inn.json","revision":"0123456789abcdef","utility_mode":true,"title":"街道の冒険"}
{"version":1,"result":{"title":"街道の冒険","present":false,"revision":"0123456789abcdef"}}
```

`title` は作品が使用する名前そのものです。空白だけの名前やNULを含む名前は受け付けません。作品の作者名・形式・ファイル名は済印を区別するキーではなく、同じ名前の作品に対して共通です。クライアントは変更前にこの影響を明示します。条件と `edit_id` の扱いは `inn_utility_funds` と同じです。

### inn_utility_stamp_set

指定作品名の済印を付与（`present:true`）または削除（`present:false`）します。上の status で確認したリビジョンを使います。他の作品の済印・ゴシップや資金は変更しません。

```json
{"version":1,"command":"inn_utility_stamp_set","inn_path":"inn.json","revision":"0123456789abcdef","utility_mode":true,"title":"街道の冒険","present":true}
```

成功時は更新後の `inn_get` と同じ形式です。同じ状態を指定した場合は書き直しません。条件、同名作品への影響、エラー、`edit_id` の扱いは `inn_utility_stamp_status` と同じです。保存済みの冒険中・中断中の宿や古いリビジョン、無効な入力は変更しません。

### 探索中のカード使用と無効果時の消費

Classic・WSNの探索画面で、敵側または敵味方両方を対象とする技能カード・アイテムカードを、表示中のメニューカード1枚に使用できます。対応機能は `hello` の `field_card_menu_target` です。カードに `menu_target: true` があれば対象の種類に対応しています。実際に使えるかどうかは現在の状態によります。NEXTの探索画面には適用しません。 探索中の `members[].items` と `skill_members[].skills` の種類内の位置を、`inspect_member` の `cards[].index` と照合します。`target: "ally"` は味方1人を指定し、`target` キーがなければ対象指定なし（本人、全体、対象なし）です。`target: null` は味方への使用不可を示します。`menu_target: true` と `target` キーなしの組み合わせでは、メニューカード1枚または対象指定なし（味方全体）を選べます。アイテムの `usable`、所有カードの残り回数、冒険者の `active` も参照し、送信後は更新された表示を読み直します。

`target_menu_id` には画面の `cards[].id`（メニューカードID）を指定します。`target_member_slot` との併用、非表示・存在しないカード、使用対象外のカードはエラーです。全体対象のカードでもメニューカードは1枚ずつ指定します。通常のクリックイベントは実行せず、使用札のキーコード・カード名に合うイベントを起動します。

```json
{"version":1,"command":"use_item","member_slot":0,"item_index":0,"target_menu_id":0,"spend_noeffect_card":false}
{"version":1,"command":"use_skill","member_slot":0,"skill_index":0,"target_menu_id":0,"spend_noeffect_card":false}
```

`spend_noeffect_card`（真偽値、初期値は `true`）は、対応機能 `spend_noeffect_card` を選択したクライアントがカード使用の要求に指定するオプションです。Classic・WSNの探索中のみ、`false` のとき、キーコード不一致や開始・分岐・待機だけで終わるイベントなど、消費の対象となる処理がなければ使用回数を減らしません。カード自体・エリア・メニューカードのイベントで消費の対象となる処理を実行した場合（会話、フラグ操作など）、対象なしのカード、キャラクターへの効果（回復済み、回避・抵抗を含む）、発動失敗、戦闘中の使用は消費します。ただし消費しない効果中断など既存の例外は維持します。NEXTでは従来の消費規則を維持します。

この設定は使用開始時に確定するため、途中の会話の選択や中断・再開で再送する必要はありません。新しい対象や設定のある使用途中の中断データはエリアチェックポイント版8です。旧版REは読めません。メニューカードへの結果は `item_used` / `skill_used` の `targets[].target` に `{"side":"menu","id":0}` として返し、キーコードが一致したかを `outcome`（`applied` / `no_effect`）で示します。メニューカードそのものへのHP効果や専用の演出通知はありません。通常のカード使用結果は変わりません。

## その他のコマンドの最小要求例

以下は各操作が可能な状態で送る代表的な最小要求です。id・対象・パス・revisionは直前の実際の応答に従います。全例を連続実行するものではありません。各オプションと結果の条件は上の対応する節を参照してください。

```json
{"version":1,"command":"accept_defeat"}
{"version":1,"command":"equip_item","member_slot":0,"backpack_index":0}
{"version":1,"command":"equip_skill","member_slot":0,"backpack_index":0}
{"version":1,"command":"finish_skill_moves"}
{"version":1,"command":"inspect_skin_import","path":"C:/Skins/Example/Skin.xml"}
{"version":1,"command":"import_skin","path":"C:/Skins/Example/Skin.xml","source_revision":"<inspection token>"}
{"version":1,"command":"inspect_member","member_slot":0}
{"version":1,"command":"preview","path":"Scenario/Example/Summary.wsm"}
{"version":1,"command":"skin_system_open","inn_path":"inn.json","area_id":1}
{"version":1,"command":"skin_system_close"}
{"version":1,"command":"skin_system_cancel"}
{"version":1,"command":"unequip_item","member_slot":0,"item_index":0}
{"version":1,"command":"unequip_skill","member_slot":0,"skill_index":0}
{"version":1,"command":"use_item","member_slot":0,"item_index":0}
{"version":1,"command":"use_skill","member_slot":0,"skill_index":0}
```

## 通信例を再現する

エンジンをビルドし、リポジトリのルートで検証用シナリオを生成します。新しい作業場所を用意する場合は、エンジンを起動する際の作業ディレクトリとシナリオの生成先を揃えてください。

```powershell
cargo build
python -c "import sys; from pathlib import Path; sys.path.insert(0, 'tests'); from skill_roundtrip import create_use_fixture; create_use_fixture(Path('Scenario'))"
.\target\debug\cardwirth-engine.exe
```

`list` → `start` → `choose` → `click` の送信例を順に入力すると、冒頭の会話から帰宿まで進みます。`Scenario` に他のシナリオがある場合は「NEXT技能使用」を選んでください。宿の例は未使用のパスから始め、応答の `revision` を使い回します。

このページの例を更新する際は、実プロセスから要求と応答を採取し、挙動が変わったコマンドの説明も同じ変更に含めてください。

### 冒険者と所持札の詳細

宿・冒険の既存メンバー表示には、取得できる範囲で `members[].details` が加わります。宿の待機中メンバーでは `adventurers[].details` です。冒険中に隠れている、または消滅した冒険者には付けません。

現在の冒険セッションで本人の所持札も見る場合は、`{"version":1,"command":"inspect_member","member_slot":0}` を送ります。宿では `{"version":1,"command":"inn_inspect_member","inn_path":"inn.json","member_slot":0}` か、登録済み冒険者の `adventurer_id` を指定します。指定できるのは本人のパーティ枠または宿に登録された冒険者だけです。敵や同行キャストは取得できません。これらの操作では宿・シナリオを書き換えません。

応答は `{"details":{"name":"...","level":2,"titles":[]},"cards":[]}` です。`details` の `ep`、`sex`、`age`、`aptitude`、`portrait`、`conditions` は判明している場合のみ返します。既存のセーブに記録されていない自己紹介は補いません。称号の内部値や非表示クーポン、標準表示の詳細には状態異常の残りターン数・強度を含めません。カードは `inn_inventory.pockets` と同じ形で、元の札の記録にある場合のみ `scenario` と `author` を返します。端末上の素材・シナリオのパスは出典にしません。

デバッグ表示に限り、可視の冒険者の `details.debug_details.titles` に非システム称号（隠蔽称号・時限称号を含む）を保存順で返します。通常の `details.titles` は公開称号のみであり、数値表示と標準表示の応答からデバッグ用フィールドは除きます。

### 数値表示（任意のクライアント表示設定）

要求ごとに `numeric_display` を追加できます。`"standard"` または省略は従来通り、`"numeric"` は数値詳細、`"debug"` は可視敵の内部データも取得します。この設定は計算・乱数・シナリオ進行・宿の保存には影響しません。古いクライアントは追加のキーを送信する必要がありません。

```json
{"version":1,"command":"inn_inspect_member","inn_path":"inn.json","member_slot":0,"numeric_display":"numeric"}
{"version":1,"command":"numeric_snapshot","numeric_display":"debug"}
```

`numeric_snapshot` は進行中のみ利用できる読み取り専用の要求です。操作・演出の再生や保存を伴わず、可視の `members`、戦闘中の `battle`、手札選択できるラウンドの `battle_hands` を返します。既に表示済みのデータに対応するフィールドを更新し、返されなかったフィールドを破棄する必要はありません。新しい詳細が必要な場合は設定を切り替えた時に再取得してください。

- `members[].card_status`：探索・会話・戦闘中のキャラクターカード表示用です。状態は入力待ちの場合も最新です。標準表示は `hp_segments`（現在HPの割合を5段階に切り上げ、意識不明は0）、`injury`（healthy/injured/heavy/unconscious）、`status_effects`（戦闘の公開用識別子と同じ配列）を返します。numeric/debug の場合のみ `hp` と `max_hp` が加わります。反転した冒険者のカードには `{"reversed":true}`、消滅した枠には `{"vanished":true}` のみを返し、非表示のパーティーと冒険終了後の表示には追加しません。`numeric_snapshot` で表示設定変更時に再取得でき、宿の保存には含めません。宿のない匿名パーティー等で `members` 自体が存在しない場合は省略します。

  ```json
  {"card_status":{"hp_segments":5,"injury":"healthy","status_effects":[]}}
  {"card_status":{"hp_segments":5,"injury":"healthy","status_effects":[],"hp":24,"max_hp":24}}
  ```

- `members[].details.numeric_details`、`adventurers[].details.numeric_details`：判明した能力値のみ。 `physical` は dexterity/agility/intelligence/strength/vitality/mind、`mental` は aggressive/cheerful/brave/cautious/trickish、`innate` は avoidance/resistance/defense。冒険中は `status` に hp/max_hp/poison/paralysis/mentality/mentality_turns/bind_turns/silence_turns/face_up_turns/antimagic_turns と、 action/avoidance/resistance/defense ごとの `enhancements`（各 value, turns）を格納します。宿の静的詳細に現在HPは生成しません。
- `battle.enemies[].numeric_details`：暴露され、反転していない敵のみ、上と同じ能力値・状態。 `debug` の場合、可視の敵に `debug_details`（hp, max_hp, 反転していない場合 level, numeric_details, 取得できた場合 owned_cards）を追加します。反転していてもHP値は表示できますが、能力値と所有カードは追加しません。従来の敵の hp/owned_cards は暴露と連動したままです。
- 所持札・手札等の `numeric_details`：取得できたカード定義を返します。physical は身体能力の上記順序で0〜5、mental は上記精神能力の順序で1〜5（負数は逆方向、0はなし）。success_rate は判定への補正で、成功確率そのものではありません。attribute は physical/magic/magical_physical/physical_magic/none、check は0=回避・1=抵抗・2=判定なし、target は0=なし・1=使用者・2=味方・3=敵・4=両方、all と spell は真偽値。enhancements と owner_enhancements は回避/抵抗/防御の補正配列です。価格、最大使用回数は得られる場合に追加します。
- `motions` の各要素は kind、element と、該当する場合は amount、mode（normal/full/level_ratio/fixed_roll）、value/turns 等を含みます。表示値はカード定義であり、実際のダメージや回復の確定値ではありません。効果処理が未対応なら null、不明な値・イベント固有の処理は推測しません。標準アクション札は攻撃・渾身の一撃・会心の一撃・フェイントのレベル比と判定補正、防御・見切りの補正、カード交換の効果を返します。それ以外は数値定義を追加しません。

開始時に `visual_playback:true` を指定してあり、かつ操作時の要求が numeric/debug の場合、`visual_events[]` にHPが実際に増減した対象の演出通知も入ります。 `damage` と `hp_recovered` は増減の絶対値で、変化なしでは通知しません。吸収は被害側と回復側の独立した通知、全体効果は対象別の通知です。表示できない対象に新規通知を出さず、中断保存から過去の通知を再生しません。クライアントは既存のカード演出と組み合わせ、表示中の対象カード上に表示できます。

```json
{"kind":"life_change","target":{"side":"party","id":0},"damage":0,"hp_recovered":12}
```

### scenario_material

Active adventure only. Resolves a relative authored material path from the current loose scenario or WSN archive, and then from authorized shared material directories. The command does not accept a directory or another scenario path.

```json
{"version":1,"command":"scenario_material","kind":"image","path":"AdventurersFrame.bmp"}
{"version":1,"result":{"image":[]}}
```

The image result contains the original bytes as an integer array, at most 2 MiB. An empty array means the material was not found. The optional kind defaults to image; the other kinds are music and sound. Audio from a WSN archive returns base64 up to 8 MiB and the actual extension without the leading dot. Larger archive entries (up to 64 MiB each) are extracted to a generated, private engine-process cache and return file_path; the cache allows at most 128 MiB and 64 files per process. Loose files also return a verified canonical file_path (no byte limit; the client streams the existing file). The client must keep the engine running while using an extracted file, stop audio before closing its input, and never persist temporary paths; the engine removes only its generated files on normal exit. Abrupt process termination can leave temporary files:

```json
{"version":1,"command":"scenario_material","kind":"music","path":"DefInn.mid"}
{"version":1,"result":{"data_base64":"","extension":"mid","file_path":"C:/Original/Data/Midi/DefInn.mid"}}
```

The scenario wins over shared materials. At engine launch, the trusted client can set CARDWIRTH_MATERIAL_ROOT to the absolute, explicitly selected original-engine installation, Py installation, skin, or material directory. Shared images use Table, and audio uses Midi/Wave or Bgm/Sound/BgmAndSound; Py Data/Materials packs within the selected root are also considered. The engine can fall back to the existing ClassicTable/ClassicAudio beside its executable. If the standard root-level Black or White Table image is unavailable, it generates a 4x4 solid-color BMP without using original artwork; the four bundled system MIDI tracks retain their established priority when the scenario has no local track. The setting grants no access outside the selected canonical root, and never authorizes redistribution. Invalid, absolute, traversal, device, alternate-data-stream and unsupported extension paths are rejected. No raw EffectBooster scripts are returned by this command.

## Node.jsの独立クライアント

[サンプルクライアント](https://github.com/kintsuba/CardWirthRE/blob/main/clients/jsonl-client.mjs) は、Node.js 18以降の標準ライブラリだけで動作します。REを子プロセスとして起動し、宿のデータ形式を直接読み書きせず、公開APIだけで受注・会話選択・帰宿を行います。

```powershell
node clients/jsonl-client.mjs --demo .\target\debug\cardwirth-engine.exe
node clients/jsonl-client.mjs --play .\target\debug\cardwirth-engine.exe ".\Inns\test.json" ".\Scenario"
```

デモは一時宿と付属の検証用シナリオを使い、既存の宿を変更しません。対話モードは冒険中・編集中でない互換性のある宿を対象とし、会話・探索の選択肢だけを扱います。戦闘や演出など未対応の状態では停止します。全滅やゲームオーバーを通常の帰宿と区別し、敗北を確定せず終了します。宿への保存が確認できた場合のみ帰宿成功とします。通信異常時に更新要求を自動再送しません。サンプルでは応答1行の上限を64 MiBに設定しています。


## 通常帰宿時の回復とレベルアップ

Classic、NEXT、WSN の通常終了が宿へ保存できた場合（済印の有無を問わず）に `return_members` が返ります。選択・戦闘・開始直後・再開後も一度だけ同じ帰宿処理を通ります。中断・破棄・敗北・保存失敗は対象外です。旧エンジンの配列省略時は従来の帰宿処理を続け、保存済み応答を再送しないでください。

```json
{"finished":true,"inn_saved":true,"return_members":[{"id":0,"final_slot":0,"name":"冒険者","level_before":1,"origin_before":1,"origin_after":3,"level_after":3,"ep_gain":20,"card_status":{"hp_segments":5,"injury":"healthy","status_effects":[]}}]}
```

配列は帰宿する隊列順です。id は冒険中のパーティの0始まりの元の枠（skill_members / members の添字）、final_slot は永久離脱者を除いた帰宿後の添字です。同名人物や欠員を名前で照合してはいけません。成長しない人も含まれます。card_status は最終レベルでの完全回復後の表示情報で、数値表示時には hp と max_hp も含みます。最終的な人物詳細・技能残数は帰宿後の宿から取得します。

経験点に消費はなく、空名と「＠」「：」「；」で始まる称号を除き負点も足します。レベル L の次の成長閾値は trunc(L×(L+1)×係数)、上限は＠レベル上限、＠本来の上限、10の順。標準は係数1・EP10、種族の明示係数は項目ごとに保存値より優先します。現在Lvより低い原点や原点欠落は二重EP防止のため現在Lvを下限とし、原点を更新した成長差分だけEPを加算します。調節中と停止中は成長原点とEPだけを反映して、実際のレベルは戻す（途中のレベルでカードを移動しない）ため、origin_after と level_after が異なる場合があります。負点によるレベル低下は行いません。能力値を持たない旧宿は既存の標準生命力式で回復・計算します。状態異常は冒険内の状態に限られ、付帯召喚獣だけを保存する既存処理を利用します。すべての変更と保存が成功してから応答するため、成功演出はクライアント専用で追加要求を送らないでください。

## イベント実行履歴（任意機能）

hello の対応機能に `debug_trace` がある場合のみ使用します。start / resume に `debug_trace: true` を指定すると、開始時から履歴を記録します。省略時は無効です。途中から記録する場合は以下を使用します。

```json
{"version":1,"command":"debug_trace_set","enabled":true}
{"version":1,"result":{"enabled":true,"generation":1}}
```

```json
{"version":1,"command":"debug_trace_read","generation":1,"after":0,"limit":200}
{"version":1,"result":{"enabled":true,"generation":1,"oldest":1,"latest":1,"cursor":1,"gap":null,"has_more":false,"entries":[{"seq":1,"operation":1,"kind":"operation","command":"click"}]}}
```

generation を省略すると現在の世代を取得できます。after は最後に取得した通し番号、limit は1～200（省略時200）です。読み取りは履歴を消費せずイベントも進めません。世代違い・範囲外の番号はエラー（debug_trace.stale_generation / debug_trace.invalid_cursor）です。gap は破棄された番号の範囲です。確定済み履歴は最大4,096件かつJSON換算4 MiB、1件8 KiBを超える情報は省略行に置き換えます。要求実行中には失敗時の巻き戻しのため、同じ上限の一時履歴を別に保持します。失敗した要求の実行履歴は確定せず、失敗位置のみ残します。source/path が null の場合は位置不明です。履歴は保存データに含めません。無効化・別の冒険の開始・中断で消去します。開始・再開の要求が失敗した場合は、それ以前の記録状態と履歴をそのまま保持します（無効だった場合は無効のままです）。

kind は operation（操作）、content（実行された命令）、route（進んだ子の位置、0始まり）、choice、selection、variable、message、return、outcome、failure、omitted です。parent は呼び出し元または対象命令の通し番号で、深さは0始まりです。記録前の命令で入力待ちになっていた場合、その命令につながる選択変更や分岐先も記録し、parent は null とします。手動メンバ選択では確定・キャンセルの実際に進んだ子の位置を route に記録します。該当する子がない場合の child は null です。変数は before/after、scope（scenario/card）、variable_kind（flag/step）を含みます。会話の speaker_slot、speaker_companion_id、speaker_enemy_id、speaker_name 等は実際の話者で selected とは別です。source が between_contents の選択変更は命令間で観測したもので、直接の書き込み位置は不明です。本文や素材、絶対パスは含めません。

### 分岐・発火の詳細（debug_trace_decisions）

hello で任意機能 `debug_trace_decisions` を確認できた場合は、`debug_trace_read` の `details: true` により既存行の details 配列を取得できます。省略時・false のときは従来の行だけを取得します。details は実際の処理中に記録した reference（変数の参照）、decision（判定）、keycode_ignition（発火照合）です。番号は0始まり。候補の evaluated は実際に照合した件数、unevaluated は採用後に評価しなかった件数です。conditions_truncated、candidates_truncated、details_truncated は説明情報が上限により省略されたことを示します。未評価は不成立ではありません。条件内の `conditions_omitted` は評価済みだが詳細が省略された件数です。短絡を決めた条件は優先して残し、各条件の index は元の順番を示します。`content` 行の `check_only: true` は子コンテントを実行する前に行った判定であり、子を実行したことを意味しません。実際に調べた子の位置と参照を持ち、details を省略した読み取りではこの行を返しません（cursor は省略した行も通過します）。 `decision` の `owned_card` は card_kind/card_id/required/scope、実際に調べた holders と各 count、評価済み・未評価・省略件数を返します。actual_count は単一対象または合算条件で実際に算出した場合のみ数値になります。`coupon` は名前と範囲、対象ごとに実際に調べた条件と一致数を返します。`compare_flags` / `compare_steps` は両方の参照元と値を返し、結果が定義されないときは null です。 common variant の変更は variable_kind: variant として扱います。カード内参照は scope: card とし、同名でも個体を一意に特定できない履歴を自動で結び付けないでください。

```json
{"version":1,"command":"debug_trace_read","generation":1,"after":0,"limit":200,"details":true}
{"version":1,"result":{"enabled":true,"generation":1,"oldest":1,"latest":1,"cursor":1,"gap":null,"has_more":false,"entries":[{"seq":1,"operation":1,"kind":"content","command":"BranchFlag","details":[{"kind":"reference","variable_kind":"flag","scope":"scenario","name":"罠解除済","value":false}]}]}}
```

### 実行位置の照合

`debug_trace_location` は履歴の世代と行番号を指定し、記録対象の定義が開始時の内容と一致する場合のみ CWXPath を返します。キーコード照合候補を開く場合は detail（details の配列番号）と candidate（候補番号）を指定します。任意のファイルパスを受け付けません。冒険開始から記録した展開済み作品に限り、定義のダイジェスト・対象を照合します。書庫、途中開始、位置が不明な場合、または定義が変わった場合は available: false と reason を返します。未保存のエディタ内編集は判定できません。

```json
{"version":1,"command":"debug_trace_location","generation":1,"seq":5}
{"version":1,"result":{"available":true,"cwxpath":"area:id:1/event:0/:0/:0"}}
```


### debug_environment

Experimental capability `debug_checkpoints`. A new protocol connection may list, create or open a private environment rooted at the host-controlled `CARDWIRTH_DEBUG_ROOT` (must be absolute, no links). Creating reads the source inn's baseline only (optionally the existing edit session), including party, items and coupons; its normal suspended adventure is not copied. No writes to the original. The environment is locked exclusively while open. IDs are opaque. Opening returns the prepared inn view, environment ID and generation.

```json
{"version":1,"command":"debug_environment","debug_action":"create","source_path":"C:/Inns/inn.json","name":"Chest test"}
{"version":1,"result":{"environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42,"name":"Chest test","created":1800000000,"has_run":false,"active":false,"prepared_inn":{"name":"Inn","members":["Hero"]}}}
```

`debug_action:list` returns environments; `open` takes environment_id. Dedicated connections reject ordinary inn commands and explicit inn_path/edit_id. All subsequent requests (including start, presentation replies and trace reads) require environment_id/debug_generation. Start takes normal scenario path and playback options but no inn_path. The engine creates a separate disposable working save. A finished trial never updates the normal inn.

### debug_checkpoint

```json
{"version":1,"command":"debug_checkpoint","debug_action":"save","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42,"name":"Before the chest"}
{"version":1,"result":{"checkpoint":{"id":"1234567890abcdef1234567890abcdef","name":"Before the chest","created":1800000000,"automatic":false,"phase":"message","intervened":false}}}
```

Actions: list (checkpoints, can_save, can_edit_variables, source_verified, source_tainted, debug_environment); save (name, up to 80 characters); restore/delete (checkpoint_id); restart (prepared inn, original source, new random seed; can use changed unpacked definition). Restore verifies the exact source tree/archive and binary, integrity and saved gameplay RNG, resumes in a separate file and increments debug_generation only on success. A failed restore leaves the existing trial and named points intact. Ordinary input with the old generation is rejected. A successful restore returns the regular adventure view plus debug_environment. Checkpoints use the underlying supported suspend boundary but bypass legacy idle resume initial-variable resets. Waits, capture, EffectBooster playback and terminal states are not supported; adventure responses and list return can_save=false at those boundaries even when ordinary suspend is supported. A detected source mismatch latches source_tainted for the active trial, including changes detected before/after gameplay commands without a new automatic point. Reverting files does not clear it; saving, suspending and variable intervention are rejected until a successful restart or restoration of a previously verified point. The corresponding response has source_verified=false and can_save=false. Automatic checkpoints retain at most 20, named points are not automatically removed. 128 MiB per point, 512 MiB aggregate. The engine reports debug_checkpoint_warning on automatic write failure or the first adventure response after detecting a source mismatch, without blocking play. External material/skin/time dependencies are not guaranteed reproducible; exact replay requires unchanged external inputs. Checkpoints are not portable between engine binaries. In debug connections save_adventure and suspend append distinct named points ("セーブ" and "中断" respectively), never overwriting prior points or writing the source inn.

Errors: debug_checkpoint.stale_generation, debug_checkpoint.source_changed, debug_checkpoint.unavailable, debug_checkpoint.capacity, debug_checkpoint.corrupt, debug_checkpoint.busy, debug_checkpoint.rejected.

Variable intervention: `debug_action: variables` returns scenario flags, steps and common variables at an idle area. `intervene` requires variable_kind (flags/steps/variants), name and value (typed bool/integer or WSN tagged scalar). The previous point is saved before modifying a candidate. Unsupported complex common variables and area/battle/package interventions are rejected; the initial revision does not implement those unsafe transitions.

Environment deletion uses `debug_environment` with `debug_action: delete`, environment_id, name and the point_count returned by list. The engine obtains an exclusive lock and verifies the count, name and private file names before removal.

### debug_step

Experimental capability debug_stepping; dedicated debug environment only.

```json
{"version":1,"command":"debug_step","debug_action":"configure","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42,"enabled":true,"pause":true,"conditions":[]}
{"version":1,"result":{"enabled":true,"conditions":[]}}
```

Configure before start to stop at the first executable instruction, or during game input to stop on the next instruction. Conditions are bounded (64), with unique id and enabled fields. Position conditions specify the exact position object and source_fingerprint from a validated stop, variable conditions specify variable_kind, scope=scenario and name (nonempty, at most 512 UTF-8 bytes); selection, keycode and card_gain conditions match actual observations. Matching conditions return together. Status does not consume input or invalidate an automatic test recording. Successful enabling of stepping (including before a fresh start) invalidates that trial's recording; rejected requests and status queries do not.

Adventure requests may return phase=debug_yield (automatic cooperative slice) or debug_paused (manual/condition stop), with can_save=false, one-use continuation_id, debug_environment, position, command, frames, reasons, source_fingerprint, can_step_return and at_operation_end. If an observed change has no later instruction boundary in the current operation, the engine pauses before returning its real result with at_operation_end=true, command=OperationEnd, the last executed position (or null), and no frames. Only resume or disable is valid at that stop; a position condition must not be registered from this final boundary. Observations never carry over to a different operation. A continuation request must use the same environment/generation and ID.

```json
{"version":1,"command":"debug_step","debug_action":"continue","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42,"continuation_id":17,"mode":"in"}
```

Modes: slice (debug_yield only), pause (debug_yield only, stop at current boundary), resume, in, over, return (non-root paused frames only), disable (resume without stepping). While suspended the same protocol worker is parked inside the active interpreter, retaining all native and logical frames, budgets and pending presentation; only step configuration/status/continuation and trace queries are accepted. Pending trace rows are separately returned as pending_entries, never committed to cursor until the original operation completes. Other inputs are rejected, including checkpoint restore while parked; resume to an ordinary input boundary first. Ordinary presentation waits retain their existing IDs; the step reservation survives them. No automatic checkpoint or animation is emitted for intermediate replies. A rejected condition configuration does not consume the continuation or change the previous configuration; correct the conditions while still paused. Definition evidence survives trace disable/enable, and a failed candidate start does not taint an independent retry. Errors include debug_step.stale_continuation, debug_step.rejected, debug_checkpoint.stale_generation.

### debug_diagnostics

Experimental capability debug_diagnostics. Isolated verification connection only. The read action is paginated (1–100 rows, default 64), with after cursor, optional kind, battle_instance, round and actor filters. reward_offset pages the separately aggregated reward changes. Committed rows and comparisons only; pending indicates that an original operation has not yet completed. Rows are bounded to 512 and 1 MiB; dropped/gap and reward_incomplete indicate limits. Reward keys include owner, card identity and origin digest; identities without registered member IDs are slot-based candidates, not proof of identity. Saved reward rows are present only after a successful inn write, not merely from an event.

```json
{"version":1,"command":"debug_diagnostics","debug_action":"read","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42,"after":0,"limit":64}
{"version":1,"result":{"available":false,"pending":false}}
```

The origin action accepts diagnostic_seq from a retained diagnostic row and returns its immutable, bounded trace snapshot, even after checkpoint restore. Read with include_origins=true includes source_trace on rows with retained provenance; absent snapshots are not reconstructed. The report action accepts sections battle, reward, comparison, warning, operations (redacted numeric operation metadata) and returns a redacted report without source paths, scenario names, dialogue, or private inn data. Intervention metadata (presence, type and count) is always included, even when no section is selected. The warning section includes warning_counts_by_reason, with fixed categories for missing, read_failed, shared_fallback and recorded legacy_rule applications; coverage is partial. No action sends or saves the report externally. Comparison is RE-only; it does not assert compatibility against other engines.

```json
{"version":1,"command":"debug_diagnostics","debug_action":"report","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42,"sections":["battle","reward","comparison","warning"]}
```

### debug_battle

The read action lists actual already-dealt cards and legal targets for active enemy and companion actors; it never deals new cards. Unavailable or custom skin action definitions are not offered. Set requires order_generation from the read reply, plus the exact battle_instance, battle_id, round, actor, hand_index, card object and target from one listed option. A pre-intervention checkpoint is saved before accepting the reservation. At queue construction the same hand and target are checked again and applied at most once; invalidated reservations are cancelled. Clear requires the current instance and round. Ordinary play and the ordinary set_battle_action command are unchanged. Restore/restart clears unapplied reservations. Round_point is read-only: given battle_instance and round, it finds the latest compatible saved battle point at or before that round, reporting exact or preceding. The UI explicitly confirms restoration and the user advances normally from a preceding point. It does not fabricate a round or skip required interaction.

```json
{"version":1,"command":"debug_battle","debug_action":"read","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42}
```

### debug_case

Experimental capability debug_cases. On an isolated verification connection, status reads the automatic recording since the last fresh start. save requires environment_id, debug_generation and name, saves private local case including initial preparation, exact RNG seed, accepted input selectors, observations and editable expectations; rejects unsupported input and manual interventions. cycle executes ordinary suspend and resume using only the isolated work inn, not a debug checkpoint. On a separate connection list, read, duplicate, delete and expect manage cases by case_id, with name validation for delete and previous expectation for expect. Deleting a case also deletes its retained runs. list returns result_capacity (limit, used, remaining). observed_finished is the immutable recorded completion, independent of expected.finished; observations independently include speaker (party/enemy slot, companion ID or speaking card name, null when absent) and selected (selected character identity, null when absent), as well as the message. Older cases missing observed_finished or either identity field in any snapshot must be recorded again before strict replay/compare (requires_rerecord); historical completion and coverage remain readable. cycle compares both identity fields and verifies the source before and after ordinary suspend/resume, latching detected changes even if the files are later reverted. Limit: 512 operations, 16 MiB per case, 64 cases. There is no export or remote send.

```json
{"version":1,"command":"debug_case","debug_action":"list"}
{"result":{"cases":[]},"version":1}
```

```json
{"version":1,"command":"debug_case","debug_action":"save","environment_id":"0123456789abcdef0123456789abcdef","debug_generation":42,"name":"Chest"}
```

### debug_run

Start on a dedicated, inactive connection with case_id and mode replay (exact engine and work fingerprints), compare (edited work/engine) statistics (independent seed, no pass assertion), condition (condition_case_id selects another prepared inn, original input sequence and seed), or sample_replay (sample_run_id selects a recorded statistical/condition run's seed and preparation). Each step processes at most one recorded input; status and cancel require run_id. At a recorded ordinary suspend boundary status reconnect requires closing the current process and asking debug_run reconnect with that run_id on a fresh connection. The continuation validates the work file, engine and scenario version before normal resume. A passed_prefix result is not a completed scenario. Failed input, difference, source change, cancellation, timeout and error are distinct from passed. Replays do not read or modify the author's inn, checkpoints or authored scenario. Limits: 512 operations, 180 seconds checked between operations, 256 result files. list reads retained runs for case_id (full details) or all:true (compact management metadata only), sorted by creation time, and reports result_capacity (limit, used, remaining). delete requires case_id and run_id; delete_all requires case_id, or all:true without case_id to clear all retained results, including orphaned results. These actions return deleted_results and the updated result_capacity. The limit is shared across cases; a full store rejects start before opening a trial. Deleting results removes their coverage contribution and sample replay data, not the recorded case or normal inn. Only sample_completed trials with complete reward diagnostics are included in statistical battle counts; other outcomes are displayed separately.

```json
{"version":1,"command":"debug_run","debug_action":"start","case_id":"0123456789abcdef0123456789abcdef","mode":"replay"}
{"result":{"run_id":"abcdef0123456789abcdef0123456789","status":"running","step":0,"total":5},"version":1}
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

### debug_coverage

Recorded completion is counted from immutable observations; legacy recordings without a reliable completion field are reported as unknown_trials, not complete or partial. Strict snapshots and ordinary resume comparison use live member status, including HP and timed conditions, rather than the public display rows.

Read observed committed coverage, separated by work fingerprint; optional fingerprint selects other version, offset and limit 1–200 paginate. Untaken known paths are unvisited, not a defect. Unsupported or incomplete enumeration is unknown; no ratio if no known paths or incomplete observations. Static coverage uses parsed WSN and Classic/NEXT area, menu, package, battle and enemy trees where readable; unsupported/dynamic sources remain unknown. Coverage is scoped to the work identity and its fingerprint, and complete and partial trials are counted separately. Statistical samples are excluded from replay totals.

```json
{"version":1,"command":"debug_coverage","case_id":"0123456789abcdef0123456789abcdef","offset":0,"limit":100}
{"result":{"known":0,"visited":0,"unknown":1,"ratio":null,"rows":[],"has_more":false},"version":1}
```

### シナリオ内部検索の解禁状態（scenario_content_access）

`hello` の `client_capabilities` で `scenario_content_access` を提示し、選択された場合に使用できます。`list`、`scenario_scan_begin`（cache_kinds 指定）、`scenario_card_definitions`、`scenario_search_terms` に `inn_path`（必要に応じて `edit_id`）および `content_access: "normal"` または `"debug"` を渡します。省略時は従来の契約を維持します。

- `normal` は宿の済印と正常終了履歴のいずれかで解禁します。済印はタイトルのみ、正常終了履歴はタイトル・作者の組で完全一致します。
- `debug` はこの制限を解除しますが、既存の出現条件やスキンの条件は維持します。解禁履歴を書き換えません。
- ページ内の各 record の `content_unlocked` は宿の記録による解禁を示す真偽値です（debug でも実際の履歴だけを反映）。ロック作品も公開 poster は返しますが normal では definitions、terms、list_rows を返しません。直接取得は error になります。list の各行および許可された直接取得の result にも同じ真偽値を返します。
- リクエスト例: `{"command":"scenario_scan_begin","directory":"Scenario","inn_path":"Inn.json","cache_kinds":["poster","list_rows"],"content_access":"normal"}`。ポスターのみが必要な場合は cache_kinds を ["poster"] とします。
- 版 15 の宿保存には、正常終了した作品のタイトルと作者の組の配列 `adventure_history` が追加されます。過去の宿（済印のみ）の読み込みは可能です。旧エンジンでは版 15 の宿を開けません。従来形式への出力では履歴は含まれません。
