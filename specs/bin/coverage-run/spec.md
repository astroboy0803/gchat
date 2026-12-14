# coverage-run 規格

## 摘要

以 `RUSTFLAGS="-C instrument-coverage"` 離線執行 `cargo test --locked --offline` 全部預設測試執行檔，合併 `.profraw` 並呼叫 `llvm-cov export --format=text` 輸出覆蓋率 JSON 報告供 [coverage-gate](../coverage-gate/spec.md) 判定。

## 職責與邊界

本目標負責：

- 建置並執行所有預設測試二進位檔（`#[ignore]` 顯式測試不執行）。
- 呼叫 `llvm-profdata merge -sparse` 與 `llvm-cov export`（排除 `test.rs`、`tests/`、`.cargo/`）。

本目標不負責：

- 不判定門檻是否通過（由 `coverage-gate` 負責）。

## 公開介面

- `coverage-run --repo <dir> --work-dir <dir> --report <report.json> --llvm-cov <path> --llvm-profdata <path>`：成功回傳 `0`，任一階段失敗回傳 `1`。

## 實作設計

- 程式位置：`src/bin/coverage-run.rs`（單元測試位於 `src/bin/coverage-run/test.rs`）。
