# cdp 使用範例

## 使用原則

- 正式環境僅接上 Chrome `--remote-debugging-pipe` 的 FD 3/4；測試環境可注入記憶體假管線。

## 發送 CDP 指令並讀取事件

### 查詢瀏覽器 Targets

說明：透過 `CdpClient` 發送 `Target.getTargets` 並取回結果。

規格依據：

- `CDP-01`、`CDP-02`、`CDP-03`

前置條件：

- 已建立有效的 `CdpTransport`。

操作方式：

```rust
use serde_json::json;
use gchat::cdp::CdpClient;

let mut client = CdpClient::new(transport);
let result = client.call("Target.getTargets", json!({}), None)?;
let events = client.drain_events();
```

預期結果：

- `result` 包含 `targetInfos` 陣列；期間抵達的非同步事件可由 `drain_events()` 依序取得。
