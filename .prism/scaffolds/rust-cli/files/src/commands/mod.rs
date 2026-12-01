//! The command table: the one place a command is registered.

use std::io::Write;

pub mod version;

/// One command: its name, a one-line summary and its entry function (returns the exit code).
pub struct Command {
    pub name: &'static str,
    pub summary: &'static str,
    pub run: fn(&[String], &mut dyn Write) -> i32,
}

/// Every command, in the order the usage text lists them.
pub fn table() -> Vec<Command> {
    vec![version::COMMAND]
}
