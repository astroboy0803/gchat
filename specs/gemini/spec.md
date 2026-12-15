# gemini 規格

## 摘要

封裝透過原廠 CDP 控制 `gemini.google.com` 的全部站點業務邏輯：頁面健康與登入牆／CAPTCHA／429 偵測、即時模型選單讀取、**嚴格不降級模型切換與二次確認**、發送多輪 prompt 與附件上傳，以及結合 DOM 狀態與 CDP 網路事件的串流完成交叉判定與純文字擷取。

## 職責與邊界

本目標負責：

- 導向 `https://gemini.google.com/app` 或既有 `conversation_url` 並啟用 `Page`／`Network` CDP 領域。
- 偵測登入牆（導向 `accounts.google.com` 或出現登入按鈕）、CAPTCHA 驗證與限流提示（429），立即回傳結構化錯誤。
- 讀取即時 DOM 模型選單回傳可用模型清單（`list_models`）。
- 嚴格切換模型：開啟選單、精確或正規化比對目標名稱、點擊切換、**再次讀回目前選中模型確認生效**；失敗即回傳 `GeminiError::ModelUnavailable` 並中止送出。
- 上傳本機附件（透過 CDP `DOM.setFileInputFiles`）並等待處理就緒。
- 送出 prompt 並交叉等待「DOM 停止按鈕消失＋最後回覆文字連續穩定＋CDP 網路請求完成」後，擷取完整純文字、是否有思考摘要與最新 `conversation_url`。

本目標不負責：

- 不負責讀寫 `sessions.json`（由 [session](../session/spec.md) 負責）。
- 不負責 Chrome 程序啟動與關閉（由 [chrome](../chrome/spec.md) 負責）。
- 不得自動重試已送出但逾時的 prompt（防重複扣額度）。

## 使用情境

| 使用者或呼叫端 | 使用時機 | 要完成的結果 |
|---|---|---|
| `cli`（`models`） | 查詢帳號可用模型 | 回傳即時網頁模型選單清單 |
| `cli`（`ask`） | 發起新對話或延續多輪 | 在確認模型無誤後送出 prompt，回傳完整純文字與最新 `conversation_url` |

## 依賴與前置條件

| 依賴或條件 | 用途 | 無法使用時的結果 |
|---|---|---|
| [cdp](../cdp/spec.md) `CdpClient<T>` | 送出 `Page.navigate`、`Runtime.evaluate`、`DOM.setFileInputFiles` 與接收 `Network.*` 事件 | 回傳 `GeminiError::Cdp` |

## 引用方式

| 項目 | 內容 |
|---|---|
| 封裝形式 | 內部 Rust 模組 `crate::gemini` |
| 加入方式 | 於 `src/lib.rs` 匯出 |
| 引用方式 | 建立 `GeminiPage::new(cdp_client)` 並呼叫 `list_models` 或 `ask`，範例見 [examples.md](examples.md) |

## 公開介面

### 公開項目摘要

| 名稱 | 類型 | 用途 | 對應規格 | 必要內部流程 |
|---|---|---|---|---|
| `GeminiPage::list_models` | 方法 | 導向 Gemini 並讀取即時模型選單 | `GM-01`、`GM-02` | 頁面健康檢查 |
| `GeminiPage::ask` | 方法 | 檢查登入、嚴格切換模型、上傳附件、送出並等待完整回覆 | `GM-01`、`GM-03`、`GM-04` | 嚴格模型切換與雙重完成判定 |

## 資料契約

### `ModelInfo`

| 欄位 | 型別 | 必要性 | 限制 | 說明 |
|---|---|---|---|---|
| `name` | `String` | 必要 | 非空 | 網頁模型選單顯示名稱 |
| `selected` | `bool` | 必要 | 布林 | 是否為目前選中模型 |
| `available` | `bool` | 必要 | 布林 | 是否可點擊（未停用／未鎖定） |

### `AskRequest` / `AskResponse`

