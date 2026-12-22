# cli 規格

## 摘要

提供 `gchat` 的命令列公開介面與分派層，統一協調 `FileLock`、`chrome`、`cdp`、`gemini` 與 `session` 模組，提供極簡省 Token 的純文字與 `--json` 輸出、以及明確可程式化的結束碼。

## 職責與邊界

本目標負責：

- 解析全域旗標（`--data-dir`、`--chrome-bin`、`--xvfb`、`--min-interval-secs`、`--idle-secs`、`--json`）與 4 個子指令：`login`、`models`、`ask`、`sessions`。
- 登入與本機資料更新以 `FileLock` 保護；models／ask 交由短命 Daemon 協調 Profile 與分頁。
- 依 `--json` 或預設精簡純文字輸出結果；若指定 `--out <path>` 則將正文寫入檔案以節省呼叫端 Token。
- 定義穩定的結束碼契約（`0` 成功、`2` 參數/輸入錯誤、`3` 鎖忙碌、`4` 需登入/CAPTCHA、`5` 限流、`6` 模型不可用/切換失敗、`7` 逾時、`1` 其他系統/CDP 錯誤）。

本目標不負責：

- 不負責常駐 HTTP/MCP 服務。
- 不實作底層 CDP 幀協議或 DOM 選擇器。

## 使用情境

| 使用者或呼叫端 | 使用時機 | 要完成的結果 |
|---|---|---|
| 使用者 | 初次或過期登入 | `gchat login` 開啟受保護人工登入通道 |
| `agy` / `codex` | 查可用模型 | `gchat models [--json]` 取得極簡清單 |
| `agy` / `codex` | 發問與延續多輪 | `gchat ask [--session <id>] [--model <name>] [--file <path>] [--out <path>] [--json] <prompt>`（也支援 `--prompt-stdin` 避免長 prompt 塞進 argv） |
| 使用者 / Agent | 檢視或清理本機 session | `gchat sessions list` / `gchat sessions remove <id>` |

## 依賴與前置條件

| 依賴或條件 | 用途 | 無法使用時的結果 |
|---|---|---|
| [clap](../../dependencies/clap.md) | CLI 參數解析 | 解析失敗回傳結束碼 `2` |
| [file_lock](../tools/file_lock/spec.md)、[session](../session/spec.md)、[chrome](../chrome/spec.md)、[gemini](../gemini/spec.md) | 執行各子指令 | 依錯誤類別轉換為穩定結束碼 |

## 引用方式

| 項目 | 內容 |
|---|---|
| 封裝形式 | 公開執行檔 `gchat` 與內部模組 `crate::cli` |
| 加入方式 | 由 `src/main.rs` 呼叫 `cli::run` |
| 引用方式 | 直接於終端執行 `gchat <子指令>`，範例見 [examples.md](examples.md) |

## 公開介面

### 公開項目摘要

| 名稱 | 類型 | 用途 | 對應規格 | 必要內部流程 |
|---|---|---|---|---|
| `gchat login` | 子指令 | 啟動獨立 Profile 人工登入流程 | `CLI-01` | 無 |
| `gchat models` | 子指令 | 讀取即時模型清單 | `CLI-02` | 無 |
| `gchat ask` | 子指令 | 發送新對話或延續多輪對話（可指定/切換模型） | `CLI-03` | 無 |
| `gchat sessions` | 子指令 | 列出或移除本機 `sessions.json` 項目 | `CLI-04` | 無 |

## 資料契約

### `ask --json` 輸出格式

| 欄位 | 型別 | 必要性 | 限制 | 說明 |
|---|---|---|---|---|
| `session_id` | `String` | 必要 | 非空 | 本機對話 ID（供下一輪 `--session` 使用） |
| `model` | `String` | 必要 | 非空 | 確認生效的模型名稱 |
| `conversation_url` | `String` | 必要 | Gemini URL | 雲端對話網址 |
| `text` | `Option<String>` | 條件式 | 未指定 `--out` 時存在 | 本輪純文字回覆 |
| `out_path` | `Option<String>` | 條件式 | 指定 `--out` 時存在 | 正文落盤檔案路徑 |
| `warnings` | `Vec<String>` | 必要 | 可為空 | 異常提醒 |

## 行為規格

### 公開行為

#### CLI-01：`gchat login`

行為規則：

- 取得 `FileLock`，依平台組裝登入計畫並啟動（macOS 可見原版 Chrome；Linux 預設綁 `127.0.0.1` 臨時 `xvfb+x11vnc+novnc` 並印出 SSH 隧道指示）。
- 等待使用者結束後清理所有臨時子行程並回傳 `0`。

#### CLI-02：`gchat models`

行為規則：

- 透過短命 Daemon 呼叫 `list_models()`；按需啟動、節流與閒置關閉依 [daemon](../daemon/spec.md) `DM-01`–`DM-04`。
- 預設每行輸出 `<name>\t<selected/available>`；`--json` 輸出精簡 JSON 陣列。

