# cli 使用範例

## 使用原則

- `gchat` 需先以 `gchat login` 完成獨立 Profile 登入；所有對話不透過常駐網路埠，供 `agy`、`codex` 或使用者於終端直接呼叫。

## 登入與查詢模型

### 初次登入與查詢可用模型

說明：完成獨立 Profile 登入後查詢 Gemini 網頁目前可用模型。

規格依據：

- `CLI-01`、`CLI-02`

前置條件：

- 已安裝 Google 官方原版 Chrome（Linux 無頭環境另需 `xvfb`、`x11vnc`、`novnc`）。

操作方式：

```bash
gchat login
gchat models --json
```

預期結果：

- `gchat login` 關閉後登入態留存於 `~/.local/share/gchat/profile`（`0700`）。
- `gchat models --json` 輸出精簡模型清單，結束碼為 `0`。

## 持續多輪對話與中途切換模型

### 建立新對話、延續追問與中途切換模型

說明：以指定模型發起對話，取得 `session_id` 後於下一輪延續並切換模型，同時將長回覆落盤以省呼叫端 Token。

規格依據：

- `CLI-03`、`CLI-04`

前置條件：

- 已完成 `gchat login`。

操作方式：

```bash
# 第 1 輪：開新對話指定模型
gchat ask --model "Pro" --json "請幫我整理這段 Rust trait 設計的邊界條件"

# 第 2 輪：延續同一個 session（沿用上一輪模型）
gchat ask --session s_demo01 "把第 2 點展開成具體測試案例"

# 第 3 輪：同一個 session 中途切換模型，並將長文落盤省 Token
gchat ask --session s_demo01 --model "Thinking" --out /tmp/reply.md --json "請給出完整比較表"
```

預期結果：

- 第 1 輪回傳含 `session_id` 與正文之精簡 JSON，並寫入 `sessions.json`（`0600`）。
- 第 2、3 輪於同一 Gemini 對話脈絡續問；若指定模型不可用，立刻回傳結束碼 `6` 而不靜默降級。
