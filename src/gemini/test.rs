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
        "execCommand('insertText'",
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
    assert!(close.contains("[document.body, document]"));
    assert!(close.contains("performance.now() + 250"));
    assert!(!close.contains("cdk-overlay-backdrop-showing"));
    assert!(
        close.find("performance.now() + 250").unwrap()
            < close.find("menuButton()?.click()").unwrap()
    );
    assert!(close.contains("performance.now() + 1500"));
    assert!(close.contains("backdrop.click()"));
    assert!(GEMINI_BOOTSTRAP_JS.contains("last.querySelector('message-content .markdown')"));
    assert!(GEMINI_BOOTSTRAP_JS.contains("text: textOf(body)"));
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
