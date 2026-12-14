# 程式與文件配置

本文件定義本專案的語言、目錄、存放邊界與索引範圍；文件撰寫與分工依[文件撰寫與維護](../documentation.md)，規格歸屬與同步原則依 [SDD 規範](../sdd/standard.md)。

## 語言與目錄

- 本專案為純 Rust CLI，正式程式、開發驗收工具與自動化測試統一使用 Rust（以受版控的 `Cargo.toml` 與 `Cargo.lock` 管理）。不引入 Node.js、Python 或第三方瀏覽器自動化框架（如 Playwright／Puppeteer）。
- 因本專案無 client／server 雙端拆分，採用單層目錄配置：正式程式放 `src/`、開發驗收命令放 `src/bin/`、跨模組輔助工具放 `src/tools/`、整合測試放 `tests/`、集中設定放 `config/`、第三方查證放 `dependencies/`。不建立空的 `client/` 或 `server/` 分層，也不採用根層 `scripts/` 或 `workflows/` 程式目錄。
- 模組 SDD 放 `specs/`，與 `src/` 模組名稱及層級 1:1 對應，不加 `components/` 分類層：

| 程式位置 | 規格位置 |
|---|---|
| `src/<模組>/` 或 `src/<檔名>.rs` | `specs/<模組或檔名>/` |
| `src/tools/<檔名>.rs` | `specs/tools/<檔名>/` |
| `src/bin/<檔名>.rs` | `specs/bin/<檔名>/` |

## 測試配置

- 單元測試拆在所屬模組的獨立 `test.rs`，不內嵌於正式程式檔；例如 `src/<模組>/mod.rs` 對應同目錄的 `test.rs`，單檔模組 `src/<模組>.rs` 對應 `src/<模組>/test.rs`。
- 同模組多檔可共用 `test.rs`，依受測責任分組，並由所屬 `test-spec.md` 逐檔對應案例；私有介面的存取仍遵守模組可見範圍。載入方式依[專案測試要求](testing.md#測試載入與定位)。
- 整合測試程式放 `tests/`，測試輔助放 `tests/support/`，合成資料與假 CDP 管線程序放 `tests/fixtures/`；這些輔助檔案不作為獨立測試入口。
- 測試規格依 [SDD 規範](../sdd/standard.md#單元與整合測試)按受測責任歸屬：單一模組案例放該模組 `test-spec.md`；跨模組協作流程放 `specs/workflows/<流程>/test-spec.md`。

## 索引位置與範圍

- 索引位於 [specs/index.md](../../specs/index.md)，內容與維護依[共用索引規範](../sdd/source-index.md)。
- 納入 `src/` 全部正式 Rust 檔案，含開發工具、CLI 與模組宣告檔；排除獨立 `test.rs` 測試檔、未修改的第三方原始碼及建置產生檔。

## 存放邊界

- 根目錄的 `README.md` 為專案入口，`AGENTS.md` 為 AI 工作入口，標準細則放 `standards/`。
- `plans/gchat/` 只放 `plan.md`（整體計畫）、`architecture.md`（現行架構）、`tasks.md`（未完成工作與執行步驟）；完成任務從 tasks 移除，必要內容更新到所屬正式文件，歷史由 Git 追溯。
- `specs/` 保存自研模組的 SDD 與操作範例；`dependencies/` 保存實際引入的第三方 crate 與外部程式（如 Google Chrome、Xvfb/noVNC）查證文件，維護要求依[第三方依賴維護](dependencies.md)。
- `src/`、`tests/` 不放第三方程式；`config/` 不放私人設定。
- 全 repo 嚴禁提交原始對話、Google 登入憑證、Chrome Profile、Cookie、私人 session、第三方 binary、下載暫存與建置產物。
