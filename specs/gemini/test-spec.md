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

### GM-T09：Runtime JavaScript 例外

Given Runtime.evaluate 同時含錯誤物件 value 與 exceptionDetails，When eval_json，Then 優先回 Protocol 並包含 description；無 description 時使用 text。
單元／預設：`src/gemini/test.rs`／`runtime_exceptions_precede_payload_decoding`，記憶體 CDP，無需清理。

### GM-T10：新版中英文 DOM 契約

Given 新版自訂元件模型按鈕、radio 項目、checked／lock 狀態與 Quill 編輯器，When 安裝 helper，Then 使用內層 button、模型專屬範圍與可靠 insertText，不直接覆寫正文；送出等待可用按鈕，無控制時不送出。
單元／預設：`src/gemini/test.rs`／`bootstrap_supports_localized_structural_controls`，檢查 helper 必要契約；實際 DOM 由本機顯式唯讀探測核對。停止按鈕與回覆區的新對話頁無實例，仍待顯式生成驗證。

### GM-T11：切換模型等待自然關閉與正文擷取

Given 選取模型後有關閉動畫，When 執行 SelectModel，Then 點擊後先等待最多 1500ms 再 finally 清理；已關閉時不再點擊，僅等待 backdrop 卸載，仍開啟時先用不依賴 showing class 的 backdrop 與含 keyCode:27 的 Escape 清理，等最多 250ms；未關閉才回退模式按鈕並等最多 1500ms。Given 回覆有正文子節點，When PollReply，Then 優先讀正文、缺少時回退外層。
單元／預設：`src/gemini/test.rs`／`model_selection_waits_before_cleanup_and_reply_prefers_body`；驗證注入 JS 的時序與必要選擇器契約，無外部資源、無需清理。動畫實際行為待使用者續測。

### GM-T12：首次展開點擊被忽略與 backdrop 卸載

Given 合成時鐘、第一個 click 被忽略、第二個 click 才出現項目，When 執行正式 openMenu JavaScript，Then 在總 deadline 前成功，恰好點擊兩次。Given 項目消失但 backdrop 仍在，When closeMenu，Then 等到 backdrop 卸載且不再點擊模型按鈕。
單元／預設（macOS）：`src/gemini/test.rs`／`menu_retries_ignored_click_and_waits_for_overlay_detach`，以系統 JavaScriptCore 執行正式 helper 和合成 DOM／時鐘；不啟動 Chrome、不連網。Linux 不執行此平台限定測試，仍執行其他記憶體 CDP 測試。JSContext 與 JSString 測後釋放。

### GM-T13：思考佔位不遮蔽正文、回覆節點不重複

Given 兩輪 model-response 各含 response-container，且最新回覆先有空 markdown 思考區、後有真正 message-content，When baseline 與 PollReply，Then 都只計兩輪且正文為 ALPHA-7。另驗證 message-content 為空時略過思考 markdown、採第一個非空正文 markdown，以及所有正文節點缺少時回退外層；無 model-response 時才使用舊版節點。
單元／預設（macOS）：`src/gemini/test.rs`／`reply_nodes_and_text_skip_thought_placeholders`；系統 JavaScriptCore 執行完整正式 bootstrap，使用合成 DOM，不讀真實對話、不啟動 Chrome。JSContext 與 JSString 測後釋放。
