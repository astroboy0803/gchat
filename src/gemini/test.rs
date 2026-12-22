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
        if method == "Input.insertText"
            || v["params"]["expression"]
                .as_str()
                .is_some_and(|e| e.starts_with("window.__gchatSend("))
        {
            let id = v["id"].as_u64().unwrap();
            for response in &mut self.responses {
                if let Some(n) = response["id"].as_u64() {
                    if n >= id {
                        response["id"] = json!(n + 1);
                    }
                }
            }
            self.responses.push_front(if method == "Input.insertText" {
                empty(id)
            } else {
                ok(id, json!(true))
            });
        }

        if method == "Runtime.evaluate" {
            let expr = v["params"]["expression"].as_str().unwrap_or("");
            if expr.starts_with("window.__gchatSend(") {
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
                model_explicit: true,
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
            model_explicit: true,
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
            model_explicit: true,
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
            model_explicit: true,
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
            model_explicit: true,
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
            model_explicit: true,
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
        model_explicit: false,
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

#[test]
fn runtime_exceptions_precede_payload_decoding() {
    for (details, expected) in [
        (
            json!({"text":"Uncaught","exception":{"description":"Error: model selector missing"}}),
            "model selector missing",
        ),
        (json!({"text":"Promise rejected"}), "Promise rejected"),
    ] {
        let transport = ScriptedTransport {
            responses: vec![
                json!({"id":1,"result":{"result":{"value":{}},"exceptionDetails":details}}),
            ]
            .into(),
            sent_methods: vec![],
            submit_count: 0,
        };
        let mut page = GeminiPage::new(CdpClient::new(transport));
        assert!(
            matches!(page.eval_json("synthetic"),Err(GeminiError::Protocol(reason)) if reason.contains(expected))
        );
    }
}

#[test]
fn bootstrap_supports_localized_structural_controls() {
    for required in [
        r#"[data-test-id="bard-mode-menu-button"]"#,
        "menuitemradio",
        "aria-checked",
        r#"fonticon="lock""#,
        "upsell",
        "rich-textarea",
        r#"contenteditable="true""#,
        "window.__gchatSend",
        "傳送訊息",
        "停止",
        "arrow_upward",
        "aria-disabled",
    ] {
        assert!(GEMINI_BOOTSTRAP_JS.contains(required), "missing {required}");
    }
    assert!(!GEMINI_BOOTSTRAP_JS.contains("box.textContent = prompt"));
    assert!(!GEMINI_BOOTSTRAP_JS.contains("key: 'Enter'"));
}

#[test]
fn model_selection_waits_before_cleanup_and_reply_prefers_body() {
    let select = GEMINI_BOOTSTRAP_JS
        .split("window.__gchatSelectModel =")
        .nth(1)
        .unwrap()
        .split("window.__gchatBaseline")
        .next()
        .unwrap();
    let clicked = select.find("hit.click();").unwrap();
    let wait = select
        .find("performance.now() + 1500")
        .expect("wait for natural close");
    let cleanup = select.find("finally { await closeMenu(); }").unwrap();
    assert!(clicked < wait && wait < cleanup);
    assert!(select[wait..cleanup].contains("while (menuItems().length"));
    let close = GEMINI_BOOTSTRAP_JS
        .split("const closeMenu =")
        .nth(1)
        .unwrap()
        .split("window.__gchatListModels")
        .next()
        .unwrap();
    assert!(
        close
            .find("if (!menuItems().length) return await waitForDetach();")
            .unwrap()
            < close.find("dispatchEvent").unwrap()
    );
    assert!(close.contains("menuButton()?.click()"));
    assert!(close.contains("keyCode:27"));
    assert!(close.contains("[document.activeElement, document.body, document]"));
    assert!(close.contains("performance.now() + 250"));
    assert!(!close.contains("cdk-overlay-backdrop-showing"));
    assert!(
        close.find("performance.now() + 250").unwrap()
            < close.find("menuButton()?.click()").unwrap()
    );
    assert!(close.contains("performance.now() + 1500"));
    assert!(close.contains("backdrop.click()"));
    assert!(GEMINI_BOOTSTRAP_JS.contains("last.querySelector('message-content .markdown')"));
    assert!(GEMINI_BOOTSTRAP_JS.contains(": textOf(body)"));
}

#[cfg(target_os = "macos")]
#[test]
fn menu_retries_ignored_click_and_waits_for_overlay_detach() {
    let helpers = GEMINI_BOOTSTRAP_JS
        .split("  const openMenu =")
        .nth(1)
        .unwrap()
        .split("  window.__gchatListModels")
        .next()
        .unwrap();
    let source = format!(
        r#"
        var now = 0, clicks = 0, opened = false, detached = false;
        var completed = false, failure = false, closeCompleted = false;
        const performance = {{ now: () => now }};
        const setTimeout = (callback, ms) => {{ now += ms; callback(); }};
        const menuItems = () => opened ? [{{}}] : [];
        const menuButton = () => ({{click: () => {{ clicks++; if (clicks >= 2) opened = true; }} }});
        const visible = () => true, enabled = () => true;
        const document = {{body: {{dispatchEvent(){{}}}}, dispatchEvent(){{}},
          querySelector: () => {{ if(now < 850) return {{click(){{}}}}; detached = true; return null; }} }};
        const KeyboardEvent = function(){{}};
        const menuPanel = () => null;
        const openMenu = {helpers}
        openMenu().then(async () => {{
          completed = true;
          opened = false;
          await closeMenu();
          closeCompleted = true;
        }}).catch(() => {{ failure = true; }});
    "#
    );
    assert_javascript(&source, "completed && !failure && closeCompleted && clicks === 2 && detached && now >= 850 && now < 10000");
}

#[cfg(target_os = "macos")]
fn assert_javascript(source: &str, condition: &str) {
    use std::ffi::{c_char, c_void, CString};
    #[link(name = "JavaScriptCore", kind = "framework")]
    unsafe extern "C" {
        fn JSGlobalContextCreate(class: *const c_void) -> *mut c_void;
        fn JSGlobalContextRelease(ctx: *mut c_void);
        fn JSStringCreateWithUTF8CString(s: *const c_char) -> *mut c_void;
        fn JSStringRelease(s: *mut c_void);
        fn JSEvaluateScript(
            ctx: *mut c_void,
            script: *mut c_void,
            object: *const c_void,
            url: *const c_void,
            line: i32,
            exception: *mut *mut c_void,
        ) -> *mut c_void;
        fn JSValueToBoolean(ctx: *mut c_void, value: *mut c_void) -> bool;
    }
    unsafe fn eval(ctx: *mut c_void, source: &str) -> *mut c_void {
        let source = CString::new(source).unwrap();
        let script = JSStringCreateWithUTF8CString(source.as_ptr());
        let mut exception = std::ptr::null_mut();
        let result = JSEvaluateScript(
            ctx,
            script,
            std::ptr::null(),
            std::ptr::null(),
            1,
            &mut exception,
        );
        JSStringRelease(script);
        assert!(
            exception.is_null(),
            "JavaScript fixture must evaluate successfully"
        );
        result
    }

    unsafe {
        let ctx = JSGlobalContextCreate(std::ptr::null());
        eval(ctx, source);
        let passed = JSValueToBoolean(ctx, eval(ctx, condition));
        JSGlobalContextRelease(ctx);
        assert!(passed, "JavaScript behavior assertion failed: {condition}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn reply_nodes_and_text_skip_thought_placeholders() {
    let fixture = r#"
      var window = {location:{href:'https://gemini.google.com/app/synthetic'}};
      const blank = {innerText:'', closest:()=>({})};
      const thought = {innerText:'thinking text', closest:()=>({})};
      const answer = {innerText:'ALPHA-7', closest:()=>null};
      const emptyContent = {innerText:'', closest:()=>null};
      const content = {innerText:'ALPHA-7', closest:()=>null};
      var mode = 'nested';
      const last = {
        innerText:'outer fallback',
        querySelector(selector) {
          if(selector === '.markdown, message-content') return blank;
          if(selector === 'message-content .markdown') return mode === 'nested' ? answer : blank;
          if(selector === 'message-content') return mode === 'content' ? content : emptyContent;
          if(selector.includes('thought')) return blank;
          return null;
        },
        querySelectorAll(selector) {
          if(selector === '.markdown') return mode === 'fallback' ? [blank,thought,answer] : [blank];
          return [];
        }
      };
      const earlier = {innerText:'earlier'};
      const child = {innerText:''};
      var canonical = true;
      const document = {
        querySelectorAll(selector) {
          if(selector === 'model-response') return canonical ? [earlier,last] : [];
          if(selector === '[data-response-id], .response-container') return [earlier,last];
          if(selector === 'model-response, [data-response-id], .response-container') return [earlier,child,last,child];
          return [];
        },
        querySelector:()=>null
      };
    "#;
    let checks = r#"
      var passed = window.__gchatBaseline().count === 2;
      passed = passed && window.__gchatPollReply().count === 2 && window.__gchatPollReply().text === 'ALPHA-7';
      mode = 'content';
      passed = passed && window.__gchatPollReply().text === 'ALPHA-7';
      mode = 'fallback';
      passed = passed && window.__gchatPollReply().text === 'ALPHA-7';
      mode = 'outer';
      passed = passed && window.__gchatPollReply().text === 'outer fallback';
      canonical = false;
      passed = passed && window.__gchatBaseline().count === 2 && window.__gchatPollReply().count === 2;
    "#;
    assert_javascript(
        &format!("{fixture}\n{GEMINI_BOOTSTRAP_JS};\n{checks}"),
        "passed",
    );
}

#[test]
fn new_model_names_accept_description_and_reject_ambiguity() {
    let models: Vec<super::ModelInfo> = serde_json::from_value(json!([
      {"name":"Neon","description":"深入分析","selected":true,"available":true},
      {"name":"氦","description":"全天候貼心協助","selected":false,"available":true}
    ]))
    .unwrap();
    assert_eq!(
        GeminiPage::<ScriptedTransport>::resolve_target_model(&models, "深入分析")
            .unwrap()
            .name,
        "Neon"
    );
    let mut duplicate_purposes = models.clone();
    duplicate_purposes[1].description = duplicate_purposes[0].description.clone();
    assert!(matches!(
        GeminiPage::<ScriptedTransport>::resolve_target_model(&duplicate_purposes, "深入分析"),
        Err(GeminiError::ModelAmbiguous(_))
    ));
}

#[cfg(target_os = "macos")]
#[test]
fn base_ui_models_and_lexical_async_text_are_supported() {
    let fixture = r#"
      var clock=0, opened=false, text='', sent=0, focused=false;
      var window={location:{href:'https://gemini.google.com/app'},getSelection:()=>({removeAllRanges(){},addRange(){}})};
      const performance={now:()=>clock};
      const setTimeout=(f,ms)=>{clock+=ms; f();};
      const KeyboardEvent=function(){};
      const attrs = values => ({getAttribute:k=>values[k] ?? null});
      const make=(name,description,checked,locked)=>({
        ...attrs({'aria-checked':String(checked),'data-test-id':locked?'bard-mode-option-upsell_ULTRA':'bard-mode-option-x','aria-description':locked?'Locked. Upgrade to unlock':null}),
        classList:{contains:()=>false}, getClientRects:()=>[1],
        querySelector:()=>null,
        querySelectorAll:s=>s==='span'?[{innerText:'check_small',closest:()=>({})},{innerText:description,closest:()=>null},{innerText:'全新',closest:()=>null},{innerText:name,closest:()=>null}]:[],
        click(){opened=false;}
      });
      const items=[make('Neon','深入分析',true,false),make('氦','全天候貼心協助',false,false),make('Carbon','程式編寫與複雜任務',false,true)];
      const panel={...attrs({'aria-labelledby':'model-button'}),querySelectorAll:()=>opened?(clock < 500 ? items.slice(0,2) : items):[]};
      const wrong={...attrs({'aria-labelledby':'input-menu'}),querySelectorAll:()=>[make('wrong','wrong',false,false)]};
      const button={id:'model-button',...attrs({}),matches:()=>true,getClientRects:()=>[1],click(){opened=!opened;}};
      const box={isContentEditable:true,get innerText(){return text;},getClientRects:()=>[1],focus(){focused=true;document.activeElement=this;}};
      const send={...attrs({}),getClientRects:()=>text?[1]:[],click(){sent++;}};
      const document={activeElement:{dispatchEvent(){opened=false;}}, body:{innerText:'',dispatchEvent(){}},dispatchEvent(){},
        createRange:()=>({selectNodeContents(){}}),
        querySelector(s){
          if(s.includes('bard-mode-menu-button'))return button;
          if(s.includes('prompt-input'))return box;
          if(s.includes('send-button'))return send;
          return null;
        },
        querySelectorAll(s){
          if(s.includes('data-base-ui-portal'))return opened?[wrong,panel]:[];
          return [];
        }
      };
      var passed=false, failed=false;
    "#;
    let checks = r#"
      (async()=>{
        const models=await window.__gchatListModels();
        if(models.length!==3 || models[0].name!=='Neon' || models[1].description!=='全天候貼心協助' || models[2].available) throw Error('models');
        if(opened)throw Error('close');
        if(!await window.__gchatSubmit('a\n\n  @*') || !focused || sent)throw Error('prepare');
        text='a\n\n  @*';
        if(!await window.__gchatSend(text) || sent!==1)throw Error('send');
        text='mismatch';
        if(await window.__gchatSend('different') || sent!==1)throw Error('must not send mismatch');
        if(!window.__gchatSendFailure.includes('expected_length=9 actual_length=8') || window.__gchatSendFailure.includes('mismatch;'))throw Error('length diagnostic');
        text='';
        if(await window.__gchatSend('') || !window.__gchatSendFailure.includes('send button unavailable') || sent!==1)throw Error('unavailable button');
        passed=true;
      })().catch(()=>{failed=true;});
    "#;
    assert_javascript(
        &format!("{fixture}\n{GEMINI_BOOTSTRAP_JS};\n{checks}"),
        "passed && !failed",
    );
}

#[test]
fn send_transport_failure_is_uncertain() {
    let transport = ScriptedTransport {
        responses: vec![].into(),
        sent_methods: vec![],
        submit_count: 0,
    };
    let mut page = GeminiPage::new(CdpClient::new(transport));
    assert!(
        matches!(page.send_checked("synthetic","https://gemini.google.com/app"),Err(GeminiError::UncertainResult{reason,..}) if reason.contains("unknown"))
    );
    assert!(GEMINI_BOOTSTRAP_JS.contains("performance.now() + 20000"));
}

fn graphql_reply_script() -> Vec<Value> {
    let mut seq = nav_ok();
    seq.extend([
      ok(7,json!("Neon")),ok(8,json!({"count":0})),ok(9,json!(true)),
      json!({"method":"Network.requestWillBeSent","params":{"requestId":"g","request":{"url":"https://synthetic/v1/executeGraphqlStream"}}}),
      json!({"method":"Network.responseReceived","params":{"requestId":"g","response":{"status":200}}}),
      json!({"method":"Network.loadingFailed","params":{"requestId":"g","errorText":"net::ERR_ABORTED"}}),
      ok(10,json!({"status":"ok"})),ok(11,json!({"count":1,"last_id":"new-turn","modern":true,"settled":false,"generating":true,"text":"answer"})),
      ok(12,json!({"status":"ok"})),ok(13,json!({"count":1,"last_id":"new-turn","modern":true,"settled":true,"generating":false,"text":"answer"})),
      ok(14,json!({"status":"ok"})),ok(15,json!({"count":1,"last_id":"new-turn","modern":true,"settled":true,"generating":false,"text":"answer"})),ok(16,json!("Neon"))
    ]);
    seq
}

#[test]
fn graphql_abort_waits_for_settled_snapshot() {
    let seq = graphql_reply_script();
    let mut page =
        GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq))).with_poll_config(fast_poll(3));
    assert_eq!(page.ask(plain_request()).unwrap().text, "answer");
}

#[cfg(target_os = "macos")]
#[test]
fn modern_reply_preserves_lists_code_and_ignores_controls() {
    let fixture = r#"
      var window={location:{href:'https://gemini.google.com/app/synthetic'}};
      function element(tag, attrs={}, children=[]) {
        const e={nodeType:1,tagName:tag,childNodes:children,children:children.filter(n=>n.nodeType===1),
          getAttribute:k=>attrs[k]??null,
          matches(s){return s.split(',').some(v=>{v=v.trim();return v==='pre'&&tag==='PRE'||v==='button'&&tag==='BUTTON'||v==='[aria-hidden="true"]'&&attrs['aria-hidden']==='true'||v==='[data-testid="code-block"]'&&attrs['data-testid']==='code-block'||v==='[data-testid="chat-response-action-bar"]'&&attrs['data-testid']==='chat-response-action-bar';});},
          querySelector(s){if(s==='pre')return find(this,n=>n.tagName==='PRE');if(s==='code')return find(this,n=>n.tagName==='CODE');if(s==='[role="region"][aria-label]')return find(this,n=>n.getAttribute('role')==='region');return null;},
          get textContent(){return children.map(n=>n.nodeValue??n.textContent).join('');}
        };children.forEach(c=>{c.parentElement=e;});return e;
      }
      function find(e,p){for(const c of e.children){if(p(c))return c;const found=find(c,p);if(found)return found;}return null;}
      const t=value=>({nodeType:3,nodeValue:value});
      const body=element('DIV',{},[
        element('P',{},[t('Answer')]),element('UL',{},[element('LI',{},[element('SPAN',{'aria-hidden':'true'},[t('icon')]),t('one')]),element('LI',{},[t('two')])]),
        element('DIV',{'data-testid':'code-block'},[element('BUTTON',{},[t('content_copy')]),element('DIV',{role:'region','aria-label':'Python'},[element('PRE',{},[element('CODE',{},[t('for x in a:\n  print(x)\n\n\nend')])])])]),
        element('DIV',{'data-testid':'chat-response-action-bar'},[t('actions')])]);
      var state='streaming', stop=true;
      const response={getAttribute:k=>k==='data-turn-status'?state:null,querySelector:s=>s==='[data-model-response-turn-id]'?body:null,querySelectorAll:()=>[]};
      const document={querySelectorAll:s=>s.startsWith('section[')?[response]:[],querySelector:s=>s==='button[data-test-id="stop-button"]'&&stop?{getClientRects:()=>[1]}:null};
    "#;
    let checks = r#"
      const a=window.__gchatPollReply();
      var passed=a.count===1 && a.modern && !a.settled && a.generating && a.text.includes('- one\n- two') && a.text.includes('```Python\nfor x in a:\n  print(x)\n\n\nend\n```') && !a.text.includes('content_copy') && !a.text.includes('actions');
      state='settled';stop=false;
      const b=window.__gchatPollReply();passed=passed&&b.settled&&!b.generating;
      state='future';passed=passed&&window.__gchatPollReply().generating;
    "#;
    assert_javascript(
        &format!("{fixture}\n{GEMINI_BOOTSTRAP_JS};\n{checks}"),
        "passed",
    );
}

#[test]
fn modern_reply_rejects_failed_network_and_unsettled_abort() {
    for scenario in [
        "status",
        "failure",
        "unsettled",
        "batchexecute",
        "streaming",
    ] {
        let mut seq = graphql_reply_script();
        for frame in &mut seq {
            if frame["method"] == "Network.responseReceived" && scenario == "status" {
                frame["params"]["response"]["status"] = json!(503);
            }
            if frame["method"] == "Network.loadingFailed" && scenario == "failure" {
                frame["params"]["errorText"] = json!("net::ERR_FAILED");
            }
            if frame["method"] == "Network.requestWillBeSent" && scenario == "batchexecute" {
                frame["params"]["request"]["url"] = json!("https://synthetic/batchexecute");
            }
            if frame.pointer("/result/result/value/modern") == Some(&json!(true))
                && (scenario == "unsettled" || scenario == "streaming")
            {
                frame["result"]["result"]["value"]["settled"] = json!(false);
                frame["result"]["result"]["value"]["generating"] = json!(true);
            }
        }
        if scenario == "streaming" {
            seq.retain(|v| v["method"] != "Network.loadingFailed");
        }
        let mut page = GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq)))
            .with_poll_config(fast_poll(3));
        let error = page.ask(plain_request()).unwrap_err();
        if scenario == "batchexecute" || scenario == "streaming" {
            assert!(
                matches!(error, GeminiError::Timeout { partial_len: 6, .. }),
                "{error}"
            );
        } else {
            assert!(
                matches!(error, GeminiError::UncertainResult { .. }),
                "{error}"
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn markdown_tables_nested_lists_and_fences_preserve_structure() {
    let helpers = GEMINI_BOOTSTRAP_JS
        .split("  const renderReply =")
        .nth(1)
        .unwrap()
        .split("  window.__gchatPollReply")
        .next()
        .unwrap();
    let fixture = r#"
      const t=value=>({nodeType:3,nodeValue:value});
      function e(tag,children=[],attrs={}) {
        const n={nodeType:1,tagName:tag,childNodes:children,children:children.filter(c=>c.nodeType===1),
          getAttribute:k=>attrs[k]??null,
          matches(s){return s.split(',').some(p=>p.trim()==='pre'&&tag==='PRE');},
          querySelector(s){return this.querySelectorAll(s)[0]||null;},
          querySelectorAll(s){const result=[];for(const child of this.children){if(s.split(',').some(p=>p.trim().toUpperCase()===child.tagName))result.push(child);result.push(...child.querySelectorAll(s));}return result;},
          get textContent(){return children.map(c=>c.nodeValue??c.textContent).join('');}
        };children.forEach(c=>c.parentElement=n);return n;
      }
      const table=e('TABLE',[e('TR',[e('TH',[t('項目')]),e('TH',[t('內容')])]),e('TR',[e('TD',[t('a|b')]),e('TD',[t('line\nb')])])]);
      const noHeader=e('TABLE',[e('TR',[e('TD',[t('Key')]),e('TD',[t('Value')])]),e('TR',[e('TD',[t('x')]),e('TD',[t('y')])])]);
      const code='x\n\n\n  ```\ny';
      const tree=e('DIV',[e('P',[e('A',[t('site')],{href:'https://example.com'})]),e('OL',[e('LI',[e('SPAN',[t('1.')]),e('P',[t('content')])]),e('LI',[e('P',[t('2. real content')])])]),e('H2',[t('Title')]),table,noHeader,e('P',[t('use '),e('CODE',[t('a`b')])]),e('UL',[e('LI',[t('outer'),e('UL',[e('LI',[t('inner')])])])]),e('DIV',[e('DIV',[e('DIV',[t('block')])])]),e('PRE',[e('CODE',[t(code)])])]);
    "#;
    let checks = r#"
      const text=renderReply(tree);
      var passed=text.includes('## Title') && text.includes('| 項目 | 內容 |\n| --- | --- |\n| a\\|b | line b |') && text.includes('| Key | Value |\n| --- | --- |') && text.includes('``a`b``') && text.includes('- outer\n  - inner') && text.includes('````\nx\n\n\n  ```\ny\n````');
      const outside=text.split('````')[0];passed=passed&&!outside.includes('\n\n\n') && text.includes('[site](https://example.com)') && text.includes('1. content') && text.includes('2. 2. real content');
    "#;
    assert_javascript(
        &format!("{fixture}\nconst renderReply = {helpers}\n{checks}"),
        "passed",
    );
}

#[cfg(target_os = "macos")]
#[test]
fn input_focus_recovers_delayed_menu_restore() {
    let fixture = r#"
      var now=0,focusCalls=0,selectionAt=-1,stolen=false,passed=false;
      var window={location:{href:''},getSelection:()=>({removeAllRanges(){},addRange(){selectionAt=now;}})};
      const performance={now:()=>now};
      const setTimeout=(callback,ms)=>{now+=ms;if(!stolen && now>=100){document.activeElement=button;stolen=true;}callback();};
      const button={};
      const box={isContentEditable:true,getClientRects:()=>[1],contains:el=>el===box,focus(){focusCalls++;document.activeElement=box;}};
      const document={activeElement:button,querySelector:()=>box,createRange:()=>({selectNodeContents(){}})};
    "#;
    let check = r#"
      window.__gchatSubmit('synthetic\n  multiline').then(result=>{passed=result && focusCalls>=2 && selectionAt>=400 && now>=selectionAt+100 && document.activeElement===box;});
    "#;
    assert_javascript(
        &format!("{fixture}\n{GEMINI_BOOTSTRAP_JS};\n{check}"),
        "passed",
    );
}

#[cfg(target_os = "macos")]
#[test]
fn focus_timeout_and_post_selection_restore_do_not_allow_input() {
    let fixture = r#"
      var now=0, selected=0, stolen=false, passed=false;
      var window={location:{href:''},getSelection:()=>({removeAllRanges(){},addRange(){selected++;}})};
      const performance={now:()=>now};
      const button={};
      var never=false;
      const box={isContentEditable:true,getClientRects:()=>[1],focus(){if(!never)document.activeElement=box;}};
      const setTimeout=(f,ms)=>{now+=ms;if(selected>0&&!stolen){stolen=true;document.activeElement=button;}f();};
      const document={activeElement:button,querySelector:()=>box,createRange:()=>({selectNodeContents(){}})};
    "#;
    let check = r#"
      (async()=>{
        const recovered=await window.__gchatSubmit('synthetic');
        passed=recovered&&selected===2&&stolen&&document.activeElement===box;
        never=true;document.activeElement=button;const before=now;
        const denied=await window.__gchatSubmit('synthetic');
        passed=passed&&!denied&&now-before>=5000&&selected===2;
      })();
    "#;
    assert_javascript(
        &format!("{fixture}\n{GEMINI_BOOTSTRAP_JS};\n{check}"),
        "passed",
    );
}

#[test]
fn unstable_focus_fails_before_insert_or_send() {
    let mut seq = nav_ok();
    seq.extend([
        ok(7, json!("Neon")),
        ok(8, json!({"count":0})),
        ok(9, json!(false)),
    ]);
    let mut page = GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq)));
    assert!(
        matches!(page.ask(plain_request()),Err(GeminiError::Protocol(reason)) if reason.contains("focus could not stabilize"))
    );
}

