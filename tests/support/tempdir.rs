//! Temp directories for tests that always clean up after themselves.
//!
//! Shared by every test crate through `#[path = ".../tests/support/tempdir.rs"]` (including the
//! unit tests inside `src/`), so the behaviour is identical everywhere. Two layers:
//!
//! * [`TempDir`] is an RAII guard: the directory is deleted when the value drops, including while
//!   a test unwinds from a panic. Use it for anything big (the 30,000-file fixtures).
//! * [`make`] / [`make_named`] return a plain `PathBuf` so the many existing helpers keep their
//!   signatures, and register the directory for removal when the test process exits. The test
//!   harness reports a panicking test and then exits normally, so those directories go too.
//!   (The exit hook is `atexit`, installed on unix; elsewhere only the RAII guard cleans up.)
#![allow(dead_code)]

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once};

static NEXT: AtomicU64 = AtomicU64::new(0);
static AT_EXIT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn unique(prefix: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("prism-{prefix}-{}-{nanos}-{n}", std::process::id()))
}

/// A directory that is removed when dropped (also on panic).
#[derive(Debug)]
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(prefix: &str) -> Self {
        let dir = unique(prefix);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Deref for TempDir {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
extern "C" {
    fn atexit(callback: extern "C" fn()) -> i32;
}

#[cfg(unix)]
extern "C" fn remove_registered() {
    let dirs = match AT_EXIT.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    for dir in dirs.iter() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Remove `path` (a file or directory) when this test process exits.
pub fn remove_at_exit(path: &Path) {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        #[cfg(unix)]
        // SAFETY: registers a plain `extern "C"` function that never panics or unwinds.
        unsafe {
            atexit(remove_registered);
        }
    });
    let mut dirs = match AT_EXIT.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    dirs.push(path.to_path_buf());
}

/// `temp_dir().join(name)`, scheduled for removal when this process exits. It does not create the
/// path: it is a drop-in for `std::env::temp_dir().join(name)` in a test's own helper.
pub fn registered(name: impl AsRef<Path>) -> PathBuf {
    let dir = std::env::temp_dir().join(name);
    remove_at_exit(&dir);
    dir
}

/// The next number of a process-wide counter. Tests run as parallel threads of one process, so a
/// name built from the pid and the clock alone can repeat; adding this keeps it unique.
pub fn seq() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A fresh, unique directory `prism-<prefix>-<pid>-<nanos>-<n>` removed at process exit.
pub fn make(prefix: &str) -> PathBuf {
    let dir = unique(prefix);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    remove_at_exit(&dir);
    dir
}

/// A process-wide directory with an exact name (`prism-<name>-<pid>`), created if missing and
/// removed at process exit. For shared per-process state such as the pricing cache.
pub fn make_named(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("prism-{name}-{}", std::process::id()));
    if std::fs::create_dir_all(&dir).is_ok() {
        remove_at_exit(&dir);
    }
    dir
}
