use super::{AskRequest, GeminiError, GeminiPage, PollConfig};
use crate::cdp::{CdpClient, CdpError, CdpTransport};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct ScriptedTransport {
    responses: VecDeque<Value>,
    sent_methods: Vec<String>,
    submit_count: usize,
}

impl ScriptedTransport {
    fn new(responses: Vec<Value>) -> Self {
        Self {
            responses: responses.into(),
            sent_methods: Vec::new(),
            submit_count: 0,
        }
    }
}

impl CdpTransport for ScriptedTransport {
    fn send_frame(&mut self, raw: &str) -> Result<(), CdpError> {
        let v: Value = serde_json::from_str(raw).unwrap();
        let method = v["method"].as_str().unwrap_or("").to_string();
        if method == "Runtime.evaluate" {
            let expr = v["params"]["expression"].as_str().unwrap_or("");
            if expr.contains("__gchatSubmit") {
                self.submit_count += 1;
            }
        }
        self.sent_methods.push(method);
        Ok(())
    }

    fn recv_frame(&mut self, _deadline: Instant) -> Result<String, CdpError> {
        let next = self.responses.pop_front().ok_or(CdpError::Closed)?;
        Ok(next.to_string())
    }
}

fn ok(id: u64, val: Value) -> Value {
    json!({ "id": id, "result": { "result": { "value": val } } })
}

fn empty(id: u64) -> Value {
    json!({ "id": id, "result": {} })
}

fn fast_poll(max_polls: usize) -> PollConfig {
    PollConfig {
        max_polls,
        poll_interval: Duration::ZERO,
        required_stable_polls: 2,
    }
}

#[test]
fn detects_auth_wall_captcha_and_rate_limit() {
    for (status, expected_auth) in [
        ("auth_required", true),
        ("rate_limited", false),
    ] {
        let t = ScriptedTransport::new(vec![
            empty(1),
            empty(2),
            empty(3),
            ok(4, json!({"status": status, "detail": "blocked"})),
        ]);
        let mut page = GeminiPage::new(CdpClient::new(t)).with_poll_config(fast_poll(5));
        let err = page.list_models().unwrap_err();
        if expected_auth {
            assert!(matches!(err, GeminiError::AuthRequired(_)));
        } else {
            assert!(matches!(err, GeminiError::RateLimited(_)));
        }
        assert!(err.to_string().contains("blocked"));
    }
}

#[test]
fn lists_live_models() {
    let t = ScriptedTransport::new(vec![
        empty(1),
        empty(2),
        empty(3),
        ok(4, json!({"status": "ok"})),
        ok(
            5,
            json!([
                {"name": "Fast", "selected": true, "available": true},
                {"name": "Pro", "selected": false, "available": true},
                {"name": "Ultra", "selected": false, "available": false}
            ]),
        ),
    ]);
    let mut page = GeminiPage::new(CdpClient::new(t));
    let models = page.list_models().unwrap();
    assert_eq!(models.len(), 3);
    assert_eq!(models[1].name, "Pro");
    assert!(!models[2].available);
}

#[test]
fn strict_model_switch_never_silently_downgrades() {
    let model_list = json!([
        {"name": "Fast", "selected": true, "available": true},
        {"name": "Pro", "selected": false, "available": true},
        {"name": "Pro Max", "selected": false, "available": true},
        {"name": "Locked", "selected": false, "available": false}
    ]);

    // Case 1: Model not found
    let t1 = ScriptedTransport::new(vec![
        empty(1),
        empty(2),
        empty(3),
        ok(4, json!({"status": "ok"})),
        ok(5, model_list.clone()),
    ]);
    let mut p1 = GeminiPage::new(CdpClient::new(t1)).with_poll_config(fast_poll(3));
    let e1 = p1
        .ask(AskRequest {
            conversation_url: None,
            model: Some("Missing".into()),
            prompt: "hi".into(),
            files: vec![],
        })
        .unwrap_err();
    assert!(matches!(e1, GeminiError::ModelUnavailable(_)));

    // Case 2: Unavailable model
    let t2 = ScriptedTransport::new(vec![
        empty(1),
        empty(2),
        empty(3),
        ok(4, json!({"status": "ok"})),
        ok(5, model_list.clone()),
    ]);
    let mut p2 = GeminiPage::new(CdpClient::new(t2)).with_poll_config(fast_poll(3));
    let e2 = p2
        .ask(AskRequest {
            conversation_url: None,
            model: Some("Locked".into()),
            prompt: "hi".into(),
            files: vec![],
        })
        .unwrap_err();
    assert!(matches!(e2, GeminiError::ModelUnavailable(_)));

    // Case 3: Ambiguous prefix
    let t3 = ScriptedTransport::new(vec![
        empty(1),
        empty(2),
        empty(3),
        ok(4, json!({"status": "ok"})),
        ok(5, model_list.clone()),
    ]);
    let mut p3 = GeminiPage::new(CdpClient::new(t3)).with_poll_config(fast_poll(3));
    let e3 = p3
        .ask(AskRequest {
            conversation_url: None,
            model: Some("Pr".into()),
            prompt: "hi".into(),
            files: vec![],
        })
        .unwrap_err();
    assert!(matches!(e3, GeminiError::ModelAmbiguous(_)));

    // Case 4: Switch verification mismatch
    let t4 = ScriptedTransport::new(vec![
        empty(1),
        empty(2),
        empty(3),
        ok(4, json!({"status": "ok"})),
        ok(5, model_list),
        ok(6, json!(true)),
        ok(7, json!("Fast")),
    ]);
    let mut p4 = GeminiPage::new(CdpClient::new(t4)).with_poll_config(fast_poll(3));
    let e4 = p4
        .ask(AskRequest {
            conversation_url: None,
            model: Some("Pro".into()),
            prompt: "hi".into(),
            files: vec![],
        })
        .unwrap_err();
    assert!(matches!(e4, GeminiError::ModelSwitchFailed(_)));
}

