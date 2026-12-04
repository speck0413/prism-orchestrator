use std::process::ExitCode;

/// Exit status after SIGINT/SIGTERM (128 + SIGINT, the shell convention for an interrupted command).
const INTERRUPTED_EXIT_CODE: u8 = 130;

#[cfg(unix)]
mod signals {
    use super::INTERRUPTED_EXIT_CODE;
    use std::time::Duration;

    /// Async-signal-safe handler: the first signal only sets the shutdown flag (an atomic store);
    /// a second one exits at once.
    extern "C" fn on_terminate(_signal: libc::c_int) {
        if prism_core::shutdown_requested() {
            // SAFETY: `_exit` is async-signal-safe.
            unsafe { libc::_exit(INTERRUPTED_EXIT_CODE as libc::c_int) };
        }
        prism_core::request_shutdown();
    }

    /// Install SIGINT/SIGTERM handlers. Agent CLIs run in their own process groups, so without
    /// this a Ctrl-C on `prism run` would kill PRISM and leave the agents running.
    pub fn install() {
        let handler = on_terminate as extern "C" fn(libc::c_int) as libc::sighandler_t;
        // SAFETY: installs a handler that only touches an atomic or calls `_exit`.
        unsafe {
            libc::signal(libc::SIGINT, handler);
            libc::signal(libc::SIGTERM, handler);
        }
        std::thread::spawn(|| loop {
            if prism_core::shutdown_requested() {
                eprintln!("prism: interrupted; terminating child agent processes...");
                let killed = prism_core::terminate_all_children();
                eprintln!("prism: terminated {killed} child process group(s).");
                // Give the run a moment to persist a clean paused state and release its lock;
                // `main` exits by itself as soon as it does.
                std::thread::sleep(Duration::from_secs(5));
                prism_core::terminate_all_children();
                std::process::exit(INTERRUPTED_EXIT_CODE as i32);
            }
            std::thread::sleep(Duration::from_millis(50));
        });
    }
}

/// Windows: Ctrl-C / Ctrl-Break / console close via `SetConsoleCtrlHandler` (declared directly,
/// no extra crate). Children are not in separate process groups here; they are killed as process
/// trees with `taskkill` by `terminate_all_children` (best-effort).
#[cfg(windows)]
mod signals {
    use super::INTERRUPTED_EXIT_CODE;
    use std::time::Duration;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(
            handler: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }

    unsafe extern "system" fn on_ctrl(_event: u32) -> i32 {
        if prism_core::shutdown_requested() {
            std::process::exit(INTERRUPTED_EXIT_CODE as i32);
        }
        prism_core::request_shutdown();
        1 // handled: do not run the default handler (which would end the process at once)
    }

    pub fn install() {
        // SAFETY: registers a handler that only stores an atomic or exits.
        unsafe {
            SetConsoleCtrlHandler(Some(on_ctrl), 1);
        }
        std::thread::spawn(|| loop {
            if prism_core::shutdown_requested() {
                eprintln!("prism: interrupted; terminating child agent processes...");
                let killed = prism_core::terminate_all_children();
                eprintln!("prism: terminated {killed} child process(es).");
                std::thread::sleep(Duration::from_secs(5));
                prism_core::terminate_all_children();
                std::process::exit(INTERRUPTED_EXIT_CODE as i32);
            }
            std::thread::sleep(Duration::from_millis(50));
        });
    }
}

fn main() -> ExitCode {
    #[cfg(any(unix, windows))]
    signals::install();

    let cwd = match std::env::current_dir() {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("error: failed to determine current directory: {err}");
            return ExitCode::FAILURE;
        }
    };

    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [cmd, lib, message] = args.as_slice() {
        if cmd == "pack-host" {
            // Hidden: hosts one call of a native pack, then exits (see `packs`).
            return ExitCode::from(
                prism_core::packs::host_main(std::path::Path::new(lib), message) as u8,
            );
        }
    }
    if let [pack, run, rest @ ..] = args.as_slice() {
        if pack == "pack" && run == "run" {
            // `prism pack run <pack> <tool> [args...]`: the tool's own stdout, stderr and exit code.
            let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
            let outcome = prism_core::pack_cli::run_tool(&rest, &cwd);
            print!("{}", outcome.stdout);
            eprint!("{}", outcome.stderr);
            return ExitCode::from(outcome.code.clamp(0, 255) as u8);
        }
    }
    if matches!(args.first().map(String::as_str), Some("nav" | "context")) {
        // `prism nav` and `prism context` have their own exit codes: 0 found, 1 nothing found,
        // 2 usage or refused, 3 needs a provider.
        let rest: Vec<&str> = args[1..].iter().map(String::as_str).collect();
        let outcome = if args[0] == "nav" {
            prism_core::nav::cli(&rest, &cwd)
        } else {
            prism_core::nav::context::run(&rest, &cwd)
        };
        print!("{}", outcome.text);
        return ExitCode::from(outcome.code as u8);
    }
    let result = prism_core::cli::run_cli(args, &cwd);
    if prism_core::shutdown_requested() {
        eprintln!(
            "prism: stopped by signal; run state was saved and can be resumed with `prism run`."
        );
        return ExitCode::from(INTERRUPTED_EXIT_CODE);
    }
    match result {
        Ok(output) => {
            print!("{output}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
