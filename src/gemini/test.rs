use super::{AskRequest, GeminiError, GeminiPage, PollConfig, GEMINI_BOOTSTRAP_JS};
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
    fn new(mut responses: Vec<Value>) -> Self {
        // 導向後先驗證 ready，再安裝 bootstrap。
        for response in &mut responses {
            if let Some(id) = response.get("id").and_then(Value::as_u64) {
                if id >= 5 {
                    response["id"] = json!(id + 1);
                }
            }
        }
        responses.insert(4, ok(5, json!(true)));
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
            if expr.starts_with("window.__gchatSubmit(") {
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

/// 6-step preamble: Page.enable, Network.enable, addScriptToEvaluateOnNewDocument,
/// Page.navigate, eval bootstrap, health_check.
fn nav_ok() -> Vec<Value> {
    vec![
        empty(1),
        empty(2),
        empty(3),
        empty(4),
        ok(5, json!(true)),
        ok(6, json!({"status": "ok"})),
    ]
}

fn fast_poll(max_polls: usize) -> PollConfig {
    PollConfig {
        max_polls,
        poll_interval: Duration::ZERO,
        required_stable_polls: 2,
        stable_duration: Duration::ZERO,
    }
}

#[test]
fn bootstrap_script_defines_all_dom_helpers() {
    for name in [
        "__gchatHealthCheck",
        "__gchatActiveModel",
        "__gchatListModels",
        "__gchatSelectModel",
        "__gchatBaseline",
        "__gchatSubmit",
        "__gchatPollReply",
    ] {
        assert!(GEMINI_BOOTSTRAP_JS.contains(name), "missing {name}");
    }
}

#[test]
fn detects_auth_wall_captcha_and_rate_limit() {
    for (status, expected_auth) in [("auth_required", true), ("rate_limited", false)] {
        let t = ScriptedTransport::new(vec![
            empty(1),
            empty(2),
            empty(3),
            empty(4),
            ok(5, json!(true)),
            ok(6, json!({"status": status, "detail": "blocked"})),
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

    let t_weird = ScriptedTransport::new(vec![
        empty(1),
        empty(2),
        empty(3),
        empty(4),
        ok(5, json!(true)),
        ok(6, json!({"status": "mystery"})),
    ]);
    let mut p_weird = GeminiPage::new(CdpClient::new(t_weird));
    assert!(matches!(
        p_weird.list_models(),
        Err(GeminiError::Protocol(_))
    ));
}

#[test]
fn lists_live_models() {
    let mut seq = nav_ok();
    seq.push(ok(
        7,
        json!([
            {"name": "Fast", "selected": true, "available": true},
            {"name": "Pro", "selected": false, "available": true},
            {"name": "Ultra", "selected": false, "available": false}
        ]),
    ));
    let mut page = GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq)));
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

    for (target, extra, check) in [
        ("Missing", vec![], "unavailable"),
        ("Locked", vec![], "unavailable"),
        ("Lock", vec![], "unavailable"),
        ("Pr", vec![], "ambiguous"),
        ("Pro", vec![ok(8, json!(false))], "switch_failed"),
        (
            "Pro",
            vec![ok(8, json!(true)), ok(9, json!("Fast"))],
            "switch_failed",
        ),
    ] {
        let mut seq = nav_ok();
        seq.push(ok(7, model_list.clone()));
        seq.extend(extra);
        let mut p = GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq)))
            .with_poll_config(fast_poll(3));
        let err = p
            .ask(AskRequest {
                conversation_url: None,
                model: Some(target.into()),
                prompt: "hi".into(),
                files: vec![],
            })
            .unwrap_err();
        let msg = err.to_string();
        match check {
            "unavailable" => assert!(matches!(err, GeminiError::ModelUnavailable(_)), "{msg}"),
            "ambiguous" => assert!(matches!(err, GeminiError::ModelAmbiguous(_)), "{msg}"),
            "switch_failed" => assert!(matches!(err, GeminiError::ModelSwitchFailed(_)), "{msg}"),
            _ => unreachable!(),
        }
    }
}

