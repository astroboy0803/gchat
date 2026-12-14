# daemon 使用範例

## 使用原則

- 由 `gchat` CLI 自動按需管理生命週期，使用者平時不需手動啟動背景服務。
- `--min-interval-secs` 與 `--idle-secs` 於新 Daemon 啟動時生效；既有 Daemon 沿用啟動設定，待閒置退出後才使用下一次設定。

## 節流閘門與多對話協調

### 以 10 秒節流閘門協調不同對話與同 session 串行

說明：多個 Agent 同時送出不同對話時，每 10 秒放行 1 個進新分頁；同一個 `session_id` 自動串行。

規格依據：

- `DM-01`、`DM-02`、`DM-03`

前置條件：

- 已完成 `gchat login`。

操作方式：

```bash
# 不同 Agent 同時執行（預設 --min-interval-secs 10、--idle-secs 120）
gchat ask --once "摘要這段文字" &
gchat ask --session s1 "延續架構討論" &
```

預期結果：

- 第 1 個請求立即進入 Chrome 分頁 1；第 2 個請求於 10 秒後進入同一個 Chrome 的分頁 2 重疊執行。
- 兩者結束且閒置 120 秒後，原版 Chrome 與短命 Daemon 自動關閉。
