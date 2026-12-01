use super::Command;
use std::io::Write;

pub const COMMAND: Command = Command {
    name: "version",
    summary: "Print the version",
    run,
};

fn run(_args: &[String], out: &mut dyn Write) -> i32 {
    let _ = writeln!(
        out,
        "{} {}",
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION")
    );
    0
}
