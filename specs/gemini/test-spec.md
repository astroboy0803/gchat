# gemini 測試規格

## 驗收原則

- 遵循 [SDD 規範](../../standards/sdd/standard.md) 與 [專案測試要求](../../standards/project/testing.md)。
- 預設單元測試全部使用記憶體假 `CdpTransport` 離線執行；真實 `gemini.google.com` 測試歸屬整合測試並標示 `#[ignore]`。

## 測試範圍：Gemini 網頁健康偵測、嚴格模型切換與串流完成

### GM-T01：偵測登入牆、CAPTCHA 與 429 限流立即 Fail-Stop

對應規格：[spec.md](spec.md) `GM-01`

測試目標：確認異常頁面狀態立即回傳對應錯誤，不送出任何 prompt。

#### Given
- 假 `CdpTransport` 分別模擬導向 `accounts.google.com`、CAPTCHA 狀態、以及 429 限流提示。

#### When
- 呼叫 `list_models` 與 `ask`。

#### Then
- 依序回傳 `AuthRequired`、`AuthRequired`、`RateLimited`，且未呼叫送出指令。

### GM-T02：讀取即時模型選單

對應規格：[spec.md](spec.md) `GM-02`

測試目標：確認正確解析 `name`、`selected`、`available`。

#### Given
- 假 `CdpTransport` 回傳含 3 個模型（含 1 個 `available: false`）的 JSON。

#### When
- 呼叫 `list_models()`。

#### Then
- 回傳 3 筆對應 `ModelInfo`。

### GM-T03：嚴格模型切換成功、不可用、模糊與切換驗證失敗皆不降級

對應規格：[spec.md](spec.md) `GM-03`

測試目標：確認僅在二次驗證相符時才送出 prompt，其餘失敗一律中止送出。

#### Given
- 假 `CdpTransport` 分別模擬：① 成功切換並二次驗證相符；② 模型不存在；③ 模型 `available: false`；④ 模糊命中多模型；⑤ 點擊後讀回仍為舊模型。

#### When
- 以對應 `model` 呼叫 `ask`。

#### Then
- 僅 ① 進入送出流程並成功；②③ 回 `ModelUnavailable`、④ 回 `ModelAmbiguous`、⑤ 回 `ModelSwitchFailed`，且 ②～⑤ 皆未送出 prompt。

### GM-T04：多輪送出、附件上傳與 DOM＋網路雙重完成判定

對應規格：[spec.md](spec.md) `GM-04`

測試目標：確認在文字仍在串流時繼續等待，待 DOM 穩定且網路事件完成後擷取完整正文與 `conversation_url`。

#### Given
- 假 `CdpTransport` 模擬帶 `conversation_url`、附件上傳、第一次取樣仍在生成（Stop 存在）、第二次穩定且收到 `Network.loadingFinished` 事件。

#### When
- 呼叫 `ask`。

#### Then
- 正確等待至完成並回傳完整正文、最新 `conversation_url` 與確認後的 `active_model`。

### GM-T05：逾時回傳 Timeout 且不自動重送

對應規格：[spec.md](spec.md) `GM-04`、錯誤與失敗行為

測試目標：確認超過輪詢上限回傳 `GeminiError::Timeout` 且送出次數僅為 1。

#### Given
- 假 `CdpTransport` 持續回報仍在生成中。

#### When
- 以極小輪詢上限呼叫 `ask`。

#### Then
- 回傳 `GeminiError::Timeout`，且假管線記錄送出指令僅被呼叫一次。

## 測試實作

### 案例追溯

| 案例 ID | 測試檔案與名稱 | 測試類型 | 執行類別 | 前置資料與失敗控制 | 實際呼叫 | 結果與副作用檢查 | 測試後清理 |
|---|---|---|---|---|---|---|---|
| GM-T01 | `src/gemini/test.rs`／`gemini::test::detects_auth_wall_captcha_and_rate_limit` | 單元 | 預設 | 假 `CdpTransport` | `list_models`, `ask` | 正確回 `AuthRequired`/`RateLimited` | 無 |
| GM-T02 | `src/gemini/test.rs`／`gemini::test::lists_live_models` | 單元 | 預設 | 假 `CdpTransport` | `list_models` | 正確解析 3 筆 `ModelInfo` | 無 |
| GM-T03 | `src/gemini/test.rs`／`gemini::test::strict_model_switch_never_silently_downgrades` | 單元 | 預設 | 假 `CdpTransport` 5 情境 | `ask` | 僅驗證成功者送出，其餘 fail-fast | 無 |
| GM-T04 | `src/gemini/test.rs`／`gemini::test::ask_waits_for_dom_and_network_completion` | 單元 | 預設 | 假 `CdpTransport` ＋暫存附件 | `ask` | 雙重確認後回傳完整正文與 URL | 移除暫存附件 |
| GM-T05 | `src/gemini/test.rs`／`gemini::test::ask_timeout_does_not_resend_prompt` | 單元 | 預設 | 假 `CdpTransport` | `ask` | 回 `Timeout` 且僅送出一次 | 無 |

### GM-T06：排除無關網路完成

Given DOM 已完成但僅收到無關 requestId 的 loadingFinished，When ask 輪詢結束，Then 回 Timeout 不誤報成功。
單元／預設：`src/gemini/test.rs`／`unrelated_network_completion_is_not_success`，記憶體合成 CDP，無需清理。

### GM-T07：HTTP 失敗、事件遺失與時間窗

Given 已辨識的 batchexecute／StreamGenerate，When HTTP 503、事件佇列溢位或兩次相同文字取樣尚未滿 stable_duration，Then 分別回 UncertainResult（HTTP／dropped）或 Timeout。
單元／預設：`src/gemini/test.rs`／`relevant_http_failure_or_dropped_events_are_uncertain`、`stable_window_requires_elapsed_monotonic_time`；合成 CDP，不需清理。

### GM-T08：頁面與附件就緒

Given 導向後第一次尚未就緒、第二次就緒，When list_models，Then 等待後才安裝 bootstrap 並讀取模型。Given 附件節點不存在或上傳未就緒，When ask，Then 在送出前中止。
單元／預設：`src/gemini/test.rs`／`waits_for_page_ready_before_bootstrap`、`attachments_require_real_node_and_readiness`；合成 CDP，不需清理。
