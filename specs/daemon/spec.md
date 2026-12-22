# daemon 規格

## 摘要

實作短命按需本機協調 Daemon（透過 `0600` Unix Domain Socket `<data-dir>/gchat.sock` 溝通，零 TCP 埠），負責持有單一原版 Chrome 實例、分配多分頁 CDP Target、執行全域 10 秒送出節流閘門、同 `session_id` 自動串行排隊，以及於無任務閒置滿指定秒數後自動關閉 Chrome 與自身行程。

## 職責與邊界

本目標負責：

- **全域送出節流閘門（Pacing Gate）**：預設每 `10` 秒（可設定 `min_interval_secs`）才放行 1 個新請求進入新分頁送出，無論前一個分頁是否已生成完畢。
- **同 `session_id` 串行排隊**：若同一持續對話 `session_id` 已有進行中任務，後續同 `session_id` 請求自動排隊等待前一輪完成；不同 `session_id` 或 `--once` 任務可在不同分頁重疊執行。
- **按需啟動與閒置自動關閉**：無背景 Daemon 時由 CLI 按需喚起；所有分頁任務完成且持續閒置達 `idle_secs`（預設 `120` 秒）後，主動關閉 Chrome process group、移除 socket 並安全退出。
- **安全邊界**：Socket 檔僅建於 `0700` 資料目錄內且權限 `0600`，絕不綁定 TCP 埠；`gchat login` 執行前若短命 Daemon 存在，須先優雅關閉以釋放 Profile 獨佔鎖。

本目標不負責：

- 不作為開機常駐服務，也不對外暴露 HTTP/MCP 介面。
- 不實作 Gemini 網頁 DOM 操作（委派給 [gemini](../gemini/spec.md)）。

## 使用情境

| 使用者或呼叫端 | 使用時機 | 要完成的結果 |
|---|---|---|
| 多個 Agent（`agy` / `codex`） | 同時送出不同對話或 `--once` 請求 | 每 10 秒放行 1 個進入同一個原版 Chrome 的新分頁重疊執行，互不搶 Profile |
| 同一個 Agent | 對同一 `session_id` 連續送出追問 | 自動串行等待前一輪完成再執行下一輪，不串線 |

## 依賴與前置條件

| 依賴或條件 | 用途 | 無法使用時的結果 |
|---|---|---|
| [file_lock](../tools/file_lock/spec.md) | 確保同一資料目錄僅 1 個短命 Daemon 持有 Chrome Profile | 已有 Daemon 時改連線既有 socket |
| [chrome](../chrome/spec.md)、[cdp](../cdp/spec.md)、[gemini](../gemini/spec.md) | 啟動原版 Chrome 並於各分頁執行業務操作 | 回傳對應錯誤碼 |

## 引用方式

| 項目 | 內容 |
|---|---|
| 封裝形式 | 內部 Rust 模組 `crate::daemon` |
| 加入方式 | 於 `src/lib.rs` 匯出 |
| 引用方式 | 透過 `PacingGate`、`SessionCoordinator`、`DaemonServer` 與 `DaemonClient`，範例見 [examples.md](examples.md) |

## 公開介面

### 公開項目摘要

| 名稱 | 類型 | 用途 | 對應規格 | 必要內部流程 |
|---|---|---|---|---|
| `PacingGate` | 結構 | 全域 N 秒節流閘門（可注入時鐘與等待函式） | `DM-01` | 無 |
| `SessionCoordinator` | 結構 | 管理同 `session_id` 串行鎖與活躍任務計數 | `DM-02` | 無 |
| `IdleTracker` | 結構 | 追蹤最後活躍時間並判斷是否達閒置關閉條件 | `DM-03` | 無 |
| `DaemonServer` / `DaemonClient` | 結構 | 本機 `0600` Unix Domain Socket 請求分派與關閉控制 | `DM-04` | 無 |

## 資料契約

Unix socket 每行一筆 JSON，`op` 使用 snake_case：

| op | 額外欄位 | 業務結果 |
|---|---|---|
| `ping` | 無 | pong |
| `shutdown` | 無 | shutting_down |
| `models` | `chrome_bin: Option<PathBuf>`、`use_xvfb: bool` | `Vec<ModelInfo>` |
| `ask` | 同 models，另含 `request: AskRequest` | `AskResponse` |

業務資料型別依 [gemini](../gemini/spec.md)。回覆為 `{ok: bool, message: String}`；控制回覆的 message 為上表文字，業務回覆的 message 為序列化的 `Result<業務結果, GeminiError>`。CDP I/O 錯誤保留文字並轉為 Protocol，模型、限流、逾時與不確定錯誤保持分類。送出後 socket 失聯視為不確定，不自動重送，並保留已知 conversation_url。

## 行為規格

### 公開行為

#### DM-01：全域送出節流閘門（10 秒放行 1 個）

行為規則：

- 維護全域 `next_allowed_at` 單調時間點。
- 每次呼叫 `acquire()` 時，原子保留下一個放行時間槽：若目前時間 `< next_allowed_at`，則等待至 `next_allowed_at`，並將 `next_allowed_at` 推進 `min_interval`（預設 10 秒）；若目前時間 `>= next_allowed_at`，立即放行並將 `next_allowed_at` 設為 `now + min_interval`。
- 不論前一個分頁是否已完成，時間一到即放行下一個請求進入新分頁。

#### DM-02：同 `session_id` 串行、不同對話可重疊

行為規則：

- `--once`（無 `session_id`）請求不需等待任何 session 鎖，通過 `PacingGate` 後即可進入新分頁重疊執行。
- 帶 `session_id` 的請求須先取得該 `session_id` 專屬鎖，確保同一持續對話同一時間僅 1 輪在執行；不同 `session_id` 互不阻塞。

#### DM-03：閒置自動關閉

行為規則：

- 只要活躍任務數 `> 0`，不得觸發閒置關閉。
- 當活躍任務數降為 `0` 且距離最後任務結束已達 `idle_secs`（預設 120 秒），觸發優雅關閉：關閉 Chrome process group、移除 `gchat.sock`、釋放 `FileLock` 並退出。

#### DM-04：Unix Domain Socket 安全通訊與停機

行為規則：

- 監聽 `<data-dir>/gchat.sock`，建立後立即設定權限 `0600`。
- 收到 `shutdown` 指令時停止接受新請求，待進行中任務結束或逾時後優雅關閉 Chrome 與 Daemon。

## 實作設計

### 實作位置與執行平台

| 項目 | 內容 |
|---|---|
| 程式位置 | `src/daemon/mod.rs`（單元測試位於 `src/daemon/test.rs`） |
| 執行平台與必要能力 | Rust 1.100+；Unix Domain Socket（`std::os::unix::net`）與標準多執行緒同步原語 |

### 業務請求與按需啟動

DaemonRequest 提供 Models 與 Ask，包含 Chrome 路徑與 xvfb 選項，Ask 攜帶完整 AskRequest。CLI 以 Unix socket 連線；未啟動時由目前執行檔按需啟動背景程序。背景程序持有獨立的 daemon.lock，僅鎖持有者可建立／清理 socket。Models 與 Ask 都經 PacingGate；Ask 以 conversation_url 作為同一對話的協調鍵。閒置秒數由啟動參數指定，活躍或排隊中任務不得觸發閒置關閉；關閉時釋放持有的 Chrome 與 socket。

模型資料可含選用 description；舊資料未提供時視為 None。Profile 鎖衝突由 CLI 等待 socket 啟動後判斷，避免將正常 daemon 啟動競爭誤判成使用者登入鎖。
