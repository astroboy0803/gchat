# gchat 總計畫

## 目的

建立一套純 Rust 實作、零小眾逆向依賴的極簡跨平台 CLI 工具（`gchat`），直接透過 **Google 官方原版 Chrome** 與原廠 Chrome DevTools Protocol（**`--remote-debugging-pipe`**，不開啟任何 TCP 監聽埠）操作 `gemini.google.com`。讓 `agy`、`codex` 或任何終端機 AI Agent 能在 **macOS 本機** 與 **無頭 Linux VPS（Oracle Cloud ARM64 Ubuntu）** 上，安全、輕量、極省呼叫端 Token 地善用 Gemini 網頁版額度，並支援持續多輪對話與嚴格模型切換。

## 使用情境

| 角色 | 時機 | 要完成的結果 |
|---|---|---|
| 使用者 | 首次登入或憑證過期補登 | 執行 `gchat login`；macOS 開啟原版 Chrome 視窗、OCI Linux 啟動僅綁 `127.0.0.1` 的臨時虛擬畫面（`xvfb` + `x11vnc` + `novnc` 經 SSH 隧道），由使用者親手輸入帳密與 2FA；登完立刻關閉畫面，登入態留存在獨立 `--user-data-dir`（`chmod 700`）。 |
| 使用者 / Agent | 查詢可用模型 | 執行 `gchat models`，讀取 Gemini 網頁版即時模型選單並回傳精簡模型清單。 |
| `agy` / `codex` / Agent | 發起新對話或延續多輪 | 執行 `gchat ask [--session <id>] [--model <name>] [--file <path>] [--json] <prompt>`；極簡輸出正文與 `session_id`，不回傳 DOM／網頁樹／多餘雜訊。 |
| 使用者 / Agent | 管理本機對話對應 | 執行 `gchat sessions list` / `remove <id>` 管理本機 `session_id ↔ conversation_url` 索引（不刪除 Gemini 雲端對話）。 |
| 使用者 | 遇到登入牆、CAPTCHA 或限流 | CLI 立刻 fail-stop 回傳明確錯誤碼（`AUTH_REQUIRED` / `RATE_LIMITED`），絕不自動重試或暴力重登，保護 Google 帳號。 |

## 已確認需求

### 核心功能與介面
- **純 CLI 模式（免常駐 MCP/HTTP 伺服器）**：單一靜態/原生 Rust 執行檔，同機直接由 `agy` / `codex` 以 shell 呼叫；不開常駐 TCP 網路埠，徹底消除未驗證 HTTP/MCP 端點風險。
- **4 個核心子指令**：`login`、`models`、`ask`、`sessions`。
- **一次性對話 vs 持續多輪對話**：
  - **一次性對話（`gchat ask --once <prompt>`）**：開新對話問完即結束，不寫入本機 `sessions.json`（避免大量獨立任務塞爆本機清單）。
  - **持續多輪對話（`gchat ask [--session <id>] <prompt>`）**：不帶 `--session` 時開新對話並將 `session_id ↔ conversation_url` 與上次模型寫入本機 `sessions.json`（`chmod 600`）；帶 `--session <id>` 時導向該 `conversation_url` 延續同一多輪脈絡。
- **短命按需背景 Chrome 多分頁 ＋ 全域 10 秒節流閘門**：
  - 呼叫 `models`／`ask` 時，若背景尚未啟動則按需拉起單一原版 Chrome 實例與本機短命協調 Daemon（僅透過 `0600` Unix Domain Socket 溝通，絕不開 TCP 埠）。
  - **全域送出節流閘門**：預設每 **10 秒**（`--min-interval-secs`，預設 `10`）才放行 1 個新請求進入瀏覽器分頁，無論前一個分頁是否已完成；不同對話（或不同 `--once` 任務）可在同一個 Chrome 的不同分頁重疊執行。
  - **同 `session_id` 自動串行**：同一個持續對話 `session_id` 內部自動排隊等待前一輪完成，防止同一對話脈絡串線或互相覆蓋。
  - **閒置自動關閉**：所有分頁任務完成且持續閒置（`--idle-secs`，預設 `120` 秒）後，自動關閉原版 Chrome 與短命 Daemon，釋放記憶體。
