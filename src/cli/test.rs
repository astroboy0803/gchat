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
                    description: None,
                    name: "Fast".into(),
                    selected: true,
                    available: true,
                },
                ModelInfo {
                    description: None,
                    name: "Pro".into(),
                    selected: false,
                    available: true,
                },
            ])),
        }
    }
}

impl Backend for FakeBackend {
    fn login(
        &mut self,
        _data_dir: &Path,
        _chrome_bin: Option<&Path>,
        _novnc_port: u16,
    ) -> Result<String, GeminiError> {
        self.called += 1;
        Ok("logged-in".into())
    }

    fn list_models(
        &mut self,
        _data_dir: &Path,
        _chrome_bin: Option<&Path>,
        _use_xvfb: bool,
    ) -> Result<Vec<ModelInfo>, GeminiError> {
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
        &[
            "gchat",
            "--data-dir",
            d,
            "ask",
            "--session",
            "missing",
            "hi",
        ],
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
        &[
            "gchat",
            "--data-dir",
            d,
            "ask",
            "--once",
            "--session",
            "s1",
            "bad",
        ],
        &mut b,
        "",
    );
    assert_eq!(c_mut, exit_code::INVALID_INPUT);

    // Turn 1: create session with Pro
    let (c1, out1, _) = run(
        &[
            "gchat",
            "--data-dir",
            d,
            "--json",
            "ask",
            "--model",
            "Pro",
            "hello",
        ],
        &mut b,
        "",
    );
    assert_eq!(c1, exit_code::OK);
    assert!(b.last_req.as_ref().unwrap().model_explicit);
    let v1: Value = serde_json::from_str(&out1).unwrap();
    let sid = v1["session_id"].as_str().unwrap().to_string();

    // Turn 2: continue session without --model -> inherits Pro
    let (c2, _, _) = run(
        &[
            "gchat",
            "--data-dir",
            d,
            "ask",
            "--session",
            &sid,
            "follow up",
        ],
        &mut b,
        "",
    );
    assert_eq!(c2, exit_code::OK);
    assert!(!b.last_req.as_ref().unwrap().model_explicit);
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
    let mut b = FakeBackend::ok_ask(
        "Pro",
        "very long answer",
        "https://gemini.google.com/app/c2",
    );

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
        (
            GeminiError::AuthRequired("login".into()),
            exit_code::AUTH_REQUIRED,
        ),
        (
            GeminiError::RateLimited("429".into()),
            exit_code::RATE_LIMITED,
        ),
        (
            GeminiError::ModelUnavailable("x".into()),
            exit_code::MODEL_UNAVAILABLE,
        ),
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
        let (code, _, _) = run(
            &["gchat", "--data-dir", d, "ask", "--once", "hi"],
            &mut b,
            "",
        );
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

    let (c3, _, _) = run(
        &["gchat", "--data-dir", d, "sessions", "remove", "s1"],
        &mut b,
        "",
    );
    assert_eq!(c3, exit_code::OK);

    let (c4, out4, _) = run(&["gchat", "--data-dir", d, "login"], &mut b, "");
    assert_eq!(c4, exit_code::OK);
    assert!(out4.contains("logged-in"));

    // Plain-text models & --json sessions list & --help
    let mut b2 = FakeBackend::ok_ask("Pro", "ok", "https://gemini.google.com/app/1");
    let (c5, out5, _) = run(&["gchat", "--data-dir", d, "models"], &mut b2, "");
    assert_eq!(c5, exit_code::OK);
    assert!(out5.contains("Fast"));

    let (c6, _, _) = run(
        &["gchat", "--data-dir", d, "--json", "sessions", "list"],
        &mut b2,
        "",
    );
    assert_eq!(c6, exit_code::OK);

    let (c7, _, _) = run(&["gchat", "--help"], &mut b2, "");
    assert_eq!(c7, exit_code::OK);

    // Attachment validation: missing file & file inside data-dir
    let (c8, _, _) = run(
        &[
            "gchat",
            "--data-dir",
            d,
            "ask",
            "--once",
            "--file",
            "/nonexistent/f.txt",
            "hi",
        ],
        &mut b2,
        "",
    );
    assert_eq!(c8, exit_code::INVALID_INPUT);

