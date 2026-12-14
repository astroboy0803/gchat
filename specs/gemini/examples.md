# gemini 使用範例

## 使用原則

- 呼叫前應由 `chrome` 建立已登入專用 Profile 的 `CdpClient`，並持有 `FileLock`。

## 嚴格指定模型發問

### 查詢模型並於既有對話切換模型發問

說明：先確認可用模型，再於既有對話 URL 切換指定模型發問。

規格依據：

- `GM-01`、`GM-02`、`GM-03`、`GM-04`

前置條件：

- `cdp_client` 已連線至已登入 `gemini.google.com` 的原版 Chrome。

操作方式：

```rust
use gchat::gemini::{AskRequest, GeminiPage};

let mut page = GeminiPage::new(cdp_client);
let models = page.list_models()?;
let reply = page.ask(AskRequest {
    conversation_url: Some("https://gemini.google.com/app/abc123".into()),
    model: Some("Pro".into()),
    prompt: "請整理這段架構的風險".into(),
    files: vec![],
})?;
```

預期結果：

- 若 `Pro` 可用且切換驗證成功，回傳 `reply.text` 與更新後 `reply.conversation_url`；否則立即回傳錯誤，絕不送出 prompt。
