# 第三方依賴維護

- `dependencies/` 記錄本專案實際引用或整合的第三方 crate 與外部工具（例如 Google Chrome、Xvfb、noVNC、以及 `Cargo.toml` 直接依賴的 Rust crate），供後續查找來源、用途、安全審計與已核對契約。Rust 語言本體與標準函式庫不另建查證文件。
- 嚴格遵守**最小信任鏈原則**：禁止引入小眾非官方 Gemini 逆向庫、瀏覽器擴充或未經查證的自動化框架。每次新增或升級直接依賴前，須先建立或更新 `dependencies/<套件名>.md`（格式依[查證文件模板](../../dependencies/templates/reference.md)），並說明為何不可由標準庫替代。
- 變更依賴版本時，須同步核對 `Cargo.lock` 並驗證受影響功能的相容性與安全性；官方已發布新版本不代表本專案自動跟進。
- 開發時的第三方查證與相容試驗使用 repo 外的隔離位置，不寫入使用者正式 Profile 或私人目錄。
