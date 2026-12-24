# Py スキン互換（部分対応）

対象は Py 形式のスキン（Skin.xml dataVersion 10–12）。旧バリアントの実行ファイル変換、PyLite固有拡張、全画面の原版UI再現は対象外。未指定の既存宿は従来の中世Ⅰ型を維持する。利用者が導入した素材のみを使い、スキン素材をREIWA配布物に同梱しない。

## 対応表

| 項目 | RE | IWA / 制限 |
| --- | --- | --- |
| スキンの識別・選択 | 宿のID/Type、Py環境とSkinVariablesの往復、SKINTYPE()、同Type切替 | 新規宿・既存宿選択、欠損警告、フォルダー/ZIP導入。中断・冒険中の切替は不可、定義XMLの変更を検知して続行・再開を拒否 |
| 世界観 | 明示TypeのWSN作品を明示スキン宿で照合。skinnameは参考情報のみ | 貼紙に反映。Typeがない旧作品は従来どおり。Rebootのフォルダー別Type割当は未対応 |
| 登録・世代交代 | 種族/性別/年代/素質/特徴、対向特徴、能力/耐性/初期資金、親EP/遺伝子/特殊型 | 登録定義、名前・顔素材、親選択。SampleTypesの自動生成・既存人物の自由編集は未対応 |
| 育成 | CW120VocationLevel、種族Coefficient、明示スキン宿の帰還時レベル/EP、年代進行/永眠 | 待機中に確認の上で年代変更/永眠。移動不能な習得技能がある場合は拒否 |
| システム称号 | 番号称号、literal/対応するregexのSystemCoupons | WSN所持分岐で部分対応。全Pyシステム称号を実称号として付与しない |
| 素材 | シナリオ・所持カード優先、選択スキン/共通素材、EffectBoosterのdirtype3 | 名前/顔、カスタム行動札画像、システム音と宿BGMの参照。全Resource/Image、Font、全解像度・表示名の再現は未対応 |
| 行動札 | ID -1〜7、山札、ターゲット、効果、キーコード、イベント、中断復帰 | 通常の戦闘UIで描画。特殊カードUseCardInBackpack等の完全再現は未確認 |
| 宿システム | Yado/Area/Package、限定Post/Event、VariablesKey別状態の保存 | 通常宿から固有宿画面を開く。既存UIへ接続。カスタムBackgroundAction、宿の特殊エリア -1〜-3、大型カード、debugOnly除外、カード置場・荷物袋への接続。売却・廃棄・全画面の再現は未対応 |
| 冒険ライフサイクル | 本編進行・帰還時成長、明示スキンに応じた素材と行動札 | Yado 04_StartScenarioの開始前イベントから本編に遷移。開始取消時は未保存。途中演出の完全再現、冒険中のキャンプ・トレード・ゲームオーバー・宿復帰イベントは未対応 |

## 検証

- Classic・BloodWirth・JUDGMENTのローカル実定義（dataVersion 10/11）。BloodWirthの黒曜の血族を作成、資金0、年代変更と永眠を確認。JUDGMENTの22種族の選択、裏メニュー→口調設定（丁寧口調の保存）、神仙型の親選択・EP消費、独自アクションカード画像と戦闘第2ラウンドを確認。検証用宿のみ使用。
- MedievalFantasy / Modern / Oedo / School / Monsters / ScienceFiction は合成定義と専用WSNでType制限を検証。後者5つの実スキン・外部スキンCyberMyth本体は未検証。
- BloodWirth付属『血の微睡み』の本来の開始条件は実装未完のWSNバージョン称号（＠Wsn.2）を要求する。通常の宿ではエンジンバージョン確認で終了する。実験専用宿にだけ称号を付けると、開幕→鏡→黒曜の矢の習得まで到達した。全ストーリー完走ではない。REがWSN全機能対応を保証するバージョン称号を一律付与することはしない。
- 自動テスト: tests/skin_*.py（tests/run.pyに登録）。IWAの実機検証スクリプト: Test-PySkinRegistration.py、Test-PySkinSystem.py、Test-PySkinImport.py、Test-PySkinAging.py。API例は [client-api.md](client-api.md)。
- Py資料: [スキン作成者向け解説](https://w.atwiki.jp/cwpy/pages/29.html)、[Rebootガイド](https://k4nagatsuki.bitbucket.io/cardwirthpy-reboot_help/07_skins/00_standard_skins.html)、[Rebootソース](https://github.com/k4nagatsuki/CardWirthPy-Reboot/tree/9bb61f1afaf7ffe2dd3d1a7a1dffd6a4d71ddced)。実装の残りは [Issue #124](https://github.com/kintsuba/CardWirthRE/issues/124) で管理する。
