# atomic_file 使用範例

## 使用原則

- 僅供內部模組保護敏感檔案與目錄；路徑請替換為實際資料目錄。

## 私人目錄與檔案寫入

### 建立目錄並原子寫入 `sessions.json`

說明：確保資料目錄為 `0700`，並以 `0600` 原子寫入內容。

規格依據：

- `AF-01`、`AF-02`

前置條件：

- 呼叫端已取得對應資料目錄的檔案鎖。

操作方式：

```rust
use std::path::Path;
use gchat::tools::atomic_file::{ensure_private_dir, write_private_file};

ensure_private_dir(Path::new("/tmp/gchat-demo/profile"))?;
write_private_file(Path::new("/tmp/gchat-demo/sessions.json"), br#"{"sessions":{}}"#)?;
```

預期結果：

- `/tmp/gchat-demo/profile` 權限為 `0700`。
- `/tmp/gchat-demo/sessions.json` 內容完整更新且權限為 `0600`，無殘留暫存檔。
