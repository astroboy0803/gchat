use super::{exit_code, run_with_backend, Backend};
use crate::gemini::{AskRequest, AskResponse, GeminiError, ModelInfo};
use crate::session::{SessionRecord, SessionStore};
use crate::tools::file_lock::FileLock;
use serde_json::Value;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static CLI_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let seq = CLI_SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("gchat_cli_{tag}_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

struct FakeBackend {
    called: usize,
    last_req: Option<AskRequest>,
    next_ask: Option<Result<AskResponse, GeminiError>>,
    next_models: Option<Result<Vec<ModelInfo>, GeminiError>>,
}

impl FakeBackend {
    fn ok_ask(model: &str, text: &str, url: &str) -> Self {
        Self {
            called: 0,
            last_req: None,
            next_ask: Some(Ok(AskResponse {
                text: text.into(),
                conversation_url: url.into(),
                active_model: model.into(),
                warnings: vec![],
            })),
            next_models: Some(Ok(vec![
                ModelInfo {
                    name: "Fast".into(),
                    selected: true,
                    available: true,
                },
                ModelInfo {
                    name: "Pro".into(),
                    selected: false,
                    available: true,
                },
            ])),
        }
    }
}

impl Backend for FakeBackend {
    fn login(&mut self, _data_dir: &Path, _chrome_bin: Option<&Path>, _novnc_port: u16) -> Result<String, GeminiError> {
        self.called += 1;
        Ok("logged-in".into())
    }

    fn list_models(&mut self, _data_dir: &Path, _chrome_bin: Option<&Path>, _use_xvfb: bool) -> Result<Vec<ModelInfo>, GeminiError> {
        self.called += 1;
        self.next_models.take().unwrap_or_else(|| Ok(vec![]))
    }

    fn ask(
        &mut self,
        _data_dir: &Path,
        _chrome_bin: Option<&Path>,
        _use_xvfb: bool,
        req: AskRequest,
    ) -> Result<AskResponse, GeminiError> {
        self.called += 1;
        let active = req.model.clone().unwrap_or_else(|| "Fast".into());
        self.last_req = Some(req);
        self.next_ask.take().unwrap_or_else(|| {
            Ok(AskResponse {
                text: "reply".into(),
                conversation_url: "https://gemini.google.com/app/conv1".into(),
                active_model: active,
                warnings: vec![],
            })
        })
    }
}

fn run(args: &[&str], backend: &mut FakeBackend, stdin_str: &str) -> (i32, String, String) {
    let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let mut stdin = Cursor::new(stdin_str.as_bytes());
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with_backend(&argv, backend, &mut stdin, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn rejects_invalid_inputs_with_exit_code_2() {
    let dir = temp_dir("invalid");
    let d = dir.to_str().unwrap();
    let mut b = FakeBackend::ok_ask("Fast", "hi", "https://gemini.google.com/app/1");

    let (c1, _, _) = run(&["gchat", "--data-dir", d, "ask", "   "], &mut b, "");
    assert_eq!(c1, exit_code::INVALID_INPUT);

    let (c2, _, _) = run(
        &["gchat", "--data-dir", d, "ask", "--prompt-stdin", "hello"],
        &mut b,
        "stdin",
    );
    assert_eq!(c2, exit_code::INVALID_INPUT);

    let (c3, _, _) = run(
        &["gchat", "--data-dir", d, "ask", "--session", "missing", "hi"],
        &mut b,
        "",
    );
    assert_eq!(c3, exit_code::INVALID_INPUT);

    let (c4, _, _) = run(
        &["gchat", "--data-dir", d, "sessions", "remove", "missing"],
        &mut b,
        "",
    );
    assert_eq!(c4, exit_code::INVALID_INPUT);

    let inside_out = dir.join("sessions.json");
    let (c5, _, _) = run(
        &[
            "gchat",
            "--data-dir",
            d,
            "ask",
            "--out",
            inside_out.to_str().unwrap(),
            "hi",
        ],
        &mut b,
        "",
    );
    assert_eq!(c5, exit_code::INVALID_INPUT);
    assert_eq!(b.called, 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ask_creates_continues_and_switches_model() {
    let dir = temp_dir("multi");
    let d = dir.to_str().unwrap();
    let mut b = FakeBackend::ok_ask("Pro", "first", "https://gemini.google.com/app/c1");

    // --once does not persist sessions.json
    let (c_once, out_once, _) = run(
        &["gchat", "--data-dir", d, "--json", "ask", "--once", "quick"],
        &mut b,
        "",
    );
    assert_eq!(c_once, exit_code::OK);
    let v_once: Value = serde_json::from_str(&out_once).unwrap();
    assert!(v_once["session_id"].is_null());
    assert!(!dir.join("sessions.json").exists());

    // --once + --session is rejected
    let (c_mut, _, _) = run(
        &["gchat", "--data-dir", d, "ask", "--once", "--session", "s1", "bad"],
        &mut b,
        "",
    );
    assert_eq!(c_mut, exit_code::INVALID_INPUT);

    // Turn 1: create session with Pro
    let (c1, out1, _) = run(
        &["gchat", "--data-dir", d, "--json", "ask", "--model", "Pro", "hello"],
        &mut b,
        "",
    );
    assert_eq!(c1, exit_code::OK);
    let v1: Value = serde_json::from_str(&out1).unwrap();
    let sid = v1["session_id"].as_str().unwrap().to_string();

    // Turn 2: continue session without --model -> inherits Pro
    let (c2, _, _) = run(
        &["gchat", "--data-dir", d, "ask", "--session", &sid, "follow up"],
        &mut b,
        "",
    );
    assert_eq!(c2, exit_code::OK);
    assert_eq!(b.last_req.as_ref().unwrap().model.as_deref(), Some("Pro"));

    // Turn 3: mid-session switch to Thinking
    let (c3, _, _) = run(
        &[
            "gchat",
            "--data-dir",
            d,
            "ask",
            "--session",
            &sid,
            "--model",
            "Thinking",
            "--prompt-stdin",
        ],
        &mut b,
        "deep question",
    );
    assert_eq!(c3, exit_code::OK);
    assert_eq!(
        b.last_req.as_ref().unwrap().model.as_deref(),
        Some("Thinking")
    );
    let stored = SessionStore::new(dir.join("sessions.json"))
        .get(&sid)
        .unwrap()
        .unwrap();
    assert_eq!(stored.model.as_deref(), Some("Thinking"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ask_out_writes_file_without_dumping_text_to_stdout() {
    let dir = temp_dir("out");
    let out_dir = temp_dir("user_out");
    let out_file = out_dir.join("reply.md");
    let d = dir.to_str().unwrap();
    let mut b = FakeBackend::ok_ask("Pro", "very long answer", "https://gemini.google.com/app/c2");

    let (code, stdout, _) = run(
        &[
            "gchat",
            "--data-dir",
            d,
            "--json",
            "ask",
            "--once",
            "--out",
            out_file.to_str().unwrap(),
            "summarize",
        ],
        &mut b,
        "",
    );
    assert_eq!(code, exit_code::OK);
    assert_eq!(fs::read_to_string(&out_file).unwrap(), "very long answer");
    let v: Value = serde_json::from_str(&stdout).unwrap();
    assert!(v.get("text").is_none());
    assert_eq!(v["out_path"].as_str().unwrap(), out_file.to_str().unwrap());

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&out_dir);
}

#[test]
fn maps_errors_to_stable_exit_codes() {
    let dir = temp_dir("errs");
    let d = dir.to_str().unwrap();

    // Lock busy -> 3
    let guard = FileLock::try_acquire(&dir.join("gchat.lock")).unwrap();
    let mut b0 = FakeBackend::ok_ask("Fast", "x", "https://gemini.google.com/app/1");
    let (c_busy, _, _) = run(&["gchat", "--data-dir", d, "models"], &mut b0, "");
    assert_eq!(c_busy, exit_code::LOCK_BUSY);
    drop(guard);

    let cases: Vec<(GeminiError, i32)> = vec![
        (GeminiError::AuthRequired("login".into()), exit_code::AUTH_REQUIRED),
        (GeminiError::RateLimited("429".into()), exit_code::RATE_LIMITED),
        (GeminiError::ModelUnavailable("x".into()), exit_code::MODEL_UNAVAILABLE),
        (
            GeminiError::Timeout {
                conversation_url: "https://gemini.google.com/app/1".into(),
                partial_len: 10,
            },
            exit_code::TIMEOUT,
        ),
        (
            GeminiError::ModelDriftDetected {
                requested: "Pro".into(),
                observed: "Fast".into(),
                conversation_url: "https://gemini.google.com/app/1".into(),
            },
            exit_code::MODEL_DRIFT,
        ),
    ];

    for (err, expected) in cases {
        let mut b = FakeBackend {
            called: 0,
            last_req: None,
            next_ask: Some(Err(err)),
            next_models: None,
        };
        let (code, _, _) = run(&["gchat", "--data-dir", d, "ask", "--once", "hi"], &mut b, "");
        assert_eq!(code, expected);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn models_and_sessions_subcommands_output_cleanly() {
    let dir = temp_dir("sub");
    let d = dir.to_str().unwrap();
    SessionStore::new(dir.join("sessions.json"))
        .upsert(
            "s1",
            SessionRecord {
                conversation_url: "https://gemini.google.com/app/1".into(),
                model: Some("Pro".into()),
                updated_at_unix: 10,
            },
        )
        .unwrap();

    let mut b = FakeBackend::ok_ask("Pro", "ok", "https://gemini.google.com/app/1");
    let (c1, out1, _) = run(&["gchat", "--data-dir", d, "--json", "models"], &mut b, "");
    assert_eq!(c1, exit_code::OK);
    assert!(out1.contains("Pro"));

    let (c2, out2, _) = run(&["gchat", "--data-dir", d, "sessions", "list"], &mut b, "");
    assert_eq!(c2, exit_code::OK);
    assert!(out2.contains("s1\tPro\thttps://gemini.google.com/app/1"));

    let (c3, _, _) = run(&["gchat", "--data-dir", d, "sessions", "remove", "s1"], &mut b, "");
    assert_eq!(c3, exit_code::OK);

    let (c4, out4, _) = run(&["gchat", "--data-dir", d, "login"], &mut b, "");
    assert_eq!(c4, exit_code::OK);
    assert!(out4.contains("logged-in"));
    let _ = fs::remove_dir_all(&dir);
}
