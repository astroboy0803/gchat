use super::{
    collect_test_binaries, execute_coverage_with_runner, parse_args, CmdOutput, CmdRunner,
    RealRunner, RunArgs,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static CR_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let seq = CR_SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("gchat_cr_{tag}_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

struct FakeRunner {
    work_dir: PathBuf,
    fail_at: Option<usize>,
    calls: usize,
}

impl CmdRunner for FakeRunner {
    fn run_cmd(
        &mut self,
        _program: &Path,
        args: &[String],
        _cwd: &Path,
        envs: &[(&str, String)],
    ) -> Result<CmdOutput, String> {
        let idx = self.calls;
        self.calls += 1;
        if self.fail_at == Some(idx) {
            return Ok(CmdOutput {
                success: false,
                stdout: vec![],
                stderr: b"boom".to_vec(),
            });
        }
        if idx <= 2 {
            let profile = envs
                .iter()
                .find(|(key, _)| *key == "LLVM_PROFILE_FILE")
                .expect("build and tests must set LLVM_PROFILE_FILE");
            let path = Path::new(&profile.1);
            assert!(path.is_absolute());
            let expected = fs::canonicalize(&self.work_dir).unwrap().join(if idx == 0 {
                "build-profraw"
            } else {
                "profraw"
            });
            assert_eq!(path.parent().unwrap(), expected);
            assert!(expected.is_dir());
            if idx == 0 {
                fs::write(expected.join("build.profraw"), b"build").unwrap();
            }
        }
        if idx == 3 {
            assert!(args.iter().any(|arg| arg.ends_with("profraw/a.profraw")));
            assert!(!args.iter().any(|arg| arg.contains("build-profraw")));
        }
        if idx == 0 {
            let line = concat!(
                r#"{"reason":"compiler-artifact","profile":{"test":true},"executable":"/fake/t1"}"#,
                "\n",
                r#"{"reason":"compiler-artifact","profile":{"test":true},"executable":"/fake/t2"}"#,
                "\n"
            );
            return Ok(CmdOutput {
                success: true,
                stdout: line.as_bytes().to_vec(),
                stderr: vec![],
            });
        }
        if idx == 1 {
            fs::write(self.work_dir.join("profraw/a.profraw"), b"prof").unwrap();
        }
        Ok(CmdOutput {
            success: true,
            stdout: br#"{"data":[]}"#.to_vec(),
            stderr: vec![],
        })
    }
}

#[test]
fn parses_all_required_coverage_run_args() {
    let args: Vec<String> = vec![
        "coverage-run".into(),
        "--repo".into(),
        "/repo".into(),
        "--work-dir".into(),
        "/work".into(),
        "--report".into(),
        "/work/report.json".into(),
        "--llvm-cov".into(),
        "/bin/llvm-cov".into(),
        "--llvm-profdata".into(),
        "/bin/llvm-profdata".into(),
    ];
    let parsed = parse_args(&args).unwrap();
    assert_eq!(parsed.repo, PathBuf::from("/repo"));
    assert_eq!(parsed.work_dir, PathBuf::from("/work"));
    assert_eq!(parsed.report, PathBuf::from("/work/report.json"));
    assert_eq!(parsed.llvm_cov, PathBuf::from("/bin/llvm-cov"));
    assert_eq!(parsed.llvm_profdata, PathBuf::from("/bin/llvm-profdata"));

    assert!(parse_args(&["coverage-run".into()]).is_err());
    assert!(parse_args(&["coverage-run".into(), "--unknown".into()]).is_err());
}

#[test]
fn extracts_unique_test_executables_from_cargo_json() {
    let lines = concat!(
        r#"{"reason":"compiler-artifact","profile":{"test":true},"executable":"/t/lib-1"}"#,
        "\n",
        r#"{"reason":"compiler-artifact","profile":{"test":true},"executable":"/t/lib-1"}"#,
        "\n",
        r#"{"reason":"compiler-artifact","profile":{"test":false},"executable":"/t/gchat"}"#,
        "\n",
        r#"{"reason":"compiler-artifact","profile":{"test":true},"executable":"/t/e2e-2"}"#,
        "\n",
        "not-json\n"
    );
    let bins = collect_test_binaries(lines);
    assert_eq!(
        bins,
        vec![PathBuf::from("/t/lib-1"), PathBuf::from("/t/e2e-2")]
    );
}

#[test]
fn executes_full_coverage_pipeline_and_handles_stage_failures() {
    let root = temp_dir("pipe");
    let report = root.join("out/report.json");
    let run_args = RunArgs {
        repo: root.clone(),
        work_dir: root.join("work"),
        report: report.clone(),
        llvm_cov: PathBuf::from("/fake/llvm-cov"),
        llvm_profdata: PathBuf::from("/fake/llvm-profdata"),
    };

    let mut runner = FakeRunner {
        work_dir: run_args.work_dir.clone(),
        fail_at: None,
        calls: 0,
    };
    execute_coverage_with_runner(&run_args, &mut runner).unwrap();
    assert_eq!(fs::read_to_string(&report).unwrap(), r#"{"data":[]}"#);

    for stage in [0usize, 1, 3, 4] {
        let mut failing = FakeRunner {
            work_dir: run_args.work_dir.clone(),
            fail_at: Some(stage),
            calls: 0,
        };
        let error = execute_coverage_with_runner(&run_args, &mut failing).unwrap_err();
        if stage == 1 {
            assert!(
                error.contains("boom"),
                "failed test output must be retained"
            );
        }
    }

    // Exercise RealRunner with a harmless `/bin/echo`
    let mut real = RealRunner;
    let echo_out = real
        .run_cmd(
            Path::new("/bin/echo"),
            &["ok".into()],
            &root,
            &[("K", "V".into())],
        )
        .unwrap();
    assert!(echo_out.success);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn profiles_use_absolute_separate_build_and_test_directories() {
    let root = temp_dir("profiles");
    let cwd = std::env::current_dir().unwrap();
    // 相對於目前程序，而非 args.repo；不得讓 cargo cwd 改變輸出位置。
    let relative = PathBuf::from("..")
        .join(cwd.file_name().unwrap())
        .join(format!(
            ".coverage-test-{}-{}",
            std::process::id(),
            CR_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
    let args = RunArgs {
        repo: root.clone(),
        work_dir: relative.clone(),
        report: root.join("report.json"),
        llvm_cov: "/fake/llvm-cov".into(),
        llvm_profdata: "/fake/llvm-profdata".into(),
    };
    let mut runner = FakeRunner {
        work_dir: relative.clone(),
        fail_at: None,
        calls: 0,
    };
    let result = execute_coverage_with_runner(&args, &mut runner);
    fs::remove_dir_all(relative).unwrap();
    fs::remove_dir_all(root).unwrap();
    result.unwrap();
    assert_eq!(runner.calls, 5);
}
