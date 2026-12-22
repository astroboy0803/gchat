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

### FIX-01：Base UI、Lexical 與送出期限

- new_model_names_accept_description_and_reject_ambiguity：用途別名解析至 Neon（有效 Red→Green）。
- base_ui_models_and_lexical_async_text_are_supported：JavaScriptCore 執行合成 Base UI DOM，排除另一個輸入選單，忽略圖示與全新標籤，upsell 不可用，焦點 Escape 關閉；合成多行更新後送出一次、不一致不送出。
- send_transport_failure_is_uncertain：送出時斷線回 submitted=unknown，不得重送，頁面期限小於 CDP。

以上均位於 src/gemini/test.rs，為預設單元測試；JavaScriptCore 測試僅 macOS。合成資料不含真實使用者內容；無外部連線。

### FIX-02 回覆與完成條件

- src/gemini/test.rs／graphql_abort_waits_for_settled_snapshot：合成 GraphQL 200 與先到達的 ERR_ABORTED，等待後續 settled 才完成；有效 Red→Green。
- src/gemini/test.rs／modern_reply_rejects_failed_network_and_unsettled_abort：非 2xx、其他失敗、未 settled 中斷回不確定；只有 batchexecute 或持續 streaming 不完成，保留 partial_len、不重送。
- src/gemini/test.rs／modern_reply_preserves_lists_code_and_ignores_controls：JavaScriptCore 合成新節點、pending/streaming/settled/未知狀態、停止鈕與正文，保留清單、程式碼縮排及空行，排除按鈕與圖示。
- base_ui_models_and_lexical_async_text_are_supported 加入延遲 500ms 才出現 Carbon 的合成選單，600ms 數量穩定後仍可讀回 locked 項目。

均為預設單元測試；JavaScriptCore 僅 macOS，無外部服務。未保存實機 DOM 或真實對話。

### FIX-03：Markdown 格式

src/gemini/test.rs／markdown_tables_nested_lists_and_fences_preserve_structure：JavaScriptCore 合成 DOM，驗證 th 表格與無 th 首列標題、儲存格管線跳脫與換行壓平、行內反引號、標題、巢狀清單縮排，程式碼含三個反引號時使用四個，圍欄內三個換行與縮排原樣保留，外部過多空行壓縮。有效 Red→Green。預設 macOS 單元測試，無真實資料、無 Chrome、無外部服務；測試 context 隨測試釋放。既有 FIX-02 文字格式測試持續保護圖示與 action bar 排除。

### FIX-04：填字焦點與錯誤分類

- src/gemini/test.rs／input_focus_recovers_delayed_menu_restore：JavaScriptCore 合成選單關閉 100ms 後搶焦點，必須重新 focus、穩定 300ms、全選後再等 100ms。舊版有效 Red，新版 Green。
- focus_timeout_and_post_selection_restore_do_not_allow_input：全選後搶焦點需重新穩定／全選；永遠無法聚焦則 5 秒 false，不許填字。
- unstable_focus_fails_before_insert_or_send：Rust 收到準備 false 時回焦點錯誤，不執行 Input.insertText。
- base_ui_models_and_lexical_async_text_are_supported 擴充驗證內容不一致只含長度，以及文字一致但送出鈕不可用的獨立診斷，不會點擊。

以上皆為預設單元測試，JavaScriptCore 僅 macOS；合成時鐘不需實際等待、不連網，無私人內容。

### FIX-05 審查追溯

預設單元測試均位於 src/gemini/test.rs；JavaScriptCore 測試僅 macOS，無外部資料。
- M1：historical_baseline_waits_and_health_ignores_conversation_text（延遲歷史、數量穩定、空歷史失敗）；historical_count_and_identity_both_must_change（只有數量或只有 id 變化不可完成）。
- M2：post_send_errors_are_marked_and_explicit_model_check_is_strict、completed_reply_survives_optional_model_check_failure；送出後錯誤標記與完整正文保留。
- M3：historical_baseline_waits_and_health_ignores_conversation_text（對話與提示元件區分）。
- M4／M5／S2：markdown_tables_nested_lists_and_fences_preserve_structure 擴充連結、有序清單獨立編號與內容數字保留。
- S1／S3：送出前清事件與 data-test-id 優先；既有 base_ui_models_and_lexical_async_text_are_supported 維持合成按鈕選擇保護。
- S4：duplicate_model_names_are_ambiguous_even_with_unique_description，有效 Red→Green。
- S6：ask_send_false_disconnect_and_once_order_are_observable，ask 層級 false／斷線與 Input.insertText、send 各一次且順序正確。
- S5：依主控裁定不處理。
- S7：本 spec 與 README 統一新版網路證據及實際模型名稱。

ask_post_send_health_and_cdp_failures_keep_submission_context 另驗證 ask 層級送出後 AuthRequired／RateLimited／CDP 分類與 submitted 標記。ask_send_false_disconnect_and_once_order_are_observable 同時注入填字前的舊 GraphQL 503 事件，須於實際送出前清除；並覆蓋逾時仍僅送一次。

### FIX-06：公式唯一輸出

src/gemini/test.rs／math_annotations_render_once_and_preserve_latex：系統 JavaScriptCore 執行正式 renderReply 與合成 MathML／KaTeX DOM，驗證行內公式、katex-display、math display=block、MathML 與視覺層不重複、無 annotation 的文字後援，以及含管線／連續空行／縮排／反斜線的 LaTeX 在正文及表格內不壓縮、不跳脫。有效 Red→Green。預設 macOS 單元測試，不連網、不啟動 Chrome，不保存真實資料。

### FIX-07 複查追溯

- R1：hidden_captcha_textarea_is_not_prompt_editor、nav_login_link_counts_but_account_link_does_not，兩個舊版有效 Red→Green。
- A：full_page_error_excludes_sidebar_but_keeps_error_banner，複本移除側欄後保留外部整頁提示，不修改原 DOM。
- B：session_model_read_failure_warns_but_observed_drift_fails：session 帶入模型事後讀取失敗保留正文、實際漂移維持報錯；舊 AskRequest JSON 無 model_explicit 時預設 false。明確模型仍由 post_send_errors_are_marked_and_explicit_model_check_is_strict 保護。
- C：ask_send_false_disconnect_and_once_order_are_observable 增加累計 dropped=9、送出後新增 dropped 兩情境，前者成功、後者不確定。
- D：duplicate_purposes_are_ambiguous，兩個不同 name、同 description 回 ModelAmbiguous。

均為 src/gemini/test.rs 預設單元測試，JavaScriptCore 僅 macOS；無 Chrome、無外部服務。