#[test]
fn duplicate_model_names_are_ambiguous_even_with_unique_description() {
    let models: Vec<super::ModelInfo> = serde_json::from_value(json!([
      {"name":"Neon","description":"first","available":true,"selected":true},
      {"name":"Neon","description":"second","available":true,"selected":false}
    ]))
    .unwrap();
    assert!(matches!(
        GeminiPage::<ScriptedTransport>::resolve_target_model(&models, "second"),
        Err(GeminiError::ModelAmbiguous(_))
    ));
}

#[test]
fn historical_count_and_identity_both_must_change() {
    for only_id in [true, false] {
        let mut seq = graphql_reply_script();
        for v in &mut seq {
            if v["id"] == 8 {
                v["result"]["result"]["value"] =
                    json!({"count":if only_id{1}else{0},"last_id":"new-turn"});
            }
            if only_id && v.pointer("/result/result/value/modern") == Some(&json!(true)) {
                v["result"]["result"]["value"]["last_id"] = json!("changed-id");
            }
        }
        let mut page = GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq)))
            .with_poll_config(fast_poll(3));
        let mut req = plain_request();
        req.conversation_url = Some("https://gemini.google.com/app/synthetic".into());
        assert!(matches!(page.ask(req), Err(GeminiError::Timeout { .. })));
    }
}