#[test]
fn ask_waits_for_dom_and_network_completion() {
    let mut seq = nav_ok();
    seq.extend([
        ok(
            7,
            json!([
                {"name": "Fast", "selected": false, "available": true},
                {"name": "Thinking", "selected": false, "available": true}
            ]),
        ),
        ok(8, json!(true)),
        ok(9, json!("Thinking")),
        json!({"id":10,"result":{"root":{"nodeId":1}}}),
        json!({"id":11,"result":{"nodeId":2}}),
        empty(12),
        ok(13, json!(true)),
        ok(14, json!("Thinking")),
        ok(15, json!({"count": 1})),
        ok(16, json!(true)),
        ok(17, json!({"status": "ok"})),
        ok(18, json!({"count": 2, "generating": true, "text": "part", "url": "https://gemini.google.com/app/c1"})),
        ok(19, json!({"status": "ok"})),
        json!({"method":"Network.requestWillBeSent","sessionId":"tab1","params":{"requestId":"req1","request":{"url":"https://example/StreamGenerate"}}}),
        json!({"method":"Network.responseReceived","sessionId":"tab1","params":{"requestId":"req1","response":{"status":200}}}),
        json!({"method": "Network.loadingFinished", "sessionId":"tab1", "params": {"requestId": "req1"}}),
        ok(20, json!({"count": 2, "generating": false, "text": "full answer", "has_thoughts": false, "url": "https://gemini.google.com/app/c1"})),
        ok(21, json!({"status": "ok"})),
        ok(22, json!({"count": 2, "generating": false, "text": "full answer", "has_thoughts": false, "url": "https://gemini.google.com/app/c1"})),
        ok(23, json!("Thinking")),
    ]);

    let mut page = GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq)))
        .with_target_session("tab1".into())
        .with_poll_config(fast_poll(5));
    let reply = page
        .ask(AskRequest {
            conversation_url: Some("https://gemini.google.com/app/c1".into()),
            model: Some("Think".into()),
            prompt: "hello".into(),
            files: vec![PathBuf::from("/tmp/sample.txt")],
        })
        .unwrap();

    assert_eq!(reply.text, "full answer");
    assert_eq!(reply.conversation_url, "https://gemini.google.com/app/c1");
    assert_eq!(reply.active_model, "Thinking");
    assert_eq!(reply.warnings.len(), 1);
}

#[test]
fn detects_post_send_model_drift_and_network_uncertain_result() {
    // Post-send drift
    let mut seq = nav_ok();
    seq.extend([
        ok(7, json!([{"name": "Pro", "selected": true, "available": true}])),
        ok(8, json!("Pro")),
        ok(9, json!({"count": 0})),
        ok(10, json!(true)),
        ok(11, json!({"status": "ok"})),
        json!({"method":"Network.requestWillBeSent","params":{"requestId":"r1","request":{"url":"https://example/StreamGenerate"}}}),
        json!({"method":"Network.responseReceived","params":{"requestId":"r1","response":{"status":200}}}),
        json!({"method": "Network.loadingFinished", "params": {"requestId": "r1"}}),
        ok(12, json!({"count": 1, "generating": false, "text": "ok", "url": "https://gemini.google.com/app/d1"})),
        ok(13, json!({"status": "ok"})),
        ok(14, json!({"count": 1, "generating": false, "text": "ok", "url": "https://gemini.google.com/app/d1"})),
        ok(15, json!("Fast")),
    ]);
    let mut p =
        GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq))).with_poll_config(fast_poll(4));
    let err = p
        .ask(AskRequest {
            conversation_url: None,
            model: Some("Pro".into()),
            prompt: "hi".into(),
            files: vec![],
        })
        .unwrap_err();
    assert!(matches!(err, GeminiError::ModelDriftDetected { .. }));
    assert!(err.to_string().contains("MODEL_DRIFT"));

    // Network loadingFailed -> UncertainResult
    let mut seq2 = nav_ok();
    seq2.extend([
        ok(7, json!("Fast")),
        ok(8, json!({"count": 0})),
        ok(9, json!(true)),
        ok(10, json!({"status": "ok"})),
        json!({"method":"Network.requestWillBeSent","params":{"requestId":"r1","request":{"url":"https://example/StreamGenerate"}}}),
        json!({"method":"Network.responseReceived","params":{"requestId":"r1","response":{"status":200}}}),
        json!({"method": "Network.loadingFinished", "params": {"requestId": "r1"}}),
        json!({"method": "Network.loadingFailed", "params": {"requestId": "r1"}}),
        ok(11, json!({"count": 1, "generating": false, "text": "ok", "url": "https://gemini.google.com/app/u1"})),
        ok(12, json!({"status": "ok"})),
        ok(13, json!({"count": 1, "generating": false, "text": "ok", "url": "https://gemini.google.com/app/u1"})),
    ]);
    let mut p2 = GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq2)))
        .with_poll_config(fast_poll(4));
    let err2 = p2
        .ask(AskRequest {
            conversation_url: None,
            model: None,
            prompt: "hi".into(),
            files: vec![],
        })
        .unwrap_err();
    assert!(matches!(err2, GeminiError::UncertainResult { .. }));
    assert!(err2.to_string().contains("UNCERTAIN_RESULT"));
}

#[test]
fn ask_timeout_does_not_resend_prompt() {
    let mut seq = nav_ok();
    seq.extend([
        ok(7, json!("Fast")),
        ok(8, json!({"count": 0})),
        ok(9, json!(true)),
        ok(10, json!({"status": "ok"})),
        ok(11, json!({"count": 1, "generating": true, "text": "still...", "url": "https://gemini.google.com/app/t1"})),
        ok(12, json!({"status": "ok"})),
        ok(13, json!({"count": 1, "generating": true, "text": "still...", "url": "https://gemini.google.com/app/t1"})),
    ]);
    let mut page =
        GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq))).with_poll_config(fast_poll(2));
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

    // Cover Cdp & Protocol Display
    let e_cdp = GeminiError::from(CdpError::Closed);
    assert!(e_cdp.to_string().contains("CDP_ERROR"));
    let e_proto = GeminiError::Protocol("bad".into());
    assert!(e_proto.to_string().contains("PROTOCOL_ERROR"));
}

