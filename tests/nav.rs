//! `prism nav` on a fixture repository with C, Python, Rust, TypeScript and C# files: every verb,
//! the caps, the log, the fallbacks (no ctags, no ripgrep), the incremental index and the
//! provider hook with a stub provider. Nothing here needs ctags, ripgrep or a network.

use prism_core::nav::tools::Tools;
use prism_core::nav::{run_with, Outcome};
use std::path::{Path, PathBuf};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = tempdir::registered(format!(
        "prism-nav-{tag}-{}-{nanos}-{}",
        std::process::id(),
        tempdir::seq()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn git(root: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=Fixture", "-c", "user.email=f@example.com"])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn fixture() -> PathBuf {
    let root = temp_dir("repo");
    git(&root, &["init", "-q"]);
    write(&root, "c/net.h", "#ifndef NET_H\n#define NET_H\n#define MAX_CONN 8\nstruct conn {\n    int fd;\n};\nint open_conn(int fd);\n#endif\n");
    write(&root, "c/net.c", "#include <stdio.h>\n#include \"net.h\"\n\nstatic int send_all(struct conn *c, const char *buf)\n{\n    printf(\"%s\", buf);\n    return open_conn(c->fd);\n}\n\nint open_conn(int fd)\n{\n    return fd + MAX_CONN;\n}\n\nint run_server(void)\n{\n    struct conn c = { 1 };\n    send_all(&c, \"hi\");\n    return open_conn(2);\n}\n");
    write(&root, "py/app.py", "import os, sys\nfrom pkg.util import helper\n\n\nclass Server:\n    def start(self):\n        return helper(1)\n\n    def stop(self):\n        self.start()\n\n\ndef main():\n    Server().start()\n");
    write(&root, "rs/lib.rs", "use std::fs::File;\nmod util;\n\npub struct Parser;\n\npub fn parse(text: &str) -> usize {\n    helper(text)\n}\n\nfn helper(text: &str) -> usize {\n    text.len()\n}\n");
    write(&root, "ts/api.ts", "import { clamp } from './util';\nimport fs from 'fs';\n\nexport interface Options { retries: number }\n\nexport function fetchData(url: string, opts: Options) {\n  return clamp(opts.retries);\n}\n");
    write(
        &root,
        "ts/util.ts",
        "export function clamp(n: number) {\n  return n;\n}\n",
    );
    write(&root, "cs/Greeter.cs", "using System;\nusing System.Linq;\n\nnamespace Demo\n{\n    public class Greeter\n    {\n        public string Hello(string who)\n        {\n            return who;\n        }\n    }\n}\n");
    // A file with many functions, for the caps.
    let mut many = String::new();
    for i in 0..400 {
        many.push_str(&format!(
            "int gen_fn_{i:03}(int a)\n{{\n    return a + {i};\n}}\n"
        ));
    }
    write(&root, "c/many.c", &many);
    // A file that uses one name a lot, for the per-file cap of `refs`.
    let mut uses = String::new();
    for _ in 0..20 {
        uses.push_str("x = open_conn(3);\n");
    }
    write(&root, "c/uses.c", &uses);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "fixture"]);
    root
}

/// Neither ripgrep nor ctags: the built-in scanner and `git grep`.
fn bare() -> Tools {
    Tools::default()
}

fn nav(root: &Path, ws: &Path, args: &[&str], tools: Tools) -> Outcome {
    std::env::set_var("PRISM_TICKET_ID", "T-NAV");
    std::env::set_var("PRISM_STATE_ID", "implement");
    let mut all: Vec<&str> = args.to_vec();
    let ws_text = ws.to_string_lossy().into_owned();
    all.extend(["--workspace", &ws_text]);
    run_with(&all, root, tools)
}

fn first_line(o: &Outcome) -> &str {
    o.text.lines().next().unwrap_or("")
}

