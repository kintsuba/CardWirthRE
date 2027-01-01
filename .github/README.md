# CardWirthRE ― 新時代のCardWirthエンジン

CardWirthREとは、令和の時代を乗り切れるCardWirthエンジンを目標に、2026年に開発を始めたエンジンです。

自動テストを導入するなど、可能な限りバグを生まないような堅牢な作りを目指しています。

## プレイヤーの皆様へ

[REIWA Windows セット版（x64）](https://github.com/kintsuba/IWA/releases) のアルファ版を配布しています。クラシック 1.50、NEXT 1.60、Py（WSN）のシナリオを同じパーティで遊べます。シナリオは別途ご用意ください。

新しく宿を作るほか、Py-Reboot、クラシック、NEXTの宿を取り込めます。クラシックとNEXTの宿の取り込みは試験対応です。冒険の中断データは引き継げないため、帰宿して保存してから取り込んでください。

荷物袋はパーティで共有します。NEXTの個人用バックパックを調べる場面では、分岐が変わることがあります。通常の技能カードは別の冒険者に渡せますが、NEXTのバックパック非対応の技能カードは習得者から外せません。

[配布サイト](https://kintsuba.github.io/cardwirth-reiwa-site/) · [操作ガイド](https://github.com/kintsuba/IWA/blob/main/docs/guide.md) · [セット版の不具合報告](https://github.com/kintsuba/IWA/issues)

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