#[test]
fn unrelated_network_completion_is_not_success() {
    let mut seq = nav_ok();
    seq.extend([
        ok(7, json!("Fast")),
        ok(8, json!({"count":0})),
        ok(9, json!(true)),
        ok(10, json!({"status":"ok"})),
        json!({"method":"Network.loadingFinished","params":{"requestId":"unrelated"}}),
        ok(11, json!({"count":1,"generating":false,"text":"done"})),
        ok(12, json!({"status":"ok"})),
        ok(13, json!({"count":1,"generating":false,"text":"done"})),
        ok(14, json!("Fast")),
    ]);
    let mut page =
        GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq))).with_poll_config(fast_poll(2));
    assert!(matches!(
        page.ask(AskRequest {
            conversation_url: None,
            model: None,
            prompt: "hi".into(),
            files: vec![]
        }),
        Err(GeminiError::Timeout { .. })
    ));
}

fn plain_request() -> AskRequest {
    AskRequest {
        conversation_url: None,
        model: None,
        prompt: "synthetic".into(),
        files: vec![],
    }
}

#[test]
fn relevant_http_failure_or_dropped_events_are_uncertain() {
    for dropped in [false, true] {
        let mut seq = nav_ok();
        seq.extend([
            ok(7, json!("Fast")), ok(8, json!({"count":0})), ok(9, json!(true)),
            json!({"method":"Network.requestWillBeSent","params":{"requestId":"r","request":{"url":"https://synthetic/batchexecute"}}}),
            json!({"method":"Network.responseReceived","params":{"requestId":"r","response":{"status":503}}}),
            ok(10, json!({"status":"ok"})), ok(11, json!({"count":1,"generating":false,"text":"done"}))
        ]);
        let mut cdp = CdpClient::new(ScriptedTransport::new(seq));
        if dropped {
            cdp = cdp.with_max_events(1);
        }
        let mut page = GeminiPage::new(cdp).with_poll_config(fast_poll(1));
        let error = page.ask(plain_request()).unwrap_err();
        assert!(
            matches!(&error, GeminiError::UncertainResult {reason,..} if reason.contains(if dropped { "dropped" } else { "HTTP" }))
        );
    }
}

#[test]
fn stable_window_requires_elapsed_monotonic_time() {
    assert_eq!(
        PollConfig::default().stable_duration,
        Duration::from_millis(1500)
    );
    let mut seq = nav_ok();
    seq.extend([
        ok(7, json!("Fast")), ok(8, json!({"count":0})), ok(9, json!(true)),
        json!({"method":"Network.requestWillBeSent","params":{"requestId":"r","request":{"url":"https://synthetic/StreamGenerate"}}}),
        json!({"method":"Network.responseReceived","params":{"requestId":"r","response":{"status":200}}}),
        json!({"method":"Network.loadingFinished","params":{"requestId":"r"}}),
        ok(10, json!({"status":"ok"})), ok(11, json!({"count":1,"generating":false,"text":"done"})),
        ok(12, json!({"status":"ok"})), ok(13, json!({"count":1,"generating":false,"text":"done"})),
    ]);
    let mut config = fast_poll(2);
    config.stable_duration = Duration::from_secs(1);
    let mut page =
        GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq))).with_poll_config(config);
    assert!(matches!(
        page.ask(plain_request()),
        Err(GeminiError::Timeout { partial_len: 4, .. })
    ));
}

#[test]
fn waits_for_page_ready_before_bootstrap() {
    let mut seq = nav_ok();
    for value in &mut seq {
        if let Some(id) = value["id"].as_u64() {
            if id >= 5 {
                value["id"] = json!(id + 2);
            }
        }
    }
    seq.insert(4, ok(5, json!(false)));
    seq.insert(5, ok(6, json!(true)));
    seq.push(ok(9, json!([])));
    let transport = ScriptedTransport {
        responses: seq.into(),
        sent_methods: vec![],
        submit_count: 0,
    };
    let mut page = GeminiPage::new(CdpClient::new(transport));
    assert!(page.list_models().unwrap().is_empty());
}

#[test]
fn attachments_require_real_node_and_readiness() {
    for missing in [true, false] {
        let mut seq = nav_ok();
        seq.extend([
            json!({"id":7,"result":{"root":{"nodeId":1}}}),
            json!({"id":8,"result":{"nodeId":if missing {0} else {2}}}),
        ]);
        if !missing {
            seq.extend([empty(9), ok(10, json!(false))]);
        }
        let mut page = GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq)));
        let mut req = plain_request();
        req.files.push(PathBuf::from("/synthetic/file"));
        let error = page.ask(req).unwrap_err();
        assert!(
            matches!(&error, GeminiError::Protocol(reason) if reason.contains(if missing {"file input"} else {"attachments not ready"}))
        );
    }
}
