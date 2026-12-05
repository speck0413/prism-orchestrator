//! The design kit (`.prism/design/`): compiled into PRISM, written into a workspace on open, kept
//! when edited, and internally consistent (the two token files agree, every rule id that is cited
//! exists, the style check finds what it claims to).

use prism_core::design;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const KIT: &[&str] = &[
    "prism/ui-guide.md",
    "prism/ui-guide-markdown.md",
    "prism/tokens.css",
    "prism/tokens.ts",
    "prism/base.css",
    "prism/check-ui-style.mjs",
    "prism/shell-demo.html",
];

fn temp_dir(tag: &str) -> PathBuf {
    let dir = tempdir::registered(format!(
        "prism-design-kit-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn kit_text(name: &str) -> String {
    let bytes = design::factory_files()
        .iter()
        .find(|(path, _)| *path == format!("prism/{name}"))
        .unwrap_or_else(|| panic!("prism/{name} is not compiled in"))
        .1;
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn repo_text(rel: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).unwrap()
}

#[test]
fn the_kit_is_compiled_in_written_on_open_and_an_edit_is_kept() {
    let compiled: BTreeSet<&str> = design::factory_files().iter().map(|(p, _)| *p).collect();
    for file in KIT {
        assert!(compiled.contains(file), "{file} is not compiled in");
    }
    let root = temp_dir("open");
    let written = design::ensure_files(&root);
    assert!(written.len() >= KIT.len(), "{written:?}");
    for file in KIT {
        let path = root.join(design::DESIGN_REL_DIR).join(file);
        assert!(path.is_file(), "{file} was not written");
    }
    // A person edits the guide; opening the workspace again keeps their edit.
    let guide = root.join(".prism/design/prism/ui-guide.md");
    std::fs::write(&guide, "# My house style\n").unwrap();
    let again = design::ensure_files(&root);
    assert!(
        !again.iter().any(|f| f.ends_with("ui-guide.md")),
        "{again:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&guide).unwrap(),
        "# My house style\n"
    );
    // A deleted file comes back.
    std::fs::remove_file(root.join(".prism/design/prism/base.css")).unwrap();
    design::ensure_files(&root);
    assert!(root.join(".prism/design/prism/base.css").is_file());
    // `read` prefers the edit and falls back to the compiled file.
    assert_eq!(
        design::read(&root, "prism", "ui-guide.md").unwrap(),
        b"# My house style\n"
    );
    std::fs::remove_file(&guide).unwrap();
    assert!(
        String::from_utf8(design::read(&root, "prism", "ui-guide.md").unwrap())
            .unwrap()
            .starts_with("# PRISM UI guide")
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// `--prism-name: value;` declarations of a CSS block body.
fn declarations(body: &str) -> BTreeMap<String, String> {
    body.lines()
        .filter_map(|l| {
            let l = l.trim();
            let (name, value) = l.strip_prefix("--prism-")?.split_once(':')?;
            Some((
                name.trim().to_string(),
                value
                    .trim()
                    .trim_end_matches(';')
                    .trim()
                    .to_ascii_uppercase(),
            ))
        })
        .collect()
}

/// The body of the block that starts with `opener` (up to its closing brace, one level only).
fn block(css: &str, opener: &str) -> String {
    let start = css
        .find(opener)
        .unwrap_or_else(|| panic!("{opener} not in tokens.css"));
    let rest = &css[start + opener.len()..];
    let end = [rest.find("\n  }\n"), rest.find("\n}\n")]
        .into_iter()
        .flatten()
        .min()
        .unwrap();
    rest[..end].to_string()
}

#[test]
fn tokens_css_and_tokens_ts_hold_the_same_colours() {
    let css = kit_text("tokens.css");
    let ts = kit_text("tokens.ts").to_ascii_uppercase();
    let light = declarations(&block(&css, ":root {"));
    let dark_media = declarations(&block(
        &css,
        "@media (prefers-color-scheme: dark) {\n  :root:not([data-theme='light']) {",
    ));
    let dark_attr = declarations(&block(&css, ":root[data-theme='dark'] {"));
    assert!(light.len() > 30, "{} light tokens", light.len());
    assert_eq!(dark_media, dark_attr, "the two dark blocks differ");
    for (name, value) in light.iter().chain(dark_media.iter()) {
        if value.starts_with('#') {
            assert!(
                ts.contains(value.as_str()),
                "--prism-{name}: {value} is in tokens.css but not in tokens.ts"
            );
        }
    }
    // PRISM's own window and the kit agree on the dark primary hover (4.5:1 under white text).
    assert_eq!(
        dark_media.get("primary-hover").map(String::as_str),
        Some("#3F6DE3")
    );
    assert!(repo_text("ui/src/theme/tokens.ts").contains("hover: '#3F6DE3'"));
}

fn rule_ids(text: &str) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while let Some(at) = text[i..].find("UI-") {
        let start = i + at + 3;
        let digits = bytes[start..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits >= 2 {
            ids.insert(format!("UI-{}", &text[start..start + digits]));
        }
        i = start;
    }
    ids
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn every_rule_cited_outside_the_guide_exists_in_it() {
    let guide = kit_text("ui-guide.md");
    let mut defined = BTreeSet::new();
    for line in guide.lines() {
        if let Some(rest) = line.strip_prefix("- **UI-") {
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            let id = format!("UI-{}", &rest[..digits]);
            assert!(defined.insert(id.clone()), "{id} is defined twice");
        }
    }
    assert!(
        defined.contains("UI-01") && defined.contains("UI-106"),
        "{defined:?}"
    );
    let mut files: Vec<PathBuf> = Vec::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    walk(&root.join(".prism/prompts"), &mut files);
    walk(&root.join(".prism/scaffolds"), &mut files);
    walk(&root.join(".prism/design"), &mut files);
    for path in files {
        if path.ends_with("prism/ui-guide.md") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for id in rule_ids(&text) {
            assert!(
                defined.contains(&id),
                "{} cites {id}, which the guide does not define",
                path.strip_prefix(root).unwrap().display()
            );
        }
    }
    // The guide's own cross-references.
    for id in rule_ids(&guide) {
        assert!(
            defined.contains(&id),
            "the guide cites {id} but never defines it"
        );
    }
}

fn node_available() -> bool {
    prism_core::process_util::command("node")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn run_check(root: &Path, script: &Path) -> (bool, String) {
    let out = prism_core::process_util::command("node")
        .arg(script)
        .current_dir(root)
        .output()
        .expect("run node");
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

#[test]
fn the_style_check_flags_each_rule_and_passes_clean_code() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let scratch = temp_dir("lint");
    let script = scratch.join("check-ui-style.mjs");
    std::fs::write(&script, kit_text("check-ui-style.mjs")).unwrap();

    let bad = scratch.join("bad");
    write(
        &bad,
        "index.html",
        "<!doctype html>\n<html><head><title>x</title>\n<link rel=\"stylesheet\" href=\"https://fonts.example.com/f.css\">\n</head><body></body></html>\n",
    );
    write(
        &bad,
        "ui/src/feature.css",
        ".a { color: #ff0000; font-size: 10px; }\n.b:focus { outline: none; }\n.c { text-transform: uppercase; }\n",
    );
    write(
        &bad,
        "ui/src/feature.ts",
        "export const el = document.createElement('div');\nel.setAttribute('style', 'color: red');\nel.style.color = 'blue';\n",
    );
    let (ok, output) = run_check(&bad, &script);
    assert!(!ok, "the bad tree passed:\n{output}");
    for rule in [
        "UI-10", "UI-11", "UI-15", "UI-17", "UI-36", "UI-72", "UI-81",
    ] {
        assert!(output.contains(rule), "{rule} was not reported:\n{output}");
    }

    let clean = scratch.join("clean");
    write(
        &clean,
        "index.html",
        "<!doctype html>\n<html><head><meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\"><title>x</title></head><body><div id=\"app\"></div></body></html>\n",
    );
    write(&clean, "ui/src/theme/tokens.css", &kit_text("tokens.css"));
    write(&clean, "ui/src/theme/tokens.ts", &kit_text("tokens.ts"));
    write(&clean, "ui/src/shell/base.css", &kit_text("base.css"));
    write(
        &clean,
        "ui/src/main.ts",
        "import './theme/tokens.css';\nimport './shell/base.css';\nexport const x = 1;\n",
    );
    let (ok, output) = run_check(&clean, &script);
    assert!(ok, "the clean tree failed:\n{output}");
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn the_markdown_guide_is_a_short_rule_list_the_ui_guide_points_to() {
    let guide = kit_text("ui-guide.md");
    assert!(guide.contains("ui-guide-markdown.md"));
    let md = kit_text("ui-guide-markdown.md");
    for needle in ["MD-01", "MD-11", "MD-31", "MD-40", "mermaid"] {
        assert!(md.contains(needle), "{needle}");
    }
    assert!(
        md.lines().count() < 120,
        "the markdown guide should stay short"
    );
}

#[path = "support/tempdir.rs"]
mod tempdir;