#[test]
fn completed_reply_survives_optional_model_check_failure() {
    let mut seq = graphql_reply_script();
    *seq.last_mut().unwrap() = json!({"id":16,"error":{"code":-1,"message":"synthetic failure"}});
    let mut page =
        GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq))).with_poll_config(fast_poll(3));
    let reply = page.ask(plain_request()).unwrap();
    assert_eq!(reply.text, "answer");
    assert!(reply.warnings[0].contains("model_not_reverified"));
}

#[test]
fn ask_send_false_disconnect_and_once_order_are_observable() {
    use std::sync::{Arc, Mutex};
    struct Controlled {
        inner: ScriptedTransport,
        mode: u8,
        broken: bool,
        calls: Arc<Mutex<Vec<String>>>,
    }
    impl CdpTransport for Controlled {
        fn dropped_events(&self) -> u64 {
            if self.mode == 4
                || (self.mode == 5 && self.calls.lock().unwrap().iter().any(|v| v == "send"))
            {
                9
            } else {
                0
            }
        }
        fn send_frame(&mut self, raw: &str) -> Result<(), CdpError> {
            let v: Value = serde_json::from_str(raw).unwrap();
            let expr = v["params"]["expression"].as_str().unwrap_or("");
            let send = expr.starts_with("window.__gchatSend(");
            self.calls.lock().unwrap().push(if send {
                "send".into()
            } else {
                v["method"].as_str().unwrap().into()
            });
            self.inner.send_frame(raw)?;
            if send && self.mode == 1 {
                self.inner.responses.front_mut().unwrap()["result"]["result"]["value"] =
                    json!(false);
            }
            if send && self.mode == 2 {
                self.broken = true;
            }
            if expr == "window.__gchatSendFailure" {
                self.inner.responses.push_front(ok(
                    v["id"].as_u64().unwrap(),
                    json!("send button unavailable; prompt not sent"),
                ));
            }
            Ok(())
        }
        fn recv_frame(&mut self, d: Instant) -> Result<String, CdpError> {
            if self.broken {
                Err(CdpError::Closed)
            } else {
                self.inner.recv_frame(d)
            }
        }
    }
    for mode in [0, 1, 2, 3, 4, 5] {
        let calls = Arc::new(Mutex::new(vec![]));
        let mut seq = graphql_reply_script();
        let before = seq.iter().position(|v| v["id"] == 9).unwrap();
        seq.splice(before..before,[json!({"method":"Network.requestWillBeSent","params":{"requestId":"stale","request":{"url":"https://synthetic/executeGraphqlStream"}}}),json!({"method":"Network.responseReceived","params":{"requestId":"stale","response":{"status":503}}})]);
        let inner = ScriptedTransport::new(seq);
        let transport = Controlled {
            inner,
            mode,
            broken: false,
            calls: calls.clone(),
        };
        let mut page = GeminiPage::new(CdpClient::new(transport))
            .with_poll_config(fast_poll(if mode == 3 { 0 } else { 3 }));
        let result = page.ask(plain_request());
        match mode {
            0 | 4 => assert!(result.is_ok()),
            5 => assert!(
                matches!(result,Err(GeminiError::UncertainResult{reason,..}) if reason.contains("dropped"))
            ),
            1 => assert!(matches!(result, Err(GeminiError::Protocol(_)))),
            3 => assert!(matches!(result, Err(GeminiError::Timeout { .. }))),
            _ => assert!(
                matches!(result,Err(GeminiError::UncertainResult{reason,..}) if reason.contains("unknown"))
            ),
        }
        let calls = calls.lock().unwrap();
        assert_eq!(calls.iter().filter(|v| *v == "send").count(), 1);
        assert_eq!(calls.iter().filter(|v| *v == "Input.insertText").count(), 1);
        assert!(
            calls.iter().position(|v| v == "Input.insertText")
                < calls.iter().position(|v| v == "send")
        );
    }
}