- **嚴格切換 Gemini 網頁模型（絕不靜默降級）**：
  - `models` 動態讀取網頁即時模型選單；`ask --model <name>` 在送出前切換模型並確認選中狀態。
  - 若指定模型不存在、不可用或切換失敗，**立即 fail-fast 回傳非零結束碼與明確錯誤**，絕不靜默回退為其他模型。
  - 若帶既有 `--session` 且未指定 `--model`，沿用該 session 上一輪記錄的模型；若傳入新 `--model`，於該對話中途切換並更新記錄。
- **極省呼叫端 Token**：
  - 預設 stdout 只輸出精簡正文（以及新對話或明確要求時的 `session_id`），`--json` 提供結構化精簡欄位（`session_id`、`model`、`text`、`conversation_url`、`warnings`）。
  - 不輸出 DOM、網頁樹、歷史對話全文或 debug 雜訊；超長回覆可支援 `--out <path>` 落盤。
- **串流完成判定與安全重試**：
  - 結合 DOM 狀態（Stop 按鈕消失＋回覆文字穩定）與 CDP 網路事件（`StreamGenerate` / `batchexecute` 完成）交叉判定，避免截斷長文。
  - 送出後逾時不自動盲目重送同一 prompt（避免重複扣額度）。

### 安全與防帳號風控硬性邊界
- **禁止 Computer Use**：不採用截圖座標點擊，全部走原廠 CDP DOM 操作與網路事件觀察。
- **禁止付費 API**：不整合付費 Gemini API key。
- **禁止明文帳密交給 AI**：AI 永遠無法取得帳密，亦不讀取使用者日常主力 Chrome/Safari Profile。
- **零 TCP 監聽埠**：Rust CLI 啟動原版 Chrome 時採用 `--remote-debugging-pipe`（透過 POSIX FD 3/4 管線溝通 CDP），不開啟 `9222` 等任何 TCP 埠。
- **最小信任鏈（源頭可控）**：不依賴任何小眾開源逆向庫、瀏覽器擴充、Node.js 或 Python/Playwright；Rust 依賴嚴格限縮於極少數主流基礎 crate（目標僅 `clap`、`serde`/`serde_json` 及必要的 Unix pipe 系統介面），全部鎖死 `Cargo.lock` 並建立 `dependencies/` 查證文件。
- **防鎖號保護**：只用 Google 官方原版 Chrome、全域每 10 秒放行 1 筆請求的節流閘門、同 `session_id` 嚴格串行、遇登入牆/CAPTCHA/429 立即停手（`AUTH_REQUIRED` / `RATE_LIMITED`）、獨立 `--user-data-dir`（`chmod 700`，關閉 Chrome Sync、關閉密碼自動儲存）。

### 平台範圍與部署
- **macOS（Apple Silicon / ARM64）**：原生使用 Google 官方 Chrome，支援視窗登入與無頭日常執行。
- **Linux VPS（Oracle Cloud Ubuntu ARM64 / x86_64）**：原生使用 Google 官方 Linux ARM64 Chrome（或系統 Chromium fallback）；首次登入／補登採臨時 `127.0.0.1` `xvfb + x11vnc + novnc` 搭配 SSH 隧道，日常優先 `--headless=new`（若 OCI 實測被擋則支援 `--xvfb` 虛擬有頭模式）。

### 開發與 SDD 規範
- 100% 沿用本 repo 的 [AGENTS.md](../../AGENTS.md) 與 [開發標準](../../standards/README.md)：
  - 先規格（`specs/<模組>/spec.md`、`test-spec.md`、`examples.md`、`diagrams.md`）再 BDD/TDD 實作。
  - 單層目錄（`src/`、`specs/`、`tests/`、`config/`、`dependencies/`）。
  - 獨立單元測試檔 `test.rs`、離線預設測試（`cargo test --locked`，以可注入假 CDP 管線執行）與真實 Chrome 顯式測試（`#[ignore]`）嚴格分離。
  - 自研正式檔逐檔 **90% Line Coverage Gate**（`config/coverage.toml`）與 `specs/index.md` SHA-256 同步索引。

## 非目標

- 不做常駐 HTTP Server、OpenAI 相容 API 代理或常駐 MCP Server（未來若有需要再另行評估）。
- 不導入 Node.js、Python、Playwright、Patchright、Camoufox 或任何第三方 Gemini 逆向套件。
- 不實作自動解 CAPTCHA、自動輸入帳密或繞過 Google 安全檢查。
- 不支援多帳號池輪詢或高併發壓測（避免觸發帳號封鎖）。
- 不自動常駐 VNC/遠端桌面容器。

