# cdp 測試規格

## 驗收原則

- 遵循 [SDD 規範](../../standards/sdd/standard.md) 與 [專案測試要求](../../standards/project/testing.md)。
- 全部案例以記憶體管線離線執行，不啟動 Chrome。

## 測試範圍：CDP NUL 幀與 JSON-RPC 客戶端

### CDP-T01：NUL 分隔幀正確送出、讀取與 EOF 偵測

對應規格：[spec.md](spec.md) `CDP-01`

測試目標：確認 `PipeTransport` 正確附加與剝除 `\0`，並在 EOF 時回傳 `Closed`。

#### Given
- 以記憶體緩衝區建構的 `PipeTransport`。

#### When
- 送出兩筆 JSON 字串，並從含兩筆 `\0` 分隔幀的緩衝區連續讀取三次。

#### Then
- 寫出緩衝區為兩段以 `\0` 結尾的位元組；前兩次讀取還原原字串；第三次遇到 EOF 回傳 `CdpError::Closed`。

### CDP-T02：拒絕含 NUL 字元的送出幀

對應規格：[spec.md](spec.md) `CDP-01`

測試目標：避免破壞幀邊界。

#### Given
- `PipeTransport` 實例。

#### When
- 呼叫 `send_frame("{\"a\":\"\0\"}")`。

#### Then
- 回傳 `CdpError::Protocol`，且寫出緩衝區保持空白。

### CDP-T03：呼叫指令期間緩衝事件並正確配對回應與遠端錯誤

對應規格：[spec.md](spec.md) `CDP-02`、`CDP-03`

測試目標：確認事件不會干擾回應配對，且 `drain_events` 依序取回事件。

#### Given
- 假 `CdpTransport` 預先排入：1 筆 `Network.responseReceived` 事件、1 筆 `id=1` 成功結果、1 筆 `id=2` 遠端錯誤。

#### When
- 依序執行兩次 `call`，再呼叫 `drain_events()`。

#### Then
- 第一次 `call` 取得成功 `Value`、第二次回傳 `CdpError::Remote`、`drain_events()` 回傳該筆事件並清空佇列。

### CDP-T04：無效 JSON 回應回傳 Protocol 錯誤

對應規格：[spec.md](spec.md) `CDP-02`、錯誤與失敗行為

測試目標：確認毀損 JSON 不會 panic。

#### Given
- 假 `CdpTransport` 回傳非 JSON 字串 `{bad`。

#### When
- 呼叫 `call("Target.getTargets", json!({}), None)`。

#### Then
- 回傳 `CdpError::Protocol`。

## 測試實作

### 案例追溯

| 案例 ID | 測試檔案與名稱 | 測試類型 | 執行類別 | 前置資料與失敗控制 | 實際呼叫 | 結果與副作用檢查 | 測試後清理 |
|---|---|---|---|---|---|---|---|
| CDP-T01 | `src/cdp/test.rs`／`cdp::test::pipe_transport_nul_framing_and_eof` | 單元 | 預設 | 記憶體 `Vec` / `Cursor` | `send_frame`, `recv_frame` | 正確 `\0` 編解碼與 `Closed` | 無 |
| CDP-T02 | `src/cdp/test.rs`／`cdp::test::pipe_transport_rejects_embedded_nul` | 單元 | 預設 | 含 `\0` 字串 | `send_frame` | 回 `Protocol` 且未寫入 | 無 |
| CDP-T03 | `src/cdp/test.rs`／`cdp::test::client_buffers_events_and_matches_responses` | 單元 | 預設 | 記憶體假 `CdpTransport` | `call`, `drain_events` | 成功/遠端錯誤配對正確且事件依序取出 | 無 |
| CDP-T04 | `src/cdp/test.rs`／`cdp::test::client_returns_protocol_error_on_invalid_json` | 單元 | 預設 | 毀損 JSON 幀 | `call` | 回 `CdpError::Protocol` | 無 |

### CDP-T06：真實 FD 逾時與幀限制

Given 合成 Unix pipe，When 沒有資料、寫端塞滿或對端送出超限無 NUL 幀，Then 讀寫在 deadline 返回 Timeout、超限立即返回 Protocol。
單元／預設：`src/cdp/test.rs`／`fd_pipe_deadlines_and_incremental_limit`；僅使用合成 UnixStream，離開 scope 關閉。

CDP-T06 同時由 `src/cdp/test.rs`／`fd_pipe_write_timeout_and_frame_errors` 驗證實際 FD 寫入塞滿逾時、收發 NUL 幀、UTF-8 與輸出大小限制及關閉；`fd_pipe_partial_eof_is_protocol_error` 驗證半幀 EOF 回報 Protocol。執行類別與清理方式相同。

### CDP-T07：多分頁 pipe 分派

Given 兩個 page client 使用同一 pipe 且原始 command id 相同，When 交錯收到兩頁事件與反序回覆，Then 還原各自 command id、事件不混收；佇列溢位可觀察。
單元／預設：`src/cdp/test.rs`／`shared_pipe_routes_reversed_responses_and_session_events`；記憶體合成傳輸，不需清理。

### CDP-T08：斷管與重設連線

Given 合成 UnixStream 的對端已關閉，When send_frame_until，Then 回 Closed。Given ConnectionReset／BrokenPipe 與空／非空接收緩衝，When 分類錯誤，Then 分別回 Closed／truncated Protocol；其他錯誤保持 Io。
單元／預設：`src/cdp/test.rs`／`fd_pipe_send_to_closed_peer_is_closed`、`pipe_disconnect_errors_match_eof_semantics`；合成 UnixStream 與 ErrorKind，不啟動 Chrome，FD 隨 scope 關閉。Linux 寫滿後關閉讀端的整合情境沿用 CDP-T06。
