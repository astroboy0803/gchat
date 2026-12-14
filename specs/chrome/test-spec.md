# chrome 測試規格

## 驗收原則

- 遵循 [SDD 規範](../../standards/sdd/standard.md) 與 [專案測試要求](../../standards/project/testing.md)。
- 預設單元測試不啟動真實 Google Chrome，不讀寫使用者真實 Profile。

## 測試範圍：Chrome 路徑、安全參數與管線子行程

### CH-T01：依優先序解析 Chrome 路徑且明確路徑無效時不靜默回退

對應規格：[spec.md](spec.md) `CH-01`

測試目標：確認 explicit → env → 平台預設順序，以及明確指定不存在路徑時直接失敗。

#### Given
- 注入的模擬檔案存在函式。

#### When
- 分別測試有效 explicit、無效 explicit、有效 env、以及平台預設候選解析。

#### Then
- 有效 explicit 優先；無效 explicit 回傳 `ChromeError::NotFound`；缺 explicit 時依序命中 env 與平台預設路徑。

### CH-T02：無頭安全參數必含 pipe 與獨立 profile，嚴禁 TCP 除錯埠

對應規格：[spec.md](spec.md) `CH-02`

測試目標：確認參數絕不開啟 TCP 埠且正確切換 `--headless=new` 與 `--xvfb`。

#### Given
- 一個專用 profile 路徑。

#### When
- 分別以 `use_xvfb = false` 與 `use_xvfb = true` 呼叫 `build_headless_args`。

#### Then
- 兩者皆含 `--remote-debugging-pipe`、`--user-data-dir`、`--disable-sync`，皆**不含** `--remote-debugging-port`；僅 `use_xvfb = false` 含 `--headless=new`。

### CH-T03：Linux 無頭 login 計畫嚴格綁定 127.0.0.1 且停用自動化 pipe

對應規格：[spec.md](spec.md) `CH-03`

測試目標：確認人工登入期間不開自動化 pipe 且絕不綁定 `0.0.0.0`。

#### Given
- 目標平台 Linux 無 `DISPLAY`、port `6080`。

#### When
- 呼叫 `build_login_plan`。

#### Then
- Chrome 參數不含 `--remote-debugging-pipe`；VNC 與 noVNC 參數明確綁定 `127.0.0.1` 且不含 `0.0.0.0`。

### CH-T04：FD 3/4 管線啟動、交換 NUL 幀與 Drop 清理子行程

對應規格：[spec.md](spec.md) `CH-04`

測試目標：以極簡合成子行程驗證 POSIX FD 3/4 掛接與釋放無殭屍程序。

#### Given
- 一個讀取 FD 3 並回寫 `\0` 結尾回應至 FD 4 的極簡合成命令（或 `sh`）。

#### When
- 呼叫 `ChromeProcess::spawn_pipe_command`，送出一幀並讀回，隨後 Drop Guard。

#### Then
- 成功收發資料，且 Drop 後子行程正確回收退出。

## 測試實作

### 案例追溯

| 案例 ID | 測試檔案與名稱 | 測試類型 | 執行類別 | 前置資料與失敗控制 | 實際呼叫 | 結果與副作用檢查 | 測試後清理 |
|---|---|---|---|---|---|---|---|
| CH-T01 | `src/chrome/test.rs`／`chrome::test::resolves_chrome_binary_by_priority_without_silent_fallback` | 單元 | 預設 | 模擬 `exists_fn` | `resolve_chrome_binary` | 優先序正確、無效 explicit 報錯 | 無 |
| CH-T02 | `src/chrome/test.rs`／`chrome::test::headless_args_enforce_pipe_and_forbid_tcp_port` | 單元 | 預設 | 暫存路徑 | `build_headless_args` | 含 pipe 與獨立 dir、不含 TCP port | 無 |
| CH-T03 | `src/chrome/test.rs`／`chrome::test::linux_login_plan_binds_loopback_only_without_pipe` | 單元 | 預設 | Linux 模擬條件 | `build_login_plan` | 綁 `127.0.0.1`、無 `0.0.0.0`、無 pipe | 無 |
| CH-T04 | `src/chrome/test.rs`／`chrome::test::spawn_pipe_exchanges_fd3_fd4_and_cleans_up_child` | 單元 | 預設 | 合成 FD 3/4 echo 命令 | `spawn_pipe_command` | 收發成功且 Drop 回收子行程 | 移除暫存目錄 |
