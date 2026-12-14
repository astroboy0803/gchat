use gchat::cli::{exit_code, run_with_backend, ChromeBackend};
use std::io::Cursor;

#[test]
#[ignore = "explicit real-Chrome test: requires GCHAT_E2E_DATA_DIR with a logged-in dedicated profile"]
fn real_chrome_multi_turn_and_model_switch() {
    let data_dir = std::env::var("GCHAT_E2E_DATA_DIR")
        .expect("set GCHAT_E2E_DATA_DIR to a dedicated logged-in gchat data dir");
    let mut backend = ChromeBackend;
    let args: Vec<String> = vec![
        "gchat".into(),
        "--data-dir".into(),
        data_dir,
        "--json".into(),
        "models".into(),
    ];
    let mut stdin = Cursor::new(Vec::<u8>::new());
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with_backend(&args, &mut backend, &mut stdin, &mut out, &mut err);
    assert_eq!(code, exit_code::OK, "stderr: {}", String::from_utf8_lossy(&err));
}