#[test]
fn post_send_errors_are_marked_and_explicit_model_check_is_strict() {
    for error in [
        GeminiError::AuthRequired("login".into()),
        GeminiError::RateLimited("limit".into()),
        GeminiError::Protocol("bad".into()),
    ] {
        let mapped = super::submitted_error(error, "https://gemini.google.com/app/synthetic");
        assert!(mapped.to_string().contains("submitted=true"));
        assert!(mapped.to_string().contains("/synthetic"));
    }
    let mut seq = graphql_reply_script();
    *seq.last_mut().unwrap() = json!({"id":16,"error":{"code":-1,"message":"model failed"}});
    for v in &mut seq {
        if let Some(id) = v["id"].as_u64() {
            if id >= 7 {
                v["id"] = json!(id + 1);
            }
        }
    }
    seq.insert(
        6,
        ok(7, json!([{"name":"Neon","selected":true,"available":true}])),
    );
    let mut page =
        GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq))).with_poll_config(fast_poll(3));
    let mut req = plain_request();
    req.model = Some("Neon".into());
    req.model_explicit = true;
    assert!(matches!(
        page.ask(req),
        Err(GeminiError::UncertainResult { .. })
    ));
}

#[cfg(target_os = "macos")]
#[test]
fn historical_baseline_waits_and_health_ignores_conversation_text() {
    let fixture = r#"
      var now=0,empty=false,alert=false,protectedAlert=false,passed=false;
      var window={location:{href:'https://gemini.google.com/app'}};
      const performance={now:()=>now};const setTimeout=(f,ms)=>{now+=ms;f();};
      const node={getAttribute:k=>k==='data-model-response-turn-id'?'old':null,querySelector:()=>null};
      const document={body:{innerText:'too many requests reached your limit unusual traffic'},
        querySelector:s=>s.includes('[role="textbox"]')?{}:null,
        querySelectorAll:s=>s.startsWith('section[')?(empty||now<100?[]:now<300?[node]:[node,node]):s.includes('[role="alert"]')&&alert?[{innerText:'too many requests',closest:()=>protectedAlert?{}:null}]:[]};
    "#;
    let checks = r#"
      (async()=>{
        const baseline=await window.__gchatHistoryBaseline();
        passed=baseline.count===2&&baseline.last_id==='old'&&now>=900;
        passed=passed&&window.__gchatHealthCheck().status==='ok';
        alert=true;passed=passed&&window.__gchatHealthCheck().status==='rate_limited';
        protectedAlert=true;passed=passed&&window.__gchatHealthCheck().status==='ok';
        empty=true;try{await window.__gchatHistoryBaseline();passed=false;}catch(e){passed=passed&&e.message.includes('prompt not sent');}
      })();
    "#;
    assert_javascript(
        &format!("{fixture}\n{GEMINI_BOOTSTRAP_JS};\n{checks}"),
        "passed",
    );
}

