//! A tiny native pack for PRISM's own tests: the same behaviour as the sidecar script, plus
//! messages that misbehave on purpose (`crash`, `hang`, `panic`, `garbage`).

use prism_pack_sdk::{reply, unsupported, Describe, Detected};

fn handle(message: &str, input: &[u8]) -> Vec<u8> {
    match message {
        "describe" => reply(&Describe {
            id: "example".into(),
            version: "1.0.0".into(),
            protocol_min: 1,
            protocol_max: 1,
            summary: "An example pack (native).".into(),
            ..Default::default()
        }),
        "detect" => reply(&Detected {
            score: 90,
            reasons: vec![format!("input was {} bytes", input.len())],
            globs: vec!["rtl/**".into()],
        }),
        "run" => input.to_vec(),
        "crash" => std::process::abort(),
        "hang" => loop {
            std::thread::sleep(std::time::Duration::from_millis(50));
        },
        "panic" => panic!("on purpose"),
        "garbage" => b"\xff\xfe not json".to_vec(),
        _ => unsupported(),
    }
}

prism_pack_sdk::export_pack!(handle);
