//! {{project_name}}: a PRISM add-on pack. The four messages are `describe`, `detect`, `digest` and
//! `run`; anything else answers `unsupported` and PRISM uses its file defaults.

use prism_pack_sdk::{
    reply, unsupported, Describe, Detected, DigestReply, DigestRequest, Finding, FlowDecl,
};

/// Findings of an example log: lines of the form `ERROR <file>:<line> <rule> <message>`. Replace
/// this with the real format of your tool's log.
fn findings_of(log: &str) -> Vec<Finding> {
    log.lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("ERROR ")?;
            let mut parts = rest.splitn(3, ' ');
            let place = parts.next()?;
            let rule = parts.next()?.to_string();
            let message = parts.next().unwrap_or("").to_string();
            let (file, line_no) = place.split_once(':').unwrap_or((place, "0"));
            Some(Finding {
                file: file.to_string(),
                line: line_no.parse().unwrap_or(0),
                rule,
                severity: "error".into(),
                message,
            })
        })
        .collect()
}

fn handle(message: &str, input: &[u8]) -> Vec<u8> {
    match message {
        "describe" => reply(&Describe {
            id: "{{project_slug}}".into(),
            version: "0.1.0".into(),
            protocol_min: 1,
            protocol_max: 1,
            summary: "{{project_name}}: a PRISM add-on pack.".into(),
            flows: vec![FlowDecl {
                id: "{{project_slug}}-block".into(),
                domain: "{{project_slug}}".into(),
                globs: vec!["src/**".into()],
                workflow: "flows/{{project_slug}}-block".into(),
            }],
            planner_fragment: "fragments/planner.md".into(),
            interview_fragment: "fragments/interview.md".into(),
            ..Default::default()
        }),
        "detect" => reply(&Detected::default()),
        "digest" => {
            let Ok(request) = serde_json::from_slice::<DigestRequest>(input) else {
                return unsupported();
            };
            if request.kind != "log" {
                return unsupported();
            }
            let log = request
                .paths
                .first()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .unwrap_or_default();
            let findings = findings_of(&log);
            let summary = format!("{} blocking finding(s)", findings.len());
            reply(&DigestReply { findings, summary })
        }
        _ => unsupported(),
    }
}

prism_pack_sdk::export_pack!(handle);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seeded_bug_is_found_and_an_unknown_message_is_unsupported() {
        let found = findings_of("ERROR src/top:12 width bad width\nok\n");
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].file.as_str(), found[0].line), ("src/top", 12));
        assert_eq!(handle("nonsense", b"{}"), unsupported());
    }
}
