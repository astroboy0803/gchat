# 第三方查證資料

本目錄保存本專案實際依賴的第三方 Rust crate 與外部程式查證文件，規範見[第三方依賴維護](../standards/project/dependencies.md)，文件格式見[查證文件模板](templates/reference.md)。

| 第三方名稱 | 類別 | 狀態 | 查證文件 |
|---|---|---|---|
| Google Chrome（官方原版） | 外部瀏覽器引擎 | 已初核（實機端到端待 P3/P4） | [chrome.md](chrome.md) |
| `clap` | Rust 直接依賴 | 已初核（`Cargo.lock` 鎖定待 P1.1） | [clap.md](clap.md) |
| `serde` / `serde_json` | Rust 直接依賴 | 已初核（`Cargo.lock` 鎖定待 P1.1） | [serde.md](serde.md) |
| `libc` | Rust 直接依賴 | 已初核（`Cargo.lock` 鎖定待 P1.1） | [libc.md](libc.md) |
| `xvfb` / `x11vnc` / `novnc` | Linux 選用登入輔助 | 已初核（Linux 實機待 P4） | [linux-login-tools.md](linux-login-tools.md) |
