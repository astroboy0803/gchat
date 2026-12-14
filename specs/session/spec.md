# session 規格

## 摘要

管理本機持續多輪對話索引檔（`sessions.json`），保存 `session_id` 與 Gemini 網頁 `conversation_url`、上次使用模型及更新時間的對應關係，支援安全原子讀寫、查詢、列舉與移除。

## 職責與邊界

本目標負責：

- 讀取與以 `0600` 權限原子寫入 `sessions.json`。
- 提供 `get`、`upsert`、`list`、`remove` 操作與驗證 `session_id`／`conversation_url` 格式。

本目標不負責：

- 不儲存原始對話全文或登入憑證。
- 不刪除 Gemini 雲端上的歷史對話。

## 使用情境

| 使用者或呼叫端 | 使用時機 | 要完成的結果 |
|---|---|---|
| `cli`（`ask`） | 延續多輪或建立新對話後 | 依 `session_id` 查得 `conversation_url` 與 `last_model`，或在完成後原子更新 |
| `cli`（`sessions`） | 使用者查詢或清理本機清單 | 列出所有本機 session 或移除指定 `session_id` |

## 依賴與前置條件

| 依賴或條件 | 用途 | 無法使用時的結果 |
|---|---|---|
| [serde / serde_json](../../dependencies/serde.md) | 解析與序列化 `sessions.json` | JSON 損毀時回傳 `SessionError::Corrupt` |
| [atomic_file](../tools/atomic_file/spec.md) | 以 `0600` 權限原子寫入檔案 | 寫入失敗時回傳 `SessionError::Io`，保留原檔 |

## 引用方式

| 項目 | 內容 |
|---|---|
| 封裝形式 | 內部 Rust 模組 `crate::session` |
| 加入方式 | 於 `src/lib.rs` 匯出 |
| 引用方式 | 建立 `SessionStore::new(path)` 並呼叫公開方法，範例見 [examples.md](examples.md) |

## 公開介面

### 公開項目摘要

| 名稱 | 類型 | 用途 | 對應規格 | 必要內部流程 |
|---|---|---|---|---|
| `SessionStore::load` | 方法 | 讀取 `sessions.json`（不存在時回傳空表） | `SS-01` | 無 |
| `SessionStore::get` | 方法 | 依 `session_id` 查詢單筆紀錄 | `SS-01` | 無 |
| `SessionStore::upsert` | 方法 | 新增或更新單筆 session 並原子寫回 | `SS-02` | 無 |
| `SessionStore::list` | 方法 | 依更新時間降冪列舉全部 session | `SS-03` | 無 |
| `SessionStore::remove` | 方法 | 移除指定 `session_id` 並原子寫回 | `SS-04` | 無 |

## 資料契約

### `sessions.json`

| 欄位 | 型別 | 必要性 | 限制 | 說明 |
|---|---|---|---|---|
| `version` | `u32` | 必要 | 固定為 `1` | 檔案格式版本 |
| `sessions` | `BTreeMap<String, SessionRecord>` | 必要 | key 為非空 `[a-zA-Z0-9_-]{1,64}` | 本機 session 對照表 |

### `SessionRecord`

| 欄位 | 型別 | 必要性 | 限制 | 說明 |
|---|---|---|---|---|
| `conversation_url` | `String` | 必要 | 必須以 `https://gemini.google.com/` 開頭 | Gemini 網頁對話網址 |
| `model` | `Option<String>` | 選填 | 非空字串 | 該對話最近一次成功確認使用的模型名稱 |
| `updated_at_unix` | `u64` | 必要 | Unix 秒數 | 最近一次更新時間 |

## 行為規格

### 公開行為

#### SS-01：載入與查詢 Session

適用條件：

- 檔案不存在，或存在為合法 version 1 JSON。

輸入或觸發：

- 呼叫 `load()` 或 `get(session_id)`。

行為規則：

- 檔案不存在時視為空對照表（不建立檔案）。
- 檔案存在但 JSON 損毀或 `version != 1` 時回傳 `SessionError::Corrupt`，不得靜默覆寫。
- `get(id)` 找不到時回傳 `Ok(None)`。

#### SS-02：新增或更新 Session

適用條件：

- `session_id` 符合 `[a-zA-Z0-9_-]{1,64}`，`conversation_url` 以 `https://gemini.google.com/` 開頭。

輸入或觸發：

- 呼叫 `upsert(session_id, record)`。

行為規則：

- 先驗證 `session_id` 與 `conversation_url`，不符時回傳 `SessionError::InvalidInput` 且不修改檔案。
- 載入既有對照表（若原本檔案損毀則回錯不覆蓋），更新對應項目後透過 `write_private_file` 以 `0600` 原子寫回。

#### SS-03：列舉 Session

適用條件：

- 對照表可正常載入。

輸入或觸發：

- 呼叫 `list()`。

行為規則：

- 回傳 `(session_id, SessionRecord)` 清單，依 `updated_at_unix` 由新到舊排序（同秒時依 `session_id` 字典序）。

#### SS-04：移除本機 Session

適用條件：

- 指定 `session_id`。

輸入或觸發：

- 呼叫 `remove(session_id)`。

行為規則：

- 若存在則移除並以 `0600` 原子寫回，回傳 `Ok(true)`；若不存在則不寫檔並回傳 `Ok(false)`。

## 錯誤與失敗行為

| 情境 | 穩定錯誤或結果 | 必要資料 | 副作用與禁止行為 |
|---|---|---|---|
| JSON 損毀或未知版本 | `SessionError::Corrupt(String)` | 檔名與解析原因 | 不覆寫原檔 |
| 非法 `session_id` 或非 Gemini URL | `SessionError::InvalidInput(String)` | 違規欄位 | 不寫檔 |
| 讀寫 I/O 失敗 | `SessionError::Io(io::Error)` | 原始 I/O 錯誤 | 保留原檔 |

## 實作設計

### 實作位置與執行平台

| 項目 | 內容 |
|---|---|
| 程式位置 | `src/session/mod.rs`（單元測試位於 `src/session/test.rs`） |
| 執行平台與必要能力 | Rust 1.100+；macOS 與 Linux |
