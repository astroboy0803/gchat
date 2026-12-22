# cli 測試規格

## 驗收原則

- 遵循 [SDD 規範](../../standards/sdd/standard.md) 與 [專案測試要求](../../standards/project/testing.md)。
- 全部單元案例注入假 `Backend`，於暫存目錄完全離線執行。

## 測試範圍：CLI 參數解析、分派、省 Token 輸出與穩定結束碼

### CLI-T01：無效參數、空 prompt、未知 session 與互斥輸入回傳結束碼 2

對應規格：[spec.md](spec.md) `CLI-03`、`CLI-04`、錯誤與失敗行為

測試目標：確認輸入驗證在啟動 Chrome 前就攔截並回傳結束碼 `2`。

#### Given
- 注入的假 `Backend` 與空暫存 `data-dir`。

#### When
- 分別以空白 prompt、同時給 `<prompt>` 與 `--prompt-stdin`、未知 `--session missing`、以及 `sessions remove missing` 執行。

#### Then
- 皆回傳結束碼 `2` 且假 `Backend` 未被呼叫。

### CLI-T02：`ask` 支援一次性（`--once`）不存檔、新建多輪 session、延續沿用模型、以及中途切換模型

對應規格：[spec.md](spec.md) `CLI-03`

測試目標：確認 `--once` 不寫入 `sessions.json`、`--once` 與 `--session` 互斥；持續模式正確寫入 `0600` 檔案並延續／切換模型。

#### Given
- 假 `Backend` 回傳固定正文與 `conversation_url`。

#### When
- 先執行 `ask --once "quick"`，確認不建檔；再執行 `ask --once --session s1 "bad"`；接著依序執行第 1 次不帶 `--session` 帶 `--model Pro`、第 2 次帶該 `session_id` 不帶 `--model`、第 3 次帶該 `session_id` 與 `--model Thinking`。

#### Then
- `--once` 成功且不寫 `sessions.json`；`--once --session` 回傳結束碼 `2`；持續模式第 1 次建立新 `session_id`、第 2 次沿用 `Pro`、第 3 次切換 `Thinking` 並更新 `sessions.json`。

### CLI-T03：`ask --out` 將正文落盤以節省 stdout Token

對應規格：[spec.md](spec.md) `CLI-03`

測試目標：確認指定 `--out` 時正文寫入目標檔，stdout 不重複印出全文。

#### Given
- 假 `Backend` 回傳長正文。

#### When
- 執行 `ask --json --out <file> "prompt"`。

#### Then
- 目標檔內容為完整正文，JSON stdout 含 `out_path` 且不含 `text`。

### CLI-T04：錯誤類型精準對應穩定結束碼 3～7

對應規格：[spec.md](spec.md) 錯誤與失敗行為

測試目標：確認 `Busy`→`3`、`AuthRequired`→`4`、`RateLimited`→`5`、`ModelUnavailable`→`6`、`Timeout`→`7`。

#### Given
- 假 `Backend` 分別回傳各類錯誤，以及已鎖定的鎖檔。

#### When
- 執行 `ask` 或 `models`。

#### Then
- 結束碼與 stderr 錯誤代碼精確相符。

### CLI-T05：`models` 與 `sessions list/remove` 正常輸出

對應規格：[spec.md](spec.md) `CLI-02`、`CLI-04`

測試目標：確認精簡純文字與 `--json` 輸出格式正確，且 `sessions` 不觸發 Chrome 後端。

#### Given
- 含 1 筆紀錄的 `sessions.json` 與回傳 2 個模型的假 `Backend`。

#### When
- 執行 `models --json`、`sessions list`、`sessions remove <id>`。

#### Then
- 結束碼皆為 `0`，輸出精簡且移除成功。

## 測試實作

### 案例追溯

