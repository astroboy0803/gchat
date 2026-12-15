# gchat

以純 Rust 實作的極簡跨平台 CLI 工具，透過 Google 官方原版 Chrome 與原廠 Chrome DevTools Protocol（`--remote-debugging-pipe`，不開 TCP 埠）控制 `gemini.google.com`，讓 `agy`、`codex` 或其他終端機代理安全、輕量、省 Token 地進行持續多輪對話與模型切換。

## 核心原則

- **最小信任鏈**：僅依賴 Google 官方原版 Chrome 與極少數主流 Rust 基礎套件（鎖定 `Cargo.lock`），不依賴小眾開源逆向庫、瀏覽器擴充或第三方自動化框架。
- **零明文帳密交給 AI**：登入由使用者親手在隔離的專用 Chrome Profile（`chmod 700`）中完成；AI 僅透過純 CLI 取得純文字回覆。
- **不開常駐網路埠**：透過 `--remote-debugging-pipe` 經由父子行程管線溝通 CDP，無 `9222` 監聽埠、無公網暴露面。
- **跨平台（macOS ARM64 ＋ Linux ARM64/x86_64）**：macOS 本機與無頭 Linux 伺服器（ARM64 / x86_64）共用同一份原始碼。
- **嚴格防靜默降級**：指定模型不可用或切換失敗時立即 fail-fast 報錯，絕不靜默改用其他模型。

## 專案文件入口

| 用途 | 路徑 |
|---|---|
| 總計畫與需求範圍 | [plans/gchat/plan.md](plans/gchat/plan.md) |
| 系統架構與安全邊界 | [plans/gchat/architecture.md](plans/gchat/architecture.md) |
| 未完成待辦與驗收步驟 | [plans/gchat/tasks.md](plans/gchat/tasks.md) |
| 開發與 SDD 規範 | [standards/README.md](standards/README.md) |
| 程式與 SDD 索引 | [specs/index.md](specs/index.md) |
| 第三方依賴查證 | [dependencies/README.md](dependencies/README.md) |
