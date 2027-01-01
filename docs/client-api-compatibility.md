# クライアントAPIの互換方針

α版の互換性についての方針です。個々の応答フィールドや試験機能については、下記の区分を確認してください。実際に動作を確認した組み合わせのみを互換性ありと判断します。
通信方法やコマンドごとの引数、応答例は [クライアントAPIの詳しい仕様](client-api.md) を参照してください。

## 通信と互換性のルール

- 信頼できるローカルのエンジンを子プロセスとして起動します。標準入力（stdin）と標準出力（stdout）を使い、UTF-8 (BOMなし) のJSON Linesで通信します。HTTPやネットワークサービスではありません。標準出力にはログを混ぜず、診断メッセージは標準エラー出力（stderr）へ出します。相対パスの基準は子プロセスの作業ディレクトリです。
- 一つの接続で同時に送れる要求は一つです。改行してフラッシュした後、応答を一行読み取ります。応答には整数の version と、result または error のどちらか一方が含まれます。知らない追加項目は無視して構いません。既存項目の意味・型の変更や、必須項目の追加は互換性を損ないます。認識できない phase、必須項目の欠落や認識できない値、未対応の応答バージョンを受け取った場合は操作を続けず通知してください。
- 接続中の冒険と宿の編集は別々に管理します。choice/card/wait/capture のIDは直前の応答とその時点の状態に対応します。表示順に番号を付け直したり、プレイヤーの意図しないACKやchooseを送ったりしないでください。
- error は診断用のメッセージです。失敗の種類を判定するには error_code と error_args を使います。知らないコードも失敗として扱ってください。v1の旧実装では error_code と error_args が省略される場合があります。作品一覧などの個別項目のエラーは要求全体のエラーと区別します。
- タイムアウト、EOF、不正な応答、通信バージョンの不一致は切断として扱います。要求の送信後に接続が途切れると実行結果が分からないため、更新操作を自動で再送しないでください。接続し直したときは保存状態を再取得して確認します。EOFは終了要求であり、データが保存されたことを保証するものではありません。
- 通信プロトコル、エンジン、宿ファイル、中断データの各バージョンは独立しています。通信に成功しただけで保存データに互換性があるとは判断できません。エンジンを差し替える前に帰宿し、編集中の変更を確定するか破棄して、子プロセスを完全に終了してください。差し替え後は保存データを変更せずに読み取れる形式かを確認します。古い形式への変換は保証しません。

## コマンドの区分

必須：宿の作成・編成、シナリオの受注・会話・帰宿など、基本操作に使うコマンドです。任意：エンジンが対応していることを確認し、未対応ならクライアントに操作を表示しないでください。試験的：仕様が変更される可能性があります。対応するエンジンとクライアントの組み合わせでのみ利用してください。

この区分はコマンドごとのものです。対応するシナリオ形式は `hello` の `scenario_formats` で確認してください。REIWAのWindowsセット版はClassic、NEXT、WSNに対応しています。

IWAでは、未対応時に安全に操作を無効化できないコマンドも必須としています。そのため、IWAの互換性判定はこの区分だけでは決まりません。

この一覧は実装済みのコマンドを分類したもので、すべての機能の安定性を保証するものではありません。対応するコマンドがあるだけでは、どのシナリオ形式・進行状況に対応するか、追加の応答項目が利用できるかまでは判断できません。

