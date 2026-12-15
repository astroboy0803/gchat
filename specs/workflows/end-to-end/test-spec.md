# 端到端流程 測試規格

## 驗收原則

- 遵循 [SDD 規範](../../../standards/sdd/standard.md) 與 [專案測試要求](../../../standards/project/testing.md)。
- 離線整合測試使用記憶體假 CDP 管線與暫存資料目錄，納入 `cargo test --locked` 預設執行。
- 真實 Google Chrome 端到端測試標示 `#[ignore]`，僅於取得使用者明示授權時顯式執行。

## 測試範圍：跨模組整合與真實 Chrome 顯式驗收

### WF-T01：離線端到端多輪對話、模型切換、落盤與錯誤攔截

對應規格：[cli/spec.md](../../cli/spec.md) `CLI-02`、`CLI-03`、[gemini/spec.md](../../gemini/spec.md) `GM-03`、`GM-04`、[session/spec.md](../../session/spec.md) `SS-02`

測試目標：串聯 `cli`、`file_lock`、`session`、`gemini` 與 `cdp` 完整離線流程，驗證不啟動真實 Chrome 即可全鏈路運作。

#### Given
- 暫存 `data-dir` 與可重放多輪腳本的假 `CdpTransport`。

#### When
- 依序執行 `models` → `ask --model Pro` → `ask --session <id>` → `ask --session <id> --model BadModel`。

#### Then
- 前三步皆成功且 `sessions.json` 權限為 `0600`；最後一步因模型不可用回傳結束碼 `6` 且未送出 prompt。

### WF-T02：真實 Google Chrome 原版管線端到端驗收（顯式）

對應規格：[chrome/spec.md](../../chrome/spec.md) `CH-04`、[gemini/spec.md](../../gemini/spec.md) `GM-01`–`GM-04`、[plan.md](../../../plans/gchat/plan.md#交付分期與階段順序) P3／P4

測試目標：在真實 macOS 或無頭 Linux ARM64 環境以已登入的獨立測試 Profile 驗證 `models`、多輪 `ask`、中途切換模型與跨行程恢復。

#### Given
- 已安裝 Google 官方原版 Chrome 且於獨立測試 `GCHAT_E2E_DATA_DIR` 完成人工 `gchat login`。

#### When
- 顯式執行端到端測試呼叫真實 `gchat` 流程。

#### Then
- 成功列出帳號即時模型、完成 2 輪持續對話與模型切換，且未觸發靜默降級或殘留 Chrome 孤兒行程。

## 測試實作

### 顯式執行條件

| 測試名稱 | 需要的資源 | 成本 | 執行時機與授權 |
|---|---|---|---|
| `tests/e2e_real_chrome.rs`／`real_chrome_multi_turn_and_model_switch` | macOS 本機或無頭 Linux 原版 Chrome ＋已登入隔離測試 Profile | 消耗真實 Gemini 網頁額度、約 30–60 秒 | 僅於 P3／P4 經使用者明示授權後以 `cargo test --locked --test e2e_real_chrome real_chrome_multi_turn_and_model_switch -- --ignored --exact` 執行 |

### 案例追溯

| 案例 ID | 測試檔案與名稱 | 測試類型 | 執行類別 | 前置資料與失敗控制 | 實際呼叫 | 結果與副作用檢查 | 測試後清理 |
|---|---|---|---|---|---|---|---|
| WF-T01 | `tests/e2e_offline.rs`／`offline_multi_turn_model_switch_and_fail_fast` | 整合 | 預設 | 暫存目錄＋假 `CdpTransport` | `cli` 完整管線 | 多輪成功、mode `0600`、錯誤模型回傳 `6` | 移除暫存目錄 |
| WF-T02 | `tests/e2e_real_chrome.rs`／`real_chrome_multi_turn_and_model_switch` | 整合 | 顯式 | 真實 Chrome ＋獨立測試 Profile（環境變數指定） | 真實 `gchat` 流程 | 多輪成功、模型切換確認、無殘留程序 | 不刪除測試 Profile，僅清理暫存檔 |

WF-T02 的實際呼叫透過獨立 gchat binary 驗證跨程序 Daemon 接線：models JSON 須至少有兩個可用且名稱非空的模型；ask --once 不建立 session；ask --model 建立 session；ask --session 保留 URL、session ID 與合成記憶標記；同 session 中途換至第二個模型後再次核對模型、URL、session ID 與標記。不存下原始對話。測試結束保留隔離 Profile 與 session，Daemon 依 idle_secs 自動關閉；含節流及生成約需數分鐘。
