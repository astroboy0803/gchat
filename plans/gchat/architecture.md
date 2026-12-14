# gchat 現行架構

本文件定義系統信任與安全邊界、模組責任劃分、資料流與可測試性設計；各模組的精確公開契約於 P0 階段落實至對應 `specs/<模組>/spec.md`。

## 信任與安全邊界

```text
[AI Agent: agy / codex / 使用者終端]
        │  純 CLI 參數 / stdin（僅交換純文字與 session_id）
        ▼  ── 邊界 1：最小介面邊界（Agent 不可讀 Profile、不可直連 CDP）
[gchat CLI 客戶端 (純 Rust 單一執行檔)]
        │  本機 Unix Domain Socket（<data-dir>/gchat.sock，chmod 0600，零 TCP 埠）
        ▼  ── 邊界 2：短命按需本機協調 Daemon（無任務閒置預設 120 秒自動退出）
[gchat 短命 Daemon]
  • Profile 獨佔檔案鎖（同一資料目錄僅 1 個 Chrome 實例）
  • 全域 10 秒送出節流閘門（--min-interval-secs，不同對話可開新分頁重疊執行）
  • 同 session_id 串行鎖（保護同一多輪脈絡不串線）
  • 模型白名單核對（絕不靜默降級）與登入牆/CAPTCHA/429 偵測（Fail-Stop）
        │  POSIX Pipe FD 3 (寫) / FD 4 (讀)，NUL (\0) 分隔 JSON-RPC（多分頁 Target Session）
        ▼  ── 邊界 3：零 TCP 埠行程管線（無 9222 監聽埠、無公網暴露）
[Google 官方原版 Chrome]
  • 獨立 --user-data-dir（chmod 700、關 Sync、關密碼自動儲存）
  • 原廠 TLS / HTTP3 / RotateCookies
        │  HTTPS
        ▼
[https://gemini.google.com]
```

### 安全不變量（Invariants）
1. **零明文帳密**：CLI 不接受、不儲存、不記錄 Google 帳號密碼；登入完全由使用者在 `login` 模式親手完成。
2. **零 TCP 監聽埠**：日常執行（`models`、`ask`）一律走 `--remote-debugging-pipe`，不開任何本地或遠端 TCP 埠。
3. **隔離資料目錄與 UID 邊界**：Profile 目錄權限 `0700`，`sessions.json` 權限 `0600`，且不納入 repo 版控；絕不觸碰使用者日常 Chrome/Safari 資料夾。`0700`/`0600` 隔離其他 OS 使用者；若呼叫端 Agent（`agy`/`codex`）與 `gchat` 同 UID 且擁有 shell，須知同 UID 行程在作業系統層級仍具讀取權限（欲強隔離須於獨立 OS 使用者／沙箱執行）；另禁止 `--file` 與 `--out` 解析後指向 `data-dir` 內部路徑。
4. **單一併發保護與乾淨回收**：Daemon 與人工登入共用 `daemon.lock` 保護 Profile；本機 session 寫入使用 `gchat.lock` 短期鎖，兩個鎖檔永不 `unlink`／`rename`，Chrome 與臨時登入工具置於獨立 process group，須於子行程完全清理後才釋放鎖。
5. **最小依賴面**：不使用非同步網路框架（無 `tokio`、`hyper`、`reqwest`、`tungstenite`），僅透過標準同步管線 I/O（搭配 `poll` 逾時）與極少數主流 crate（`clap`、`serde`/`serde_json`、`libc`）完成全部功能。

## 模組劃分與責任（1:1 對應 `specs/`）

