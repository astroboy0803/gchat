# chrome 規格

## 摘要

負責跨平台（macOS 與 Linux ARM64/x86_64）解析 Google 官方原版 Chrome 路徑、組裝安全的啟動參數（獨立 `--user-data-dir`、`--remote-debugging-pipe`、無頭或 `--xvfb`）、管理子行程與 FD 3/4 管線生命週期，以及處理 `gchat login` 的互動式人工登入流程（macOS 原生視窗 / Linux 臨時 `127.0.0.1` `xvfb+x11vnc+novnc`）。

## 職責與邊界

本目標負責：

- 解析原版 Chrome 執行檔路徑（優先 `--chrome-bin` → 環境變數 `GCHAT_CHROME_BIN` → 平台標準路徑）。
- 確保獨立 `--user-data-dir` 權限為 `0700` 且絕不指向系統預設 Chrome Profile。
- 組裝不含 TCP 監聽埠的 `--remote-debugging-pipe` 啟動參數（無 `--remote-debugging-port`）。
- 啟動 Chrome 並將匿名 POSIX pipe 掛接至子行程 FD 3（輸入）與 FD 4（輸出），結束時確保子行程確實終止清理。
- 實作 `login` 流程的啟動參數組裝與生命週期管理（macOS 可見視窗；Linux 僅綁 `127.0.0.1` 的臨時虛擬顯示與 noVNC 轉發）。

本目標不負責：

- 不負責 CDP JSON-RPC 協議解析（由 [cdp](../cdp/spec.md) 負責）。
- 不負責 `gemini.google.com` 頁面操作（由 [gemini](../gemini/spec.md) 負責）。
- 不負責輸入帳號密碼或自動解驗證。

## 使用情境

| 使用者或呼叫端 | 使用時機 | 要完成的結果 |
|---|---|---|
| `cli`（`models`、`ask`） | 日常無頭執行 | 以 `--remote-debugging-pipe` 啟動原版 Chrome 並取得 `CdpClient`，操作結束後自動關閉 Chrome |
| `cli`（`login`） | 首次登入或過期補登 | 開啟獨立 Profile 的互動視窗（macOS）或僅綁 `127.0.0.1` 的臨時 noVNC（Linux）讓使用者親手登入 |

## 依賴與前置條件

| 依賴或條件 | 用途 | 無法使用時的結果 |
|---|---|---|
| [Google Chrome](../../dependencies/chrome.md) | 原廠瀏覽器與 `--remote-debugging-pipe` | 找不到執行檔時回傳 `ChromeError::NotFound` |
| [libc](../../dependencies/libc.md) | `pipe` 與 `pre_exec` `dup2` 掛接 FD 3/4 | 系統呼叫失敗回傳 `ChromeError::Io` |
| [atomic_file](../tools/atomic_file/spec.md) | 確保 `profile/` 目錄權限 `0700` | 回傳 `ChromeError::Io` |
| [Linux 臨時登入輔助工具](../../dependencies/linux-login-tools.md) | 僅 Linux `gchat login`（或 `--xvfb`） | 缺少套件時回傳 `ChromeError::MissingTool` 並提示安裝指令 |

## 引用方式

| 項目 | 內容 |
|---|---|
| 封裝形式 | 內部 Rust 模組 `crate::chrome` |
| 加入方式 | 於 `src/lib.rs` 匯出 |
| 引用方式 | 透過 `resolve_chrome_binary`、`build_headless_args`、`build_login_plan` 與 `ChromeProcess::spawn_pipe`，範例見 [examples.md](examples.md) |

## 公開介面

### 公開項目摘要

| 名稱 | 類型 | 用途 | 對應規格 | 必要內部流程 |
|---|---|---|---|---|
| `resolve_chrome_binary` | 函式 | 依優先序解析跨平台原版 Chrome 執行檔 | `CH-01` | 無 |
| `build_headless_args` | 函式 | 組裝無頭 `--remote-debugging-pipe` 安全啟動參數 | `CH-02` | 無 |
| `build_login_plan` | 函式 | 組裝 macOS／Linux 臨時人工登入執行計畫 | `CH-03` | 無 |
| `ChromeProcess::spawn_pipe` | 方法 | 啟動 Chrome 並回傳掛接 FD 3/4 的 `PipeTransport` 與子行程 Guard | `CH-04` | FD 3/4 管線掛接 |

## 行為規格

### 公開行為

#### CH-01：跨平台解析 Chrome 執行檔

行為規則：

