# session 測試規格

## 驗收原則

- 遵循 [SDD 規範](../../standards/sdd/standard.md) 與 [專案測試要求](../../standards/project/testing.md)。
- 全部案例於獨立暫存目錄離線執行。

## 測試範圍：本機 Session 持久化管理

### SS-T01：檔案不存在時回傳空表且不建檔

對應規格：[spec.md](spec.md) `SS-01`

測試目標：確認首次載入不產生多餘檔案。

#### Given
- 不存在的 `sessions.json` 路徑。

#### When
- 呼叫 `list()` 與 `get("s1")`。

#### Then
- 回傳空清單與 `Ok(None)`，且檔案仍不存在。

### SS-T02：新增、查詢、更新、排序列舉與移除

對應規格：[spec.md](spec.md) `SS-01`、`SS-02`、`SS-03`、`SS-04`

測試目標：確認完整 CRUD 流程、權限 `0600` 與排序正確。

#### Given
- 空暫存目錄的 `SessionStore`。

#### When
- `upsert` 兩筆不同時間的 session、更新其中一筆的模型、呼叫 `list()`，最後 `remove` 其中一筆及移除不存在的 ID。

#### Then
- 檔案權限為 `0600`、`list()` 依 `updated_at_unix` 降冪排序、存在的移除回傳 `true`、不存在回傳 `false`。

### SS-T03：拒絕非法 session_id 與非 Gemini URL

對應規格：[spec.md](spec.md) `SS-02`

測試目標：確認輸入驗證阻擋非法字元與非 `https://gemini.google.com/` URL。

#### Given
- 空暫存目錄的 `SessionStore`。

#### When
- 以含空白或 `/` 的 `session_id`，或 `https://example.com/app` 呼叫 `upsert`。

#### Then
- 皆回傳 `SessionError::InvalidInput` 且不建立檔案。

### SS-T04：檔案損毀或版本不符時回傳 Corrupt 且不覆蓋

對應規格：[spec.md](spec.md) `SS-01`、`SS-02`

測試目標：確認損毀檔案不會被靜默清空。

#### Given
- 內容為無效 JSON（或 `version: 99`）的 `sessions.json`。

#### When
- 呼叫 `load()` 與 `upsert(...)`。

#### Then
- 皆回傳 `SessionError::Corrupt`，原檔內容維持不變。

## 測試實作

### 案例追溯

| 案例 ID | 測試檔案與名稱 | 測試類型 | 執行類別 | 前置資料與失敗控制 | 實際呼叫 | 結果與副作用檢查 | 測試後清理 |
|---|---|---|---|---|---|---|---|
| SS-T01 | `src/session/test.rs`／`session::test::missing_file_returns_empty_without_creating` | 單元 | 預設 | 不存在路徑 | `list`, `get` | 回空、`None`、不建檔 | 移除暫存目錄 |
| SS-T02 | `src/session/test.rs`／`session::test::upsert_list_sorted_and_remove` | 單元 | 預設 | 暫存目錄 | `upsert`, `get`, `list`, `remove` | 排序正確、mode `0600`、移除回傳值正確 | 移除暫存目錄 |
| SS-T03 | `src/session/test.rs`／`session::test::rejects_invalid_id_and_non_gemini_url` | 單元 | 預設 | 暫存目錄 | `upsert` | 回 `InvalidInput` 且不建檔 | 移除暫存目錄 |
| SS-T04 | `src/session/test.rs`／`session::test::corrupt_or_unknown_version_is_preserved` | 單元 | 預設 | 損毀與未知版本檔 | `load`, `upsert` | 回 `Corrupt` 且原檔未變 | 移除暫存目錄 |