#[test]
fn def_and_symbol_find_definitions_in_every_language_with_the_built_in_scanner() {
    let (root, ws) = (fixture(), temp_dir("ws"));
    for (name, expect) in [
        ("open_conn", "c/net.c:10  fn  int open_conn(int fd)"),
        ("MAX_CONN", "c/net.h:3  macro  #define MAX_CONN 8"),
        ("conn", "c/net.h:4  type  struct conn {"),
        ("Server", "py/app.py:5  type  class Server:"),
        ("start", "py/app.py:6  fn  def start(self):"),
        (
            "parse",
            "rs/lib.rs:6  fn  pub fn parse(text: &str) -> usize {",
        ),
        ("Parser", "rs/lib.rs:4  type  pub struct Parser;"),
        (
            "fetchData",
            "ts/api.ts:6  fn  export function fetchData(url: string, opts: Options) {",
        ),
        (
            "Options",
            "ts/api.ts:4  type  export interface Options { retries: number }",
        ),
        (
            "Hello",
            "cs/Greeter.cs:8  fn  public string Hello(string who)",
        ),
        ("Greeter", "cs/Greeter.cs:6  type  public class Greeter"),
    ] {
        for verb in ["def", "symbol"] {
            let o = nav(&root, &ws, &[verb, name], bare());
            assert_eq!(o.code, 0, "{verb} {name}: {}", o.text);
            assert!(
                first_line(&o)
                    .starts_with("source: built-in scanner (universal-ctags is not installed)"),
                "{}",
                o.text
            );
            assert!(o.text.contains(expect), "{verb} {name}: {}", o.text);
        }
    }
    let nothing = nav(&root, &ws, &["def", "no_such_thing"], bare());
    assert_eq!(nothing.code, 1);
    assert!(nothing
        .text
        .contains("No definition of `no_such_thing` found."));
}

#[test]
fn refs_group_by_file_use_git_grep_without_ripgrep_and_cap_each_file() {
    let (root, ws) = (fixture(), temp_dir("ws"));
    let o = nav(&root, &ws, &["refs", "open_conn"], bare());
    assert_eq!(o.code, 0, "{}", o.text);
    assert!(
        first_line(&o)
            .starts_with("source: git grep (ripgrep is not installed), whole word `open_conn`"),
        "{}",
        o.text
    );
    assert!(o.text.contains("c/net.c:7  ref  return open_conn(c->fd);"));
    assert!(o.text.contains("c/uses.c:1  ref  x = open_conn(3);"));
    assert!(
        o.text.contains("c/uses.c  +14 more in this file"),
        "{}",
        o.text
    );
    let files: Vec<&str> = o
        .text
        .lines()
        .filter(|l| l.contains("  ref  "))
        .map(|l| l.split(':').next().unwrap())
        .collect();
    let mut sorted = files.clone();
    sorted.sort();
    assert_eq!(files, sorted, "grouped and sorted by file");
    // --path narrows.
    let only = nav(
        &root,
        &ws,
        &["refs", "open_conn", "--path", "c/uses.c"],
        bare(),
    );
    assert!(!only.text.contains("c/net.c"));
}

#[test]
fn callers_and_callees_are_labelled_approximate() {
    let (root, ws) = (fixture(), temp_dir("ws"));
    let callers = nav(&root, &ws, &["callers", "open_conn"], bare());
    assert_eq!(callers.code, 0, "{}", callers.text);
    assert!(
        first_line(&callers).contains("approximate"),
        "{}",
        callers.text
    );
    assert!(
        callers
            .text
            .contains("c/net.c:7  call  in send_all: return open_conn(c->fd);"),
        "{}",
        callers.text
    );
    assert!(
        callers.text.contains("c/net.c:19  call  in run_server"),
        "{}",
        callers.text
    );
    assert!(
        callers
            .text
            .contains("c/uses.c:1  call  in (top level) (20 calls)"),
        "{}",
        callers.text
    );
    assert!(
        !callers.text.contains("int open_conn(int fd)\n"),
        "the definition is not a call"
    );

    let callees = nav(&root, &ws, &["callees", "run_server"], bare());
    assert_eq!(callees.code, 0, "{}", callees.text);
    assert!(first_line(&callees).contains("approximate"));
    assert!(
        callees
            .text
            .contains("c/net.c:4  fn  static int send_all(struct conn *c, const char *buf)"),
        "{}",
        callees.text
    );
    assert!(callees
        .text
        .contains("c/net.c:10  fn  int open_conn(int fd)"));
    let py = nav(&root, &ws, &["callers", "start"], bare());
    assert!(
        py.text.contains("py/app.py:10  call  in stop"),
        "{}",
        py.text
    );
}

