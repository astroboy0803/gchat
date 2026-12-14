# serde / serde_json

## 基本資訊

| 項目 | 內容 |
|---|---|
| 類別 | Rust 直接依賴 |
| 精確版本與來源 | `serde`（2026-12-14 crates.io 最新版 `1.0.230`；`https://crates.io/crates/serde`）、`serde_json`（最新版 `1.0.157`；`https://crates.io/crates/serde_json`）；精確鎖定版本待 P1.1 產生 `Cargo.lock` 後更新 |
| 用途 | 序列化／反序列化 CDP JSON-RPC 訊息、本機 `sessions.json` 狀態檔與 CLI `--json` 輸出 |
| 查證方式與日期 | `2026-12-14`；crates.io 官方資訊查核（實際 `Cargo.lock` 鎖定與建置待 P1.1） |

### 官方文件

- `serde`：`https://docs.rs/serde`
- `serde_json`：`https://docs.rs/serde_json`

### 已核對契約與限制

- `serde` 僅啟用 `derive` feature。
- `serde_json` 解析失敗須明確回傳結構化錯誤，不得 panic。

### 適用 Patch

無

## 基本使用方式

用於 `src/cdp/` 編解碼 CDP JSON-RPC 幀、`src/session/` 讀寫 `sessions.json`，以及 `src/cli/` 格式化 `--json` 輸出。
