use gchat::cdp::{CdpClient, CdpError, CdpTransport};
use gchat::cli::{exit_code, run_with_backend, Backend};
use gchat::gemini::{AskRequest, AskResponse, GeminiError, GeminiPage, ModelInfo, PollConfig};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fs;
use std::io::Cursor;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static WF_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let seq = WF_SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("gchat_wf_{tag}_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

struct ReplayTransport(VecDeque<Value>);
impl CdpTransport for ReplayTransport {
    fn send_frame(&mut self, _raw: &str) -> Result<(), CdpError> {
        Ok(())
    }
    fn recv_frame(&mut self, _deadline: Instant) -> Result<String, CdpError> {
        self.0
            .pop_front()
            .map(|v| v.to_string())
            .ok_or(CdpError::Closed)
    }
}

struct OfflineBackend(VecDeque<Vec<Value>>);

impl Backend for OfflineBackend {
    fn login(&mut self, _: &Path, _: Option<&Path>, _: u16) -> Result<String, GeminiError> {
        Ok("ok".into())
    }
    fn list_models(&mut self, _: &Path, _: Option<&Path>, _: bool) -> Result<Vec<ModelInfo>, GeminiError> {
        let script = self.0.pop_front().unwrap();
        let mut page = GeminiPage::new(CdpClient::new(ReplayTransport(script.into())));
        page.list_models()
    }
    fn ask(&mut self, _: &Path, _: Option<&Path>, _: bool, req: AskRequest) -> Result<AskResponse, GeminiError> {
        let script = self.0.pop_front().unwrap();
        let mut page = GeminiPage::new(CdpClient::new(ReplayTransport(script.into())))
            .with_poll_config(PollConfig {
                max_polls: 4,
                poll_interval: Duration::ZERO,
                required_stable_polls: 2,
            });
        page.ask(req)
    }
}

fn ok(id: u64, val: Value) -> Value {
    json!({ "id": id, "result": { "result": { "value": val } } })
}
fn empty(id: u64) -> Value {
    json!({ "id": id, "result": {} })
}

#[test]
fn offline_multi_turn_model_switch_and_fail_fast() {
    let dir = temp_dir("e2e");
    let d = dir.to_str().unwrap();

    let models_json = json!([
        {"name": "Fast", "selected": true, "available": true},
        {"name": "Pro", "selected": false, "available": true}
    ]);

    let mut backend = OfflineBackend(
        vec![
            // Step 1: models
            vec![empty(1), empty(2), empty(3), ok(4, json!({"status": "ok"})), ok(5, models_json.clone())],
            // Step 2: ask --model Pro
            vec![
                empty(1), empty(2), empty(3), ok(4, json!({"status": "ok"})),
                ok(5, models_json.clone()), ok(6, json!(true)), ok(7, json!("Pro")),
                ok(8, json!({"count": 0})), ok(9, json!(true)),
                ok(10, json!({"status": "ok"})),
                json!({"method": "Network.loadingFinished", "params": {"requestId": "r1"}}),
                ok(11, json!({"count": 1, "generating": false, "text": "ans1", "url": "https://gemini.google.com/app/e2e1"})),
                ok(12, json!({"status": "ok"})),
                ok(13, json!({"count": 1, "generating": false, "text": "ans1", "url": "https://gemini.google.com/app/e2e1"})),
                ok(14, json!("Pro")),
            ],
            // Step 3: ask --session <id> --model BadModel -> fail-fast 6
            vec![empty(1), empty(2), empty(3), ok(4, json!({"status": "ok"})), ok(5, models_json)],
        ]
        .into(),
    );

    let run_cli = |argv: &[&str], b: &mut OfflineBackend| {
        let args: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
        let mut stdin = Cursor::new(Vec::<u8>::new());
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_with_backend(&args, b, &mut stdin, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    };

    let (c1, out1, _) = run_cli(&["gchat", "--data-dir", d, "--json", "models"], &mut backend);
    assert_eq!(c1, exit_code::OK);
    assert!(out1.contains("Pro"));

    let (c2, out2, _) = run_cli(&["gchat", "--data-dir", d, "--json", "ask", "--model", "Pro", "q1"], &mut backend);
    assert_eq!(c2, exit_code::OK);
    let v2: Value = serde_json::from_str(&out2).unwrap();
    let sid = v2["session_id"].as_str().unwrap();
    assert_eq!(v2["text"].as_str().unwrap(), "ans1");
    assert_eq!(
        fs::metadata(dir.join("sessions.json")).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let (c3, _, _) = run_cli(&["gchat", "--data-dir", d, "ask", "--session", sid, "--model", "BadModel", "q2"], &mut backend);
    assert_eq!(c3, exit_code::MODEL_UNAVAILABLE);

    let _ = fs::remove_dir_all(&dir);
}
