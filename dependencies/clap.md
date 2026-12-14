# clap

## 基本資訊

| 項目 | 內容 |
|---|---|
| 類別 | Rust 直接依賴 |
| 精確版本與來源 | `clap`（2026-12-14 crates.io 最新版 `4.6.10`；`https://crates.io/crates/clap`）；精確鎖定版本待 P1.1 產生 `Cargo.lock` 後更新 |
| 用途 | 解析 `gchat` 子指令（`login`、`models`、`ask`、`sessions`）、旗標、環境變數預設值與說明訊息 |
| 查證方式與日期 | `2026-12-14`；crates.io 官方資訊查核（實際 `Cargo.lock` 鎖定與建置待 P1.1） |

### 官方文件

- crates.io 套件頁：`https://crates.io/crates/clap`
- 官方文件：`https://docs.rs/clap`

### 已核對契約與限制

- 僅啟用必要 feature（`derive`），不啟用多餘可選功能。
- 解析錯誤時由 `gchat` 統一轉換為穩定非零結束碼與精簡錯誤訊息。

### 適用 Patch

無

## 基本使用方式

於 `src/cli/` 使用 `#[derive(Parser)]` 與 `#[derive(Subcommand)]` 定義子指令與參數契約。
