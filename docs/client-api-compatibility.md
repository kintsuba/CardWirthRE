# クライアントAPIの互換方針

状態：α版契約。個々の応答フィールドや試験機能は安定性区分を確認すること。実際に検証した組合せのみ互換と呼ぶ。
通信の詳細・コマンドごとの引数と応答例の正本は [client-api.md](client-api.md)。

## 契約の境界

- ローカルの信頼できるエンジンを子プロセスとして起動し、UTF-8 (BOMなし) のJSON Linesをstdin/stdoutで交換する。HTTPやネットワークサービスではない。stdoutにログを混ぜず、診断はstderrへ。相対パスは子プロセスの作業ディレクトリに依存する。
- 一接続で同時に一要求のみ。改行・flush→応答一行。応答は整数 version と result または error のどちらか一方。未知の追加項目は無視可、既知項目の意味・型の変更や必須追加は破壊的変更。未知の phase / 必須値 / 応答版は実行を継続せず通知する。
- 接続中の冒険・編集状態は別物。choice/card/wait/capture ID は直前の応答・該当状態に属する。表示順で再採番しない。意図しないACKやchooseを送らない。
- error は診断文（判定用でない）。error_code と error_args は機械判定用。未知のコードも失敗として扱う。v1旧実装では省略され得る。作品一覧などの要素エラーは全体エラーと区別する。
- timeout、EOF、壊れた応答、版不一致は切断扱い。書込み後は実行結果が不明なため更新操作を自動再送しない。接続再開時は保存状態を再取得・確認する。EOFは終了要求であり、保存の保証ではない。
- プロトコル版、エンジンビルド版、宿フォーマット版、中断データ版は独立。通信成功を保存互換の証明としない。差し替えは帰宿・編集確定/破棄・子プロセス完全終了後、対応保存形式を無変更で確認する。降格変換は保証しない。

## 安定性区分

必須 = α版の宿作成・編成、Classic/NEXTの受注・会話・帰宿に必要な最小契約の候補。任意 = クライアントが能力として明示的に確認し、未対応なら操作を提供しない。試験 = 今後変更され得る、既存IWAとの合意した機能のみ使う。WSNをα版の対応対象とするかは #1 の決定に従う。

IWAの実際の必須コマンドはこの最小公開契約より広い（安全な縮退UIが存在しない操作も必須）。IWAの互換判定はこの区分だけに依存しない。

この一覧は実装済みコマンドを分類した棚卸しであり、全機能の安定性を保証する宣言ではない。コマンドの存在だけではシナリオ形式・状態・追加の応答契約を判断できない。

| 分類 | コマンド | 状態・副作用 |
| --- | --- | --- |
| 必須 | hello, inn_preflight | 接続確認と保存形式の非変更検査 |
| 必須 | list, scenario_image | 一覧・画像の読み出し、宿指定時は受注条件も判定 |
| 必須 | inn_create, inn_get, inn_add_member, inn_register_adventurer, inn_enlist_adventurer, inn_reorder, inn_dismiss_adventurer | 宿作成・編成・参照。更新はrevisionによる競合検査 |
| 必須 | start, choose, click, scenario_material | 同一プロセス内の冒険進行・素材参照、帰宿時は保存し得る |
| 必須 | set_battle_action, start_battle_round, escape_battle, accept_defeat | 冒険中の戦闘・敗北処理 |
| 任意 | inn_inventory, inn_inspect_member, inn_album, inn_move_card, inn_move_cards, inn_move_storage_cards, inn_set_party_money | 所有カード・金額の参照/更新 |
| 任意 | inn_dissolve_party, inn_switch_party, inn_park_party, inn_duplicate, inn_delete | 隊列・宿管理、複製・削除は不可逆操作に注意 |
| 任意 | inn_snapshot_list, inn_snapshot_status, inn_save_snapshot, inn_restore_snapshot | 保存点管理、復元は別の宿 |
| 任意 | inn_edit_begin, inn_edit_status, inn_edit_commit, inn_edit_discard | 編集作業用コピーの開始、状態、確定、破棄。edit_id と revision |
| 任意 | resume, discard_adventure, save_adventure, suspend | 中断データ。対応形式とセッション状態の確認が必要 |
| 任意 | open_camp, close_camp, adventure_inventory, equip_skill, unequip_skill, use_skill, equip_item, unequip_item, use_item, finish_skill_moves | 冒険内のキャンプ・カード移動使用。対応形式と状態は個別 |
| 任意 | inspect_scenario_import, import_scenario, inspect_inn_import, import_inn, export_py_inn, inspect_next_transfer_inn, export_next_transfer_inn | 外部ファイル検査・別保存先への入出力 |
| 任意 | inspect_member, preview, numeric_snapshot | 表示・検証用、previewは宿を伴わない |
| 試験 | effect_booster_image, ack_effect_booster_frame, ack_capture, ack_wait | 開始時の表示フラグと対になる。対応しないクライアントへ待機を発生させない |
| 試験 | skin_list, inspect_skin_import, import_skin, inn_set_skin, inn_grow_adventurer, skin_system_open, skin_system_close, skin_system_cancel | Pyスキン固有。定義・宿・システムエリア状態に依存 |

## 検証の順序

1. 現行v1の通信、エラー、保存副作用をfixtureで固定。
2. ハンドシェイクを既存v1の上に追加。バージョン不一致・必須能力欠落は保存に触れる前に拒否。
3. 保存形式を別途検査。互換性不明な宿を開いて書き換えない。
4. スキーマ・公開リファレンスを同じ契約から整備し、実装・例とのずれを検出。
5. 独立言語クライアントと新旧RE/IWA差し替え表で実証（別の作業項目）。

## 機械可読な棚卸し

[client-api-manifest.json](client-api-manifest.json) は実装済みの全コマンドの安定性区分を示す。未対応の機能は要求を送る前に判断する。
