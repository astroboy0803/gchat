# Linux 臨時登入輔助工具（Xvfb / x11vnc / noVNC）

## 基本資訊

| 項目 | 內容 |
|---|---|
| 類別 | 外部程式（僅 Linux 無頭環境 `gchat login` 選用） |
| 精確版本與來源 | Ubuntu/Debian 官方 APT 套件 `xvfb`、`x11vnc`、`novnc`／`websockify`；無頭 Linux ARM64 實機版本待 P4 查證 |
| 用途 | 在無畫面 Linux Server 上僅於 `gchat login` 期間臨時提供綁定 `127.0.0.1` 的虛擬顯示畫面，供使用者經 SSH 隧道親手完成 Google 登入與 2FA |
| 查證方式與日期 | `2026-12-14`；架構與標準契約核對（無頭 Linux ARM64 實機安裝與驗證待 P4） |

### 官方文件

- X.Org Xvfb：`https://www.x.org/releases/X11R7.6/doc/man/man1/Xvfb.1.xhtml`
- noVNC：`https://github.com/novnc/noVNC`

### 已核對契約與限制

- **絕不常駐**：僅於 `gchat login` 執行期間啟動，使用者結束登入（`Ctrl+C` 或關閉視窗）時由父行程一併清理終止。
- **僅綁 `127.0.0.1`**：`x11vnc` 與 `novnc`/`websockify` 一律傳入 `-listen 127.0.0.1`（或等效參數），禁止對 `0.0.0.0` 開埠。
- **macOS 不需要**：macOS `gchat login` 直接開啟原生 Chrome 視窗，完全不依賴本組套件。

### 適用 Patch

無

## 基本使用方式

於無頭 Linux Server 執行 `gchat login` 後，由本機透過 `ssh -L 6080:127.0.0.1:6080 <user>@<host>` 連線 `http://127.0.0.1:6080` 完成人工登入。