| 欄位 | 型別 | 必要性 | 限制 | 說明 |
|---|---|---|---|---|
| `conversation_url`（輸入） | `Option<String>` | 選填 | 無則開 `https://gemini.google.com/app` | 延續既有對話的網址 |
| `model`（輸入） | `Option<String>` | 選填 | 非空則強制嚴格切換 | 目標模型名稱 |
| `prompt`（輸入） | `String` | 必要 | 非空白 | 欲送出的提示文字 |
| `files`（輸入） | `Vec<PathBuf>` | 選填 | 檔案必須存在 | 欲上傳附件路徑 |
| `text`（輸出） | `String` | 必要 | 非空 | 最終完整純文字回覆 |
| `conversation_url`（輸出） | `String` | 必要 | 以 `https://gemini.google.com/` 開頭 | 本輪完成後的對話網址 |
| `active_model`（輸出） | `String` | 必要 | 實測選中名稱 | 送出前確認生效的模型名稱 |
| `warnings`（輸出） | `Vec<String>` | 必要 | 可為空 | 異常警示（例如疑似無思考摘要） |

## 行為規格

### 公開行為

#### GM-01：頁面健康與風控狀態偵測

行為規則：

- 導向目標頁並待頁面就緒後，檢查目前 URL 與頁面語意狀態：
  - 若 URL 指向 `accounts.google.com` 或頁面出現登入要求，回傳 `GeminiError::AuthRequired`。
  - 若偵測到 CAPTCHA／人機驗證，回傳 `GeminiError::AuthRequired`（附明確提示）。
  - 若偵測到限流／配額耗盡提示，回傳 `GeminiError::RateLimited`。

#### GM-02：讀取即時模型選單

行為規則：

- 先執行 `GM-01`；通過後展開模型選單並讀取所有項目之 `name`、`selected`、`available`，關閉選單後回傳清單。

#### GM-03：嚴格模型切換與二次驗證（絕不靜默降級）

行為規則：

- 若 `AskRequest.model` 為 `Some(target)`：
  1. 開啟即時選單，解析成唯一完整模型項目（優先不分大小寫完全相符；其次唯一正規化別名相符；多重模糊命中回傳 `GeminiError::ModelAmbiguous`，不靠任意子字串矇過錯字）。
  2. 若找不到或 `available == false`，立即回傳 `GeminiError::ModelUnavailable`，**絕不送出 prompt**。
  3. 若尚未選中則點擊切換；若有附件上傳，須於**附件處理完成後、送出前**再次讀取當前選中模型確認未偏移；不符則回傳 `GeminiError::ModelSwitchFailed`，**絕不送出 prompt**。
  4. 生成結束後再次讀取頁面選中模型標籤：若與送出前目標不符，回傳 `GeminiError::ModelDriftDetected`（並明確標記 `submitted = true` 禁止重送）。
  5. 邊界誠實聲明：UI 選中標籤與思考摘要檢查屬於最高強度前端驗證，仍無法密碼學證明 Google 遠端後端模型身分，此限制須於回傳與文件中明示。

#### GM-04：送出 Prompt、附件與雙重完成判定

行為規則：

- 若 `files` 非空，透過 CDP `DOM.setFileInputFiles` 上傳並等待附件就緒；失敗直接中止。
- 送出前先清空 CDP 事件佇列並記錄既有回覆基準（回覆數量與最後一則回覆的身分／指紋）。
- 輸入 `prompt` 並送出，立即記錄 `submitted = true`。
- 輪詢等待完成，須同時滿足：
  1. 生成期間持續檢查未跳出登入牆／CAPTCHA／429 限流；
  2. 出現新回覆（新身分或數量增加）且正文非空；
  3. DOM 中無「Stop generating」狀態，且正文在明定的穩定時間窗（例如連續 1.5 秒內兩次取樣）完全不變；
  4. CDP 事件中屬於本輪送出後觸發的 `StreamGenerate` / `batchexecute` `requestId` 已成功結束（HTTP 2xx 且非 `loadingFailed`／取消）。