#[test]
fn outline_includes_symbols_and_files() {
    let (root, ws) = (fixture(), temp_dir("ws"));
    let o = nav(&root, &ws, &["outline", "c/net.c"], bare());
    assert_eq!(o.code, 0);
    let lines: Vec<&str> = o.text.lines().skip(1).collect();
    assert_eq!(lines.len(), 3, "{}", o.text);
    assert!(lines[0].starts_with("c/net.c:4  fn  static int send_all"));
    let dir = nav(&root, &ws, &["outline", "ts"], bare());
    assert!(
        dir.text.contains("ts/api.ts:6  fn") && dir.text.contains("ts/util.ts:1  fn"),
        "{}",
        dir.text
    );
    assert_eq!(nav(&root, &ws, &["outline", "nope.c"], bare()).code, 2);

    let c = nav(&root, &ws, &["includes", "c/net.c"], bare());
    assert!(
        c.text.contains("c/net.c:1  include  <stdio.h>"),
        "{}",
        c.text
    );
    assert!(
        c.text.contains("c/net.c:2  include  \"net.h\" -> c/net.h"),
        "{}",
        c.text
    );
    let py = nav(&root, &ws, &["includes", "py/app.py"], bare());
    assert!(
        py.text.contains("py/app.py:1  include  os, sys") && py.text.contains("pkg.util"),
        "{}",
        py.text
    );
    let rs = nav(&root, &ws, &["includes", "rs/lib.rs"], bare());
    assert!(
        rs.text.contains("std::fs::File") && rs.text.contains("mod util"),
        "{}",
        rs.text
    );
    let ts = nav(&root, &ws, &["includes", "ts/api.ts"], bare());
    assert!(
        ts.text.contains("./util") && ts.text.contains("fs"),
        "{}",
        ts.text
    );
    let cs = nav(&root, &ws, &["includes", "cs/Greeter.cs"], bare());
    assert!(cs.text.contains("System.Linq"), "{}", cs.text);
    let rev = nav(&root, &ws, &["includes", "c/net.h", "--reverse"], bare());
    assert!(
        rev.text.contains("c/net.c:2  include  \"net.h\""),
        "{}",
        rev.text
    );

    let syms = nav(&root, &ws, &["symbols", "conn", "--kind", "fn"], bare());
    assert!(
        syms.text.contains("open_conn") && !syms.text.contains("struct conn {"),
        "{}",
        syms.text
    );
    let files = nav(&root, &ws, &["files", "*.ts"], bare());
    assert_eq!(
        files.text.lines().skip(1).collect::<Vec<_>>(),
        ["ts/api.ts", "ts/util.ts"]
    );
    let deep = nav(&root, &ws, &["files", "c/**/*.h"], bare());
    assert!(deep.text.contains("c/net.h"));
}

#[test]
fn answers_are_capped_deterministic_json_capable_and_logged() {
    let (root, ws) = (fixture(), temp_dir("ws"));
    let a = nav(
        &root,
        &ws,
        &["symbols", "gen_fn", "--tokens", "300"],
        bare(),
    );
    let b = nav(
        &root,
        &ws,
        &["symbols", "gen_fn", "--tokens", "300"],
        bare(),
    );
    assert_eq!(
        a.text.split_once('\n').unwrap().1,
        b.text.split_once('\n').unwrap().1,
        "same answer twice"
    );
    assert!(
        a.text.contains(" more. Narrow with --path <dir>."),
        "{}",
        a.text
    );
    assert!(
        prism_core::nav::est_tokens(&a.text) <= 300,
        "{}",
        prism_core::nav::est_tokens(&a.text)
    );
    let full = nav(&root, &ws, &["symbols", "gen_fn"], bare());
    assert!(prism_core::nav::est_tokens(&full.text) <= 1500);
    assert!(
        full.text.contains(" more."),
        "400 results do not fit in 1500 tokens"
    );
    let limited = nav(&root, &ws, &["symbols", "gen_fn", "--limit", "5"], bare());
    assert_eq!(
        limited
            .text
            .lines()
            .filter(|l| l.contains("  fn  "))
            .count(),
        5
    );

    let json = nav(&root, &ws, &["def", "open_conn", "--json"], bare());
    let v: serde_json::Value = serde_json::from_str(json.text.trim()).unwrap();
    assert_eq!(v["results"][0]["path"], "c/net.c");
    assert_eq!(v["results"][0]["line"], 10);
    assert_eq!(v["results"][0]["kind"], "fn");
    assert_eq!(v["approximate"], false);

    let log = std::fs::read_to_string(ws.join(".prism/state/nav-log.jsonl")).unwrap();
    let rows: Vec<serde_json::Value> = log
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["command"], "symbols");
    assert_eq!(rows[0]["ticket"], "T-NAV");
    assert_eq!(rows[0]["step"], "implement");
    assert_eq!(rows[4]["command"], "def");
    assert_eq!(rows[4]["results"], 2, "the definition and the prototype");
    assert_eq!(rows[4]["exit"], 0);
    assert!(rows[0]["tokens"].as_u64().unwrap() > 0 && rows[0]["tokens"].as_u64().unwrap() <= 300);
    assert!(rows[0]["backend"]
        .as_str()
        .unwrap()
        .starts_with("built-in scanner"));
}

