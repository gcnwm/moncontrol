//! `moncontrol` — safe command-line control for supported MSI monitors.

mod args;
mod backend;
mod commands;
mod output;
#[cfg(test)]
mod tests;

use backend::HidBackend;
use commands::execute;
use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let outcome = execute(&args, &HidBackend);
    if !outcome.stdout.is_empty() {
        print!("{}", outcome.stdout);
    }
    if !outcome.stderr.is_empty() {
        eprint!("{}", outcome.stderr);
    }
    ExitCode::from(outcome.code)
}
