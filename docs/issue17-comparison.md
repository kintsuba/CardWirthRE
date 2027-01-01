# #17 カード使用と戦闘自動選択の比較記録（2027-01-01）

## 原版比較の状況

比較用の6作品を `python tests/card_battle_compatibility.py --export target/issue17-native-01` で用意した。REの観測を再現するには `python tests/card_battle_compatibility.py --record target/issue17-RE-20270101` を実行する（出力先は未作成のディレクトリを指定）。各フォルダーの `RE-observation.json` に行動確定時、各入力・応答、行動者・対象・残り回数・発火順を保存する。行動者の順は敏捷性と出目によって変わるため固定値とはしない。

| 形式 | キーコード | RE 1ラウンド目の発火順 | RE 2ラウンド目の発火順 | 原版観測 | 判断 |
| --- | --- | --- | --- | --- | --- |
| Classic | 一致 | global → hit-1 → dead-1 → global → hit-1 | global → hit-2 → dead-2 → victory | 1.50本体を確認できず未実施 | 既存を維持 |
| Classic | 不一致 | dead-1 | dead-2 → victory | 同上 | 同上 |
| NEXT | 一致 | global → hit-1 → dead-1 → global → hit-1 | global → hit-2 → dead-2 → victory | 1.60タイトル表示まで確認。入力は操作競合で中止 | 既存を維持 |
| NEXT | 不一致 | dead-1 | dead-2 → victory | 未実施 | 同上 |
| WSN | 一致 | global → hit-1 → dead-1 → global | global → hit-2 → dead-2 → victory | Py Reboot UIは未起動。固定版のメソッド試験のみ | RE既存を維持 |
| WSN | 不一致 | dead-1 | dead-2 → victory | 同上 | 同上 |

全6例でREは残数2・2から1・1になり、後続の攻撃も敵Aを指定したまま。実ダメージは先行する1回だけで、敵Bが残り、次のラウンドでBを倒して終了する。Classic/NEXTの撃破済み敵への発火順は、原版で差が確定するまでは変更しない。NEXTの比較用宿は隔離した既存の `target/issue17-next-40ed7762`。今回撮影した原版タイトルの画像は `target/issue17-native-10094954.png`。ユーザーの通常の宿は変更していない。

## Py Reboot の固定版メソッド比較

参照： [9bb61f1](https://github.com/k4nagatsuki/CardWirthPy-Reboot/tree/9bb61f1afaf7ffe2dd3d1a7a1dffd6a4d71ddced)。`tests/reboot_card_compatibility.py` はこの版から対象メソッドを抽出し、固定入力・代替UIで実行する。ゲーム本体での6例比較とは区別する。

- [deck.py](https://github.com/k4nagatsuki/CardWirthPy-Reboot/blob/9bb61f1afaf7ffe2dd3d1a7a1dffd6a4d71ddced/cw/deck.py#L281-L409)：残数3・手札1・山札2の技能カードで通常使用なら山札2、消費なし中断なら山札3。技能追加時に山札をシャッフル。
- [character.py](https://github.com/k4nagatsuki/CardWirthPy-Reboot/blob/9bb61f1afaf7ffe2dd3d1a7a1dffd6a4d71ddced/cw/character.py#L1231-L1257)：行動不能で引き直し、意識不明・麻痺・睡眠では配付予約を消去。呪縛だけの場合は保持。試験モードのWSNに限定して修正。
- 同ファイルの `is_effective` / `_get_targetingbonus_and_targets`：効果を個別に判定。回復と状態解除の複合、効果対象がない場合、単体・全体、召喚枠の空きと満杯を確認。試験モードのみ `DisSilence`・`FaceDown` の判定をPyに合わせた。
- [battle.py](https://github.com/k4nagatsuki/CardWirthPy-Reboot/blob/9bb61f1afaf7ffe2dd3d1a7a1dffd6a4d71ddced/cw/battle.py#L482-L501)：初期選択は陣営ごと、召喚獣と本体を個別のリストで処理した後、原版は初期分を通常の優先行動リストに合流させる。`Character.action` の実行終了ではリストを消去しない。`clear_action` とラウンド終了で除く。途中加入ではそれまでの対象を参照するため、実行済みの使用札を再取得せず、確定時の対象と効果種別を記録する。後から加入した召喚獣のリストは区別する。
- `tests/reboot_priority_history.py`：先行回復の実行前／後に回復可能な同行者を加入させる。どちらも回復予定が重複しないよう別の負傷者を選び、中断再開と連続実行でHPとラウンドが一致する。取消を挟む例では、取消済みの行動と補正が除かれることも確認した。途中加入で必要な履歴は版9として保存。版の偽装と旧REによる読込みを拒否し、保存内容を維持する。旧データでは実行済み履歴は再構成できないため、残りのキューから補う。

## 残作業

- Classic 1.50・NEXT 1.60・固定版Pyの本体で6例を行動確定から勝利まで比較する。今回の調査ではClassicの実行可能な本体が手元になく、NEXTは入力操作でユーザー操作との競合が検知された。Py Rebootソースは存在するがGUI依存の wx/pygame が環境にない。
- 固定版Pyの本体と同一のダイス系列・手札構築の完全比較、途中加入での召喚獣だけの複合ケースについては、さらに比較例を追加する。確認していない内容を完全互換とはしない。
- #17 は原版の比較が残っているため閉じない。
