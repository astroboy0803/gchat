# 專案測試要求

本文件補充本專案 Rust 測試的具體要求；BDD／TDD、執行分類、資料安全、coverage 門檻與完成回報依 [SDD 規範](../sdd/standard.md#開發與測試)。

## 測試載入與定位

配置與命名依[程式與文件配置](structure.md#測試配置)。單元測試由所屬模組以 `#[cfg(test)] mod test;` 載入，`test.rs` 內的案例以 `#[test]` 標示。入口檔或多個模組共用目錄而有路徑衝突時，以 `#[path = "..."]` 指定各自所屬的 `test.rs`。

| 類型 | test-spec.md 中的定位格式 |
|---|---|
| Rust 單元測試 | 實際 `test.rs` 路徑／`<測試模組路徑>::<測試函式名稱>` |
| Rust 整合測試 | 實際測試檔路徑／`<測試模組路徑>::<測試函式名稱>`；根層函式可省略模組前綴 |

## 測試執行與核對

- 建置與測試一律使用 `--locked`，依受版控的 `Cargo.lock` 執行，不在執行過程自動改動依賴版本。
- **預設測試（`cargo test --locked`）**：完全離線，透過可注入的假 CDP 管線（Mock/Fake Pipe Transport）、暫存目錄與合成 DOM 回應執行；絕不啟動真實 Chrome、不讀寫真實使用者 Profile、不連網、不消耗額度。
- **顯式測試（`#[ignore]`）**：啟動真實 Google Chrome、驗證真實 `gemini.google.com` DOM 選擇器、真實登入態跨日恢復與無頭 Linux ARM64 實機測試，一律標示 `#[ignore]` 排除於預設執行之外；執行前須依對應 `test-spec.md` 條件取得使用者明示授權，並以 `cargo test --locked --test <目標名稱> <完整測試名稱> -- --ignored --exact` 執行。
- library 單元測試使用 `cargo test --locked --lib`，binary 單元測試使用 `cargo test --locked --bin <名稱>`；整合測試使用 `cargo test --locked --test <目標名稱>`。
- 搬移、更名或拆分測試時，前後以 `cargo test --locked -- --list` 核對案例與目標，確認沒有遺漏或重複載入。

## Coverage 範圍與設定

- 納入 `src/` 全部正式 Rust 程式，含 binary 入口與自研開發驗收工具；逐檔 Line coverage 門檻為 **90%**。
- 不納入 `tests/`、獨立 `test.rs` 測試檔、第三方依賴與建置產物。
- 量測與判定集中設定於 `config/coverage.toml`，工具位於 `src/bin/`（`coverage-run` 與 `coverage-gate`）。未達 90% 門檻時 gate 須回傳非零結束碼。