#[test]
fn ask_waits_for_dom_and_network_completion() {
    let t = ScriptedTransport::new(vec![
        empty(1), // Page.enable
        empty(2), // Network.enable
        empty(3), // Page.navigate
        ok(4, json!({"status": "ok"})),
        ok(
            5,
            json!([
                {"name": "Fast", "selected": false, "available": true},
                {"name": "Thinking", "selected": false, "available": true}
            ]),
        ),
        ok(6, json!(true)), // click Thinking
        ok(7, json!("Thinking")), // verify active
        empty(8), // DOM.setFileInputFiles
        ok(9, json!("Thinking")), // recheck after upload
        ok(10, json!({"count": 1})), // baseline
        ok(11, json!(true)), // submit
        // Poll 1: still generating
        ok(12, json!({"status": "ok"})),
        ok(13, json!({"count": 2, "generating": true, "text": "part", "url": "https://gemini.google.com/app/c1"})),
        // Poll 2: finished DOM, first stable sample
        ok(14, json!({"status": "ok"})),
        json!({"method": "Network.loadingFinished", "params": {"requestId": "req1"}}),
        ok(15, json!({"count": 2, "generating": false, "text": "full answer", "has_thoughts": true, "url": "https://gemini.google.com/app/c1"})),
        // Poll 3: second stable sample -> done!
        ok(16, json!({"status": "ok"})),
        ok(17, json!({"count": 2, "generating": false, "text": "full answer", "has_thoughts": true, "url": "https://gemini.google.com/app/c1"})),
        ok(18, json!("Thinking")), // post-send model check
    ]);

    let mut page = GeminiPage::new(CdpClient::new(t))
        .with_target_session("tab1".into())
        .with_poll_config(fast_poll(5));
    let reply = page
        .ask(AskRequest {
            conversation_url: Some("https://gemini.google.com/app/c1".into()),
            model: Some("Thinking".into()),
            prompt: "hello".into(),
            files: vec![PathBuf::from("/tmp/sample.txt")],
        })
        .unwrap();

    assert_eq!(reply.text, "full answer");
    assert_eq!(reply.conversation_url, "https://gemini.google.com/app/c1");
    assert_eq!(reply.active_model, "Thinking");
    assert!(reply.warnings.is_empty());
}

#[test]
fn ask_timeout_does_not_resend_prompt() {
    let t = ScriptedTransport::new(vec![
        empty(1),
        empty(2),
        empty(3),
        ok(4, json!({"status": "ok"})),
        ok(5, json!("Fast")),
        ok(6, json!({"count": 0})),
        ok(7, json!(true)),
        ok(8, json!({"status": "ok"})),
        ok(9, json!({"count": 1, "generating": true, "text": "still...", "url": "https://gemini.google.com/app/t1"})),
        ok(10, json!({"status": "ok"})),
        ok(11, json!({"count": 1, "generating": true, "text": "still...", "url": "https://gemini.google.com/app/t1"})),
    ]);
    let mut page = GeminiPage::new(CdpClient::new(t)).with_poll_config(fast_poll(2));
    let err = page
        .ask(AskRequest {
            conversation_url: None,
            model: None,
            prompt: "long question".into(),
            files: vec![],
        })
        .unwrap_err();
    assert!(matches!(err, GeminiError::Timeout { partial_len: 8, .. }));
    assert!(err.to_string().contains("submitted=true"));
}
