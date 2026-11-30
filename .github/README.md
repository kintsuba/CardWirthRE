# CardWirthRE

CardWirthREは、クラシックとNEXTのシナリオを同じ宿で遊ぶためのRust製互換エンジンです。現在はα版に向けて開発中です。

## Windowsで遊びたい方へ

プレイヤー向けには **REIWA Windowsセット版** を配布する予定です。WindowsクライアントのIWAと、動作を確認したCardWirthREを一緒に収録し、IWAの起動だけで遊べる形を目指します。

## 開発する方へ

このリポジトリはエンジン、通信仕様、検証用のPythonクライアントを担当します。IWAはC#、WinUI 3、Win2Dを使い、別リポジトリで開発します。ゲームの状態や宿の保存はエンジン、描画・再生・入力はクライアントの担当です。独自クライアントも同じ通信仕様を利用できる設計です。

[α版の対象範囲と公開条件](https://github.com/kintsuba/cardwirth-reiwa/issues/1)

### 宿と編成の通信

エンジンの標準入出力でUTF-8のJSONを1行ずつ交換します。要求に `version: 1`、`command`、`inn_path` を含めます。

| コマンド | 追加の項目 | 操作 |
| --- | --- | --- |
| `inn_create` | `name` | 宿を新しく作成する |
| `inn_get` | | 保存済みの宿を開く |
| `inn_add_member` | `name`、`revision` | レベル1の冒険者を末尾に追加する。隊列は最大6人 |
| `inn_reorder` | `order`、`revision` | 現在の位置を0始まりで全員分並べる。`[1, 0]` は2人の順番を入れ替える |

応答の `result` には宿の `name`、`money`、隊列順の `members`（各要素に `name` と `level`）、`revision`、NEXTの中断データの有無を示す `has_checkpoint` が入ります。旧データの未登録名には `null` が入ります。失敗時には `error` が返ります。追加・並べ替えの際は読み込んだ `revision` を渡し、他のセッションが変更した場合は宿を読み直します。中断データがある場合は、冒険から帰宿するか中断データを破棄すると編成を変更できます。
