pub fn run_entrypoint() -> i32 {
    gchat::cli::run_from_env()
}

#[cfg(not(test))]
fn main() {
    std::process::exit(run_entrypoint());
}

#[cfg(test)]
#[path = "main/test.rs"]
mod test;
