# gchat 待辦與執行步驟

本文件只追蹤尚未完成的工作；完成後移出並同步更新對應正式文件與 [specs/index.md](../../specs/index.md)。

## P1：核心模組 BDD / TDD 實作

- [ ] **P1.1 初始化 Rust 專案**：建立 `Cargo.toml` 與受版控的 `Cargo.lock`（嚴格鎖定最少主流依賴：`clap`、`serde`、`serde_json`、`libc`），同步更新 `dependencies/` 精確鎖定版本。
- [ ] **P1.2 逐模組嚴格 TDD（Red → Green → Refactor）**：
  - [ ] `src/tools/atomic_file.rs` ＋ `test.rs`
  - [ ] `src/tools/file_lock.rs` ＋ `test.rs`
  - [ ] `src/session/`（`sessions.json` 持久化管理）＋ `test.rs`
  - [ ] `src/cdp/`（`CdpTransport` trait ＋ `--remote-debugging-pipe` 實作）＋ `test.rs`
  - [ ] `src/chrome/`（跨平台路徑偵測、安全參數、`login` 流程與 process group 清理）＋ `test.rs`
  - [ ] `src/gemini/`（登入牆偵測、即時模型讀取與嚴格切換、多輪發送、附件、串流完成交叉判定）＋ `test.rs`
  - [ ] `src/daemon/`（短命按需背景 Chrome 多分頁、全域 10 秒節流閘門、同 `session_id` 串行與閒置自動關閉）＋ `test.rs`
  - [ ] `src/cli/` 與 `src/main.rs` ＋ `test.rs`
- [ ] **P1.3 離線整合測試**：於 `tests/` 以假 CDP 管線驗證完整 CLI 與 Daemon 流程（`cargo test --locked` 全綠）。

## P2：Coverage Gate 與索引同步

- [ ] **P2.1 建立 Coverage 工具**：參考 SDD 規範建立 `src/bin/coverage-run.rs`、`src/bin/coverage-gate.rs` 與對應規格，更新 `config/coverage.toml`。
- [ ] **P2.2 執行逐檔 90% Line Coverage Gate**：確認 `src/` 全部正式檔逐檔達 ≥ 90%。
- [ ] **P2.3 更新 `specs/index.md`**：補齊所有正式檔完整 SHA-256 與主要 `spec.md` 連結並核對無遺漏。

## P3：macOS 本機真實 Chrome 顯式驗收（須明示授權）

- [ ] **P3.1 顯式登入驗證**：執行 `gchat login` 完成獨立 Profile 登入。
- [ ] **P3.2 模型與多輪實測**：驗證 `models`、`ask --model`（確認未靜默降級）、多輪延續、中途切換模型、長文與附件、以及錯誤模型 fail-fast。
- [ ] **P3.3 整合 `agy` / `codex` 試跑**：確認輸出極簡省 Token 且不觸發多餘操作。

## P4：OCI Linux ARM64 實機驗收與 GitHub Releases（須明示授權）

- [ ] **P4.1 GitHub Actions 雙平台編譯發布**：建立 `.github/workflows/release.yml` 自動編譯打包 macOS ARM64 與 Linux ARM64 單檔至 GitHub Releases（含 SHA-256 checksum）。
- [ ] **P4.2 OCI 臨時 SSH + noVNC 登入驗證**：於 OCI Ubuntu ARM64 主機以獨立副帳號完成原地登入並確認關閉後零常駐進程。
- [ ] **P4.3 無頭執行與跨日恢復**：驗證 `--headless=new`（若需則驗 `--xvfb`）、10 秒閘門多分頁、多輪切模型與隔日重啟恢復。
