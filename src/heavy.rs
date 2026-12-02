//! A separate concurrency limit for heavy commands (end-to-end suites, release builds).
//!
//! Agents run `[runner] max_parallel` at a time, but several of them reaching a heavy command at
//! once (a full e2e suite, a release build) overloads the machine and makes timing-sensitive tests
//! time out. A command is heavy when its entry carries the `heavy` flag
//! (`{ command = "...", heavy = true }`) or matches a `[runner] heavy_commands` pattern; at most
//! `[runner] max_parallel_heavy` heavy commands (and base checks) run at once, the rest queue for
//! a slot. A "quiet" run waits until nothing else holds a slot and keeps the others out while it
//! runs (bounded), so a failure that looks like a timeout can be told from a broken branch.

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Default `[runner].heavy_commands`: substrings (or `*`/`?` globs) of the command line.
pub const DEFAULT_HEAVY_COMMANDS: &[&str] = &[
    "cargo test",
    "--release",
    "test:e2e",
    "e2e",
    "playwright",
    "tauri build",
];

/// Default `[runner].max_parallel_heavy`.
pub const DEFAULT_MAX_PARALLEL_HEAVY: usize = 2;

/// Default `[runner].quiet_wait_secs`.
pub const DEFAULT_QUIET_WAIT_SECS: u64 = 900;

struct Inner {
    /// 0 = no limit.
    limit: usize,
    /// `None` = [`DEFAULT_HEAVY_COMMANDS`].
    patterns: Option<Vec<String>>,
    quiet_wait: Duration,
    running: usize,
    /// A quiet run holds the gate: nothing else starts until it ends.
    exclusive_held: bool,
    /// Quiet runs waiting for the gate to empty: normal runs queue behind them.
    exclusive_waiting: usize,
    /// (subject, command) pairs whose next run must be quiet.
    quiet_requests: Vec<(String, String)>,
}

/// The heavy-command gate. The run uses the process-wide [`global`] one.
pub struct HeavyGate {
    inner: Mutex<Inner>,
    cv: Condvar,
}

/// Holds a heavy slot until dropped.
pub struct Permit<'a> {
    gate: &'a HeavyGate,
    exclusive: bool,
    /// True when the run really was quiet (nothing else held a slot).
    pub quiet: bool,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut g = self.gate.lock();
        g.running = g.running.saturating_sub(1);
        if self.exclusive {
            g.exclusive_held = false;
        }
        drop(g);
        self.gate.cv.notify_all();
    }
}

impl Default for HeavyGate {
    fn default() -> Self {
        Self::new()
    }
}

const POLL: Duration = Duration::from_millis(200);

