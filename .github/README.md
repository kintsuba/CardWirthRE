# CardWirthRE

CardWirthREは、クラシックとNEXTのシナリオを同じ宿で遊ぶためのRust製互換エンジンです。現在はα版に向けて開発中です。

## Windowsで遊びたい方へ

プレイヤー向けには **REIWA Windowsセット版** を配布する予定です。WindowsクライアントのIWAと、動作を確認したCardWirthREを一緒に収録し、IWAの起動だけで遊べる形を目指します。

## 開発する方へ

このリポジトリはエンジン、通信仕様、検証用のPythonクライアントを担当します。IWAはC#、WinUI 3、Win2Dを使い、別リポジトリで開発します。ゲームの状態や宿の保存はエンジン、描画・再生・入力はクライアントの担当です。独自クライアントも同じ通信仕様を利用できる設計です。

[α版の対象範囲と公開条件](https://github.com/kintsuba/cardwirth-reiwa/issues/1)

### クライアントAPI

[クライアントAPIリファレンス](../docs/client-api.md)に、コマンド一覧と実際の送信・応答JSONを掲載しています。IWAや独自UIの実装では、まずこのリファレンスを参照してください。GitHubのファイル表示で「Raw」を開くと、AIに渡せるMarkdownを取得できます。
