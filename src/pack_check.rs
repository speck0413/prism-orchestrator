//! `prism pack check <folder>`: the conformance suite every pack must pass.
//!
//! It runs every message against fixtures, with the pack exactly as written (no trust needed:
//! the person running the check chose the folder). A pack author, human or AI, runs it until it
//! is clean; only then does a person approve the pack.
//!
//! What it checks: the folder loads; `describe` is valid and stable (flows with real
//! `workflow.toml` files, fragments inside the folder, usable lint texts); `detect` answers;
//! an unknown message is `unsupported` and never a crash; `digest` of every kind answers; every
//! `[[fixture]]` of `pack.toml` is digested and judged (`expect = "clean"` must not block,
//! `expect = "findings"` is a seeded bug the pack's checks must catch, and a pack that digests
//! at all must have one); `run` with an unknown tool is `unsupported` or a JSON object.

use crate::packs::{self, CallError, Pack, Reply, Source};
use prism_pack_sdk::{Describe, DigestReply};
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant};

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

/// The whole report.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub checks: Vec<Check>,
}

impl Report {
    fn add(&mut self, name: impl Into<String>, ok: bool, detail: impl Into<String>) {
        self.checks.push(Check {
            name: name.into(),
            ok,
            detail: detail.into(),
        });
    }

    pub fn passed(&self) -> bool {
        !self.checks.is_empty() && self.checks.iter().all(|c| c.ok)
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        for c in &self.checks {
            out.push_str(&format!(
                "{} {}{}\n",
                if c.ok { "PASS" } else { "FAIL" },
                c.name,
                if c.detail.is_empty() {
                    String::new()
                } else {
                    format!(": {}", c.detail)
                }
            ));
        }
        let failed = self.checks.iter().filter(|c| !c.ok).count();
        out.push_str(&if failed == 0 {
            format!(
                "All {} checks passed. A person can now approve this pack (Settings, or `prism pack approve <id>`).\n",
                self.checks.len()
            )
        } else {
            format!("{failed} of {} checks failed.\n", self.checks.len())
        });
        out
    }
}

struct Fixture {
    name: String,
    kind: String,
    path: String,
    exit_code: Option<i32>,
    expect: String,
}

fn fixtures(dir: &Path) -> Vec<Fixture> {
    let Ok(text) = std::fs::read_to_string(dir.join(packs::PACK_FILE)) else {
        return Vec::new();
    };
    let Ok(value) = toml::from_str::<toml::Value>(&text) else {
        return Vec::new();
    };
    value
        .get("fixture")
        .and_then(|f| f.as_array())
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let get = |k: &str| f.get(k).and_then(|v| v.as_str()).map(str::to_string);
            Some(Fixture {
                name: get("name").or_else(|| get("path"))?,
                kind: get("kind").unwrap_or_else(|| "log".into()),
                path: get("path")?,
                exit_code: f
                    .get("exit_code")
                    .and_then(|v| v.as_integer())
                    .map(|v| v as i32),
                expect: get("expect").unwrap_or_else(|| "clean".into()),
            })
        })
        .collect()
}

fn ask(pack: &Pack, message: &str, input: &Value, timeout: Duration) -> Result<Reply, CallError> {
    packs::call_once(pack, &packs::host_exe(), message, input, timeout)
}