#[test]
fn the_index_is_kept_and_updated_only_for_changed_files() {
    let (root, ws) = (fixture(), temp_dir("ws"));
    let first = nav(&root, &ws, &["def", "open_conn"], bare());
    assert!(
        first_line(&first).contains("built now from"),
        "{}",
        first.text
    );
    let second = nav(&root, &ws, &["def", "open_conn"], bare());
    assert!(
        !first_line(&second).contains("built now") && !first_line(&second).contains("re-read"),
        "{}",
        second.text
    );
    assert!(ws.join(".prism/cache/nav").is_dir());

    // An uncommitted edit and a new untracked file are seen at once.
    write(
        &root,
        "c/net.c",
        &(std::fs::read_to_string(root.join("c/net.c")).unwrap()
            + "\nint added_later(void)\n{\n    return 1;\n}\n"),
    );
    write(&root, "py/new.py", "def brand_new():\n    pass\n");
    let o = nav(&root, &ws, &["def", "added_later"], bare());
    assert_eq!(o.code, 0, "{}", o.text);
    assert!(
        first_line(&o).contains("2 changed or uncommitted file(s) re-read"),
        "{}",
        o.text
    );
    assert_eq!(nav(&root, &ws, &["def", "brand_new"], bare()).code, 0);

    // Committed, then a file is deleted: gone from the index.
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "more"]);
    assert_eq!(nav(&root, &ws, &["def", "added_later"], bare()).code, 0);
    git(&root, &["rm", "-q", "py/new.py"]);
    assert_eq!(nav(&root, &ws, &["def", "brand_new"], bare()).code, 1);
    // A reverted edit is not remembered.
    git(&root, &["commit", "-q", "-m", "rm"]);
    assert_eq!(nav(&root, &ws, &["def", "added_later"], bare()).code, 0);
}

#[test]
fn a_ticket_worktree_seeds_its_index_from_the_workspace_and_sees_its_own_files() {
    let (root, ws) = (fixture(), temp_dir("ws"));
    let _ = nav(&root, &ws, &["def", "open_conn"], bare());
    let wt = temp_dir("wt").join("ticket");
    git(
        &root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "ticket",
            wt.to_str().unwrap(),
        ],
    );
    write(
        &wt,
        "c/ticket_only.c",
        "int only_in_the_ticket(void)\n{\n    return 0;\n}\n",
    );
    // Run from a subfolder of the worktree.
    let o = nav(&wt.join("c"), &ws, &["def", "only_in_the_ticket"], bare());
    assert_eq!(o.code, 0, "{}", o.text);
    assert!(o
        .text
        .contains("c/ticket_only.c:1  fn  int only_in_the_ticket(void)"));
    assert!(
        first_line(&o).contains("re-read") && !first_line(&o).contains("built now"),
        "seeded, not rebuilt: {}",
        o.text
    );
    assert_eq!(
        nav(&root, &ws, &["def", "only_in_the_ticket"], bare()).code,
        1,
        "the main checkout does not have it"
    );
}

