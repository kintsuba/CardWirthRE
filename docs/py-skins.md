# Py スキン互換（部分対応）

Py形式のスキン（Skin.xml dataVersion 10–12）に部分対応しています。旧バリアントの実行ファイルの変換、PyLite独自の拡張、原版のすべての画面の再現は対象外です。スキンが未指定の既存宿では従来の中世Ⅰ型を使います。利用者が導入した素材だけを使い、スキンの素材はREIWAの配布物には含めません。

## 対応表

| 項目 | RE | IWA / 制限 |
| --- | --- | --- |
| スキンの識別・選択 | 宿ごとにIDとTypeを保持。Py形式の入出力でSkinVariablesを引き継ぐ。SKINTYPE()に対応し、同じTypeのスキンに切り替えられます。 | 新しい宿でも既存の宿でもスキンを選択でき、フォルダー・ZIPから導入できます。指定スキンがない場合は警告します。中断中や冒険中は変更できず、定義XMLが変更されると冒険の続行・再開を拒否します。 |
| 世界観 | Typeを指定したWSN作品と、スキンを選択した宿のTypeを照合。skinnameは参考情報のみです。 | 貼紙の受注条件に反映します。Typeがない旧作品は従来どおりです。Rebootのフォルダー別Type割当は未対応です。 |
| 登録・世代交代 | 種族、性別、年代、素質、特徴と対向する特徴、能力、耐性、初期資金を扱います。親のEPと遺伝子、特殊型にも対応します。 | 登録時にスキンの定義を使い、名前と顔素材、親を選べます。SampleTypesの自動生成や既存人物の自由編集は未対応です。 |
| 育成 | CW120VocationLevelと種族のCoefficientを使います。スキンを選択した宿で帰還したときのレベルとEP、年代の進行と永眠に対応します。 | 待機中の冒険者は確認の上で年代変更・永眠ができます。移動できない習得技能がある場合は拒否します。 |
| システム称号 | 番号称号、通常文字列または対応する正規表現によるSystemCouponsを扱います。 | WSNの称号所持分岐に部分対応します。Pyのシステム称号をすべて実際の称号として冒険者に付与するわけではありません。 |
| 素材 | シナリオ・所有カードの素材を優先し、選択中のスキンと共通素材を参照します。EffectBoosterのdirtype3にも対応します。 | 名前・顔、独自アクションカード画像、システム音と宿BGMを参照できます。Resource/ImageやFontの全項目、すべての解像度・表示名の再現は未対応です。 |
| アクションカード | ID -1〜7、山札、対象、効果、キーコード、イベントを扱い、中断からの再開にも対応します。 | 通常の戦闘画面で表示します。特殊カードUseCardInBackpackなどの完全再現は未確認です。 |
| 宿システム | Yado/Area/Packageと一部のPost/Eventに対応します。VariablesKeyごとに状態を保存します。 | 通常の宿から専用の宿画面を開き、BackgroundAction、特殊エリア -1〜-3、大型カード、カード置場と荷物袋への接続を扱います。debugOnlyカードは表示しません。売却・廃棄やすべての画面の再現は未対応です。 |
| 冒険の開始と帰還 | 本編を進め、帰還時の成長を処理します。選択したスキンの素材とアクションカードに対応します。 | Yado 04_StartScenarioの開始前イベントを経て本編に進みます。開始を取り消すと宿には保存しません。途中演出の完全再現、冒険中のキャンプ・トレード・ゲームオーバー・宿復帰イベントは未対応です。 |

## 検証

- ローカルにあるClassic・BloodWirth・JUDGMENTの定義（dataVersion 10/11）で検証しました。BloodWirthの黒曜の血族を作成、資金0、年代変更と永眠を確認しました。JUDGMENTの22種族の選択、裏メニュー→口調設定（丁寧口調の保存）、神仙型の親選択・EP消費、独自アクションカード画像と戦闘第2ラウンドを確認しました。検証用の宿だけを使いました。
- MedievalFantasy / Modern / Oedo / School / Monsters / ScienceFiction は検証用に作成した定義と専用WSNでTypeの制限を確認しました。Modern、Oedo、School、Monsters、ScienceFictionの実際のスキン本体と、外部スキンCyberMythは未検証です。
- BloodWirth付属『血の微睡み』は開始時に、REがまだ一律には付与していないWSNのバージョン称号（＠Wsn.2）を確認します。通常の宿ではこの確認で終了します。検証用の宿にだけその称号を付けた場合は、冒頭の場面から鏡を経て「黒曜の矢」を習得するところまで進めました。物語全体を最後までプレイしたわけではありません。REがWSNの全機能に対応していると示すバージョン称号は一律には付与しません。
- 自動テスト: tests/skin_*.py（tests/run.pyに登録）。IWAの実機検証スクリプト: Test-PySkinRegistration.py、Test-PySkinSystem.py、Test-PySkinImport.py、Test-PySkinAging.py。API例は [client-api.md](client-api.md)。
- Py資料: [スキン作成者向け解説](https://w.atwiki.jp/cwpy/pages/29.html)、[Rebootガイド](https://k4nagatsuki.bitbucket.io/cardwirthpy-reboot_help/07_skins/00_standard_skins.html)、[Rebootソース](https://github.com/k4nagatsuki/CardWirthPy-Reboot/tree/9bb61f1afaf7ffe2dd3d1a7a1dffd6a4d71ddced)。未対応の機能は [Issue #124](https://github.com/kintsuba/CardWirthRE/issues/124) で管理する。