fn valid_flow_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn check_describe(report: &mut Report, pack: &Pack, dir: &Path, timeout: Duration) {
    let first = match ask(pack, "describe", &json!({}), timeout) {
        Ok(Reply::Value(v)) => v,
        Ok(Reply::Unsupported) => {
            report.add(
                "describe",
                false,
                "describe must be answered, not `unsupported`",
            );
            return;
        }
        Err(e) => {
            report.add("describe", false, e.to_string());
            return;
        }
    };
    let described: Describe = match serde_json::from_value(first.clone()) {
        Ok(d) => d,
        Err(e) => {
            report.add("describe", false, format!("not a valid manifest: {e}"));
            return;
        }
    };
    let max = if described.protocol_max == 0 {
        packs::PROTOCOL
    } else {
        described.protocol_max
    };
    let mut problems: Vec<String> = Vec::new();
    if described.id != pack.id {
        problems.push(format!(
            "id `{}` differs from the folder `{}`",
            described.id, pack.id
        ));
    }
    if described.version.trim().is_empty() {
        problems.push("version is empty".into());
    }
    if described.protocol_min > packs::PROTOCOL || max < packs::PROTOCOL {
        problems.push(format!(
            "protocol {}..{} does not include {}",
            described.protocol_min,
            max,
            packs::PROTOCOL
        ));
    }
    if described.summary.trim().is_empty() || described.summary.contains('\n') {
        problems.push("summary must be one sentence".into());
    }
    for flow in &described.flows {
        if !valid_flow_id(&flow.id) {
            problems.push(format!(
                "flow id `{}` must be lowercase letters, digits and hyphens",
                flow.id
            ));
        }
        if flow.workflow.trim().is_empty() {
            continue;
        }
        if !packs::is_inside_pack(&flow.workflow) {
            problems.push(format!(
                "flow `{}`: workflow folder is outside the pack",
                flow.id
            ));
            continue;
        }
        let folder = dir.join(flow.workflow.replace('\\', "/"));
        let toml_text = std::fs::read_to_string(folder.join("workflow.toml")).unwrap_or_default();
        if toml_text.is_empty() {
            problems.push(format!(
                "flow `{}`: {}/workflow.toml is missing",
                flow.id, flow.workflow
            ));
            continue;
        }
        let mut agents = Vec::new();
        if let Ok(entries) = std::fs::read_dir(folder.join("agents")) {
            for e in entries.flatten() {
                if let Ok(text) = std::fs::read_to_string(e.path()) {
                    agents.push((e.file_name().to_string_lossy().into_owned(), text));
                }
            }
        }
        let folder_name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Err(p) = crate::workflow::parse_workflow(
            &folder_name,
            &toml_text,
            String::new(),
            agents,
            crate::workflow::Origin::Workspace,
        ) {
            problems.push(format!("flow `{}`: {}", flow.id, p.join("; ")));
        }
    }
    let fragments = described
        .planner_fragments()
        .into_iter()
        .map(|f| ("planner fragment", f))
        .chain(
            described
                .interview_fragments()
                .into_iter()
                .map(|f| ("interview fragment", f)),
        );
    for (what, rel) in fragments {
        let rel = &rel;
        if rel.trim().is_empty() {
            continue;
        }
        let ok = packs::is_inside_pack(rel)
            && std::fs::read_to_string(dir.join(rel.replace('\\', "/")))
                .is_ok_and(|t| !t.trim().is_empty());
        if !ok {
            problems.push(format!(
                "{what} `{rel}` is not a non-empty file inside the pack"
            ));
        }
    }
    if described
        .gate_lint_patterns()
        .iter()
        .any(|p| p.trim().is_empty())
    {
        problems.push("gate_lint holds an empty text".into());
    }
    report.add(
        "describe is a valid manifest",
        problems.is_empty(),
        problems.join("; "),
    );
    // Stateless: the same question gets the same answer.
    let again = ask(pack, "describe", &json!({}), timeout);
    report.add(
        "describe is stable (the pack keeps no state between calls)",
        matches!(&again, Ok(Reply::Value(v)) if *v == first),
        "",
    );
}

fn digest_request(kind: &str, exit: Option<i32>, path: Option<&str>) -> Value {
    json!({
        "kind": kind,
        "exit_code": exit,
        "paths": path.map(|p| vec![p.to_string()]).unwrap_or_default(),
    })
}

