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

fn main() -> ExitCode {
    #[cfg(unix)]
    signals::install();

    let cwd = match std::env::current_dir() {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("error: failed to determine current directory: {err}");
            return ExitCode::FAILURE;
        }
    };

    let result = prism_core::cli::run_cli(std::env::args().skip(1), &cwd);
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
