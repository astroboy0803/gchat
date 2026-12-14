use serde_json::Value;
use std::process::Command;

#[test]
#[ignore = "explicit real-Chrome test: requires GCHAT_E2E_DATA_DIR with a logged-in dedicated profile"]
fn real_chrome_multi_turn_and_model_switch() {
    let data = std::env::var("GCHAT_E2E_DATA_DIR")
        .expect("set GCHAT_E2E_DATA_DIR to a dedicated logged-in gchat data dir");
    let run = |args: &[&str]| -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_gchat"))
            .args(["--data-dir", &data, "--json"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "gchat failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).expect("valid JSON output")
    };
    let models = run(&["models"]);
    let available: Vec<&str> = models
        .as_array()
        .expect("models array")
        .iter()
        .filter(|m| m["available"] == true)
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert!(
        available.len() >= 2,
        "model switching requires two available models"
    );
    assert!(available.iter().all(|m| !m.trim().is_empty()));
    let check = |v: &Value, model: Option<&str>| {
        assert!(!v["text"].as_str().unwrap().trim().is_empty());
        assert!(v["conversation_url"]
            .as_str()
            .unwrap()
            .starts_with("https://gemini.google.com/"));
        if let Some(model) = model {
            assert!(v["model"].as_str().unwrap().eq_ignore_ascii_case(model));
        }
    };
    let once = run(&["ask", "--once", "Reply with OK."]);
    check(&once, None);
    assert!(once["session_id"].is_null());
    let first = run(&[
        "ask",
        "--model",
        available[0],
        "Remember the synthetic marker BLUE42. Reply OK.",
    ]);
    check(&first, Some(available[0]));
    let session = first["session_id"].as_str().expect("saved session id");
    let second = run(&[
        "ask",
        "--session",
        session,
        "What synthetic marker did I ask you to remember?",
    ]);
    check(&second, Some(available[0]));
    assert_eq!(second["session_id"], session);
    assert_eq!(second["conversation_url"], first["conversation_url"]);
    assert!(second["text"].as_str().unwrap().contains("BLUE42"));
    let switched = run(&[
        "ask",
        "--session",
        session,
        "--model",
        available[1],
        "Repeat the synthetic marker from this conversation.",
    ]);
    check(&switched, Some(available[1]));
    assert_eq!(switched["session_id"], session);
    assert_eq!(switched["conversation_url"], first["conversation_url"]);
    assert!(switched["text"].as_str().unwrap().contains("BLUE42"));
}
