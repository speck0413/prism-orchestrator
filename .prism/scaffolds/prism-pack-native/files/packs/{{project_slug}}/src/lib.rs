//! {{project_name}}: a PRISM add-on pack. The three messages are `describe`, `detect` and `run`;
//! anything else answers `unsupported` and PRISM uses its file defaults.

use prism_pack_sdk::{reply, unsupported, Describe, Detected, FlowDecl};

fn handle(message: &str, _input: &[u8]) -> Vec<u8> {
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
        _ => unsupported(),
    }
}

prism_pack_sdk::export_pack!(handle);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_message_is_unsupported() {
        assert_eq!(handle("nonsense", b"{}"), unsupported());
    }
}
