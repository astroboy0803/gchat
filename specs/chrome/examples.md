# chrome 使用範例

## 使用原則

- 正式環境須已安裝 Google 官方原版 Chrome；profile 路徑一律獨立於日常瀏覽器。

## 啟動無頭 Chrome 管線

### 依平台解析並建立無頭參數

說明：解析 Chrome 執行檔並組裝零 TCP 埠啟動參數。

規格依據：

- `CH-01`、`CH-02`

前置條件：

- 系統已安裝 Google Chrome 或設定 `GCHAT_CHROME_BIN`。

操作方式：

```rust
use std::path::Path;
use gchat::chrome::{build_headless_args, resolve_chrome_binary};

let bin = resolve_chrome_binary(None, None)?;
let args = build_headless_args(Path::new("/tmp/gchat-demo/profile"), false);
```

預期結果：

- `bin` 指向原版 Chrome 路徑；`args` 包含 `--remote-debugging-pipe` 與 `--headless=new`，且不包含 `--remote-debugging-port`。