#[test]
fn it_can_be_turned_off_and_reports_usage_errors() {
    let (root, ws) = (fixture(), temp_dir("ws"));
    assert_eq!(nav(&root, &ws, &["bogus", "x"], bare()).code, 2);
    assert_eq!(nav(&root, &ws, &["def"], bare()).code, 2);
    assert_eq!(nav(&root, &ws, &[], bare()).code, 2);
    assert_eq!(nav(&root, &ws, &["def", "x", "--nope"], bare()).code, 2);
    let h = nav(&root, &ws, &["hierarchy", "x"], bare());
    assert_eq!(h.code, 3);
    assert!(h.text.contains("needs a navigation provider"));
    write(&ws, "prism.config.toml", "[nav]\nenabled = false\n");
    let off = nav(&root, &ws, &["def", "open_conn"], bare());
    assert_eq!(off.code, 2);
    assert!(off.text.contains("turned off"));
}

#[cfg(unix)]
mod stubs {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[test]
    fn ripgrep_is_used_when_present() {
        let (root, ws, bin) = (fixture(), temp_dir("ws"), temp_dir("bin"));
        let rg = script(
            &bin,
            "rg",
            "echo 'c/net.c:7:    return open_conn(c->fd);'; echo 'c/uses.c:2:x = open_conn(3);'",
        );
        let o = nav(
            &root,
            &ws,
            &["refs", "open_conn"],
            Tools {
                ctags: None,
                rg: Some(rg),
            },
        );
        assert!(
            first_line(&o)
                .starts_with("source: ripgrep, whole word `open_conn` (2 lines in 2 files)"),
            "{}",
            o.text
        );
        assert!(o.text.contains("c/net.c:7  ref  return open_conn(c->fd);"));
        let none = script(&bin, "rg-none", "exit 1");
        let o = nav(
            &root,
            &ws,
            &["refs", "open_conn"],
            Tools {
                ctags: None,
                rg: Some(none),
            },
        );
        assert_eq!(o.code, 1, "ripgrep answered: no match; no fallback");
    }

    #[test]
    fn ctags_builds_the_index_when_present() {
        let (root, ws, bin) = (fixture(), temp_dir("ws"), temp_dir("bin"));
        let ctags = script(
            &bin,
            "ctags",
            "printf '!_TAG_FILE_FORMAT\\t2\\t/x/\\nopen_conn\\tc/net.c\\t10;\"\\tfunction\\tline:10\\tend:13\\nMAX_CONN\\tc/net.h\\t3;\"\\tmacro\\tline:3\\nfd\\tc/net.h\\t5;\"\\tmember\\tline:5\\n'",
        );
        let tools = Tools {
            ctags: Some(ctags),
            rg: None,
        };
        let o = nav(&root, &ws, &["def", "open_conn"], tools.clone());
        assert!(
            first_line(&o).starts_with("source: universal-ctags index, built now"),
            "{}",
            o.text
        );
        assert!(o.text.contains("c/net.c:10  fn  int open_conn(int fd)"));
        // Only what the stub reported is in the index (the scanner was not used); a name it does
        // not have is looked for by searching for definition-looking lines.
        let found = nav(&root, &ws, &["def", "send_all"], tools.clone());
        assert!(
            first_line(&found).contains("definition-looking lines (the index has no entry)"),
            "{}",
            found.text
        );
        assert_eq!(
            nav(&root, &ws, &["def", "gen_fn_001"], tools.clone()).code,
            0
        );
        // Members are not definitions unless nothing else matches.
        assert_eq!(nav(&root, &ws, &["def", "MAX_CONN"], tools.clone()).code, 0);
        let again = nav(&root, &ws, &["def", "open_conn"], tools);
        assert_eq!(first_line(&again), "source: universal-ctags index");
        // A ctags that fails falls back to the built-in scanner.
        let broken = script(&bin, "ctags-broken", "exit 1");
        let ws2 = temp_dir("ws");
        let o = nav(
            &root,
            &ws2,
            &["def", "send_all"],
            Tools {
                ctags: Some(broken),
                rg: None,
            },
        );
        assert_eq!(o.code, 0, "{}", o.text);
        assert!(
            first_line(&o).contains("built-in scanner (ctags failed)"),
            "{}",
            o.text
        );
    }

