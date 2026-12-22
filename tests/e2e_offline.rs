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
fn ready_script(mut script: Vec<Value>) -> VecDeque<Value> {
    for v in &mut script {
        if let Some(id) = v["id"].as_u64() {
            if id >= 5 {
                v["id"] = json!(id + 1);
            }
        }
    }
    script.insert(4, ok(5, json!(true)));
    script.into()
}
impl CdpTransport for ReplayTransport {
    fn send_frame(&mut self, raw: &str) -> Result<(), CdpError> {
        let v: Value = serde_json::from_str(raw).unwrap();
        if v["method"] == "Input.insertText"
            || v["params"]["expression"]
                .as_str()
                .is_some_and(|e| e.starts_with("window.__gchatSend("))
        {
            let id = v["id"].as_u64().unwrap();
            for r in &mut self.0 {
                if let Some(n) = r["id"].as_u64() {
                    if n >= id {
                        r["id"] = json!(n + 1);
                    }
                }
            }
            self.0.push_front(if v["method"] == "Input.insertText" {
                empty(id)
            } else {
                ok(id, json!(true))
            });
        }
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
    fn list_models(
        &mut self,
        _: &Path,
        _: Option<&Path>,
        _: bool,
    ) -> Result<Vec<ModelInfo>, GeminiError> {
        let script = self.0.pop_front().unwrap();
        let mut page = GeminiPage::new(CdpClient::new(ReplayTransport(ready_script(script))));
        page.list_models()
    }
    fn ask(
        &mut self,
        _: &Path,
        _: Option<&Path>,
        _: bool,
        req: AskRequest,
    ) -> Result<AskResponse, GeminiError> {
        let script = self.0.pop_front().unwrap();
        let mut page = GeminiPage::new(CdpClient::new(ReplayTransport(ready_script(script))))
            .with_poll_config(PollConfig {
                max_polls: 4,
                poll_interval: Duration::ZERO,
                required_stable_polls: 2,
                stable_duration: Duration::ZERO,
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

    let nav = || {
        vec![
            empty(1),
            empty(2),
            empty(3),
            empty(4),
            ok(5, json!(true)),
            ok(6, json!({"status": "ok"})),
        ]
    };

    let mut s1 = nav();
    s1.push(ok(7, models_json.clone()));

    let mut s2 = nav();
    s2.extend([
        ok(7, models_json.clone()),
        ok(8, json!(true)),
        ok(9, json!("Pro")),
        ok(10, json!({"count": 0})),
        ok(11, json!(true)),
        ok(12, json!({"status": "ok"})),
        json!({"method":"Network.requestWillBeSent","params":{"requestId":"r1","request":{"url":"https://example/StreamGenerate"}}}),
        json!({"method":"Network.responseReceived","params":{"requestId":"r1","response":{"status":200}}}),
        json!({"method": "Network.loadingFinished", "params": {"requestId": "r1"}}),
        ok(13, json!({"count": 1, "generating": false, "text": "ans1", "url": "https://gemini.google.com/app/e2e1"})),
        ok(14, json!({"status": "ok"})),
        ok(15, json!({"count": 1, "generating": false, "text": "ans1", "url": "https://gemini.google.com/app/e2e1"})),
        ok(16, json!("Pro")),
    ]);

    let mut s3 = nav();
    s3.push(ok(7, models_json));

    let mut backend = OfflineBackend(vec![s1, s2, s3].into());

    let run_cli = |argv: &[&str], b: &mut OfflineBackend| {
        let args: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
        let mut stdin = Cursor::new(Vec::<u8>::new());
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_with_backend(&args, b, &mut stdin, &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    };

    let (c1, out1, _) = run_cli(
        &["gchat", "--data-dir", d, "--json", "models"],
        &mut backend,
    );
    assert_eq!(c1, exit_code::OK);
    assert!(out1.contains("Pro"));

    let (c2, out2, _) = run_cli(
        &[
            "gchat",
            "--data-dir",
            d,
            "--json",
            "ask",
            "--model",
            "Pro",
            "q1",
        ],
        &mut backend,
    );
    assert_eq!(c2, exit_code::OK);
    let v2: Value = serde_json::from_str(&out2).unwrap();
    let sid = v2["session_id"].as_str().unwrap();
    assert_eq!(v2["text"].as_str().unwrap(), "ans1");
    assert_eq!(
        fs::metadata(dir.join("sessions.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    let (c3, _, _) = run_cli(
        &[
            "gchat",
            "--data-dir",
            d,
            "ask",
            "--session",
            sid,
            "--model",
            "BadModel",
            "q2",
        ],
        &mut backend,
    );
    assert_eq!(c3, exit_code::MODEL_UNAVAILABLE);

    let _ = fs::remove_dir_all(&dir);
}
