# cli 使用範例

## 使用原則

- `gchat` 需先以 `gchat login` 完成獨立 Profile 登入；所有對話不透過常駐網路埠，供 `agy`、`codex` 或使用者於終端直接呼叫。
- 每個 `--data-dir` 擁有各自獨立的 Profile、Unix Domain Socket、背景 Daemon、10 秒節流閘門與 `sessions.json`。

## 登入與查詢模型

### 初次登入與查詢可用模型

說明：完成獨立 Profile 登入後查詢 Gemini 網頁目前可用模型。

規格依據：

- `CLI-01`、`CLI-02`

前置條件：

- 已安裝 Google 官方原版 Chrome（無頭 Linux 環境另需 `xvfb`、`x11vnc`、`novnc`／`websockify`）。

操作方式：

```bash
# macOS 本機直接開啟隔離 Chrome 視窗；無頭 Linux 搭配 ssh -L 6080:127.0.0.1:6080
gchat login
gchat --json models
```

預期結果：

- `gchat login` 關閉後登入態留存於 `~/.local/share/gchat/profile`（`0700`）。
- `gchat --json models` 輸出精簡模型清單與可用狀態，結束碼為 `0`。

## 一次性問答與多帳號隔離

### 一次性問答與以 `--data-dir` 隔離多組 Google 帳號

說明：使用 `--once` 進行不落盤的一次性問答，並示範以不同 `--data-dir` 同時操作多組帳號。

規格依據：

- `CLI-03`、`CLI-04`

前置條件：

- 各帳號對應的 `--data-dir` 已分別完成 `gchat login`。

操作方式：

```bash
# 一次性問答（不寫入 sessions.json）
gchat --json ask --once "用三句話解釋 Rust 所有權"

# 多帳號隔離
gchat --data-dir ~/.local/share/gchat-a login
gchat --data-dir ~/.local/share/gchat-b login
gchat --data-dir ~/.local/share/gchat-a ask --once "用帳號 A 問問題"
gchat --data-dir ~/.local/share/gchat-b ask --model "深入分析" "用帳號 B 開新對話"
```

預期結果：

- `--once` 不會建立或修改 `sessions.json`，回傳 `session_id: null`。
- 不同 `--data-dir` 各自使用獨立的 `gchat.sock`、背景 Daemon 與 10 秒節流閘門，互不干擾。

## 持續多輪對話與中途切換模型

### 建立新對話、延續追問、中途切換模型與長文落盤

說明：以指定模型發起對話，取得 `session_id` 後於下一輪延續並中途切換模型，同時將長回覆落盤以省呼叫端 Token。

規格依據：

- `CLI-03`、`CLI-04`、`CLI-05`

前置條件：

- 已完成 `gchat login`。

操作方式：

```bash
# 第 1 輪：開新對話並指定模型
gchat --json ask --model "全天候貼心協助" "請記住暗號 BETA-9，只要回覆：已記住"

# 第 2 輪：延續同一個 session（沿用上一輪模型）
gchat ask --session s_demo01 "把剛剛的規則整理成 3 個重點"

# 第 3 輪：同一個 session 中途切換模型，並將長文落盤省 Token
gchat --json ask --session s_demo01 --model "深入分析" --out /tmp/reply.md "請給出完整比較表"

# 查看與清理本機 session 紀錄
gchat --json sessions list
gchat sessions remove s_demo01
```

預期結果：

- 第 1 輪回傳含 `session_id` 與正文之精簡 JSON，並寫入 `sessions.json`（`0600`）。
- 第 2、3 輪於同一 Gemini 對話脈絡續問；若指定模型不可用，立刻回傳結束碼 `6` 而不靜默降級。
- `sessions remove` 後 `sessions list` 不再包含該 `session_id`。