#### CLI-03：`gchat ask`

行為規則：

- 透過短命 Daemon 取得同對話協調鎖與節流時間槽；完成後取得本機資料鎖更新 session，不在生成期間鎖住整個資料目錄。
- 支援位置參數 `<prompt>` 或 `--prompt-stdin`（兩者擇一，皆缺或皆給回傳結束碼 `2`；空 prompt 回傳 `2`）。
- 支援一次性模式 `--once`（與 `--session` 互斥；兩者同時給回傳結束碼 `2`）：開新對話問完即結束，**不寫入本機 `sessions.json`**。
- 若帶 `--session <id>`，先查 `sessions.json`（找不到回傳結束碼 `2`，不偷偷開新對話）；未帶 `--model` 時自動沿用該 session 的 `last_model`；帶 `--model` 則強制切換。
- 若未帶 `--session` 且未帶 `--once`，成功後自動產生新的唯一 `session_id` 並寫入 `sessions.json`（`0600`）。
- 預設輸出：stdout 輸出精簡正文，若建立新 session 則於 stderr 印出 `session=<id> model=<name>`（避免污染正文管線，同時讓 Agent 易讀）；`--json` 則全數結構化輸出於 stdout。
- 路徑安全禁區：對 `--file` 與 `--out` 執行路徑正規化（含 symlink 解析），**禁止指向 `--data-dir` 內部任何路徑**（保護 `profile/`、`gchat.lock` 與 `sessions.json`），違規回傳結束碼 `2`。
- 若指定 `--out <path>`，最後一層為 symlink（含懸空連結）時在送出前以結束碼 `2` 拒絕。寫檔使用 `O_NOFOLLOW` 防止檢查後遭置換；不改動父目錄權限，stdout 僅輸出摘要與路徑。
- 若送出後發生逾時、`ModelDriftDetected`、`UncertainResult` 或本機寫檔失敗，錯誤輸出必須包含 `submitted=true` 與已知 `conversation_url`，明確告知呼叫端禁止盲目重送。

#### CLI-04：`gchat sessions`

行為規則：

- `sessions list`：列出本機 `session_id`、`model`、`conversation_url`（不啟動 Chrome）。
- `sessions remove <id>`：移除指定本機紀錄（不刪雲端對話）；不存在時回傳結束碼 `2`。

## 錯誤與失敗行為

| 情境 | 穩定錯誤或結果（結束碼） | 必要資料 | 副作用與禁止行為 |
|---|---|---|---|
| 參數錯誤／空 prompt／未知 session | `2` | 精簡錯誤原因於 stderr | 不啟動 Chrome |
| 另一個 `gchat` 正在使用同資料目錄 | `3`（`LOCK_BUSY`） | 鎖檔路徑 | 不中斷既有行程 |
| 需登入或 CAPTCHA | `4`（`AUTH_REQUIRED`） | 提示執行 `gchat login` | 不重試、不改 `sessions.json` |
| 限流或配額不足 | `5`（`RATE_LIMITED`） | 頁面提示 | 不重試 |
| 模型不存在／停用／送出前切換失敗 | `6`（`MODEL_UNAVAILABLE`） | 目標模型與可用清單（`submitted=false`） | 絕不靜默降級、不送出 prompt |
| 送出後偵測模型漂移 | `8`（`MODEL_DRIFT`） | 目標模型、實際 UI 標籤、`conversation_url`（`submitted=true`） | 禁止自動重送 |
| 生成逾時或完成狀態不確定 | `7`（`TIMEOUT` / `UNCERTAIN`） | `submitted=true` 與已知 `conversation_url` | 不重送 prompt |
| 其他系統／Chrome／CDP 錯誤 | `1` | 錯誤訊息 | 確保子行程與鎖已釋放 |

## 實作設計

### 實作位置與執行平台

| 項目 | 內容 |
|---|---|
| 程式位置 | `src/cli/mod.rs`、`src/main.rs`（單元測試位於 `src/cli/test.rs`、`src/main/test.rs`） |
| 執行平台與必要能力 | Rust 1.100+；透過可注入 `Backend` trait 讓預設測試完全離線執行 |

### Page target 接線

Chrome pipe 首次連線先 `Target.getTargets`，選 `type == "page"` 的 target；無 page 時以 `Target.createTarget` 建立 `about:blank`。再以 `flatten:true` attach，後續 GeminiPage 呼叫帶回傳的 `sessionId`。後續工作各自建立並 attach 新 page，結束後關閉該 page；共用 pipe 分派依 [cdp](../cdp/spec.md)。Chrome 保留至 Daemon 閒置退出。

登入持有 daemon.lock 時 models／ask 與另一個 login 回鎖忙碌結束碼 3。並行啟動的 CLI 仍等待先啟動的 daemon socket，不因短暫鎖競爭失敗。

CLI 以本次是否有 --model 設定 AskRequest.model_explicit，session 自動帶入模型不設此旗標。資料轉送與來源行為依 Gemini FIX-07。