| 案例 ID | 測試檔案與名稱 | 測試類型 | 執行類別 | 前置資料與失敗控制 | 實際呼叫 | 結果與副作用檢查 | 測試後清理 |
|---|---|---|---|---|---|---|---|
| CLI-T01 | `src/cli/test.rs`／`cli::test::rejects_invalid_inputs_with_exit_code_2` | 單元 | 預設 | 假 `Backend` ＋暫存目錄 | `cli::run_with_backend` | 回傳碼 `2` 且未呼叫後端 | 移除暫存目錄 |
| CLI-T02 | `src/cli/test.rs`／`cli::test::ask_creates_continues_and_switches_model` | 單元 | 預設 | 假 `Backend` ＋暫存目錄 | `cli::run_with_backend` | `sessions.json` 正確更新且模型延續/切換無誤 | 移除暫存目錄 |
| CLI-T03 | `src/cli/test.rs`／`cli::test::ask_out_writes_file_without_dumping_text_to_stdout` | 單元 | 預設 | 假 `Backend` ＋暫存輸出檔 | `cli::run_with_backend` | 檔案含全文、stdout JSON 不含 `text` | 移除暫存目錄 |
| CLI-T04 | `src/cli/test.rs`／`cli::test::maps_errors_to_stable_exit_codes` | 單元 | 預設 | 鎖檔＋各錯誤假 `Backend` | `cli::run_with_backend` | 結束碼 `3`/`4`/`5`/`6`/`7` 精準對應 | 移除暫存目錄 |
| CLI-T05 | `src/cli/test.rs`／`cli::test::models_and_sessions_subcommands_output_cleanly` | 單元 | 預設 | 假 `Backend` ＋暫存 `sessions.json` | `cli::run_with_backend` | 結束碼 `0`、輸出精簡、移除成功 | 移除暫存目錄 |

### CLI-T08：拒絕懸空輸出連結

Given 暫存目錄中指向 data-dir 尚不存在檔案的 symlink，When 執行 ask --out，Then 回傳 2、backend 未被呼叫且目標不存在。

單元／預設：`src/cli/test.rs`／`rejects_dangling_output_symlink`；使用暫存目錄，完成後移除。

### CLI-T09：target attach

Given 合成 CDP 有 page 或沒有 page，When 建立頁面連線，Then 分別 attach 既有 page 或建立 about:blank 後 attach，且 flatten=true、回傳 sessionId。
單元／預設：`src/cli/test.rs`／`attaches_existing_or_created_page`；記憶體 pipe，無需清理。

### CLI-T10：合成 Chrome 與 Daemon 完整往返

Given 暫存 shell 啟動器與 Rust 合成 CDP 子程序只回覆 CDP JSON、短命 Daemon 與隔離 data-dir，When ChromeBackend 查詢模型、指定 Pro 送出並再次查詢，Then 取得完整答案、實測 Pro、browser 重用且閒置後移除 socket、釋放鎖；兩個分頁須在各自送出後才能完成，並刻意共用 requestId 驗證並行不混線。
單元／預設：`src/cli/test.rs`／`synthetic_chrome_daemon_round_trip_and_idle_cleanup`（子程序由同檔 `synthetic_pipe_peer` 支援）；不啟動 Chrome、不連網，完成後移除合成程式與暫存目錄。

### CLI-T11：Daemon 入口與失敗不重送

Given 合成資料目錄、鎖衝突與錯誤 socket 回覆，When 執行內部 Daemon 入口、解碼 CDP 錯誤、連線不支援的背景啟動程序，Then 參數錯誤為 2、正常閒置退出為 0、鎖衝突為 1、錯誤保留且啟動等待有期限，不送出業務。
單元／預設：`src/cli/test.rs`／`daemon_entrypoint_and_wire_failures_are_explicit`；合成 Unix socket 與目前測試執行檔，完成後移除目錄。

### CLI-T12：輸入、Profile 與保存失敗邊界

Given 合成登入程序、Profile 鎖、資料鎖或損壞 stdin，When 執行 CLI，Then 鎖衝突及輸入錯誤不送出；已送出後保存鎖衝突須回報 submitted=true 且不產生 sessions.json。Given CDP 缺少 targetId／sessionId，When attach，Then 明確回報 Protocol。
單元／預設：`src/cli/test.rs`／`frontend_failure_boundaries_preserve_input_and_profile`、`attach_rejects_missing_target_or_session_identifiers`、`coordinated_save_lock_failure_reports_submitted`；暫存目錄、/usr/bin/true 與合成輸入，完成後移除。

### CLI-T13：送出後 Daemon 斷線

Given 合成 socket 回覆 ping 後僅接收一次 Ask 並斷線，When ChromeBackend.ask，Then 回 UncertainResult、禁止重送；若 socket 路徑為目錄而無法建立 server，須明確失敗。
單元／預設：`src/cli/test.rs`／`daemon_disconnect_after_request_is_uncertain_without_retry`；合成 Unix socket，完成後移除。

### FIX-01：Profile 鎖忙碌

src/cli/test.rs／login_and_requests_report_profile_busy：暫存 daemon.lock 持有期間，login 與 models 均映射為結束碼 3。預設單元測試，無 Chrome、無外部連線，測後清除目錄。既有合成 Chrome Daemon 往返測試持續保護 socket 啟動與共用流程。

ask_creates_continues_and_switches_model 擴充斷言：本次 --model 的 model_explicit=true，未指定、沿用 session 模型則為 false。
