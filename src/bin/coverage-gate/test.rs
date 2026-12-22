use super::{evaluate_gate, parse_cli_args, parse_gate_config, run_gate};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static CG_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let seq = CG_SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("gchat_cg_{tag}_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn parses_threshold_and_whole_file_exclusions() {
    let raw = r#"
threshold = 90
[[exclusions]]
path = "src/lib.rs"
whole_file = true
[[exclusions]]
path = "src/main.rs"
whole_file = false
excluded_lines = 2
[[exclusions]]
path = "src/other.rs"
whole_file = false
excluded_lines = 3
"#;
    let cfg = parse_gate_config(raw).unwrap();
    assert_eq!(cfg.threshold, 90.0);
    assert_eq!(cfg.excluded_files, vec!["src/lib.rs".to_string()]);
    assert_eq!(cfg.excluded_uncovered_lines.get("src/main.rs"), Some(&2));
    assert_eq!(cfg.excluded_uncovered_lines.get("src/other.rs"), Some(&3));
    assert!(parse_gate_config("threshold = bad").is_err());
    assert!(parse_gate_config("[[exclusions]]\npath = \"a\"\nexcluded_lines = bad").is_err());
}

#[test]
fn evaluates_pass_fail_and_unloaded_zero_percent() {
    let root = temp_dir("eval");
    fs::create_dir_all(root.join("src/mod_a")).unwrap();
    fs::write(root.join("src/mod_a/mod.rs"), "fn a() {}").unwrap();
    fs::write(root.join("src/mod_a/test.rs"), "#[test] fn t() {}").unwrap();
    fs::write(root.join("src/unloaded.rs"), "fn u() {}").unwrap();
    fs::write(root.join("src/lib.rs"), "pub mod mod_a;").unwrap();

    let cfg = parse_gate_config(
        "threshold = 90\n[[exclusions]]\npath = \"src/lib.rs\"\nwhole_file = true\n[[exclusions]]\npath = \"src/mod_a/mod.rs\"\nwhole_file = false\nexcluded_lines = 1\n",
    )
    .unwrap();
    let report = format!(
        r#"{{"data":[{{"files":[{{"filename":"{}/src/mod_a/mod.rs","summary":{{"lines":{{"count":10,"covered":9,"percent":90.0}}}}}}]}}]}}"#,
        root.display()
    );

    let res = evaluate_gate(&root, &report, &cfg).unwrap();
    assert_eq!(res.len(), 2);
    assert!(res.iter().any(|r| r.path == "src/mod_a/mod.rs" && r.passed));
    assert!(res
        .iter()
        .any(|r| r.path == "src/unloaded.rs" && !r.passed && r.percent == 0.0));

    let cfg_path = root.join("coverage.toml");
    let rep_path = root.join("report.json");
    fs::write(
        &cfg_path,
        "threshold = 90\n[[exclusions]]\npath = \"src/lib.rs\"\nwhole_file = true\n",
    )
    .unwrap();
    fs::write(&rep_path, &report).unwrap();
    assert_eq!(run_gate(&root, &cfg_path, &rep_path).unwrap(), 1);

    let full_report = format!(
        r#"{{"data":[{{"files":[
            {{"filename":"{0}/src/mod_a/mod.rs","summary":{{"lines":{{"count":10,"covered":10,"percent":100.0}}}}}},
            {{"filename":"{0}/src/unloaded.rs","summary":{{"lines":{{"count":10,"covered":9,"percent":90.0}}}}}}
        ]}}]}}"#,
        root.display()
    );
    fs::write(&rep_path, &full_report).unwrap();
    assert_eq!(run_gate(&root, &cfg_path, &rep_path).unwrap(), 0);
    let ok_args: Vec<String> = vec![
        "coverage-gate".into(),
        "--repo".into(),
        root.display().to_string(),
        "--config".into(),
        cfg_path.display().to_string(),
        "--report".into(),
        rep_path.display().to_string(),
    ];
    assert_eq!(super::run_main_args(&ok_args), 0);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn parses_cli_arguments_and_rejects_missing_report() {
    let args: Vec<String> = vec![
        "coverage-gate".into(),
        "--repo".into(),
        ".".into(),
        "--config".into(),
        "c.toml".into(),
        "--report".into(),
        "r.json".into(),
    ];
    let (repo, cfg, rep) = parse_cli_args(&args).unwrap();
    assert_eq!(repo, PathBuf::from("."));
    assert_eq!(cfg, PathBuf::from("c.toml"));
    assert_eq!(rep, PathBuf::from("r.json"));

    let missing: Vec<String> = vec!["coverage-gate".into()];
    assert!(parse_cli_args(&missing).is_err());
    assert_eq!(super::run_main_args(&missing), 2);
    let unknown: Vec<String> = vec!["coverage-gate".into(), "--bogus".into()];
    assert!(parse_cli_args(&unknown).is_err());
}