- 優先順序：`explicit_bin`（`--chrome-bin`）→ `env_bin`（`GCHAT_CHROME_BIN`）→ 平台預設候選路徑（macOS：`/Applications/Google Chrome.app/Contents/MacOS/Google Chrome`；Linux：`google-chrome`、`google-chrome-stable`、`chromium`、`chromium-browser`）。
- 若明確指定的路徑不存在或不可執行，立即回傳 `ChromeError::NotFound`，不得靜默回退至其他路徑。

#### CH-02：組裝無頭安全啟動參數

行為規則：

- 必含 `--remote-debugging-pipe`、`--user-data-dir=<profile_dir>`、`--no-first-run`、`--no-default-browser-check`、`--disable-sync`、`about:blank`。
- **嚴禁使用 `--password-store=basic`**（Linux 上該旗標會啟用明文密碼儲存）；停用密碼自動儲存改於 Profile 初始化 `Preferences` 設定檔中設定 `credentials_enable_service = false`、`profile.password_manager_enabled = false`。
- `use_xvfb == false` 時加入 `--headless=new`；`use_xvfb == true` 時不加 `--headless=new`（由外部 `xvfb-run` 提供虛擬螢幕）。
- 嚴禁出現任何 `--remote-debugging-port` 旗標。

#### CH-03：組裝 `login` 人工登入計畫

行為規則：

- 必用獨立 `--user-data-dir`（`0700`）並開啟 `https://gemini.google.com/app`，不加 `--remote-debugging-pipe`（人工登入期間完全停用自動化）。
- macOS：直接啟動可見 Chrome 視窗。
- Linux 無頭模式（無 `DISPLAY` 或指定 `--novnc`）：組裝 `Xvfb` + `x11vnc -listen 127.0.0.1` + `websockify/novnc 127.0.0.1:<port>` 計畫，**強制僅綁 `127.0.0.1`**，禁止綁定 `0.0.0.0`。

#### CH-04：啟動 Chrome 管線子行程與資源清理

行為規則：

- 建立兩對匿名 POSIX pipe（先設 `FD_CLOEXEC`），於 `pre_exec` 中僅使用 async-signal-safe 呼叫：
  1. `setpgid(0, 0)` 使子行程自成獨立 process group（確保 `xvfb-run`／Chrome 及其所有子程序可整組回收）。
  2. **碰撞安全 FD 重映射**：若來源 FD 本身剛好等於 `3` 或 `4`，先 `dup` 移至 `>= 5` 的暫存 FD，再安全 `dup2` 至目標 FD `3`（讀端）與 FD `4`（寫端），並確保 FD 3/4 清除 `FD_CLOEXEC`、關閉其餘暫存 FD。
- Chrome 的 stdout/stderr 導向 `/dev/null`（或受限排水管線），避免子行程因 stderr 緩衝滿而死鎖。
- 提供顯式 `shutdown()`（亦於 `SIGINT`/`SIGTERM` 處理與 `Drop` 備援呼叫）：先關閉父行程持有的 FD 3 寫端 → 對整個 process group（`-pgid`）送出 `SIGTERM` 並限時等待（例如 3 秒）→ 未退出則送 `SIGKILL` 並 `wait()`，**確保完全回收後才由上層釋放 `FileLock`**。

## 錯誤與失敗行為

| 情境 | 穩定錯誤或結果 | 必要資料 | 副作用與禁止行為 |
|---|---|---|---|
| 找不到 Chrome 執行檔 | `ChromeError::NotFound(String)` | 已嘗試路徑清單 | 不啟動任何子行程 |
| Linux 登入缺少 `xvfb`/`x11vnc`/`novnc` | `ChromeError::MissingTool(String)` | 缺少的執行檔名 | 不殘留部分啟動的子行程 |
| 系統管線或啟動失敗 | `ChromeError::Io(io::Error)` | 原始錯誤 | 關閉已開 fd |

## 實作設計

### 實作位置與執行平台

| 項目 | 內容 |
|---|---|
| 程式位置 | `src/chrome/mod.rs`（單元測試位於 `src/chrome/test.rs`） |
| 執行平台與必要能力 | Rust 1.100+；macOS ARM64 與 Linux ARM64/x86_64 |

### 測試接點

| 要控制的條件 | 接點或替代介面 | 正式環境限制 |
|---|---|---|
| 路徑偵測與參數組裝 | 注入 `exists_fn` 與目標 OS 參數進行純函式離線測試 | 正式環境呼叫真實檔案系統與當前 OS |
| 真實 Chrome 管線啟動 | 單元測試以簡易 Unix 合成子行程（如 `sh` 讀寫 FD 3/4）驗證管線與清理；真實 Chrome 移至 `#[ignore]` 顯式測試 | 正式環境僅啟動原版 Chrome |