    let secret = dir.join("secret.txt");
    fs::write(&secret, b"nope").unwrap();
    let (c9, _, _) = run(
        &[
            "gchat",
            "--data-dir",
            d,
            "ask",
            "--once",
            "--file",
            secret.to_str().unwrap(),
            "hi",
        ],
        &mut b2,
        "",
    );
    assert_eq!(c9, exit_code::INVALID_INPUT);

    // ChromeBackend offline failure paths & synthetic pipe binary execution
    let mut real_backend = super::DirectChromeBackend::default();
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
                model_explicit: true,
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
            model_explicit: true,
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
        run(
            &["gchat", "--data-dir", d, "ask", "--once", "hi"],
            &mut b_proto,
            ""
        )
        .0,
        exit_code::GENERAL_ERROR
    );

    // Corrupt sessions.json error paths across sessions list/remove, ask --session, and ask persist failure
    fs::write(dir.join("sessions.json"), b"{corrupt").unwrap();
    assert_eq!(
        run(&["gchat", "--data-dir", d, "sessions", "list"], &mut b3, "").0,
        exit_code::GENERAL_ERROR
    );
    assert_eq!(
        run(
            &["gchat", "--data-dir", d, "sessions", "remove", "s1"],
            &mut b3,
            ""
        )
        .0,
        exit_code::GENERAL_ERROR
    );
    assert_eq!(
        run(
            &["gchat", "--data-dir", d, "ask", "--session", "s1", "hi"],
            &mut b3,
            ""
        )
        .0,
        exit_code::GENERAL_ERROR
    );
    assert_eq!(
        run(
            &["gchat", "--data-dir", d, "ask", "new-conv-corrupt-store"],
            &mut b3,
            ""
        )
        .0,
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
            &[
                "gchat",
                "--data-dir",
                file_as_dir.to_str().unwrap(),
                "ask",
                "--once",
                "hi"
            ],
            &mut b_login_err,
            "",
        )
        .0,
        exit_code::GENERAL_ERROR
    );
    assert_eq!(
        run(
            &[
                "gchat",
                "--data-dir",
                file_as_dir.to_str().unwrap(),
                "models"
            ],
            &mut b_login_err,
            "",
        )
        .0,
        exit_code::GENERAL_ERROR
    );

    // Cover resolve_data_dir default & is_inside_dir non-existent path
    let _default_dir = super::resolve_data_dir(None);
    assert!(!super::is_inside_dir(
        Path::new("/nonexistent_xyz/out.txt"),
        &dir
    ));

    let _ = fs::remove_dir_all(&out_dir2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rejects_dangling_output_symlink() {
    let root = temp_dir("dangling");
    let data = root.join("data");
    fs::create_dir(&data).unwrap();
    let out = root.join("out");
    std::os::unix::fs::symlink(data.join("secret"), &out).unwrap();
    let mut b = FakeBackend::ok_ask("Fast", "answer", "https://gemini.google.com/app/1");
    let (code, _, _) = run(
        &[
            "gchat",
            "--data-dir",
            data.to_str().unwrap(),
            "ask",
            "--out",
            out.to_str().unwrap(),
            "hello",
        ],
        &mut b,
        "",
    );
    assert_eq!(code, 2);
    assert_eq!(b.called, 0);
    assert!(!data.join("secret").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn attaches_existing_or_created_page() {
    use crate::cdp::{CdpClient, PipeTransport};
    use serde_json::json;
    for existing in [true, false] {
        let targets = if existing {
            json!([{"type":"worker","targetId":"w"},{"type":"page","targetId":"p"}])
        } else {
            json!([])
        };
        let mut frames = vec![json!({"id":1,"result":{"targetInfos":targets}})];
        if !existing {
            frames.push(json!({"id":2,"result":{"targetId":"p"}}));
        }
        frames.push(json!({"id": if existing {2} else {3},"result":{"sessionId":"sid"}}));
        let bytes = frames
            .iter()
            .map(|v| format!("{v}\0"))
            .collect::<String>()
            .into_bytes();
        let mut client = CdpClient::new(PipeTransport::new(Vec::new(), Cursor::new(bytes)));
        assert_eq!(super::attach_page(&mut client).unwrap(), "sid");
    }
}

#[test]
fn synthetic_chrome_daemon_round_trip_and_idle_cleanup() {
    use crate::daemon::DaemonClient;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    let root = temp_dir("daemon_round_trip");
    let bin = root.join("synthetic-chrome");
    let executable = std::env::current_exe()
        .unwrap()
        .display()
        .to_string()
        .replace('\'', "'\\''");
    fs::write(&bin, format!("#!/bin/sh\nGCHAT_TEST_SYNTHETIC_CDP_PEER=1 exec '{executable}' --exact cli::test::synthetic_pipe_peer --nocapture\n")).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let data = root.join("data");
    let serve_data = data.clone();
    let handle = std::thread::spawn(move || super::serve_daemon(&serve_data, 0, 1).unwrap());
    let client = DaemonClient::new(data.join("gchat.sock"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while client.ping().is_err() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut backend = super::ChromeBackend::default();
    let run_cli = |tail: &[&str], backend: &mut super::ChromeBackend| -> Value {
        let mut args = vec![
            "gchat".to_string(),
            "--data-dir".into(),
            data.display().to_string(),
            "--chrome-bin".into(),
            bin.display().to_string(),
            "--min-interval-secs".into(),
            "0".into(),
            "--idle-secs".into(),
            "1".into(),
            "--json".into(),
        ];
        args.extend(tail.iter().map(|s| s.to_string()));
        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(
            super::run_with_backend(&args, backend, &mut Cursor::new(""), &mut out, &mut err),
            0,
            "{}",
            String::from_utf8_lossy(&err)
        );
        serde_json::from_slice(&out).unwrap()
    };
    assert_eq!(
        run_cli(&["models"], &mut backend).as_array().unwrap().len(),
        2
    );
    let reply = run_cli(&["ask", "--model", "Pro", "synthetic"], &mut backend);
    assert_eq!(reply["text"], "synthetic answer");
    assert_eq!(reply["model"], "Pro");
    assert!(reply["session_id"].as_str().is_some());
    assert!(data.join("sessions.json").exists());
    // 既有 browser 持續存活，第二輪維持同一份 CDP id 與 target session。
    assert_eq!(
        backend.list_models(&data, Some(&bin), false).unwrap().len(),
        2
    );
    // 兩頁刻意共用 requestId r；第一頁要等第二頁送出才可完成。
    std::thread::scope(|scope| {
        let jobs: Vec<_> = ["Fast", "Pro"]
            .into_iter()
            .map(|model| {
                let (data, bin) = (&data, &bin);
                scope.spawn(move || {
                    let mut backend = super::ChromeBackend::default();
                    let result = backend
                        .ask(
                            data,
                            Some(bin),
                            false,
                            AskRequest {
                                model_explicit: true,
                                conversation_url: None,
                                model: Some(model.into()),
                                prompt: "parallel".into(),
                                files: vec![],
                            },
                        )
                        .unwrap();
                    assert_eq!(result.active_model, model);
                    assert_eq!(result.text, "synthetic answer");
                })
            })
            .collect();
        for job in jobs {
            job.join().unwrap();
        }
    });
    handle.join().unwrap();
    assert!(!data.join("gchat.sock").exists());
    assert!(crate::tools::file_lock::FileLock::try_acquire(&data.join("daemon.lock")).is_ok());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn synthetic_pipe_peer() {
    if std::env::var("GCHAT_TEST_SYNTHETIC_CDP_PEER").as_deref() != Ok("1") {
        return;
    }
    use serde_json::json;
    use std::io::{BufRead, Write};
    use std::os::fd::FromRawFd;
    let mut reader = std::io::BufReader::new(unsafe { fs::File::from_raw_fd(3) });
    let mut writer = unsafe { fs::File::from_raw_fd(4) };
    let mut page_counter = 0;
    let mut models = std::collections::HashMap::<String, String>::new();
    let mut parallel_pages = std::collections::HashSet::<String>::new();
    loop {
        let mut bytes = Vec::new();
        if reader.read_until(0, &mut bytes).unwrap() == 0 {
            break;
        }
        bytes.pop();
        let req: Value = serde_json::from_slice(&bytes).unwrap();
        let params = &req["params"];
        let result = match req["method"].as_str().unwrap() {
            "Target.getTargets" => json!({"targetInfos":[]}),
            "Target.createTarget" => {
                assert_eq!(params["url"], "about:blank");
                page_counter += 1;
                json!({"targetId":format!("page{page_counter}")})
            }
            "Target.attachToTarget" => {
                assert_eq!(params["flatten"], true);
                assert!(params["targetId"].as_str().unwrap().starts_with("page"));
                json!({"sessionId":format!("tab-{}",params["targetId"].as_str().unwrap())})
            }
            "Runtime.evaluate" => {
                assert_eq!(params["awaitPromise"], true);
                let session = req["sessionId"].as_str().unwrap();
                assert!(session.starts_with("tab-page"));
                let model = models
                    .entry(session.to_owned())
                    .or_insert_with(|| "Fast".into());
                let expr = params["expression"].as_str().unwrap();
                let value = match expr {
                    "window.__gchatHealthCheck()" => json!({"status":"ok"}),
                    "window.__gchatListModels()" | "window.__gchatListModels(false)" => json!([
                        {"name":"Fast","selected":model.as_str()=="Fast","available":true},
                        {"name":"Pro","selected":model.as_str()=="Pro","available":true}
                    ]),
                    "window.__gchatActiveModel()" => json!(model),
                    "window.__gchatBaseline()" | "window.__gchatHistoryBaseline()" => {
                        json!({"count":0})
                    }
                    "window.__gchatPollReply()" => {
                        json!({"count":1,"generating":parallel_pages.contains(session) && parallel_pages.len()<2,"text":"synthetic answer","url":"https://gemini.google.com/app/synthetic"})
                    }
                    e if e.starts_with("window.__gchatSelectModel(") => {
                        *model = serde_json::from_str(
                            e.strip_prefix("window.__gchatSelectModel(")
                                .unwrap()
                                .strip_suffix(')')
                                .unwrap(),
                        )
                        .unwrap();
                        json!(true)
                    }
                    e if e.starts_with("window.__gchatSend(") => {
                        if e.contains("parallel") {
                            parallel_pages.insert(session.to_owned());
                        }
                        for (method, params) in [
                            (
                                "Network.requestWillBeSent",
                                json!({"requestId":"r","request":{"url":"https://synthetic/StreamGenerate"}}),
                            ),
                            (
                                "Network.responseReceived",
                                json!({"requestId":"r","response":{"status":200}}),
                            ),
                            ("Network.loadingFinished", json!({"requestId":"r"})),
                        ] {
                            write!(
                                writer,
                                "{}\0",
                                json!({"method":method,"params":params,"sessionId":session})
                            )
                            .unwrap();
                        }
                        json!(true)
                    }
                    _ => json!(true),
                };
                json!({"result":{"value":value}})
            }
            _ => json!({}),
        };
        write!(writer, "{}\0", json!({"id":req["id"],"result":result})).unwrap();
        writer.flush().unwrap();
    }
}

#[test]
fn daemon_entrypoint_and_wire_failures_are_explicit() {
    use crate::cdp::CdpError;
    use crate::daemon::{DaemonClient, DaemonResponse, DaemonServer};
    let root = temp_dir("daemon_entry");
    let args = |extra: &[&str]| -> Vec<String> {
        let mut args = vec!["gchat".into(), "--gchat-daemon".into()];
        args.extend(extra.iter().map(|s| s.to_string()));
        args
    };
    assert_eq!(super::run_process_args(args(&[])), 2);
    assert_eq!(
        super::run_process_args(args(&[root.to_str().unwrap(), "0", "0"])),
        0
    );
    let lock = FileLock::try_acquire(&root.join("daemon.lock")).unwrap();
    assert_eq!(
        super::run_process_args(args(&[root.to_str().unwrap(), "0", "0"])),
        1
    );
    drop(lock);
    let wire = super::wire_response::<Value>(Err(GeminiError::Cdp(CdpError::Closed)));
    assert!(!wire.ok);
    let decoded: Result<Value, GeminiError> = serde_json::from_str(&wire.message).unwrap();
    assert!(matches!(decoded, Err(GeminiError::Protocol(_))));
    let server = DaemonServer::start_with_handler(
        root.join("gchat.sock"),
        std::time::Duration::ZERO,
        std::time::Duration::from_secs(60),
        |_| DaemonResponse {
            ok: false,
            message: "invalid JSON".into(),
        },
    )
    .unwrap();
    let mut backend = super::ChromeBackend::default();
    assert!(matches!(
        backend.list_models(&root, None, false),
        Err(GeminiError::Protocol(_))
    ));
    DaemonClient::new(root.join("gchat.sock"))
        .shutdown()
        .unwrap();
    server.join();
    // 測試程序不接受內部 daemon 參數，啟動失敗必須有 deadline、不得送出 Ask。
    assert!(
        matches!(backend.list_models(&root, None, false), Err(GeminiError::Protocol(message)) if message.contains("startup timed out"))
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn frontend_failure_boundaries_preserve_input_and_profile() {
    let root = temp_dir("boundaries");
    let mut backend = super::ChromeBackend::default();
    // /usr/bin/true 僅模擬登入程序，不開啟瀏覽器。
    assert!(backend
        .login(&root, Some(Path::new("/usr/bin/true")), 6080)
        .is_ok());
    let guard = FileLock::try_acquire(&root.join("daemon.lock")).unwrap();
    assert!(backend
        .login(&root, Some(Path::new("/usr/bin/true")), 6080)
        .is_err());
    drop(guard);
    let mut out = Vec::new();
    let mut err = Vec::new();
    let argv = |tail: &[&str]| {
        let mut args = vec![
            "gchat".to_string(),
            "--data-dir".into(),
            root.display().to_string(),
        ];
        args.extend(tail.iter().map(|s| s.to_string()));
        args
    };
    assert_eq!(
        run_with_backend(
            &argv(&["--chrome-bin", "/nonexistent/chrome", "login"]),
            &mut backend,
            &mut Cursor::new(""),
            &mut out,
            &mut err
        ),
        1
    );
    let mut fake = FakeBackend::ok_ask("Fast", "answer", "https://gemini.google.com/app/test");
    let guard = FileLock::try_acquire(&root.join("gchat.lock")).unwrap();
    for args in [
        &["login"][..],
        &["sessions", "remove", "s1"],
        &["ask", "hi"],
    ] {
        assert_eq!(
            run_with_backend(
                &argv(args),
                &mut fake,
                &mut Cursor::new(""),
                &mut out,
                &mut err
            ),
            3
        );
    }
    assert_eq!(fake.called, 0);
    drop(guard);
    struct BrokenInput;
    impl std::io::Read for BrokenInput {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("synthetic input failure"))
        }
    }
    assert_eq!(
        run_with_backend(
            &argv(&["ask", "--prompt-stdin"]),
            &mut fake,
            &mut BrokenInput,
            &mut out,
            &mut err
        ),
        1
    );
    assert_eq!(fake.called, 0);
    let wire =
        super::wire_response::<Value>(Err(GeminiError::RateLimited("synthetic quota".into())));
    let decoded: Result<Value, GeminiError> = serde_json::from_str(&wire.message).unwrap();
    assert!(matches!(decoded, Err(GeminiError::RateLimited(_))));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn attach_rejects_missing_target_or_session_identifiers() {
    use crate::cdp::{CdpClient, PipeTransport};
    for target_exists in [false, true] {
        let targets = if target_exists {
            serde_json::json!([{"type":"page","targetId":"page"}])
        } else {
            serde_json::json!([])
        };
        let frames = format!(
            "{}\0{}\0",
            serde_json::json!({"id":1,"result":{"targetInfos":targets}}),
            serde_json::json!({"id":2,"result":{}})
        );
        let mut client = CdpClient::new(PipeTransport::new(
            Vec::new(),
            Cursor::new(frames.into_bytes()),
        ));
        assert!(
            matches!(super::attach_page(&mut client),Err(GeminiError::Protocol(message)) if message.contains(if target_exists {"sessionId"} else {"targetId"}))
        );
    }
}

#[test]
fn coordinated_save_lock_failure_reports_submitted() {
    struct CoordinatedFake(FakeBackend);
    impl Backend for CoordinatedFake {
        fn coordinates_requests(&self) -> bool {
            true
        }
        fn login(&mut self, _: &Path, _: Option<&Path>, _: u16) -> Result<String, GeminiError> {
            unreachable!()
        }
        fn list_models(
            &mut self,
            _: &Path,
            _: Option<&Path>,
            _: bool,
        ) -> Result<Vec<ModelInfo>, GeminiError> {
            unreachable!()
        }
        fn ask(
            &mut self,
            data: &Path,
            bin: Option<&Path>,
            xvfb: bool,
            req: AskRequest,
        ) -> Result<AskResponse, GeminiError> {
            self.0.ask(data, bin, xvfb, req)
        }
    }
    let root = temp_dir("save_busy");
    let guard = FileLock::try_acquire(&root.join("gchat.lock")).unwrap();
    let mut backend = CoordinatedFake(FakeBackend::ok_ask(
        "Fast",
        "answer",
        "https://gemini.google.com/app/test",
    ));
    let args = vec![
        "gchat".into(),
        "--data-dir".into(),
        root.display().to_string(),
        "ask".into(),
        "hi".into(),
    ];
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(
        run_with_backend(
            &args,
            &mut backend,
            &mut Cursor::new(""),
            &mut out,
            &mut err
        ),
        3
    );
    assert_eq!(backend.0.called, 1);
    assert!(String::from_utf8(err).unwrap().contains("submitted=true"));
    assert!(!root.join("sessions.json").exists());
    drop(guard);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn daemon_disconnect_after_request_is_uncertain_without_retry() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    let root = temp_dir("disconnect");
    let sock = root.join("gchat.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let peer = std::thread::spawn(move || {
        let (mut ping, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&ping).read_line(&mut line).unwrap();
        assert!(line.contains("ping"));
        ping.write_all(b"{\"ok\":true,\"message\":\"pong\"}\n")
            .unwrap();
        let (request, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&request).read_line(&mut line).unwrap();
        assert!(line.contains("ask"));
        // 模擬收到業務後遺失回覆；只接受一次業務，不重試。
        drop(request);
    });
    let mut backend = super::ChromeBackend::default();
    let request = AskRequest {
        model_explicit: true,
        conversation_url: Some("https://gemini.google.com/app/synthetic".into()),
        model: None,
        prompt: "synthetic".into(),
        files: vec![],
    };
    assert!(
        matches!(backend.ask(&root,None,false,request),Err(GeminiError::UncertainResult {reason,conversation_url}) if reason.contains("do not resend") && conversation_url == "https://gemini.google.com/app/synthetic")
    );
    peer.join().unwrap();
    fs::remove_file(&sock).unwrap();
    fs::create_dir(&sock).unwrap();
    assert!(matches!(
        super::serve_daemon(&root, 0, 0),
        Err(GeminiError::Protocol(_))
    ));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn login_and_requests_report_profile_busy() {
    let root = temp_dir("login_busy");
    let _guard = FileLock::try_acquire(&root.join("daemon.lock")).unwrap();
    let mut backend = super::ChromeBackend::default();
    let error = backend
        .login(&root, Some(Path::new("/usr/bin/true")), 6080)
        .unwrap_err();
    assert_eq!(super::map_gemini_error(error, &mut Vec::new()), 3);
    let error = backend.list_models(&root, None, false).unwrap_err();
    assert_eq!(super::map_gemini_error(error, &mut Vec::new()), 3);
    drop(_guard);
    fs::remove_dir_all(root).unwrap();
}
