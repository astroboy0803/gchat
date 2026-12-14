# file_lock 使用範例

## 使用原則

- 鎖檔應置於受保護的資料目錄內；持有期間勿開啟多個 Chrome 程序存取同一 Profile。

## 取得與釋放獨佔鎖

### 操作 Profile 前取得鎖

說明：確保同一資料目錄同時僅單一 `gchat` 行程執行。

規格依據：

- `FL-01`

前置條件：

- 具備目標暫存或資料目錄寫入權限。

操作方式：

```rust
use std::path::Path;
use gchat::tools::file_lock::FileLock;

let _guard = FileLock::try_acquire(Path::new("/tmp/gchat-demo/gchat.lock"))?;
// 在此安全執行 Chrome 操作；離開作用域自動釋放鎖
```

預期結果：

- 首次取得成功；同時若有另一行程嘗試鎖定同一路徑，將立即收到 `LockError::Busy`。
