//! `{{project_slug}}`: argument dispatch. Commands live in `commands/`.

pub mod commands;

use std::io::Write;

/// Run the program with `args` (without the program name); returns the exit code.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let table = commands::table();
    let Some(name) = args.first() else {
        let _ = write_usage(&table, out);
        return 0;
    };
    if name == "--help" || name == "-h" || name == "help" {
        let _ = write_usage(&table, out);
        return 0;
    }
    match table.iter().find(|c| c.name == name) {
        Some(command) => (command.run)(&args[1..], out),
        None => {
            let _ = writeln!(err, "unknown command `{name}`");
            let _ = write_usage(&table, err);
            2
        }
    }
}

fn write_usage(table: &[commands::Command], out: &mut dyn Write) -> std::io::Result<()> {
    writeln!(out, "Usage: {{project_slug}} <command>")?;
    for command in table {
        writeln!(out, "  {:<12} {}", command.name, command.summary)?;
    }
    Ok(())
}
