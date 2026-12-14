# session 使用範例

## 使用原則

- 呼叫端於寫入前應持有對應資料目錄的 `FileLock`；範例路徑僅供示意。

## 本機多輪對照表操作

### 記錄與讀取對話 Session

說明：儲存新對話的 URL 與模型，供後續多輪延續使用。

規格依據：

- `SS-01`、`SS-02`、`SS-03`、`SS-04`

前置條件：

- 具備暫存目錄寫入權限。

操作方式：

```rust
use std::path::Path;
use gchat::session::{SessionRecord, SessionStore};

let store = SessionStore::new(Path::new("/tmp/gchat-demo/sessions.json"));
store.upsert("s1", SessionRecord {
    conversation_url: "https://gemini.google.com/app/abc123".to_string(),
    model: Some("Pro".to_string()),
    updated_at_unix: 1_765_000_000,
})?;
let rec = store.get("s1")?;
```

預期結果：

- `sessions.json` 以 `0600` 原子寫入；`store.get("s1")` 回傳對應紀錄。
