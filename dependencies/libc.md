# libc

## 基本資訊

| 項目 | 內容 |
|---|---|
| 類別 | Rust 直接依賴 |
| 精確版本與來源 | `libc`（2026-12-14 crates.io 最新版 `0.2.191`；`https://crates.io/crates/libc`）；精確鎖定版本待 P1.1 產生 `Cargo.lock` 後更新 |
| 用途 | 提供 Unix（macOS／Linux）低階系統呼叫：`pipe`、`dup2`（將管線掛接至 Chrome 子行程 FD 3/4）與 `flock`（Profile 獨佔檔案鎖） |
| 查證方式與日期 | `2026-12-14`；crates.io 官方資訊查核（實際 `Cargo.lock` 鎖定與建置待 P1.1） |

### 官方文件

- crates.io 套件頁：`https://crates.io/crates/libc`
- 官方文件：`https://docs.rs/libc`

### 已核對契約與限制

- 僅限用於 `src/chrome/`（子行程 `pre_exec` 碰撞安全掛接 FD 3/4 與 `setpgid` 建立獨立 process group）與 `src/tools/file_lock.rs`（`flock` 非阻塞鎖），以及 `src/cdp/`（`poll` 逾時讀取），不散布於業務邏輯模組。
- 所有 `unsafe` 呼叫須集中封裝並逐一驗證回傳值與 `errno`；`pre_exec` 內僅允許 async-signal-safe 系統呼叫（禁止記憶體配置、日誌與 mutex）。

### 適用 Patch

無

## 基本使用方式

於 `CommandExt::pre_exec` 中以 `libc::dup2` 將匿名管線對應至 FD 3 與 FD 4，並於 `file_lock.rs` 以 `libc::flock(fd, LOCK_EX | LOCK_NB)` 確保單一併發。
