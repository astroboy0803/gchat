# cdp 規格

## 摘要

提供原廠 Chrome DevTools Protocol（CDP）的同步 JSON-RPC 傳輸抽象（`CdpTransport` trait）與基於 `--remote-debugging-pipe`（POSIX FD 3/4 `\0` 分隔幀）的實作，讓上層模組以零 TCP 埠、零非同步執行期的方式與原版 Chrome 溝通，並可在離線測試中注入假管線。

## 職責與邊界

本目標負責：

- 定義 `CdpTransport` trait（送出 JSON-RPC 請求、讀取並分派回應與事件）。
- 實作 `\0`（NUL）分隔的 JSON-RPC 幀編碼與解碼。
- 管理單調遞增 `id`、選用 `sessionId`（Target attach）、將非同步抵達的 CDP 事件收集入事件佇列供呼叫端查閱，並對應 `id` 回傳結果或協定錯誤。

本目標不負責：

- 不負責啟動或終止 Chrome 子行程（由 [chrome](../chrome/spec.md) 負責）。
- 不負責 `gemini.google.com` DOM 選擇器或業務邏輯（由 [gemini](../gemini/spec.md) 負責）。

## 使用情境

| 使用者或呼叫端 | 使用時機 | 要完成的結果 |
|---|---|---|
| `gemini` 模組 | 導向頁面、注入 JS、觀察網路事件 | 透過 `CdpClient::call` 送出 CDP 指令並取得 JSON 結果，或透過 `drain_events` 檢查已收到的網路事件 |
| 單元／整合測試 | 離線測試 `gemini` 與 `cli` | 注入記憶體假 `CdpTransport`，完全不啟動真實 Chrome |

## 依賴與前置條件

| 依賴或條件 | 用途 | 無法使用時的結果 |
|---|---|---|
| [serde / serde_json](../../dependencies/serde.md) | 編解碼 CDP JSON-RPC 請求、回應與事件 | 無效 JSON 回傳 `CdpError::Protocol` |
| [Google Chrome](../../dependencies/chrome.md) `--remote-debugging-pipe` | 實際執行時透過 FD 3/4 交換 `\0` 分隔 JSON | 管線提前關閉回傳 `CdpError::Closed` |

## 引用方式

| 項目 | 內容 |
|---|---|
| 封裝形式 | 內部 Rust 模組 `crate::cdp` |
| 加入方式 | 於 `src/lib.rs` 匯出 |
| 引用方式 | 真實 FD 建立 `FdPipeTransport`，多分頁透過 `SharedPipeTransport::fork` 取得獨立 handle，再建立 `CdpClient::new(transport)`，範例見 [examples.md](examples.md) |

## 公開介面

### 公開項目摘要

| 名稱 | 類型 | 用途 | 對應規格 | 必要內部流程 |
|---|---|---|---|---|
| `CdpTransport` | Trait | 抽象「送出一幀 JSON 字串／讀回一幀 JSON 字串」 | `CDP-01` | 無 |
| `PipeTransport<W, R>` | 結構 | 以 `\0` 分隔讀寫任意 `Write`/`BufRead`（對應 FD 3/4） | `CDP-01` | NUL 幀讀寫 |
| `FdPipeTransport` | 結構 | 真實 Unix FD 非阻塞讀寫與 poll deadline | `CDP-01` | NUL 幀讀寫 |
| `SharedPipeTransport<T>` | 結構 | 多分頁共用 pipe，隔離 command id 與 target session 事件 | `CDP-02`、`CDP-03` | 共用 pipe 分派 |
| `CdpClient<T>` | 結構 | 發送 CDP 指令、匹配 `id`、緩衝事件並回傳結果 | `CDP-02`、`CDP-03` | 事件緩衝與回應配對 |

## 行為規格

### 公開行為

#### CDP-01：NUL 分隔幀編解碼

適用條件：

- 底層 `Write` 與 `BufRead` 可正常讀寫。

輸入或觸發：

- 呼叫 `PipeTransport::send_frame(json)` 與 `recv_frame()`。

行為規則：

