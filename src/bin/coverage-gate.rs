use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct GateConfig {
    pub threshold: f64,
    pub excluded_files: Vec<String>,
    pub excluded_uncovered_lines: BTreeMap<String, u64>,
}

#[derive(Debug, Deserialize)]
struct LlvmCovExport {
    data: Vec<LlvmCovData>,
}

#[derive(Debug, Deserialize)]
struct LlvmCovData {
    files: Vec<LlvmCovFile>,
}

#[derive(Debug, Deserialize)]
struct LlvmCovFile {
    filename: String,
    summary: LlvmCovSummary,
}

#[derive(Debug, Deserialize)]
struct LlvmCovSummary {
    lines: LlvmCovLines,
}

#[derive(Debug, Deserialize)]
struct LlvmCovLines {
    count: u64,
    covered: u64,
    percent: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileCoverage {
    pub path: String,
    pub covered: u64,
    pub total: u64,
    pub percent: f64,
    pub passed: bool,
}

pub fn parse_gate_config(raw: &str) -> Result<GateConfig, String> {
    let mut threshold = 90.0f64;
    let mut excluded_files = Vec::new();
    let mut excluded_uncovered_lines: BTreeMap<String, u64> = BTreeMap::new();
    let mut cur_path: Option<String> = None;
    let mut cur_whole = false;
    let mut cur_lines = 0u64;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "[[exclusions]]" {
            if let Some(p) = cur_path.take() {
                if cur_whole {
                    excluded_files.push(p);
                } else if cur_lines > 0 {
                    *excluded_uncovered_lines.entry(p).or_insert(0) += cur_lines;
                }
            }
            cur_whole = false;
            cur_lines = 0;
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            let val = v.trim().trim_matches('"').trim_matches('\'');
            match key {
                "threshold" => {
                    threshold = val
                        .parse::<f64>()
                        .map_err(|e| format!("invalid threshold '{val}': {e}"))?;
                }
                "path" => cur_path = Some(val.to_string()),
                "whole_file" => cur_whole = val == "true",
                "excluded_lines" => {
                    cur_lines = val
                        .parse::<u64>()
                        .map_err(|e| format!("invalid excluded_lines '{val}': {e}"))?;
                }
                _ => {}
            }
        }
    }
    if let Some(p) = cur_path.take() {
        if cur_whole {
            excluded_files.push(p);
        } else if cur_lines > 0 {
            *excluded_uncovered_lines.entry(p).or_insert(0) += cur_lines;
        }
    }

    Ok(GateConfig {
        threshold,
        excluded_files,
        excluded_uncovered_lines,
    })
}

pub fn collect_formal_sources(repo_root: &Path) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    let src_dir = repo_root.join("src");
    walk_rs(&src_dir, repo_root, &mut files)?;
    files.sort();
    Ok(files)
}

fn walk_rs(dir: &Path, root: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.is_dir() {
            walk_rs(&path, root, out)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            if rel.ends_with("/test.rs") || rel == "src/test.rs" {
                continue;
            }
            out.push(rel);
        }
    }
    Ok(())
}

pub fn evaluate_gate(
    repo_root: &Path,
    report_json: &str,
    config: &GateConfig,
) -> Result<Vec<FileCoverage>, String> {
    let export: LlvmCovExport =
        serde_json::from_str(report_json).map_err(|e| format!("invalid llvm-cov json: {e}"))?;
    let canon_root = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let root_prefix = format!("{}/", canon_root.to_string_lossy().replace('\\', "/"));

    let mut measured: BTreeMap<String, (u64, u64, f64)> = BTreeMap::new();
    for data in export.data {
        for f in data.files {
            let norm = f.filename.replace('\\', "/");
            let rel = norm
                .strip_prefix(&root_prefix)
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    if let Some(idx) = norm.find("/src/") {
                        norm[idx + 1..].to_string()
                    } else {
                        norm
                    }
                });
            measured.insert(
                rel,
                (
                    f.summary.lines.covered,
                    f.summary.lines.count,
                    f.summary.lines.percent,
                ),
            );
        }
    }

    let sources = collect_formal_sources(repo_root)?;
    let mut results = Vec::new();
    for src in sources {
        if config.excluded_files.iter().any(|e| e == &src) {
            continue;
        }
        let (covered, raw_total, raw_percent) = measured.get(&src).copied().unwrap_or((0, 0, 0.0));
        let excl = config
            .excluded_uncovered_lines
            .get(&src)
            .copied()
            .unwrap_or(0);
        let total = raw_total.saturating_sub(excl).max(covered);
        let percent = if excl > 0 && total > 0 {
            (covered as f64) * 100.0 / (total as f64)
        } else {
            raw_percent
        };
        let passed = percent >= config.threshold;
        results.push(FileCoverage {
            path: src,
            covered,
            total,
            percent,
            passed,
        });
    }
    Ok(results)
}

pub fn run_gate(repo: &Path, config_path: &Path, report_path: &Path) -> Result<i32, String> {
    let cfg_raw = fs::read_to_string(config_path)
        .map_err(|e| format!("read config {}: {e}", config_path.display()))?;
    let cfg = parse_gate_config(&cfg_raw)?;
    let report_raw = fs::read_to_string(report_path)
        .map_err(|e| format!("read report {}: {e}", report_path.display()))?;
    let results = evaluate_gate(repo, &report_raw, &cfg)?;

    let mut all_passed = true;
    for r in &results {
        let mark = if r.passed { "PASS" } else { "FAIL" };
        println!(
            "[{mark}] {:<32} {:>6.2}% ({}/{})",
            r.path, r.percent, r.covered, r.total
        );
        if !r.passed {
            all_passed = false;
        }
    }
    if all_passed {
        println!(
            "Coverage gate PASSED: all {} files >= {:.1}%",
            results.len(),
            cfg.threshold
        );
        Ok(0)
    } else {
        eprintln!("Coverage gate FAILED: threshold is {:.1}%", cfg.threshold);
        Ok(1)
    }
}

fn parse_cli_args(args: &[String]) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let mut repo = PathBuf::from(".");
    let mut config = PathBuf::from("config/coverage.toml");
    let mut report: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--repo" if i + 1 < args.len() => {
                repo = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--config" if i + 1 < args.len() => {
                config = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--report" if i + 1 < args.len() => {
                report = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            other => return Err(format!("unknown or incomplete argument: {other}")),
        }
    }
    let report = report.ok_or_else(|| "missing required --report <path>".to_string())?;
    Ok((repo, config, report))
}

pub fn run_main_args(args: &[String]) -> i32 {
    match parse_cli_args(args).and_then(|(repo, cfg, report)| run_gate(&repo, &cfg, &report)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("coverage-gate error: {e}");
            2
        }
    }
}

#[cfg(not(test))]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    std::process::exit(run_main_args(&args));
}

#[cfg(test)]
#[path = "coverage-gate/test.rs"]
mod test;