| 模組路徑 | 規格目錄 | 核心責任 |
|---|---|---|
| `src/cli/` | `specs/cli/` | 解析 `login`、`models`、`ask`、`sessions` 參數、全域選項（`--data-dir`、`--chrome-bin`、`--xvfb`、`--json`）與標準化結束碼／輸出格式。 |
| `src/cdp/` | `specs/cdp/` | 實作 `CdpTransport` trait 與原廠 `--remote-debugging-pipe`（FD 3/4 `\0` 分隔 JSON-RPC）客戶端；提供可替換的假管線介面供離線單元／整合測試注入。 |
| `src/chrome/` | `specs/chrome/` | 跨平台偵測原版 Chrome 路徑（macOS / Linux）、組裝安全啟動參數（獨立 `--user-data-dir`、`--headless=new` / `--xvfb`）、管理子行程生命週期與 `login` 模式（macOS 視窗 / Linux 臨時 `127.0.0.1` `xvfb+x11vnc+novnc`）。 |
| `src/gemini/` | `specs/gemini/` | 集中管理 `gemini.google.com` 業務操作：偵測登入牆／CAPTCHA／429、讀取即時模型選單與嚴格切換驗證、發送 prompt 與上傳附件、結合 DOM 狀態與 CDP 網路事件判定串流完成、擷取最終純文字與 `conversation_url`。 |
| `src/session/` | `specs/session/` | 管理本機 `sessions.json`（`0600`）原子讀寫：`session_id ↔ conversation_url + last_model + updated_at` 映射與清單／移除操作。 |
| `src/daemon/` | `specs/daemon/` | 短命按需本機協調 Daemon（Unix Domain Socket `0600`）：管理單一原版 Chrome 實例、多分頁 Target 生命週期、全域 10 秒送出節流閘門、同 `session_id` 串行排隊與閒置自動關閉。 |
| `src/tools/` | `specs/tools/` | 跨模組共用基礎工具：原子寫檔（`atomic_file.rs`，確保 `0600` 權限）與 Profile 獨佔檔案鎖（`file_lock.rs`）。 |
| `src/bin/` | `specs/bin/` | 開發驗收工具：`coverage-run.rs` 與 `coverage-gate.rs`（落實逐檔 90% Line Coverage Gate）。 |

## 關鍵工作流設計

### 1. `ask` 多輪與嚴格模型切換流程
1. 若帶 `--session <id>`，從 `sessions.json` 查出對應 `conversation_url` 與 `last_model`（找不到即報錯退出）。
2. CLI 連線按需啟動的短命 Daemon，由其持有 Profile 鎖與原版 Chrome。取得同對話鎖與節流時間槽後，各工作 attach 獨立 page target，導向 `conversation_url`（新對話則為 `https://gemini.google.com/app`）。
3. **頁面健康檢查**：若偵測到 Google 登入頁、CAPTCHA 或限流訊息，立即關閉 Chrome 並回傳 `AUTH_REQUIRED` / `RATE_LIMITED`（非零結束碼）。
4. **嚴格模型切換**：決定目標模型（`--model` 優先，否則沿用既有 session 的 `last_model`）；若指定目標模型，開啟即時選單核對名稱並點擊切換，切換後再次讀回選單顯示值確認生效；**若找不到、不可用或驗證不符，立刻失敗退出，絕不送出 prompt**。
5. 若帶 `--file <path>`，先檢查檔案存在並透過 DOM 上傳，等待附件處理完成。
6. 送出 prompt，同時監聽 CDP 網路事件（`StreamGenerate` / `batchexecute`）與 DOM 狀態（Stop 按鈕消失＋回覆文字穩定），待交叉確認完成後擷取最終正文與最新 `conversation_url`。
7. 工作結束後關閉該分頁；CLI 短期取得資料鎖並原子更新 `sessions.json`（`0600`），向 stdout 輸出精簡結果。Daemon 待所有任務結束且閒置達設定秒數後，回收 Chrome、socket 與 Profile 鎖。

### 2. 可測試性設計（滿足逐檔 90% Coverage Gate）
- `cdp` 層將底層讀寫抽象為 `CdpTransport` trait，業務層（`gemini`、`cli`）完全不直接綁死真實 Chrome 程序。
- 預設測試（`cargo test --locked`）以記憶體假管線腳本模擬：正常多輪、模型切換成功／找不到／不可用、登入牆、CAPTCHA、429 限流、串流分塊完成、逾時不重送、檔案鎖競爭與權限檢查，確保完全離線即可達成逐檔 ≥ 90% Line Coverage。
- 真實原版 Chrome 端到端測試集中於獨立整合測試檔並標示 `#[ignore]`，僅在取得使用者授權時顯式執行。