/// Check the pack in `dir`.
pub fn check(dir: &Path) -> Report {
    let mut report = Report::default();
    let pack = match packs::load_pack(dir, Source::User) {
        Ok(p) => p,
        Err(e) => {
            report.add("pack.toml loads", false, e);
            return report;
        }
    };
    report.add(
        "pack.toml loads",
        true,
        format!("{} {}", pack.id, pack.version),
    );
    let timeout = Duration::from_secs(pack.timeout_secs.max(5));
    let started = Instant::now();

    check_describe(&mut report, &pack, dir, timeout);

    // detect: a folder with nothing in it.
    let empty = std::env::temp_dir().join(format!("prism-pack-check-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&empty);
    let detected = ask(
        &pack,
        "detect",
        &json!({"root": empty.display().to_string()}),
        timeout,
    );
    let _ = std::fs::remove_dir(&empty);
    report.add(
        "detect answers for an empty folder",
        match &detected {
            Ok(Reply::Unsupported) => true,
            Ok(Reply::Value(v)) => v
                .get("score")
                .and_then(|s| s.as_u64())
                .is_some_and(|s| s <= 100),
            Err(_) => false,
        },
        match &detected {
            Err(e) => e.to_string(),
            Ok(Reply::Value(v)) if v.get("score").is_none() => "no `score`".into(),
            _ => String::new(),
        },
    );

    let unknown = ask(&pack, "nonsense", &json!({}), timeout);
    report.add(
        "an unknown message is `unsupported`, never a crash",
        matches!(unknown, Ok(Reply::Unsupported)),
        match &unknown {
            Err(e) => e.to_string(),
            Ok(Reply::Value(_)) => "answered a message it does not define".into(),
            _ => String::new(),
        },
    );

    // digest: every kind answers (or is unsupported).
    let mut supports_digest = false;
    for kind in ["log", "evidence", "brief"] {
        let reply = ask(
            &pack,
            "digest",
            &digest_request(kind, Some(0), None),
            timeout,
        );
        let ok = match &reply {
            Ok(Reply::Unsupported) => true,
            Ok(Reply::Value(v)) => {
                supports_digest = true;
                serde_json::from_value::<DigestReply>(v.clone()).is_ok()
            }
            Err(CallError::Reported(_)) => {
                supports_digest = true;
                true
            }
            Err(_) => false,
        };
        report.add(
            format!("digest kind `{kind}` answers"),
            ok,
            match &reply {
                Err(e) if !ok => e.to_string(),
                _ => String::new(),
            },
        );
    }

    // fixtures: every one is digested and judged.
    let cases = fixtures(dir);
    let mut seeded = 0;
    for f in &cases {
        let path = dir.join(f.path.replace('\\', "/"));
        if !packs::is_inside_pack(&f.path) || !path.is_file() {
            report.add(
                format!("fixture: {}", f.name),
                false,
                format!("`{}` is not a file inside the pack", f.path),
            );
            continue;
        }
        let reply = ask(
            &pack,
            "digest",
            &digest_request(&f.kind, f.exit_code, Some(&path.display().to_string())),
            timeout,
        );
        let digest: Option<DigestReply> = match reply {
            Ok(Reply::Value(v)) => serde_json::from_value(v).ok(),
            _ => None,
        };
        let blocking = digest
            .as_ref()
            .map(|d| crate::pack_run::judge(f.exit_code.unwrap_or(0) == 0, d, &[]).blocking);
        let (ok, detail) = match (f.expect.as_str(), blocking) {
            (_, None) => (false, "the digest gave no usable answer".to_string()),
            ("clean", Some(0)) => (true, String::new()),
            ("clean", Some(n)) => (false, format!("{n} blocking finding(s) on a clean fixture")),
            ("findings", Some(0)) => (
                false,
                "the seeded bug was NOT caught: the digest reported nothing blocking".into(),
            ),
            ("findings", Some(_)) => {
                seeded += 1;
                (true, String::new())
            }
            (other, _) => (
                false,
                format!("`expect` must be `clean` or `findings`, not `{other}`"),
            ),
        };
        report.add(format!("fixture: {}", f.name), ok, detail);
    }
    if supports_digest {
        report.add(
            "a seeded-bug fixture exists and its bug is caught",
            seeded > 0,
            if seeded > 0 {
                String::new()
            } else {
                "add a [[fixture]] with expect = \"findings\": a log or file with a real defect that the pack's checks must report".into()
            },
        );
    }

    // run: an unknown tool is `unsupported` or an object.
    let run = ask(
        &pack,
        "run",
        &json!({"tool": "__no_such_tool__", "args": []}),
        timeout,
    );
    report.add(
        "run with an unknown tool is `unsupported` or a JSON object",
        run.is_ok(),
        match &run {
            Err(e) => e.to_string(),
            _ => String::new(),
        },
    );

    report.add(
        "every call answered within its time limit",
        started.elapsed() < timeout * 12,
        format!("{:.1}s in all", started.elapsed().as_secs_f64()),
    );
    report
}
