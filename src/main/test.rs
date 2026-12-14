use super::run_entrypoint;

#[test]
fn main_entrypoint_delegates_to_cli() {
    // Under `cargo test`, argv contains the test harness binary path (no subcommand),
    // so clap returns INVALID_INPUT (2) cleanly without touching Chrome.
    let code = run_entrypoint();
    assert_eq!(code, gchat::cli::exit_code::INVALID_INPUT);
}
