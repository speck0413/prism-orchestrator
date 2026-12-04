//! In-process git reads, the initial commit and the bundled HTTP client: they must agree with the
//! `git` command line where they replace it, and must start no child process. This binary holds
//! no test that spawns anything, so the process counter is exact.

use prism_core::gitread;
use prism_core::http::{request, HttpOptions};
use prism_core::process_util::spawned_process_count;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

fn temp_dir(name: &str) -> PathBuf {
    let dir = tempdir::registered(format!("prism-inproc-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A repository with a commit, a tracked change, a staged file and untracked files.
fn sample_repo(name: &str) -> PathBuf {
    let dir = temp_dir(name);
    gitread::init_repo(&dir).unwrap();
    gitread::ensure_identity(&dir).unwrap();
    write(&dir, ".gitignore", "target/\n*.log\n");
    write(
        &dir,
        "src/main.rs",
        "fn main() {\n    println!(\"v1\");\n}\n",
    );
    write(&dir, "target/out.bin", "ignored");
    write(&dir, "debug.log", "ignored");
    write(&dir, "notes/a.txt", "a\n");
    gitread::commit_all(&dir, "chore: first").unwrap();
    write(
        &dir,
        "src/main.rs",
        "fn main() {\n    println!(\"v2\");\n}\n",
    );
    write(&dir, "staged.txt", "s\n");
    write(&dir, "fresh/one.txt", "1\n");
    write(&dir, "fresh/two.txt", "2\n");
    let repo = git2::Repository::open(&dir).unwrap();
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("staged.txt")).unwrap();
    index.write().unwrap();
    dir
}

#[test]
fn git_reads_and_commit_are_in_process() {
    let before = spawned_process_count();
    let dir = sample_repo("reads");

    // The initial commit respected .gitignore.
    let tracked: Vec<String> = git2::Repository::open(&dir)
        .unwrap()
        .head()
        .unwrap()
        .peel_to_tree()
        .unwrap()
        .iter()
        .map(|e| e.name().unwrap().to_string())
        .collect();
    assert!(tracked.contains(&".gitignore".to_string()), "{tracked:?}");
    assert!(!tracked.contains(&"target".to_string()), "{tracked:?}");
    assert!(!tracked.contains(&"debug.log".to_string()), "{tracked:?}");

    assert!(gitread::is_repo(&dir));
    assert!(!matches!(
        gitread::current_branch(&dir).as_deref(),
        Ok("HEAD")
    ));
    assert_eq!(gitread::head_sha(&dir, false).unwrap().len(), 40);
    assert!(gitread::head_sha(&dir, true).unwrap().len() >= 7);
    assert_eq!(
        gitread::log_subjects(&dir, 5).unwrap(),
        vec!["chore: first".to_string()]
    );
    assert!(gitread::is_ignored(&dir, "debug.log"));
    assert!(!gitread::is_ignored(&dir, "src/main.rs"));
    assert!(gitread::ref_exists(&dir, "HEAD"));
    assert!(!gitread::ref_exists(&dir, "MERGE_HEAD"));
    assert_eq!(
        gitread::common_dir(&dir.join("src"))
            .unwrap()
            .file_name()
            .unwrap(),
        ".git"
    );
    let patch = gitread::diff_workdir_patch(&dir).unwrap();
    assert!(
        patch.contains("diff --git a/src/main.rs b/src/main.rs"),
        "{patch}"
    );
    assert!(patch.contains("-    println!(\"v1\");"), "{patch}");
    assert!(patch.contains("+    println!(\"v2\");"), "{patch}");

    assert_eq!(
        spawned_process_count(),
        before,
        "in-process git must not start a child process"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn status_and_diff_match_the_git_command_line() {
    let dir = sample_repo("parity");
    let cli = |args: &[&str]| -> Option<String> {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(&dir)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let Some(cli_status) = cli(&["status", "--porcelain"]) else {
        eprintln!("git is not installed: skipping the parity check");
        return;
    };
    let ours: Vec<String> = gitread::status_entries(&dir, false)
        .unwrap()
        .iter()
        .map(|e| e.porcelain_line())
        .collect();
    let theirs: Vec<String> = cli_status.lines().map(str::to_string).collect();
    assert_eq!(ours, theirs, "status --porcelain differs");

    let ours_all: Vec<String> = gitread::status_entries(&dir, true)
        .unwrap()
        .iter()
        .map(|e| e.porcelain_line())
        .collect();
    let theirs_all: Vec<String> = cli(&["status", "--porcelain", "--untracked-files=all"])
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(ours_all, theirs_all, "status --untracked-files=all differs");

    // The diff parses to the same lines: compare the +/-/context lines (headers differ in the
    // abbreviated blob ids only).
    let body = |text: &str| -> Vec<String> {
        text.lines()
            .filter(|l| !l.starts_with("index "))
            .map(str::to_string)
            .collect()
    };
    assert_eq!(
        body(&gitread::diff_workdir_patch(&dir).unwrap()),
        body(&cli(&["diff"]).unwrap()),
        "git diff differs"
    );
    assert_eq!(
        gitread::head_sha(&dir, false).unwrap(),
        cli(&["rev-parse", "HEAD"]).unwrap().trim()
    );

    // A staged rename reads as `R  old -> new`.
    cli(&["add", "-A"]).unwrap();
    cli(&["mv", "notes/a.txt", "notes/b.txt"]).unwrap();
    let ours: Vec<String> = gitread::status_entries(&dir, false)
        .unwrap()
        .iter()
        .map(|e| e.porcelain_line())
        .collect();
    let theirs: Vec<String> = cli(&["status", "--porcelain"])
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(ours, theirs, "rename status differs");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tags_come_newest_first() {
    let dir = sample_repo("tags");
    let repo = git2::Repository::open(&dir).unwrap();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.tag_lightweight("prism-stable-v0.1.0", head.as_object(), false)
        .unwrap();
    let sig =
        git2::Signature::new("t", "t@e", &git2::Time::new(head.time().seconds() + 100, 0)).unwrap();
    repo.tag("prism-stable-v0.2.0", head.as_object(), &sig, "m", false)
        .unwrap();
    repo.tag_lightweight("other-1", head.as_object(), false)
        .unwrap();
    assert_eq!(
        gitread::tags_newest_first(&dir, "prism-stable-*").unwrap(),
        vec!["prism-stable-v0.2.0", "prism-stable-v0.1.0"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// One-shot server: answers the first request with `reply`, hands back the raw request.
fn serve_once(reply: &'static str) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1/models", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut seen = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = stream.read(&mut buf).unwrap();
            seen.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&seen).to_string();
            if let Some(split) = text.find("\r\n\r\n") {
                let length = text
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                if seen.len() >= split + 4 + length {
                    break;
                }
            }
            if n == 0 {
                break;
            }
        }
        stream.write_all(reply.as_bytes()).unwrap();
        String::from_utf8_lossy(&seen).to_string()
    });
    (url, handle)
}

#[test]
fn http_client_sends_headers_and_returns_any_status_without_a_child_process() {
    let before = spawned_process_count();
    let opts = HttpOptions {
        connect_timeout_secs: 3,
        max_time_secs: 5,
        bearer_token: Some("  sekret  "),
        ..Default::default()
    };
    let (url, server) = serve_once("HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n{\"ok\":true}\n");
    let reply = request(&url, None, &opts).unwrap();
    assert_eq!((reply.status, reply.body.trim()), (200, "{\"ok\":true}"));
    let seen = server.join().unwrap().to_ascii_lowercase();
    assert!(seen.starts_with("get /v1/models"), "{seen}");
    assert!(seen.contains("authorization: bearer sekret"), "{seen}");

    let (url, server) = serve_once("HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\n\r\nnope");
    let reply = request(&url, Some("{\"a\":1}"), &opts).unwrap();
    assert_eq!((reply.status, reply.body.as_str()), (404, "nope"));
    let seen = server.join().unwrap().to_ascii_lowercase();
    assert!(seen.starts_with("post /v1/models"), "{seen}");
    assert!(seen.contains("content-type: application/json"), "{seen}");
    assert!(seen.ends_with("{\"a\":1}"), "{seen}");

    // A redirect is not followed unless asked (curl without -L).
    let (url, server) = serve_once(
        "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/x\r\nContent-Length: 0\r\n\r\n",
    );
    assert_eq!(request(&url, None, &opts).unwrap().status, 302);
    server.join().unwrap();

    // Nothing listening: a transport error, not a status.
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let dead = format!("http://{}/", closed.local_addr().unwrap());
    drop(closed);
    assert!(request(&dead, None, &opts).is_err());

    assert_eq!(spawned_process_count(), before);
}

#[path = "support/tempdir.rs"]
mod tempdir;