## 交付分期與階段順序

| 階段 | 工作目的 | 放行條件 |
|---|---|---|
| **P0：外部契約查證與模組 SDD** | 查證 Chrome `--remote-debugging-pipe`、直接 Rust 依賴（`dependencies/`），完成全部核心模組的 `spec.md`、`test-spec.md`、`examples.md`、`diagrams.md` | 使用者審閱並確認所有規格與依賴清單，未動手寫正式程式 |
| **P1：核心模組 BDD/TDD 實作** | 依 TDD（Red → Green → Refactor）逐案實作 `cdp`、`chrome`、`gemini`、`session`、`cli`、`tools` 與入口 `main` | `cargo test --locked` 全數通過（離線假 CDP 管線覆蓋所有正常／錯誤／降級／登入牆情境） |
| **P2：Coverage Gate 與索引核對** | 建立 `src/bin/coverage-run.rs`、`coverage-gate.rs` 與 `config/coverage.toml`，完成 `specs/index.md` SHA-256 同步 | 逐檔 Line coverage 全數 ≥ 90% 且 gate 回傳 0 |
| **P3：macOS 本機真實 Chrome 顯式驗收** | 經使用者授權，執行 `#[ignore]` 顯式測試：本機 `login` → `models` → `ask` 多輪＋切換模型＋長文＋附件＋重啟恢復 | macOS 真實帳號（建議先用測試/副帳號）端到端通過並記錄實測限制 |
| **P4：OCI Linux ARM64 實機驗收與 GitHub Releases** | 建立 GitHub Actions workflow 自動編譯打包 macOS ARM64 與 Linux ARM64 單一執行檔至 GitHub Releases；於 OCI Ubuntu ARM64 實機驗證臨時 `xvfb+noVNC` 登入、`--headless=new`（或 `--xvfb`）與跨日 Session 恢復 | GitHub Actions 雙平台編譯打包成功，OCI ARM64 實機端到端通過（建議使用隔離副帳號驗證） |

## 待使用者確認事項

| 項目 | 建議預設 | 待確認 |
|---|---|---|
| 預設資料目錄 | `~/.local/share/gchat/`（`profile/` `0700`、`sessions.json` `0600`、`lock`） | 確認是否接受（可由 `--data-dir` 或環境變數覆蓋） |
| 測試帳號策略 | P3 macOS 與 P4 OCI 實測優先使用隔離副帳號，避免主力帳號風險 | 確認實測時使用的帳號策略 |

## 風險與因應

| 風險 | 影響 | 因應 |
|---|---|---|
| Gemini 網頁版前端 DOM 改版 | 模型選單或回覆選擇器失效 | 將選擇器與腳本集中於單一 `gemini` 模組並採語意化 ARIA 屬性優先；搭配網路事件交叉驗證，改版時只需修改集中位置 |
| OCI 機房 IP 觸發 Google 驗證牆或無頭偵測 | 登入失敗或反覆 CAPTCHA | 採原版 Chrome＋獨立副帳號；實測 `--headless=new` 若被擋即切換 `--xvfb` 虛擬有頭；遇驗證立刻 fail-stop 人工處理，絕不重試 |
| `--remote-debugging-pipe` 跨平台 FD 3/4 行為差異 | macOS 與 Linux 管線讀寫不一致 | P0 先查證 Chromium 官方文件與最小隔離實驗，將管線抽象為 `CdpTransport` trait，確保可測試與可替換 |
| 主力 Google 帳號受 ToS 風控影響 | 帳號受限或停權 | 嚴守單一併發、類人節奏、不自動重試與每日用量節制；OCI 強制建議使用獨立副帳號 |

## 正式文件入口

| 文件 | 用途 |
|---|---|
| [README.md](../../README.md) | 專案介紹與核心原則 |
| [AGENTS.md](../../AGENTS.md)、[開發標準](../../standards/README.md) | AI 工作規則、SDD／BDD／TDD 與測試規範 |
| [architecture.md](architecture.md) | 系統架構、信任邊界、模組劃分與資料流 |
| [tasks.md](tasks.md) | 未完成待辦與各階段執行步驟 |
| [specs/index.md](../../specs/index.md) | 正式程式與主要 SDD 的 SHA-256 對照索引 |
| [dependencies/README.md](../../dependencies/README.md) | 第三方 crate 與外部程式查證入口 |
