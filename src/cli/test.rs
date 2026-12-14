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

    // Plain-text models & --json sessions list & --help
    let mut b2 = FakeBackend::ok_ask("Pro", "ok", "https://gemini.google.com/app/1");
    let (c5, out5, _) = run(&["gchat", "--data-dir", d, "models"], &mut b2, "");
    assert_eq!(c5, exit_code::OK);
    assert!(out5.contains("Fast"));

    let (c6, _, _) = run(&["gchat", "--data-dir", d, "--json", "sessions", "list"], &mut b2, "");
    assert_eq!(c6, exit_code::OK);

    let (c7, _, _) = run(&["gchat", "--help"], &mut b2, "");
    assert_eq!(c7, exit_code::OK);

    // Attachment validation: missing file & file inside data-dir
    let (c8, _, _) = run(
        &["gchat", "--data-dir", d, "ask", "--once", "--file", "/nonexistent/f.txt", "hi"],
        &mut b2,
        "",
    );
    assert_eq!(c8, exit_code::INVALID_INPUT);

    let secret = dir.join("secret.txt");
    fs::write(&secret, b"nope").unwrap();
    let (c9, _, _) = run(
        &["gchat", "--data-dir", d, "ask", "--once", "--file", secret.to_str().unwrap(), "hi"],
        &mut b2,
        "",
    );
    assert_eq!(c9, exit_code::INVALID_INPUT);

    // ChromeBackend offline failure paths & synthetic pipe binary execution
    let mut real_backend = super::ChromeBackend;
    assert!(real_backend
        .login(&dir, Some(Path::new("/nonexistent/chrome")), 6080)
        .is_err());
    assert!(real_backend
        .list_models(&dir, Some(Path::new("/nonexistent/chrome")), false)
        .is_err());
    assert!(real_backend
        .ask(
            &dir,
            Some(Path::new("/nonexistent/chrome")),
            false,
            AskRequest {
                conversation_url: None,
                model: None,
                prompt: "hi".into(),
                files: vec![],
            },
        )
        .is_err());

    // Synthetic executable script exercising ChromeBackend::login/list_models/ask cleanly offline
    let fake_bin = dir.join("fake-chrome.sh");
    fs::write(&fake_bin, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(
        &fake_bin,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let _ = real_backend.login(&dir, Some(&fake_bin), 6080);
    let _ = real_backend.list_models(&dir, Some(&fake_bin), false);
    let _ = real_backend.ask(
        &dir,
        Some(&fake_bin),
        false,
        AskRequest {
            conversation_url: None,
            model: None,
            prompt: "hi".into(),
            files: vec![],
        },
    );

    // Cover plain-text --out and resolve_data_dir default
    let out_dir2 = temp_dir("plain_out");
    let out_f2 = out_dir2.join("plain.txt");
    let mut b3 = FakeBackend::ok_ask("Fast", "plain text", "https://gemini.google.com/app/p1");
    let (c10, stdout10, _) = run(
        &[
            "gchat",
            "--data-dir",
            d,
            "ask",
            "--once",
            "--out",
            out_f2.to_str().unwrap(),
            "hi",
        ],
        &mut b3,
        "",
    );
    assert_eq!(c10, exit_code::OK);
    assert!(stdout10.contains("saved to"));

    // Cover missing prompt, valid external --file, failed --out (dir), corrupt sessions, Protocol error
    let (c_noprompt, _, _) = run(&["gchat", "--data-dir", d, "ask"], &mut b3, "");
    assert_eq!(c_noprompt, exit_code::INVALID_INPUT);

    let ext_file = out_dir2.join("attach.txt");
    fs::write(&ext_file, b"hello").unwrap();
    let (c_attach, _, _) = run(
        &[
            "gchat",
            "--data-dir",
            d,
            "ask",
            "--once",
            "--file",
            ext_file.to_str().unwrap(),
            "check",
        ],
        &mut b3,
        "",
    );
    assert_eq!(c_attach, exit_code::OK);

    let (c_bad_out, _, _) = run(
        &[
            "gchat",
            "--data-dir",
            d,
            "ask",
            "--once",
            "--out",
            out_dir2.to_str().unwrap(),
            "check",
        ],
        &mut b3,
        "",
    );
    assert_eq!(c_bad_out, exit_code::GENERAL_ERROR);

    let mut b_proto = FakeBackend {
        called: 0,
        last_req: None,
        next_ask: Some(Err(GeminiError::Protocol("proto".into()))),
        next_models: Some(Err(GeminiError::Protocol("proto".into()))),
    };
    assert_eq!(
        run(&["gchat", "--data-dir", d, "models"], &mut b_proto, "").0,
        exit_code::GENERAL_ERROR
    );
    assert_eq!(
        run(&["gchat", "--data-dir", d, "ask", "--once", "hi"], &mut b_proto, "").0,
        exit_code::GENERAL_ERROR
    );

    // Corrupt sessions.json error paths across sessions list/remove, ask --session, and ask persist failure
    fs::write(dir.join("sessions.json"), b"{corrupt").unwrap();
    assert_eq!(
        run(&["gchat", "--data-dir", d, "sessions", "list"], &mut b3, "").0,
        exit_code::GENERAL_ERROR
    );
    assert_eq!(
        run(&["gchat", "--data-dir", d, "sessions", "remove", "s1"], &mut b3, "").0,
        exit_code::GENERAL_ERROR
    );
    assert_eq!(
        run(&["gchat", "--data-dir", d, "ask", "--session", "s1", "hi"], &mut b3, "").0,
        exit_code::GENERAL_ERROR
    );
    assert_eq!(
        run(&["gchat", "--data-dir", d, "ask", "new-conv-corrupt-store"], &mut b3, "").0,
        exit_code::GENERAL_ERROR
    );
    let _ = fs::remove_file(dir.join("sessions.json"));

    // Cover login error path and lock error path (data-dir is a plain file)
    let mut b_login_err = FakeBackend {
        called: 0,
        last_req: None,
        next_ask: None,
        next_models: None,
    };
    let file_as_dir = out_dir2.join("not_a_dir");
    fs::write(&file_as_dir, b"x").unwrap();
    assert_eq!(
        run(
            &["gchat", "--data-dir", file_as_dir.to_str().unwrap(), "ask", "--once", "hi"],
            &mut b_login_err,
            "",
        )
        .0,
        exit_code::GENERAL_ERROR
    );
    assert_eq!(
        run(
            &["gchat", "--data-dir", file_as_dir.to_str().unwrap(), "models"],
            &mut b_login_err,
            "",
        )
        .0,
        exit_code::GENERAL_ERROR
    );

    // Cover resolve_data_dir default & is_inside_dir non-existent path
    let _default_dir = super::resolve_data_dir(None);
    assert!(!super::is_inside_dir(Path::new("/nonexistent_xyz/out.txt"), &dir));

    let _ = fs::remove_dir_all(&out_dir2);
    let _ = fs::remove_dir_all(&dir);
}