| 分類 | コマンド | 利用条件とデータへの影響 |
| --- | --- | --- |
| 必須 | hello, inn_preflight | 接続確認と保存形式の読み取り確認 |
| 必須 | list, scenario_image | 一覧・画像の読み出し、宿指定時は受注条件も判定 |
| 必須 | inn_create, inn_get, inn_add_member, inn_register_adventurer, inn_enlist_adventurer, inn_reorder, inn_dismiss_adventurer | 宿作成・編成・参照。更新はrevisionによる競合検査 |
| 必須 | start, choose, click, scenario_material | 同じプロセス内で冒険を進めたり、素材を取得したりする。帰宿時に保存する場合がある |
| 必須 | set_battle_action, start_battle_round, escape_battle, accept_defeat | 冒険中の戦闘・敗北処理 |
| 任意 | inn_adjust_level | 冒険者のレベル調節 |
| 任意 | inn_set_description | 冒険者の解説の更新 |
| 任意 | inn_inventory, inn_inspect_member, inn_album, inn_move_card, inn_move_cards, inn_move_storage_cards, inn_set_party_money, inn_set_levelup_suspended | 所有カード・金額・成長停止設定の参照/更新 |
| 任意 | inn_dissolve_party, inn_switch_party, inn_park_party, inn_duplicate, inn_delete | 隊列・宿管理、複製・削除は不可逆操作に注意 |
| 任意 | inn_snapshot_list, inn_snapshot_status, inn_save_snapshot, inn_restore_snapshot | 保存点管理、復元は別の宿 |
| 任意 | inn_edit_begin, inn_edit_status, inn_edit_commit, inn_edit_discard | 編集作業用コピーの開始、状態、確定、破棄。edit_id と revision |
| 任意 | resume, discard_adventure, save_adventure, suspend | 中断データ。対応形式とセッション状態の確認が必要 |
| 任意 | open_camp, close_camp, adventure_inventory, equip_skill, unequip_skill, use_skill, equip_item, unequip_item, use_item, finish_skill_moves | 冒険内のキャンプ・カード移動使用。対応形式と状態は個別 |
| 任意 | inspect_scenario_import, import_scenario, inspect_inn_import, import_inn, export_py_inn, inspect_next_transfer_inn, export_next_transfer_inn | 外部ファイル検査・別保存先への入出力 |
| 任意 | scenario_scan_begin, scenario_scan_poll, scenario_scan_cancel, scenario_documents, scenario_document, import_scenario_archive | 一覧の段階的な取得、添付文書の参照、検査済みの書庫のコピー |
| 任意 | inspect_member, preview, numeric_snapshot | 表示・検証用、previewは宿を伴わない |
| 試験的 | effect_booster_image, ack_effect_booster_frame, ack_capture, ack_wait | 開始時に指定した描画機能と組み合わせて使う。対応しない描画や待機機能は開始要求で有効にしない |
| 試験的 | skin_list, inspect_skin_import, import_skin, inn_set_skin, inn_grow_adventurer, skin_system_open, skin_system_close, skin_system_cancel, skin_background | Pyスキンの操作。スキンの定義、宿や専用画面の状態によって利用条件が異なる |

## 検証の順序

1. 現在のv1の通信、エラー、保存時に変わる内容について、検証用データを使ってテストします。
2. 既存のv1に接続時の確認処理を追加します。バージョンが一致しない場合や必要な機能が足りない場合は保存データを変更せずに操作を拒否します。
3. 保存形式を別途確認します。互換性が不明な宿を開いて書き換えることはしません。
4. 共通の仕様に基づいてJSON Schemaと公開リファレンスを作成し、実装や通信例と食い違っていないかを確認します。
5. 別のプログラミング言語で作ったクライアントと新旧RE/IWAの組み合わせを検証します。下記の独立クライアントと実機の組み合わせで確認しました。

## コマンド一覧のJSONファイル

[client-api-manifest.json](client-api-manifest.json) には実装済みの全コマンドと安定性区分が記載されています。要求を送る前に未対応の機能を判定してください。

## 独立クライアントと実機の組み合わせ検証（#8）

Node.jsのサンプルはREの公開JSON Lines APIのみを使用します。`node --test tests/jsonl-client.test.mjs` で接続拒否、不正な応答、タイムアウト、EOF、機能交渉、更新要求を再送しないことを確認できます。実エンジンでのデモは別途、受注から帰宿までを検証します。

2026-12-27、配布済みの旧版と現行ビルドを使い、同じ検証用シナリオで確認しました。新旧は下表に限った呼称です。

| IWA | RE | 結果 |
| --- | --- | --- |
| 857fe42 | c0ef6bc | 受注・会話選択・帰宿・保存成功 |
| 857fe42 | 51754d1 | 同上 |
| b572ab3 | c0ef6bc | 同上 |
| b572ab3 | 51754d1 | 同上 |
| b572ab3 | fd70d4f (hello未対応) | 接続拒否、宿は不変 |
| b572ab3 / 857fe42 | c0ef6bc（対応外の中断データv8） | それぞれ宿の利用を拒否、ファイルは不変 |
| 3bdf4d3 (hello導入前) | 51754d1 | 旧版と互換のある検証用宿で受注・会話選択・帰宿・保存成功 |

IWA側の再現用テストは、IWAリポジトリで次のように実行します（各パスは使用するビルドの場所に置き換えてください）。

```powershell
python -X utf8 tests/Test-EngineCompatibility.py "C:\new\App" "C:\old\App" "C:\legacy\App\cardwirth-engine.exe" --legacy-iwa "C:\legacy\App"
```

実際に各クライアントを起動し、テスト専用宿のファイルの変更有無を検証します。IWAとREの差し替えは再起動時に行います。すべてのシナリオや過去のバージョンに対する互換性を保証するものではありません。hello導入前のIWAは事前確認機能を持たないため、対応外の新しい保存データでは使用しないでください。
