# gchat 待辦與執行步驟

本文件只追蹤尚未完成的工作；完成後移出並同步更新對應正式文件與 [specs/index.md](../../specs/index.md)。

## P2：Coverage Gate 實測與補測

- [ ] **P2.1 建立 Coverage Gate 工具**：依 `config/coverage.toml` 建立 `src/bin/coverage-run.rs` 與 `src/bin/coverage-gate.rs` 並補齊對應規格。
- [ ] **P2.2 執行逐檔 90% Line Coverage Gate**：實測 `src/` 全部正式檔（補齊 `ChromeBackend` 真實分派與錯誤分支測試覆蓋率達 ≥ 90%），同步更新 `specs/index.md` SHA-256。

## P3：macOS 本機真實 Chrome 顯式驗收（須明示授權）

- [ ] **P3.1 實裝 `gemini.google.com` DOM 腳本與顯式登入**：補上真實頁面注入腳本（`__gchatHealthCheck` / `__gchatListModels` / `__gchatSelectModel` / `__gchatSubmit` / `__gchatPollReply`），執行 `gchat login` 完成獨立 Profile 登入。
- [ ] **P3.2 模型與多輪實測**：驗證 `models`、`ask --once`、`ask --model`（確認未靜默降級）、多輪延續、中途切換模型、長文與附件、以及錯誤模型 fail-fast。
- [ ] **P3.3 整合 `agy` / `codex` 試跑**：確認輸出極簡省 Token 且短命背景 Daemon 10 秒閘門與閒置關閉運作正常。

## P4：OCI Linux ARM64 實機驗收與 GitHub Releases（須明示授權）

- [ ] **P4.2 OCI 臨時 SSH + noVNC 登入驗證**：於 OCI Ubuntu ARM64 主機以獨立副帳號完成原地登入並確認關閉後零常駐進程。
- [ ] **P4.3 無頭執行與跨日恢復**：驗證 `--headless=new`（若需則驗 `--xvfb`）、10 秒閘門多分頁、多輪切模型與隔日重啟恢復。
- [ ] **P4.4 打上 `v0.1.0` Tag 發布首版 Release**：確認 `.github/workflows/release.yml` 產出 `gchat-darwin-arm64` 與 `gchat-linux-arm64` 單檔與 `.sha256`。