- 若逾時或網路與 DOM 訊號互相矛盾，回傳 `GeminiError::Timeout` / `GeminiError::UncertainResult`（皆攜帶 `submitted = true` 與已知 `conversation_url`），**嚴禁自動重送**。

## 錯誤與失敗行為

| 情境 | 穩定錯誤或結果 | 必要資料 | 副作用與禁止行為 |
|---|---|---|---|
| 登入牆或 CAPTCHA | `GeminiError::AuthRequired(String)` | 偵測原因 | 立即停手不重試 |
| 限流或配額不足 | `GeminiError::RateLimited(String)` | 頁面臨界提示 | 立即停手不重試 |
| 模型不存在／停用／切換不符 | `GeminiError::ModelUnavailable` / `ModelSwitchFailed` / `ModelAmbiguous` | 目標名稱與可用清單 | **絕不送出 prompt** |
| 生成逾時 | `GeminiError::Timeout` | 目前已收字數 | **絕不自動重送** |

## 實作設計

### 實作位置與執行平台

| 項目 | 內容 |
|---|---|
| 程式位置 | `src/gemini/mod.rs`（單元測試位於 `src/gemini/test.rs`） |
| 執行平台與必要能力 | Rust 1.100+；依賴泛型 `CdpClient<T>` |

### 就緒與完成判定的必要設計

導向後以單調時鐘 deadline 輪詢，須 document.readyState 非 loading，且登入牆、風控提示或輸入框出現才安裝 helper。模型清單與切換以 async Promise 展開選單並等待項目，結束時關閉選單。附件先取得 DOM document，再查詢 input[type="file"] 的非零 nodeId，設定檔案後等待上傳指示消失且附件項目出現。

僅接納目標 session 的 Network.requestWillBeSent 中 URL 含 StreamGenerate 或 batchexecute 的 requestId。每個相關 request 須 HTTP 2xx 且 loadingFinished；相關失敗、非 2xx 或事件遺失皆回報 UncertainResult。正文穩定時間使用 Instant，預設 1.5 秒；測試可設零。

### Runtime 錯誤與新版介面

Runtime.evaluate 若有 exceptionDetails，優先回傳 Protocol，內容包含 exception.description 或 text，不解析錯誤物件為業務資料。模型按鈕支援 data-test-id 所在自訂元件的內層 button；模型清單限模型選單內項目，支援 menuitemradio、aria-checked，排除設定子選單，以 lock 圖示或 upsell 標記識別不可用模型。讀取與切換驗證使用同一模型項目名稱，避免頁首簡稱與完整選項不一致。開啟選單須等待延遲載入的按鈕，完成後關閉 overlay。

輸入鎖定 rich-textarea 的 role=textbox/contenteditable 編輯器（不選 Quill clipboard），以 execCommand insertText 通知編輯器；等待真正可見、可用的送出按鈕才點擊。送出／停止控制優先使用結構屬性及 mat-icon，並支援英文與繁體中文 aria-label；無可用送出控制時回傳失敗，不以合成 Enter 假報已送出。

模型項目點擊後先輪詢最多 1500ms 等待自然關閉，才進入 finally 清理。closeMenu 對已關閉選單不再點擊，僅等待 backdrop 卸載後返回；仍開啟時先點擊 .cdk-overlay-backdrop，並在 document.body 與 document 派發含 keyCode:27 的 Escape，等待最多 250ms；仍未關閉才點擊模式按鈕，等待最多 1500ms，最後未關閉才回報錯誤。回覆節點共用 responseNodes()：優先 model-response，完全沒有時才回退 [data-response-id], .response-container。正文依序採用非空的 message-content .markdown、message-content，再找第一個不在 model-thoughts 內且文字非空的 .markdown，最後回退整個最後回覆。

展開選單每次點擊最多等待 500ms（不超過總計 10 秒 deadline）；未出現項目就回到外層重新點擊，避免 overlay 退出動畫忽略第一次 click 後等待到總逾時。關閉後不再點擊按鈕，另等最多 200ms 直到 backdrop 卸載，包含清理入口時項目已消失的情況。
