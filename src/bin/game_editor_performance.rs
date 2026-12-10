#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, test))]
#[allow(dead_code)]
#[path = "../performance.rs"]
mod performance;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    if performance::run_helper().is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Game Editor's post-exit graphics helper is available on Windows.");
}
