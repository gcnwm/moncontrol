//! Command parser and renderer shared by the binary and the daemon integration suite.
mod args;
mod commands;
mod output;
pub use commands::{execute_auto, execute_with_endpoint, hex_upper};
pub use output::CommandOutcome;