    #[test]
    fn a_provider_answers_in_one_json_shape_and_the_built_ins_cover_for_it() {
        let (root, ws, bin) = (fixture(), temp_dir("ws"), temp_dir("bin"));
        let provider = script(
            &bin,
            "stub-nav",
            "case \"$*\" in\n  *hierarchy*) exit 3;;\n  *garbage*) echo 'not json';;\n  *crash*) exit 9;;\n  *) echo '{\"provider\":\"stub 1.0 (clangd)\",\"exact\":true,\"results\":[{\"path\":\"z/b.c\",\"line\":4,\"kind\":\"fn\",\"text\":\"int b(void)\"},{\"path\":\"a/a.c\",\"line\":2,\"kind\":\"fn\",\"text\":\"int a(void)\"}],\"more\":3}';;\nesac",
        );
        write(
            &ws,
            "prism.config.toml",
            &format!("[nav]\nprovider = \"{} --stdio\"\n", provider.display()),
        );
        let o = nav(&root, &ws, &["def", "open_conn"], bare());
        assert_eq!(o.code, 0, "{}", o.text);
        assert_eq!(first_line(&o), "source: provider stub 1.0 (clangd) (exact)");
        let lines: Vec<&str> = o.text.lines().collect();
        assert_eq!(lines[1], "a/a.c:2  fn  int a(void)", "sorted by path");
        assert_eq!(lines[2], "z/b.c:4  fn  int b(void)");
        assert_eq!(lines[3], "3 more. Narrow with --path <dir>.");
        // The folder filter applies to provider results too.
        let narrowed = nav(&root, &ws, &["def", "open_conn", "--path", "z"], bare());
        assert!(narrowed.text.contains("z/b.c") && !narrowed.text.contains("a/a.c"));
        // Garbage, a crash and "cannot answer" fall back to the built-in answer and say so.
        for (name, why) in [("garbage", "invalid JSON"), ("crash", "failed (exit 9)")] {
            let o = nav(&root, &ws, &["symbol", name], bare());
            assert!(
                first_line(&o).contains(&format!("provider unavailable: `{}", provider.display())),
                "{}",
                o.text
            );
            assert!(
                first_line(&o).contains(why)
                    && first_line(&o).contains("using the built-in answer"),
                "{}",
                o.text
            );
        }
        let h = nav(&root, &ws, &["hierarchy", "open_conn"], bare());
        assert_eq!(h.code, 3);
        assert!(h.text.contains("cannot answer"), "{}", h.text);
        // `files` never asks the provider.
        let f = nav(&root, &ws, &["files", "*.py"], bare());
        assert_eq!(first_line(&f), "source: git ls-files");
        let log = std::fs::read_to_string(ws.join(".prism/state/nav-log.jsonl")).unwrap();
        assert!(log
            .lines()
            .next()
            .unwrap()
            .contains("\"backend\":\"provider\""));
    }
}

#[test]
fn agents_may_run_prism_nav_unless_navigation_is_off() {
    use prism_core::permissions::{effective, PermissionsConfig};
    let base =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/prism.config.toml")).unwrap();
    let load = |extra: &str| {
        let ws = temp_dir("cfg");
        write(&ws, "prism.config.toml", &format!("{base}\n{extra}\n"));
        prism_core::PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap()
    };
    let entries = |c: &prism_core::PrismConfig| {
        effective(c, &PermissionsConfig::default(), None, None)
            .entries
            .into_iter()
            .map(|e| e.command)
            .collect::<Vec<_>>()
    };
    let on = entries(&load(""));
    assert!(on.iter().any(|c| c == "prism nav"), "{on:?}");
    assert!(on.iter().any(|c| c == "prism context"), "{on:?}");
    let off = entries(&load("[nav]\nenabled = false\nanswer_tokens = 900"));
    assert!(!off.iter().any(|c| c.ends_with("nav")), "{off:?}");
    assert!(!off.iter().any(|c| c.ends_with("context")), "{off:?}");
}

#[path = "support/tempdir.rs"]
mod tempdir;

fn scope_file(ws: &Path, text: &str) {
    write(ws, ".prism/scopes/net.toml", text);
}