- `send_frame` 檢查字串不含 `\0` 且未超過單幀上限（預設 16 MiB，超過或含 `\0` 回傳 `CdpError::Protocol`），寫入位元組並附加單一 `\0` 後 `flush()`；真實 FD 讀寫一律受單調時鐘（`Instant`）deadline 與 `poll` 控制；記憶體 `PipeTransport` 僅用於離線重放，避免管線阻塞死鎖。
- `recv_frame` 持續以 deadline 讀取至下一個 `\0`，剝除尾端 `\0` 並驗證 UTF-8；遇到 0 位元組 EOF 回傳 `CdpError::Closed`；若收到半幀（未見 `\0`）即 EOF，回傳 `CdpError::Protocol("truncated frame")`；超過單幀上限或 deadline 分別回傳 `CdpError::Protocol` / `CdpError::Timeout`。

#### CDP-02：CDP 指令呼叫與事件緩衝

適用條件：

- `CdpClient` 持有有效 `CdpTransport`。

輸入或觸發：

- 呼叫 `call(method, params, session_id, timeout)`。

行為規則：

- 產生遞增正整數 `id`，組裝 `{"id": id, "method": method, "params": params}`（有 `session_id` 時附加 `"sessionId"`）並送出。
- 在單調時鐘 `timeout` 內持續讀取回應幀（並透過 `poll` 避免寫滿死鎖）：
  - 若幀含 `method`（沒有 `id`），視為 CDP 事件並存入有上限的內部事件佇列（預設 4,096 筆；滿時丟棄最舊非關鍵事件並記錄溢位計數），繼續等待目標 `id`。
  - 若幀的 `id` 與本次請求相符：有 `error` 欄位則回傳 `CdpError::Remote { code, message }`；有 `result` 則回傳該 `Value`（缺 `result` 視為空物件 `{}`）。
  - 超過 `timeout` 回傳 `CdpError::Timeout`；管線關閉回傳 `CdpError::Closed`。

#### CDP-03：取出緩衝事件

適用條件：

- 曾接收一筆以上 CDP 事件。

輸入或觸發：

- 呼叫 `drain_events()`。

行為規則：

- 依接收順序回傳並清空內部事件佇列（含 `method`、`params`、`session_id`）。

## 錯誤與失敗行為

| 情境 | 穩定錯誤或結果 | 必要資料 | 副作用與禁止行為 |
|---|---|---|---|
| Chrome 端回傳 CDP 錯誤 | `CdpError::Remote { code, message }` | 錯誤碼與訊息 | 不 panic |
| 管線中斷或 EOF | `CdpError::Closed` | 無 | 保留已緩衝事件供診斷 |
| 幀格式無效或含 NUL | `CdpError::Protocol(String)` | 解析原因 | 不送出殘缺幀 |
| 底層 I/O 失敗 | `CdpError::Io(io::Error)` | 原始錯誤 | 無 |

## 實作設計

### 實作位置與執行平台

| 項目 | 內容 |
|---|---|
| 程式位置 | `src/cdp/mod.rs`（單元測試位於 `src/cdp/test.rs`） |
| 執行平台與必要能力 | Rust 1.100+；macOS 與 Linux |

### 測試接點

| 要控制的條件 | 接點或替代介面 | 正式環境限制 |
|---|---|---|
| 真實 Chrome FD 3/4 管線 | `CdpTransport` trait 與 `PipeTransport<Cursor/Vec>` | 正式環境僅以真實 Chrome FD 3/4 注入 |

### 真實 FD deadline

真實 Chrome pipe 使用非阻塞 FD 與 libc::poll，讀寫共用單調時鐘 deadline；EINTR 重試仍遵守原 deadline。增量累積超過 max_frame_bytes 立即中止，不等待 NUL。

### 共用 pipe 分派

同一 Chrome 的多個 page client 共用一條 pipe：送出時配置全域唯一 command id，回覆還原呼叫端 id，事件依 target session 分派。跨 session 的回覆與事件須暫存，不得被其他 page 取走；事件佇列仍有上限，任何丟棄均納入 dropped_events。

### 對端中斷的跨平台分類

真實 FD 讀寫遇到 ConnectionReset 或 BrokenPipe 視同 EOF：送出回 Closed；接收未累積內容時回 Closed，已有非空半幀時回 truncated Protocol。其他 I/O 錯誤維持 Io。
