# daemon 測試規格

## 驗收原則

- 遵循 [SDD 規範](../../standards/sdd/standard.md) 與 [專案測試要求](../../standards/project/testing.md)。
- 預設測試透過可注入假時鐘離線執行，不實際 sleep 10 秒、不啟動真實 Chrome。

## 測試範圍：節流閘門、同 Session 串行與閒置關閉

### DM-T01：全域節流閘門精準每隔 min_interval 放行 1 個請求

對應規格：[spec.md](spec.md) `DM-01`

測試目標：確認連續 3 個請求分別於 `t=0`、`t=10`、`t=20` 放行，不受前一個任務是否結束影響。

#### Given
- `min_interval = 10s` 與可控制之假時鐘 `PacingGate`。

#### When
- 在 `t=0` 連續三次呼叫 `acquire()`。

#### Then
- 第 1 次等待 `0s`、第 2 次等待 `10s`、第 3 次等待 `20s`。

### DM-T02：同 session_id 串行、不同 session_id 與 `--once` 可重疊

對應規格：[spec.md](spec.md) `DM-02`

測試目標：確認相同 session 互斥，不同 session 或 `None` 不互相阻塞。

#### Given
- `SessionCoordinator` 實例。

#### When
- 取得 `Some("s1")` 鎖後，嘗試同時取得 `Some("s2")`、`None`（`--once`）以及非阻塞檢查 `Some("s1")`。

#### Then
- `Some("s2")` 與 `None` 立即成功；同一個 `Some("s1")` 必須等第一個 Guard 釋放後才取得。

### DM-T03：活躍任務歸零且超過 idle_secs 才觸發閒置關閉

對應規格：[spec.md](spec.md) `DM-03`

測試目標：確認有任務進行中絕不關閉，歸零並滿 `idle_secs` 才回傳 `should_shutdown == true`。

#### Given
- `idle_secs = 120` 之 `IdleTracker`。

#### When
- 有 1 個活躍任務時經過 200 秒；任務結束後經過 119 秒；再經過 2 秒。

#### Then
- 前兩次 `should_shutdown` 皆為 `false`，最後一次為 `true`。

### DM-T04：Unix Domain Socket 權限 0600 並能處理 ping 與 shutdown

對應規格：[spec.md](spec.md) `DM-04`

測試目標：確認 socket 權限為 `0600`、能正常收發 JSON 請求並優雅關閉移除 socket。

#### Given
- 暫存資料目錄的 `DaemonServer`。

#### When
- 啟動 server、檢查 socket 權限、透過 `DaemonClient` 呼叫 `ping` 與 `shutdown`。

#### Then
- socket 權限為 `0600`、`ping` 成功、`shutdown` 後 server 退出且 socket 檔被清理。

## 測試實作

### 案例追溯

| 案例 ID | 測試檔案與名稱 | 測試類型 | 執行類別 | 前置資料與失敗控制 | 實際呼叫 | 結果與副作用檢查 | 測試後清理 |
|---|---|---|---|---|---|---|---|
| DM-T01 | `src/daemon/test.rs`／`daemon::test::pacing_gate_releases_one_per_interval` | 單元 | 預設 | 假時鐘 `PacingGate` | `acquire` | 等待時間依序 `0s, 10s, 20s` | 無 |
| DM-T02 | `src/daemon/test.rs`／`daemon::test::coordinator_serializes_same_session_allows_distinct` | 單元 | 預設 | `SessionCoordinator` | `acquire_session` | 同 session 串行、異 session 與 `--once` 並發通過 | 無 |
| DM-T03 | `src/daemon/test.rs`／`daemon::test::idle_tracker_triggers_only_when_zero_active_and_elapsed` | 單元 | 預設 | 假時鐘 `IdleTracker` | `should_shutdown` | 活躍不關、逾時歸零才關 | 無 |
| DM-T04 | `src/daemon/test.rs`／`daemon::test::unix_socket_enforces_0600_and_graceful_shutdown` | 單元 | 預設 | 暫存目錄 `DaemonServer` | `DaemonClient::ping`, `shutdown` | mode `0600`、優雅退出並刪 socket | 移除暫存目錄 |

### DM-T05：業務分派、節流與閒置關閉

Given 合成業務 handler 與短時間 min_interval、idle_secs，When 經 socket 連續送出 Models 與 Ask，Then handler 收到完整輸入、放行間隔滿足設定，最後無任務時自動移除 socket。
單元／預設：`src/daemon/test.rs`／`business_requests_are_paced_and_idle_shutdown`；暫存 socket、合成 handler，完成後移除目錄。

FIX-01：模型 JSON 新增選用 description 的轉送由 src/cli/test.rs／synthetic_chrome_daemon_round_trip_and_idle_cleanup 的合成 daemon 往返，以及 src/gemini/test.rs 的模型解析測試保護；預設離線單元測試，不讀私人資料。

FIX-07 穩定性：business_requests_are_paced_and_idle_shutdown 的業務 socket 部分改用 channel／barrier 保證兩請求同時活躍，再明確 shutdown；不再依賴 30ms OS 排程完成第二請求。精確節流由 pacing_gate_releases_one_per_interval 假時鐘驗證，閒置條件由 idle_tracker_triggers_only_when_zero_active_and_elapsed 假時鐘驗證，不以放寬時間窗或重試代替驗證。