#[test]
fn map_lists_folders_from_the_tree_with_counts_and_depth() {
    let (root, ws) = (fixture(), temp_dir("ws-map"));
    let top = nav(&root, &ws, &["map"], bare());
    assert_eq!(top.code, 0, "{}", top.text);
    assert_eq!(first_line(&top), "source: git tree (HEAD)");
    assert!(top.text.contains("c/  dir  "), "{}", top.text);
    assert!(top.text.contains("ts/  dir  2 files"), "{}", top.text);
    assert!(!top.text.contains("c/net.c"), "folders only: {}", top.text);
    let deep = nav(&root, &ws, &["map", "--depth", "2"], bare());
    assert!(deep.text.lines().count() >= top.text.lines().count());
    // Sparse or not, the map reads the tree, not the folder: remove a folder from disk.
    std::fs::remove_dir_all(root.join("py")).unwrap();
    let again = nav(&root, &ws, &["map"], bare());
    assert!(again.text.contains("py/  dir  1 files"), "{}", again.text);
    // A folder with no folders below says so (exit 1).
    let leaf = nav(&root, &ws, &["map", "ts"], bare());
    assert_eq!(leaf.code, 1, "{}", leaf.text);
}

#[test]
fn a_ticket_scope_counts_what_it_leaves_out_instead_of_showing_it() {
    let (root, ws) = (fixture(), temp_dir("ws-scope"));
    scope_file(
        &ws,
        "id = \"net\"\nname = \"Net\"\nchange = [\"c\"]\nread = [\"rs\"]\n",
    );
    let map = nav(&root, &ws, &["map", "--scope", "net"], bare());
    assert!(map.text.contains("c/  dir"), "{}", map.text);
    assert!(map.text.contains("rs/  dir"), "{}", map.text);
    assert!(!map.text.contains("py/"), "{}", map.text);
    assert!(
        map.text.contains("more outside this ticket's scope"),
        "{}",
        map.text
    );
    let defs = nav(&root, &ws, &["def", "helper", "--scope", "net"], bare());
    assert!(defs.text.contains("rs/lib.rs"), "{}", defs.text);
    let refs = nav(&root, &ws, &["refs", "start", "--scope", "net"], bare());
    assert!(!refs.text.contains("py/app.py"), "{}", refs.text);
}

#[test]
fn context_show_prints_a_capped_range_and_refuses_outside_the_scope() {
    let (root, ws) = (fixture(), temp_dir("ws-context"));
    scope_file(&ws, "id = \"net\"\nname = \"Net\"\nchange = [\"c\"]\n");
    let ws_text = ws.to_string_lossy().into_owned();
    let ctx = |args: &[&str]| {
        let mut all = args.to_vec();
        all.extend(["--scope", "net"]);
        std::env::set_var("PRISM_WORKSPACE_ROOT", &ws_text);
        prism_core::nav::context::run(&all, &root)
    };
    let part = ctx(&["show", "c/net.h:3-4"]);
    assert_eq!(part.code, 0, "{}", part.text);
    assert!(part.text.starts_with("source: file in this folder; c/net.h has 8 lines\n3\t#define MAX_CONN 8\n4\tstruct conn {"), "{}", part.text);
    assert_eq!(part.text.lines().count(), 3);
    // Capped, with the way to ask for the rest.
    let big = ctx(&["show", "c/many.c", "--tokens", "100"]);
    assert!(
        big.text.contains("more lines. Ask for them with c/many.c:"),
        "{}",
        big.text
    );
    assert!(
        prism_core::nav::est_tokens(&big.text) <= 140,
        "{}",
        big.text.len()
    );
    // Not on disk, but in Git's tree: read through Git and say so.
    std::fs::remove_file(root.join("c/net.c")).unwrap();
    let from_git = ctx(&["show", "c/net.c:1-2"]);
    assert!(
        from_git.text.contains("git object HEAD"),
        "{}",
        from_git.text
    );
    // Outside the scope: refused, exit 2, with the way to ask for it.
    let refused = ctx(&["show", "py/app.py"]);
    assert_eq!(refused.code, 2);
    assert!(
        refused.text.contains("scope_too_narrow: py/app.py"),
        "{}",
        refused.text
    );
    assert!(!refused.text.contains("import os"));
    let missing = ctx(&["show", "c/none.c"]);
    assert_eq!(missing.code, 1);
    let log = std::fs::read_to_string(ws.join(".prism/state/nav-log.jsonl")).unwrap();
    assert!(log.contains("\"command\":\"show\"") && log.contains("\"backend\":\"refused\""));
    std::env::remove_var("PRISM_WORKSPACE_ROOT");
}
