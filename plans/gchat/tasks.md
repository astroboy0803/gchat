# gchat 待辦與執行步驟

本文件只追蹤尚未完成的工作；完成後移出並同步更新對應正式文件與 [specs/index.md](../../specs/index.md)。

## P4：無頭 Linux ARM64 實機驗收與 GitHub Releases（待使用者明示授權）

- [ ] **P4.2 無頭 Linux 臨時 SSH + noVNC 登入驗證**：於無頭 Linux ARM64 伺服器以獨立副帳號完成原地登入並確認關閉後零常駐進程。
- [ ] **P4.3 無頭執行與跨日恢復**：驗證 `--headless=new`（若需則驗 `--xvfb`）、10 秒閘門多分頁、多輪切模型與隔日重啟恢復。

## 測試診斷

- [ ] **Coverage 偶發失敗來源**：FIX-06 首輪 library binary 失敗未取得個別案例，根因未知。FIX-07 已改善錯誤尾段輸出並移除業務 socket 測試的排程競態；最終兩輪 coverage 皆成功，仍不能據此宣稱原失敗已修復。若再發生，以新增輸出定位。