impl HeavyGate {
    pub const fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                limit: DEFAULT_MAX_PARALLEL_HEAVY,
                patterns: None,
                quiet_wait: Duration::from_secs(DEFAULT_QUIET_WAIT_SECS),
                running: 0,
                exclusive_held: false,
                exclusive_waiting: 0,
                quiet_requests: Vec::new(),
            }),
            cv: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Apply `[runner]` settings (`limit` 0 = no limit; `patterns` empty = the defaults).
    pub fn configure(&self, limit: usize, patterns: &[String], quiet_wait: Duration) {
        let mut g = self.lock();
        g.limit = limit;
        g.patterns = if patterns.is_empty() {
            None
        } else {
            Some(patterns.to_vec())
        };
        g.quiet_wait = quiet_wait;
        drop(g);
        self.cv.notify_all();
    }

    /// Whether a configured command entry is heavy: flagged, or matching a pattern.
    pub fn is_heavy(&self, entry: &str) -> bool {
        if crate::cmdspec::is_flagged_heavy(entry) {
            return true;
        }
        let command = crate::cmdspec::command_of(entry).to_lowercase();
        let g = self.lock();
        let matches = |p: &str| pattern_matches(p, &command);
        match &g.patterns {
            Some(list) => list.iter().any(|p| matches(p)),
            None => DEFAULT_HEAVY_COMMANDS.iter().any(|p| matches(p)),
        }
    }

    /// Heavy slots in use right now.
    pub fn running(&self) -> usize {
        self.lock().running
    }

    /// The next run of `command` for `subject` must be quiet (see [`HeavyGate::acquire_quiet`]).
    pub fn request_quiet(&self, subject: &str, command: &str) {
        let key = (subject.to_string(), command.trim().to_string());
        let mut g = self.lock();
        if !g.quiet_requests.contains(&key) {
            g.quiet_requests.push(key);
        }
    }

    /// Whether a quiet run was requested for it (consumed).
    pub fn take_quiet(&self, subject: &str, command: &str) -> bool {
        let key = (subject.to_string(), command.trim().to_string());
        let mut g = self.lock();
        let before = g.quiet_requests.len();
        g.quiet_requests.retain(|k| *k != key);
        g.quiet_requests.len() != before
    }

    /// Wait for a heavy slot. `on_wait` is called once, before the first wait, when the caller
    /// has to queue. `None` when `stop` turned true while waiting.
    pub fn acquire(
        &self,
        stop: &dyn Fn() -> bool,
        on_wait: &mut dyn FnMut(),
    ) -> Option<Permit<'_>> {
        let mut g = self.lock();
        let mut announced = false;
        loop {
            let full = g.limit > 0 && g.running >= g.limit;
            if !full && !g.exclusive_held && g.exclusive_waiting == 0 {
                g.running += 1;
                return Some(Permit {
                    gate: self,
                    exclusive: false,
                    quiet: false,
                });
            }
            if stop() {
                return None;
            }
            if !announced {
                announced = true;
                drop(g);
                on_wait();
                g = self.lock();
                continue;
            }
            g = self
                .cv
                .wait_timeout(g, POLL)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// Wait (at most the configured quiet wait) until nothing else holds a slot, and keep
    /// everything else out until the permit is dropped. When the wait runs out the permit is a
    /// normal one and `quiet` is false. `None` when `stop` turned true while waiting.
    pub fn acquire_quiet(
        &self,
        stop: &dyn Fn() -> bool,
        on_wait: &mut dyn FnMut(),
    ) -> Option<Permit<'_>> {
        let mut g = self.lock();
        let deadline = Instant::now() + g.quiet_wait;
        g.exclusive_waiting += 1;
        let mut announced = false;
        loop {
            if g.running == 0 && !g.exclusive_held {
                g.exclusive_waiting -= 1;
                g.running += 1;
                g.exclusive_held = true;
                return Some(Permit {
                    gate: self,
                    exclusive: true,
                    quiet: true,
                });
            }
            if stop() {
                g.exclusive_waiting -= 1;
                drop(g);
                self.cv.notify_all();
                return None;
            }
            if Instant::now() >= deadline {
                g.exclusive_waiting -= 1;
                drop(g);
                self.cv.notify_all();
                return self.acquire(stop, on_wait);
            }
            if !announced {
                announced = true;
                drop(g);
                on_wait();
                g = self.lock();
                continue;
            }
            g = self
                .cv
                .wait_timeout(g, POLL)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

/// A pattern with `*` or `?` is a glob over the whole command line; one without is a substring.
/// Case-insensitive (`command` is already lower case).
pub fn pattern_matches(pattern: &str, command: &str) -> bool {
    let p = pattern.trim().to_lowercase();
    if p.is_empty() {
        return false;
    }
    if !p.contains(['*', '?']) {
        return command.contains(&p);
    }
    let p: Vec<char> = p.chars().collect();
    let c: Vec<char> = command.chars().collect();
    let (mut pi, mut ci, mut star, mut mark) = (0, 0, None, 0);
    while ci < c.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == c[ci]) {
            pi += 1;
            ci += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ci;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ci = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

static GLOBAL: HeavyGate = HeavyGate::new();

/// The process-wide gate the runner uses.
pub fn global() -> &'static HeavyGate {
    &GLOBAL
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn heavy_by_default_patterns_globs_and_flag() {
        let g = HeavyGate::new();
        assert!(g.is_heavy("npm run test:e2e"));
        assert!(g.is_heavy("cargo build --release"));
        assert!(g.is_heavy("[timeout 900s] cargo test --workspace"));
        assert!(!g.is_heavy("npx tsc --noEmit"));
        assert!(g.is_heavy(&crate::cmdspec::encode_with("make lint", None, true)));
        g.configure(2, &["make *-slow".to_string()], Duration::from_secs(1));
        assert!(g.is_heavy("make all-slow"));
        assert!(!g.is_heavy("npm run test:e2e"));
    }

    #[test]
    fn heavy_commands_never_exceed_the_limit_and_the_rest_queue() {
        let gate = Arc::new(HeavyGate::new());
        gate.configure(2, &[], Duration::from_secs(5));
        let live = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let waited = Arc::new(AtomicUsize::new(0));
        let handles: Vec<_> = (0..6)
            .map(|_| {
                let (gate, live, peak, waited) =
                    (gate.clone(), live.clone(), peak.clone(), waited.clone());
                std::thread::spawn(move || {
                    let permit = gate
                        .acquire(&|| false, &mut || {
                            waited.fetch_add(1, Ordering::SeqCst);
                        })
                        .unwrap();
                    let now = live.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(30));
                    live.fetch_sub(1, Ordering::SeqCst);
                    drop(permit);
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(peak.load(Ordering::SeqCst), 2, "never more than the limit");
        assert!(waited.load(Ordering::SeqCst) >= 1, "some had to queue");
        assert_eq!(gate.running(), 0);
    }

    #[test]
    fn a_zero_limit_means_no_limit() {
        let gate = HeavyGate::new();
        gate.configure(0, &[], Duration::from_secs(1));
        let a = gate
            .acquire(&|| false, &mut || panic!("no queueing"))
            .unwrap();
        let b = gate
            .acquire(&|| false, &mut || panic!("no queueing"))
            .unwrap();
        let c = gate
            .acquire(&|| false, &mut || panic!("no queueing"))
            .unwrap();
        assert_eq!(gate.running(), 3);
        drop((a, b, c));
        assert_eq!(gate.running(), 0);
    }

    #[test]
    fn a_quiet_run_waits_for_the_others_and_keeps_them_out() {
        let gate = Arc::new(HeavyGate::new());
        gate.configure(4, &[], Duration::from_secs(5));
        let other = gate.acquire(&|| false, &mut || {}).unwrap();
        let g2 = gate.clone();
        let quiet = std::thread::spawn(move || {
            let p = g2.acquire_quiet(&|| false, &mut || {}).unwrap();
            assert!(p.quiet);
            assert_eq!(g2.running(), 1, "alone while it runs");
            std::thread::sleep(Duration::from_millis(30));
        });
        std::thread::sleep(Duration::from_millis(50));
        drop(other);
        quiet.join().unwrap();
        assert_eq!(gate.running(), 0);
    }

    #[test]
    fn a_quiet_wait_that_runs_out_falls_back_to_a_normal_slot() {
        let gate = HeavyGate::new();
        gate.configure(4, &[], Duration::from_millis(50));
        let _busy = gate.acquire(&|| false, &mut || {}).unwrap();
        let p = gate.acquire_quiet(&|| false, &mut || {}).unwrap();
        assert!(!p.quiet);
    }

    #[test]
    fn stopping_ends_the_wait() {
        let gate = HeavyGate::new();
        gate.configure(1, &[], Duration::from_secs(5));
        let _busy = gate.acquire(&|| false, &mut || {}).unwrap();
        assert!(gate.acquire(&|| true, &mut || {}).is_none());
        assert!(gate.acquire_quiet(&|| true, &mut || {}).is_none());
    }

    #[test]
    fn quiet_requests_are_consumed_once() {
        let g = HeavyGate::new();
        g.request_quiet("T1", "npm run test:e2e");
        assert!(g.take_quiet("T1", " npm run test:e2e "));
        assert!(!g.take_quiet("T1", "npm run test:e2e"));
    }
}
