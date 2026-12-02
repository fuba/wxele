# 印刷の自動縮小の照合（2026-11-08）

一次資料: [LibreOffice Calc の printfun.cxx](https://github.com/LibreOffice/core/blob/master/sc/source/ui/view/printfun.cxx)。この調査は仕様・挙動の確認に用い、実装は Rust のページ分割処理に基づく。

- 複数の印刷範囲では `CalcZoom` が範囲ごとに呼ばれる。現行の範囲別計算を維持する。
- `ZOOM_MIN` は10で、倍率と探索の値は整数。通常の倍率もこの基準で下限を処理している。自動縮小は10〜100%の整数％を選択する形にそろえる。
- 幅だけの制限で縦が複数ページになる場合、少し低い整数倍率で縦ページ数が減るかを確認して採用している。末尾だけのページを避ける処理を実装する。

現実装では10%でも指定ページ数に入らない場合をエラーとして明示する。ページ境界の寸法、ヘッダー・フッター、最低倍率付近の失敗時の扱いまで参考実装と同じという検証は完了していない。Excel・LibreOffice の実機比較を継続する。

検証では、整数倍率の実グリフサイズ、10%の成功境界とその直下、異なる印刷範囲の倍率、末尾ページが減る場合と減らない場合、行列見出しで本文領域が消えないことを確認する。

`scripts/verify-excel-pagination.ps1` では `-Locale ja-JP` などで Wxele の出力ロケールを固定できる。 `-VisualOutput` と `-VisualDiff` に `-AllowVisualDifferences` を加えると、画像と差分は保存し、終了コードはページ数と用紙寸法で判定する。画像も完全一致させる場合は `-AllowVisualDifferences` を省く。

2026-11-14 に Windows 開発版で `examples/複数の印刷範囲.xlsx` を `--export-print` と `--verify-printer-pdf` で出力した。独立した PDF 情報ツールで両方とも A4 縦の2ページと確認した。用紙寸法は直接出力が 595.28 × 841.89 pt、Microsoft Print to PDF が 595.32 × 841.92 pt（600 dpi）。入力ファイルの SHA-256 は出力前後で一致した。今回の結果は Windows の出力経路の比較であり、Excel 自体の参照出力は未取得。
