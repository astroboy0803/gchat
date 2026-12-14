# atomic_file 規格

## 摘要

提供安全的檔案原子寫入與目錄權限保護功能，確保 `sessions.json` 等敏感本機資料在寫入中斷時不會損毀，且建立之檔案與目錄權限嚴格收斂（檔案 `0600`、目錄 `0700`）。

## 職責與邊界

本目標負責：

- 建立權限為 `0700` 的私人目錄（含必要父層）。
- 以「同目錄暫存檔寫入 → `0600` 權限設定 → `sync_all` → 原子 `rename`」寫入檔案內容。

本目標不負責：

- 不負責檔案內容的 JSON Schema 解析或業務邏輯。
- 不負責多行程併發鎖定（由 [file_lock](../file_lock/spec.md) 負責）。

## 使用情境

| 使用者或呼叫端 | 使用時機 | 要完成的結果 |
|---|---|---|
| `session` 模組 | 更新 `sessions.json` | 原子替換內容並維持 `0600` 權限，中斷時不留半成品 |
| `chrome` 模組 | 初始化專用 `profile/` 目錄 | 確保目錄存在且權限收緊為 `0700` |

## 依賴與前置條件

| 依賴或條件 | 用途 | 無法使用時的結果 |
|---|---|---|
| Rust 標準函式庫 `std::fs`、`std::os::unix::fs::PermissionsExt` | 建立目錄、設定 Unix 權限、寫檔與 rename | 回傳 `io::Error`，不覆寫既有目標檔 |

## 引用方式

| 項目 | 內容 |
|---|---|
| 封裝形式 | 內部 Rust 模組 `crate::tools::atomic_file` |
| 加入方式 | 於 `src/tools/mod.rs` 匯出 |
| 引用方式 | 呼叫 `ensure_private_dir` 或 `write_private_file`，範例見 [examples.md](examples.md) |

## 公開介面

### 公開項目摘要

| 名稱 | 類型 | 用途 | 對應規格 | 必要內部流程 |
|---|---|---|---|---|
| `ensure_private_dir` | 公開函式 | 建立並收緊目錄權限為 `0700` | `AF-01` | 無 |
| `write_private_file` | 公開函式 | 以 `0600` 權限原子寫入檔案 | `AF-02` | 原子替換流程 |

### `ensure_private_dir(path: &Path) -> io::Result<()>`

確保指定目錄存在並將其權限設為 `0700`。

對應規格：`AF-01`

#### 輸入

| 名稱 | 型別 | 必要性 | 預設值 | 限制與說明 |
|---|---|---|---|---|
| `path` | `&Path` | 必要 | 無 | 目標目錄路徑；不可指向既有一般檔案 |

#### 輸出

| 型別或結果 | 說明 |
|---|---|
| `io::Result<()>` | 成功時目錄存在且權限為 `0700` |

#### 失敗

| 情境 | 穩定錯誤或結果 |
|---|---|
| `path` 已存在且為一般檔案，或無建立權限 | 回傳 `io::Error`，不刪除既有檔案 |

### `write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()>`

以 `0600` 權限原子寫入並替換目標檔案。

對應規格：`AF-02`、原子替換流程

#### 輸入

| 名稱 | 型別 | 必要性 | 預設值 | 限制與說明 |
|---|---|---|---|---|
| `path` | `&Path` | 必要 | 無 | 目標檔案路徑，必須具有父目錄 |
| `bytes` | `&[u8]` | 必要 | 無 | 完整檔案位元組內容 |

#### 輸出

| 型別或結果 | 說明 |
|---|---|
| `io::Result<()>` | 成功時目標檔完整更新為 `bytes` 且權限為 `0600` |

#### 失敗

| 情境 | 穩定錯誤或結果 |
|---|---|
| 缺少父目錄、寫入失敗或 rename 失敗 | 回傳 `io::Error`，清理暫存檔且保留原目標檔不變 |

## 行為規格

### 公開行為

#### AF-01：建立與收緊私人目錄

適用條件：

- 目標路徑不存在，或已存在為目錄（即使原權限較寬鬆如 `0755`）。

輸入或觸發：

- 呼叫 `ensure_private_dir(path)`。

行為規則：

- 若目錄不存在則遞迴建立；完成後一律將目標目錄權限收緊為 `0700`。
- 若目標路徑已存在且不是目錄，立即回傳錯誤。

輸出與副作用：

- 目標目錄存在且 Unix mode 為 `0700`。

失敗或禁止行為：

- 不得刪除或覆寫同名一般檔案。

#### AF-02：原子寫入私人檔案

適用條件：

- 目標路徑具有有效父目錄。

輸入或觸發：

- 呼叫 `write_private_file(path, bytes)`。

行為規則：

- 先透過 `ensure_private_dir` 確保父目錄存在且為 `0700`。
- 在同目錄建立唯一暫存檔（於建立時即設權限 `0600`，避免短暫以 `0644` 暴露）。
- 寫入全部 `bytes` 並呼叫 `sync_all()`，再以 `fs::rename` 原子替換目標檔。
- 若目標檔原本權限較寬鬆（如 `0644`），替換後必須成為 `0600`。

輸出與副作用：

- 目標檔案內容等於 `bytes`、權限為 `0600`，同目錄無殘留暫存檔。

失敗或禁止行為：

- 任一步驟失敗時移除暫存檔並保留既有目標檔原貌。

## 錯誤與失敗行為

| 情境 | 穩定錯誤或結果 | 必要資料 | 副作用與禁止行為 |
|---|---|---|---|
| 路徑無父目錄 | `io::ErrorKind::InvalidInput` | 錯誤訊息含目標路徑 | 不建立任何暫存檔 |
| 目標目錄實為檔案 | `io::ErrorKind::AlreadyExists` | 錯誤訊息含目標路徑 | 不刪除既有檔案 |
| 寫入或權限失敗 | 對應 `io::Error` | 原始 OS 錯誤 | 清理暫存檔，保留原目標檔 |

## 實作設計

### 實作位置與執行平台

| 項目 | 內容 |
|---|---|
| 程式位置 | `src/tools/atomic_file.rs`（單元測試位於 `src/tools/atomic_file/test.rs`） |
| 執行平台與必要能力 | Rust 1.100+；macOS 與 Linux（Unix `OpenOptionsExt::mode` 與 `PermissionsExt`） |

### 必要內部流程與設計約束

#### 原子替換流程

使用於公開入口：

- `write_private_file`

落實規格：

- `AF-02`

必須固定的理由：

- 若先以預設 umask 建檔再 `chmod`，在極短時間內敏感資料仍會以 `0644` 暴露；必須於 `OpenOptions::new().create_new(true).mode(0o600)` 建檔時直接指定權限，再 `sync_all` 與 `rename`。

```text
1. 取得 parent = path.parent()（無則回傳 InvalidInput），驗證 path 與 parent 非指向非法 symlink
2. ensure_private_dir(parent)
3. 以唯一名稱建立同目錄 tmp 檔（create_new(true), write(true), mode(0o600)）
4. write_all(bytes) -> sync_all()（失敗則 remove_file(tmp) 並回錯）
5. fs::rename(tmp, path)（失敗則 remove_file(tmp) 並回錯）
6. 開啟 parent 目錄並執行 sync_all() 確保目錄項目持久化（僅在 rename 後失敗時回報「已替換但耐久性未確認」，不宣稱原檔不變）
```

> 注意：本模組僅供內部私人狀態檔（如 `sessions.json`）使用；使用者指定的 `--out` 輸出檔不得呼叫 `write_private_file`（避免將使用者既有輸出目錄 `chmod 0700`）。
