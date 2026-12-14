# coverage-gate 規格

## 摘要

讀取 `llvm-cov export --format=text` JSON 報告與集中設定 [config/coverage.toml](../../../config/coverage.toml)，盤點 `src/` 全部自研正式 Rust 檔案（未載入以 `0%` 計），逐檔驗證 Line coverage 是否達門檻（預設 `90%`）；任一檔案未達標時回傳非零結束碼 `1`。

## 職責與邊界

本目標負責：

- 解析 `config/coverage.toml` 之 `threshold`、`whole_file` 排除與已核准的技術不可量測行數排除（`excluded_lines`）。
- 盤點 `src/` 下所有非 `test.rs` 之正式 `.rs` 檔，逐檔輸出 `[PASS]`／`[FAIL]` 與覆蓋率。

本目標不負責：

- 不執行測試或產生 `.profraw`（由 [coverage-run](../coverage-run/spec.md) 負責）。

## 公開介面

- `coverage-gate --repo <dir> --config <coverage.toml> --report <report.json>`：全部達標回傳 `0`，任一未達標回傳 `1`，參數或讀檔錯誤回傳 `2`。

## 實作設計

- 程式位置：`src/bin/coverage-gate.rs`（單元測試位於 `src/bin/coverage-gate/test.rs`）。
