# atomic_file 測試規格

## 驗收原則

- 遵循 [SDD 規範](../../../standards/sdd/standard.md) 與 [專案測試要求](../../../standards/project/testing.md)。
- 所有預設測試皆在獨立暫存目錄執行，不讀寫使用者真實目錄。

## 測試範圍：私人目錄與原子寫檔

### AF-T01：建立新私人目錄並收緊既有寬鬆目錄權限

對應規格：[spec.md](spec.md) `AF-01`

測試目標：確認建立新目錄與既有 `0755` 目錄都會被收緊為 `0700`。

#### Given
- 一個空暫存根目錄，以及一個權限為 `0755` 的既有子目錄。

#### When
- 對不存在的子目錄與既有的 `0755` 子目錄分別呼叫 `ensure_private_dir`。

#### Then
- 兩個目錄皆存在且 Unix 權限遮罩 `& 0o777` 皆為 `0o700`。

### AF-T02：目標路徑為既有一般檔案時拒絕覆寫

對應規格：[spec.md](spec.md) `AF-01`

測試目標：確認 `ensure_private_dir` 不會刪除既有一般檔案。

#### Given
- 一個含內容的既有一般檔案。

#### When
- 對該檔案路徑呼叫 `ensure_private_dir`。

#### Then
- 回傳 `Err` 且原檔案內容保持不變。

### AF-T03：原子寫入新檔並以 0600 覆蓋寬鬆舊檔

對應規格：[spec.md](spec.md) `AF-02`

測試目標：確認寫入內容正確、權限為 `0600`，且不殘留暫存檔。

#### Given
- 一個權限為 `0644`、含舊內容的目標檔。

#### When
- 呼叫 `write_private_file` 寫入新內容。

#### Then
- 目標檔內容為新內容、權限為 `0o600`，且父目錄無殘留暫存檔。

### AF-T04：無父目錄路徑回傳 InvalidInput

對應規格：[spec.md](spec.md) `AF-02`、錯誤與失敗行為

測試目標：確認缺少父目錄時安全失敗。

#### Given
- 空路徑 `Path::new("")`。

#### When
- 呼叫 `write_private_file`。

#### Then
- 回傳 `io::ErrorKind::InvalidInput`。

## 測試實作

### 案例追溯

| 案例 ID | 測試檔案與名稱 | 測試類型 | 執行類別 | 前置資料與失敗控制 | 實際呼叫 | 結果與副作用檢查 | 測試後清理 |
|---|---|---|---|---|---|---|---|
| AF-T01 | `src/tools/atomic_file/test.rs`／`tools::atomic_file::test::ensures_private_dir_mode_0700` | 單元 | 預設 | 暫存根目錄與 `0755` 子目錄 | `ensure_private_dir` | 目錄存在且 mode `& 0o777 == 0o700` | 移除暫存根目錄 |
| AF-T02 | `src/tools/atomic_file/test.rs`／`tools::atomic_file::test::rejects_file_path_for_dir` | 單元 | 預設 | 暫存一般檔案 | `ensure_private_dir` | 回傳 `Err` 且原檔內容不變 | 移除暫存根目錄 |
| AF-T03 | `src/tools/atomic_file/test.rs`／`tools::atomic_file::test::writes_atomically_with_0600_and_tightens_existing` | 單元 | 預設 | 暫存 `0644` 舊檔 | `write_private_file` | 內容更新、mode `0o600`、無殘留暫存檔 | 移除暫存根目錄 |
| AF-T04 | `src/tools/atomic_file/test.rs`／`tools::atomic_file::test::rejects_empty_path_without_parent` | 單元 | 預設 | 空路徑 | `write_private_file` | `ErrorKind::InvalidInput` | 無 |