#[test]
fn ask_post_send_health_and_cdp_failures_keep_submission_context() {
    for status in ["auth_required", "rate_limited", "cdp"] {
        let mut seq = graphql_reply_script();
        let health = seq.iter_mut().find(|v| v["id"] == 10).unwrap();
        *health = if status == "cdp" {
            json!({"id":10,"error":{"code":-1,"message":"poll failed"}})
        } else {
            ok(10, json!({"status":status,"detail":"synthetic"}))
        };
        let mut page = GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq)))
            .with_poll_config(fast_poll(3));
        let error = page.ask(plain_request()).unwrap_err();
        assert!(error.to_string().contains("submitted=true"));
        match status {
            "auth_required" => assert!(matches!(error, GeminiError::AuthRequired(_))),
            "rate_limited" => assert!(matches!(error, GeminiError::RateLimited(_))),
            _ => assert!(matches!(error, GeminiError::UncertainResult { .. })),
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn math_annotations_render_once_and_preserve_latex() {
    let helpers = GEMINI_BOOTSTRAP_JS
        .split("  const renderReply =")
        .nth(1)
        .unwrap()
        .split("  window.__gchatPollReply")
        .next()
        .unwrap();
    let fixture = r#"
      const t=value=>({nodeType:3,nodeValue:value});
      function e(tag,children=[],attrs={}) {
        const n={nodeType:1,tagName:tag,childNodes:children,children:children.filter(c=>c.nodeType===1),getAttribute:k=>attrs[k]??null,
          matches(s){return s.split(',').some(p=>{p=p.trim();return p==='math'&&tag==='MATH'||p==='.katex'&&attrs.class==='katex'||p==='.katex-display'&&attrs.class==='katex-display';});},
          closest(s){let node=this;while(node){if(node.matches(s))return node;node=node.parentElement;}return null;},
          querySelector(s){return this.querySelectorAll(s)[0]||null;},
          querySelectorAll(s){const all=[];for(const c of this.children){if(s==='annotation[encoding="application/x-tex"]'&&c.tagName==='ANNOTATION'&&c.getAttribute('encoding')==='application/x-tex'||s==='math[display="block"]'&&c.tagName==='MATH'&&c.getAttribute('display')==='block')all.push(c);all.push(...c.querySelectorAll(s));}return all;},
          get textContent(){return children.map(c=>c.nodeValue??c.textContent).join('');}
        };children.forEach(c=>c.parentElement=n);return n;
      }
      const latex='a|b\n\n\n  \\frac{x}{y}';
      const annotation=()=>e('ANNOTATION',[t(latex)],{encoding:'application/x-tex'});
      const math=display=>e('MATH',[e('MI',[t('duplicate')]),annotation()],{display});
      const inline=e('SPAN',[math('inline'),e('SPAN',[t('visual duplicate')])],{class:'katex'});
      const display=e('SPAN',[e('SPAN',[math('inline')],{class:'katex'})],{class:'katex-display'});
      const plain=e('MATH',[e('MI',[t('x')]),e('MO',[t('+')]),e('MI',[t('y')])]);
    "#;
    let checks = r#"
      var passed=renderReply(inline)==='$'+latex+'$' && renderReply(display)==='$$'+latex+'$$' && renderReply(math('block'))==='$$'+latex+'$$' && renderReply(plain)==='x+y';
      passed=passed&&renderReply(e('DIV',[t('before'),display,t('after')])).includes('\n$$'+latex+'$$\n');
      const table=e('TABLE',[e('TR',[e('TH',[t('Formula')])]),e('TR',[e('TD',[inline])])]);
      table.querySelectorAll=s=>s==='tr'?table.children:[];
      passed=passed&&renderReply(table).includes('| $'+latex+'$ |');
    "#;
    assert_javascript(
        &format!("{fixture}\nconst renderReply = {helpers}\n{checks}"),
        "passed",
    );
}

#[cfg(target_os = "macos")]
#[test]
fn hidden_captcha_textarea_is_not_prompt_editor() {
    let fixture = r#"
      var window={location:{href:'https://gemini.google.com/app'}};
      const document={body:{innerText:'unusual traffic',cloneNode:()=>({innerText:'unusual traffic',querySelectorAll:()=>[]})},
        querySelector:s=>s==='textarea'||s.includes('iframe')||s==='[role="textbox"], textarea, [contenteditable="true"]'?{}:null,
        querySelectorAll:()=>[]};
    "#;
    assert_javascript(
        &format!("{fixture}\n{GEMINI_BOOTSTRAP_JS};"),
        "window.__gchatHealthCheck().status==='auth_required'",
    );
}

#[cfg(target_os = "macos")]
#[test]
fn nav_login_link_counts_but_account_link_does_not() {
    let fixture = r#"
      var window={location:{href:'https://gemini.google.com/app'}};var login=true;
      const navLink={closest:s=>s.includes('nav')?{}:null};
      const responseLink={closest:()=>({})};
      const document={body:{innerText:'',cloneNode:()=>({innerText:'',querySelectorAll:()=>[]})},
        querySelector:s=>s.includes('ServiceLogin')?responseLink:null,
        querySelectorAll:s=>s.includes('ServiceLogin')?(login?[responseLink,navLink]:[]):[]};
    "#;
    let checks="var passed=window.__gchatHealthCheck().status==='auth_required';login=false;passed=passed&&window.__gchatHealthCheck().status==='ok';";
    assert_javascript(
        &format!("{fixture}\n{GEMINI_BOOTSTRAP_JS};\n{checks}"),
        "passed",
    );
}

#[test]
fn session_model_read_failure_warns_but_observed_drift_fails() {
    for drift in [false, true] {
        let mut seq = graphql_reply_script();
        *seq.last_mut().unwrap() = if drift {
            ok(16, json!("Other"))
        } else {
            json!({"id":16,"error":{"code":-1,"message":"check failed"}})
        };
        for v in &mut seq {
            if let Some(id) = v["id"].as_u64() {
                if id >= 7 {
                    v["id"] = json!(id + 1);
                }
            }
        }
        seq.insert(
            6,
            ok(7, json!([{"name":"Neon","selected":true,"available":true}])),
        );
        let mut req = plain_request();
        req.model = Some("Neon".into());
        req.model_explicit = false;
        let mut page = GeminiPage::new(CdpClient::new(ScriptedTransport::new(seq)))
            .with_poll_config(fast_poll(3));
        let result = page.ask(req);
        if drift {
            assert!(matches!(
                result,
                Err(GeminiError::ModelDriftDetected { .. })
            ));
        } else {
            let reply = result.unwrap();
            assert_eq!(reply.text, "answer");
            assert!(reply.warnings[0].contains("model_not_reverified"));
        }
    }
    let old: AskRequest = serde_json::from_value(
        json!({"conversation_url":null,"model":"Neon","prompt":"synthetic","files":[]}),
    )
    .unwrap();
    assert!(!old.model_explicit);
}

#[test]
fn duplicate_purposes_are_ambiguous() {
    let models: Vec<super::ModelInfo> = serde_json::from_value(json!([
      {"name":"Neon","description":"same","available":true,"selected":true},
      {"name":"Other","description":"same","available":true,"selected":false}
    ]))
    .unwrap();
    assert!(matches!(
        GeminiPage::<ScriptedTransport>::resolve_target_model(&models, "same"),
        Err(GeminiError::ModelAmbiguous(_))
    ));
}

#[cfg(target_os = "macos")]
#[test]
fn full_page_error_excludes_sidebar_but_keeps_error_banner() {
    let fixture = r#"
      var window={location:{href:'https://gemini.google.com/app'}}, error=true;
      const document={querySelector:()=>null,querySelectorAll:()=>[],body:{cloneNode(){
        const copy={innerText:'sidebar too many requests',querySelectorAll:()=>[{remove(){copy.innerText=error?'reached your limit':'';}}]};return copy;
      }}};
    "#;
    let check="var passed=window.__gchatHealthCheck().status==='rate_limited';error=false;passed=passed&&window.__gchatHealthCheck().status==='ok';";
    assert_javascript(
        &format!("{fixture}\n{GEMINI_BOOTSTRAP_JS};\n{check}"),
        "passed",
    );
}
