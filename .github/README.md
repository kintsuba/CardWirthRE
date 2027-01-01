# CardWirthRE ― 新時代のCardWirthエンジン

CardWirthREとは、令和の時代を乗り切れるCardWirthエンジンを目標に、2026年に開発を始めたエンジンです。

自動テストを導入するなど、可能な限りバグを生まないような堅牢な作りを目指しています。

## プレイヤーの皆様へ

2027年1〜2月を目標に、[IWA の Releases](https://github.com/kintsuba/IWA/releases) で REIWA Windows セット版（x64）のα版を配布する予定です。

新しく作った宿で、クラシック1.50とNEXT1.60の検証済みの作品を同じ冒険者で遊べます。荷物袋はパーティで共有します。通常の技能は宿で別の冒険者に渡せますが、NEXTのバックパック非対応の技能は習得者から外せません。

Py専用のWSNは読み込めますが、試験対応でα版の動作保証の対象外です。既存の宿の取り込みもα版の確認対象外です。元の宿は保管しておいてください。

## 開発者の皆様へ

CardWirthREはシナリオの進行、ゲーム内の判定、宿データの保存を担当し、JSON Linesでクライアントと通信します。

画面表示やプレイヤーの操作、音声再生はクライアントが担当します。ブラウザなどの独自クライアントには、ローカルのエンジンと通信する仕組みが必要です。

現状kintsubaはWindows版として[IWA](https://github.com/kintsuba/IWA)の開発に注力しているため、スマホ版やブラウザ版のクライアントを作ってくださる方を募集しております。API仕様は以下を参照してください。  

[クライアントAPIリファレンス（GitHub Pages）](https://kintsuba.github.io/CardWirthRE/api/) · [詳しい通信仕様](../docs/client-api.md) · [互換性について](../docs/client-api-compatibility.md)

AIにクライアントの実装を依頼するときは、[llms.txt](https://kintsuba.github.io/CardWirthRE/llms.txt) を渡してください。資料を1ファイルで読み込ませる場合は [llms-full.txt](https://kintsuba.github.io/CardWirthRE/llms-full.txt) を利用できます。

## 謝辞

CardWirth REIWA の開発にあたって、原作と先行エンジンの仕様や挙動を参考にしています。

- [CardWirth](https://cardwirth.net/office/message.php) の groupAsk の皆さん
- [CardWirthNext](https://lyna.space/cardwirth/) の Lyna さん
- [CardWirthPy](https://github.com/shiwano/cwpy/blob/master/ReadMe.txt) の logの中の人さんと開発に携わった皆さん
- [CardWirthPy Reboot](https://github.com/k4nagatsuki/CardWirthPy-Reboot) の長月さんとコントリビューターの皆さん
- [CardWirthPy_C](https://github.com/kaadowaasu/CardWirthPy_C) の kaadowaasu さんとコントリビューターの皆さん

CardWirth を作り、遊び続けられるように手を入れてきた皆さんに感謝します。シナリオ作者、検証や情報整理に携わってきた皆さんにも、ありがとうございます。

## ライセンス

CardWirthRE の自作コードとドキュメントは [MIT License](../LICENSE) です。
CardWirthPy Reboot 由来の箇所は [出典とライセンス](../THIRD-PARTY-SOURCE.txt)、Rust の依存ライブラリは [第三者ライセンス一覧](../THIRD-PARTY-NOTICES.txt) を参照してください。
原作の画像・音声、フォント、第三者のシナリオは、この MIT License の対象外です。
