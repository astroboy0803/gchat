# file_lock 規格

## 摘要

提供基於 Unix `flock` 的非阻塞獨佔檔案鎖，確保同一個 `gchat` 資料目錄與 Chrome Profile 在同一時間僅由單一行程存取，避免多 Agent 並行操作造成 Profile 損毀或對話串線。

## 職責與邊界

本目標負責：

- 於指定鎖檔路徑取得非阻塞獨佔鎖（`LOCK_EX | LOCK_NB`），並在 Guard Drop 時自動釋放。
- 鎖定失敗（已被其他行程持有）時回傳明確的 `Busy` 錯誤，不無止盡阻塞。

本目標不負責：

- 不負責跨機器分散式鎖定。
- 不負責實作任務排隊佇列（呼叫端可依明確錯誤自行決定重試）。

## 使用情境

| 使用者或呼叫端 | 使用時機 | 要完成的結果 |
|---|---|---|
| `cli` 分派層 | 執行 `login`、`models`、`ask`、`sessions` 前 | 取得獨佔鎖；若已有另一 `gchat` 執行中，立即報錯退出 |

## 依賴與前置條件

| 依賴或條件 | 用途 | 無法使用時的結果 |
|---|---|---|
| [libc](../../../dependencies/libc.md) `flock` | 取得與釋放非阻塞獨佔鎖 | 回傳 `LockError::Io` |
| [atomic_file](../atomic_file/spec.md) | 確保鎖檔父目錄為 `0700` | 回傳 `LockError::Io` |

## 引用方式

| 項目 | 內容 |
|---|---|
| 封裝形式 | 內部 Rust 模組 `crate::tools::file_lock` |
| 加入方式 | 於 `src/tools/mod.rs` 匯出 |
| 引用方式 | 呼叫 `FileLock::try_acquire(path)` 並持有回傳之 Guard，範例見 [examples.md](examples.md) |

## 公開介面

### `FileLock::try_acquire(path: &Path) -> Result<FileLock, LockError>`

嘗試對指定鎖檔取得非阻塞獨佔鎖。

對應規格：`FL-01`

#### 輸入

| 名稱 | 型別 | 必要性 | 預設值 | 限制與說明 |
|---|---|---|---|---|
| `path` | `&Path` | 必要 | 無 | 鎖檔路徑（如 `<data-dir>/gchat.lock`） |

#### 輸出

| 型別或結果 | 說明 |
|---|---|
| `Result<FileLock, LockError>` | 成功回傳持有鎖之 `FileLock` Guard；Drop 時自動釋放 |

#### 失敗

| 情境 | 穩定錯誤或結果 |
|---|---|
| 鎖已被其他行程或另一未釋放之 `FileLock` 持有 | `LockError::Busy(PathBuf)` |
| 目錄建立、開檔或系統呼叫失敗 | `LockError::Io(io::Error)` |

## 行為規格

### 公開行為

#### FL-01：非阻塞獨佔鎖定與自動釋放

適用條件：

- 目標路徑具備有效父目錄。

輸入或觸發：

- 呼叫 `FileLock::try_acquire(path)`，以及後續 Drop `FileLock`。

行為規則：

- 先透過 `ensure_private_dir` 確保父目錄為 `0700`，以 `0600` 開啟或建立鎖檔。
- 呼叫 `flock(fd, LOCK_EX | LOCK_NB)`；若 `errno` 為 `EWOULDBLOCK` 或 `EAGAIN`，回傳 `LockError::Busy`。
- Guard Drop 時釋放鎖並關閉檔案描述符；釋放後同一路徑可立即再次取得鎖。

輸出與副作用：

- 建立權限為 `0600` 的鎖檔，持有期間阻擋其他並發取得。

失敗或禁止行為：

- 不得在鎖被佔用時強制刪除鎖檔或強行覆蓋。

## 錯誤與失敗行為

| 情境 | 穩定錯誤或結果 | 必要資料 | 副作用與禁止行為 |
|---|---|---|---|
| 已被佔用 | `LockError::Busy(path)` | 鎖檔路徑 | 不破壞既有鎖持有者狀態 |
| I/O 或權限錯誤 | `LockError::Io(err)` | 原始 `io::Error` | 不殘留開啟的 fd |

## 實作設計

### 實作位置與執行平台

| 項目 | 內容 |
|---|---|
| 程式位置 | `src/tools/file_lock.rs`（單元測試位於 `src/tools/file_lock/test.rs`） |
| 執行平台與必要能力 | Rust 1.100+；macOS 與 Linux（Unix `flock`） |
