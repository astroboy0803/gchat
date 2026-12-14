# file_lock 測試規格

## 驗收原則

- 遵循 [SDD 規範](../../../standards/sdd/standard.md) 與 [專案測試要求](../../../standards/project/testing.md)。
- 全部案例於暫存目錄離線執行。

## 測試範圍：獨佔檔案鎖

### FL-T01：成功取得鎖、阻擋並發取得、釋放後可再取得

對應規格：[spec.md](spec.md) `FL-01`

測試目標：確認非阻塞互斥與 Drop 自動釋放運作正確。

#### Given
- 一個空暫存目錄內的鎖檔路徑。

#### When
- 第一次呼叫 `FileLock::try_acquire`，持有期間進行第二次 `try_acquire`，再 Drop 第一個 Guard 後進行第三次 `try_acquire`。

#### Then
- 第一次成功且鎖檔權限為 `0600`；第二次回傳 `LockError::Busy`；Drop 後第三次成功。

### FL-T02：無效路徑回傳 Io 錯誤

對應規格：[spec.md](spec.md) `FL-01`、錯誤與失敗行為

測試目標：確認無法建立鎖檔時回傳 `LockError::Io`。

#### Given
- 空路徑 `Path::new("")`。

#### When
- 呼叫 `FileLock::try_acquire`。

#### Then
- 回傳 `LockError::Io`。

## 測試實作

### 案例追溯

| 案例 ID | 測試檔案與名稱 | 測試類型 | 執行類別 | 前置資料與失敗控制 | 實際呼叫 | 結果與副作用檢查 | 測試後清理 |
|---|---|---|---|---|---|---|---|
| FL-T01 | `src/tools/file_lock/test.rs`／`tools::file_lock::test::acquires_blocks_and_releases_lock` | 單元 | 預設 | 暫存目錄鎖檔路徑 | `FileLock::try_acquire` | 首取成功且 `0600`、次取 `Busy`、釋放後重取成功 | 移除暫存目錄 |
| FL-T02 | `src/tools/file_lock/test.rs`／`tools::file_lock::test::returns_io_error_for_invalid_path` | 單元 | 預設 | 空路徑 | `FileLock::try_acquire` | 回傳 `LockError::Io` | 無 |
