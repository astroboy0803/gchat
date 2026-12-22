use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunArgs {
    pub repo: PathBuf,
    pub work_dir: PathBuf,
    pub report: PathBuf,
    pub llvm_cov: PathBuf,
    pub llvm_profdata: PathBuf,
}

#[derive(Debug, Clone)]
pub struct CmdOutput {
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub trait CmdRunner {
    fn run_cmd(
        &mut self,
        program: &Path,
        args: &[String],
        cwd: &Path,
        envs: &[(&str, String)],
    ) -> Result<CmdOutput, String>;
}

struct RealRunner;

impl CmdRunner for RealRunner {
    fn run_cmd(
        &mut self,
        program: &Path,
        args: &[String],
        cwd: &Path,
        envs: &[(&str, String)],
    ) -> Result<CmdOutput, String> {
        let mut cmd = Command::new(program);
        cmd.current_dir(cwd).args(args);
        for (k, v) in envs {
            cmd.env(k, v);
        }
        let out = cmd
            .output()
            .map_err(|e| format!("failed to run {}: {e}", program.display()))?;
        Ok(CmdOutput {
            success: out.status.success(),
            stdout: out.stdout,
            stderr: out.stderr,
        })
    }
}

pub fn parse_args(args: &[String]) -> Result<RunArgs, String> {
    let mut repo = PathBuf::from(".");
    let mut work_dir: Option<PathBuf> = None;
    let mut report: Option<PathBuf> = None;
    let mut llvm_cov: Option<PathBuf> = None;
    let mut llvm_profdata: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--repo" if i + 1 < args.len() => {
                repo = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--work-dir" if i + 1 < args.len() => {
                work_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--report" if i + 1 < args.len() => {
                report = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--llvm-cov" if i + 1 < args.len() => {
                llvm_cov = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--llvm-profdata" if i + 1 < args.len() => {
                llvm_profdata = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            other => return Err(format!("unknown or incomplete argument: {other}")),
        }
    }

    Ok(RunArgs {
        repo,
        work_dir: work_dir.ok_or("missing --work-dir")?,
        report: report.ok_or("missing --report")?,
        llvm_cov: llvm_cov.ok_or("missing --llvm-cov")?,
        llvm_profdata: llvm_profdata.ok_or("missing --llvm-profdata")?,
    })
}

pub fn collect_test_binaries(json_lines: &str) -> Vec<PathBuf> {
    let mut bins = Vec::new();
    for line in json_lines.lines() {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(line) {
            if val.get("reason").and_then(|v| v.as_str()) == Some("compiler-artifact")
                && val.pointer("/profile/test").and_then(|v| v.as_bool()) == Some(true)
            {
                if let Some(exe) = val.get("executable").and_then(|v| v.as_str()) {
                    let p = PathBuf::from(exe);
                    if !bins.contains(&p) {
                        bins.push(p);
                    }
                }
            }
        }
    }
    bins
}

pub fn execute_coverage_with_runner<R: CmdRunner>(
    args: &RunArgs,
    runner: &mut R,
) -> Result<(), String> {
    fs::create_dir_all(&args.work_dir).map_err(|e| e.to_string())?;
    let work_dir = fs::canonicalize(&args.work_dir).map_err(|e| e.to_string())?;
    let build_prof_dir = work_dir.join("build-profraw");
    fs::create_dir_all(&build_prof_dir).map_err(|e| e.to_string())?;
    let build_prof_pattern = build_prof_dir.join("build-%p-%m.profraw");
    let prof_dir = work_dir.join("profraw");
    let _ = fs::remove_dir_all(&prof_dir);
    fs::create_dir_all(&prof_dir).map_err(|e| e.to_string())?;
    let target_dir = work_dir.join("target");
    let prof_pattern = prof_dir.join("gchat-%p-%m.profraw");

    let build_args: Vec<String> = [
        "test",
        "--locked",
        "--offline",
        "--no-run",
        "--message-format=json",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let build_out = runner.run_cmd(
        Path::new("cargo"),
        &build_args,
        &args.repo,
        &[
            ("RUSTFLAGS", "-C instrument-coverage".into()),
            ("CARGO_TARGET_DIR", target_dir.display().to_string()),
            (
                "LLVM_PROFILE_FILE",
                build_prof_pattern.display().to_string(),
            ),
        ],
    )?;
    if !build_out.success {
        return Err(String::from_utf8_lossy(&build_out.stderr).to_string());
    }

    let test_bins = collect_test_binaries(&String::from_utf8_lossy(&build_out.stdout));
    if test_bins.is_empty() {
        return Err("no test binaries discovered".into());
    }

    for bin in &test_bins {
        let out = runner.run_cmd(
            bin,
            &[],
            &args.repo,
            &[("LLVM_PROFILE_FILE", prof_pattern.display().to_string())],
        )?;
        if !out.success {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let tail = |text: &str| {
                text.lines()
                    .rev()
                    .take(60)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            return Err(format!(
                "test binary failed: {}\nstdout (last 60 lines):\n{}\nstderr (last 60 lines):\n{}",
                bin.display(),
                tail(&stdout),
                tail(&stderr)
            ));
        }
    }

    let profraws: Vec<PathBuf> = fs::read_dir(&prof_dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("profraw"))
        .collect();
    if profraws.is_empty() {
        return Err("no profraw files generated".into());
    }

    let profdata = work_dir.join("merged.profdata");
    let mut merge_args = vec!["merge".to_string(), "-sparse".to_string()];
    for p in &profraws {
        merge_args.push(p.display().to_string());
    }
    merge_args.push("-o".to_string());
    merge_args.push(profdata.display().to_string());
    let merge = runner.run_cmd(&args.llvm_profdata, &merge_args, &args.repo, &[])?;
    if !merge.success {
        return Err("llvm-profdata merge failed".into());
    }

    let mut cov_args = vec![
        "export".to_string(),
        "--format=text".to_string(),
        format!("--instr-profile={}", profdata.display()),
        "--ignore-filename-regex=(/test\\.rs$|/tests/|/\\.cargo/)".to_string(),
    ];
    for (idx, bin) in test_bins.iter().enumerate() {
        if idx > 0 {
            cov_args.push("--object".to_string());
        }
        cov_args.push(bin.display().to_string());
    }
    let cov_out = runner.run_cmd(&args.llvm_cov, &cov_args, &args.repo, &[])?;
    if !cov_out.success {
        return Err(String::from_utf8_lossy(&cov_out.stderr).to_string());
    }

    if let Some(parent) = Path::new(&args.report).parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    fs::write(&args.report, &cov_out.stdout).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(not(test))]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut runner = RealRunner;
    if let Err(e) = parse_args(&args).and_then(|a| execute_coverage_with_runner(&a, &mut runner)) {
        eprintln!("coverage-run error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
#[path = "coverage-run/test.rs"]
mod test;
