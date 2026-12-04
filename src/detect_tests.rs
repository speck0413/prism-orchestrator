//! Tests of project-kind detection: the 28 fixtures of the specification, the precedence rules,
//! truncation, determinism, pack states and the speed on a 36,000-file tree.

use super::*;

/// A fixture: `(path, content)` pairs, nothing on disk.
#[derive(Default, Clone)]
struct Fx(Vec<(String, String)>);

impl Fx {
    fn new() -> Self {
        Self::default()
    }
    fn file(mut self, path: &str, content: &str) -> Self {
        self.0.push((path.to_string(), content.to_string()));
        self
    }
    /// `n` files `<dir>/<stem><i>.<ext>`.
    fn many(mut self, dir: &str, stem: &str, ext: &str, n: usize) -> Self {
        for i in 0..n {
            self.0
                .push((format!("{dir}/{stem}{i}.{ext}"), String::new()));
        }
        self
    }
    fn with(mut self, other: Fx) -> Self {
        self.0.extend(other.0);
        self
    }
    fn run(&self) -> Detection {
        self.run_with(&[])
    }
    fn run_with(&self, packs: &[PackStatus]) -> Detection {
        let paths: Vec<&str> = self.0.iter().map(|(p, _)| p.as_str()).collect();
        let read = |p: &str| {
            self.0
                .iter()
                .find(|(q, _)| q == p)
                .map(|(_, c)| c.as_bytes().to_vec())
        };
        detect_from_paths(&paths, &read, packs)
    }
}

fn pack(id: &str, state: PackState) -> PackStatus {
    PackStatus {
        id: id.to_string(),
        state,
    }
}

fn score_of(d: &Detection, kind: ProjectKind) -> Option<u8> {
    d.candidates
        .iter()
        .find(|c| c.kind == kind)
        .map(|c| c.score)
}

fn flow(d: &Detection) -> &str {
    d.recommendation.as_ref().map_or("", |r| r.flow.as_str())
}

fn asic() -> Fx {
    Fx::new()
        .many("rtl", "fifo", "sv", 5)
        .file("tb/fifo_tb.sv", "")
        .file("rtl/fifo.f", "+incdir+rtl\nrtl/fifo0.sv\n")
        .file("syn/top.sdc", "")
        .file("Makefile", "sim:\n\tvcs -f rtl/fifo.f\n")
}

fn vite_react() -> Fx {
    Fx::new()
        .file(
            "package.json",
            r#"{"name":"app","dependencies":{"react":"^18"},"devDependencies":{"vite":"^5"}}"#,
        )
        .file("vite.config.ts", "")
        .file("index.html", "")
        .many("src", "C", "tsx", 4)
}

fn tauri_conf() -> Fx {
    Fx::new().file("src-tauri/tauri.conf.json", "{}").file(
        "src-tauri/Cargo.toml",
        "[dependencies]\ntauri = { version = \"2\" }\n",
    )
}

// ---- the 28 fixtures -------------------------------------------------------------------------

#[test]
fn f01_pure_asic_rtl() {
    let d = asic().run();
    assert_eq!(d.kind, ProjectKind::Rtl);
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(score_of(&d, ProjectKind::Rtl), Some(100));
    let r = d.recommendation.as_ref().unwrap();
    assert_eq!(r.flow, "sv-block");
    assert!(r.extra_flows.contains(&"sv-bugfix".to_string()));
    assert_eq!(r.pack.as_deref(), Some("sv"));
    assert_eq!(r.pack_state, PackState::NotInstalled);
    assert_eq!(r.scaffold.as_deref(), Some("sv-asic-block"));
    assert!(d.candidates[0].reasons.iter().any(|x| x.signal == "R4"));
    assert!(d.candidates[0]
        .reasons
        .iter()
        .all(|x| !x.text.contains("{{")));
}

#[test]
fn f02_rtl_with_cocotb() {
    let d = Fx::new()
        .many("hdl", "m", "v", 4)
        .file("tb/test_x.py", "")
        .file("Makefile", "TOPLEVEL_LANG = verilog\n")
        .file("requirements.txt", "cocotb==1.9\n")
        .run();
    assert_eq!(d.kind, ProjectKind::Rtl);
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(score_of(&d, ProjectKind::Rtl), Some(70));
    assert_eq!(flow(&d), "sv-block");
}

#[test]
fn f03_verilator_project() {
    let d = Fx::new()
        .many("rtl", "a", "sv", 3)
        .file("sim/main.cpp", "")
        .file("Makefile", "all:\n\tverilator --cc rtl/a0.sv\n")
        .run();
    assert_eq!(d.kind, ProjectKind::Rtl);
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(score_of(&d, ProjectKind::Rtl), Some(75));
    assert_eq!(flow(&d), "sv-block");
}

#[test]
fn f04_vhdl_only_asks_with_rtl_first() {
    let d = Fx::new().many("src", "e", "vhd", 6).run();
    assert_eq!(d.kind, ProjectKind::Rtl);
    assert_eq!(d.subkind.as_deref(), Some("vhdl"));
    assert_eq!(d.confidence, Confidence::Low);
    assert!(d.recommendation.is_none());
    assert_eq!(d.candidates[0].kind, ProjectKind::Rtl);
    assert_eq!(score_of(&d, ProjectKind::Rtl), Some(35));
}

#[test]
fn f05_coq_project_is_not_rtl() {
    let d = Fx::new()
        .many("theories", "T", "v", 10)
        .file("_CoqProject", "-R theories T\n")
        .run();
    assert_ne!(d.kind, ProjectKind::Rtl);
    assert_eq!(d.kind, ProjectKind::Unknown);
    assert_eq!(d.confidence, Confidence::Low);
    assert!(d.recommendation.is_none());
}

#[test]
fn f06_vite_react_app() {
    let d = vite_react().run();
    assert_eq!(d.kind, ProjectKind::WebApp);
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(score_of(&d, ProjectKind::WebApp), Some(85));
    assert_eq!(flow(&d), "prism-e2e");
    let r = d.recommendation.unwrap();
    assert_eq!(r.scaffold.as_deref(), Some("typescript-web-app"));
    assert!(!r.tdd);
    assert_eq!(r.pack_state, PackState::NotNeeded);
}

#[test]
fn f07_django_site() {
    let d = Fx::new()
        .file("manage.py", "")
        .file("requirements.txt", "Django==4.2\n")
        .file("templates/base.html", "")
        .run();
    assert_eq!(d.kind, ProjectKind::WebApp);
    assert_eq!(d.confidence, Confidence::Medium);
    assert_eq!(score_of(&d, ProjectKind::WebApp), Some(45));
    assert_eq!(flow(&d), "prism-e2e");
}

#[test]
fn f08_tauri_app() {
    let d = vite_react().with(tauri_conf()).run();
    assert_eq!(d.kind, ProjectKind::DesktopApp);
    assert_eq!(d.subkind.as_deref(), Some("tauri"));
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(flow(&d), "prism-e2e");
    // The web signals are reasons for the desktop app (X2).
    assert_eq!(score_of(&d, ProjectKind::WebApp), None);
    assert_eq!(
        d.recommendation.unwrap().scaffold.as_deref(),
        Some("rust-tauri-app")
    );
}

#[test]
fn f09_this_repository_shape() {
    let d = vite_react()
        .with(tauri_conf())
        .file(
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/x\"]\n[dependencies]\nclap = \"4\"\n",
        )
        .file("src/main.rs", "fn main() {}")
        .file("src/lib.rs", "")
        .file("crates/x/Cargo.toml", "")
        .run();
    assert_eq!(d.kind, ProjectKind::DesktopApp);
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(flow(&d), "prism-e2e");
    // X5: an app with a main.rs and a lib.rs is still an app.
    assert!(score_of(&d, ProjectKind::Cli).unwrap_or(0) < 40);
    assert_eq!(score_of(&d, ProjectKind::Library), None);
}

#[test]
fn f10_electron_app() {
    let d = Fx::new()
        .file(
            "package.json",
            r#"{"dependencies":{"electron":"^30","react":"^18"}}"#,
        )
        .run();
    assert_eq!(d.kind, ProjectKind::DesktopApp);
    assert_eq!(d.subkind.as_deref(), Some("electron"));
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(flow(&d), "prism-e2e");
}

#[test]
fn f11_rust_cli() {
    let d = Fx::new()
        .file("Cargo.toml", "[dependencies]\nclap = { version = \"4\" }\n")
        .file("src/main.rs", "fn main() {}")
        .file("src/lib.rs", "")
        .run();
    assert_eq!(d.kind, ProjectKind::Cli);
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(score_of(&d, ProjectKind::Cli), Some(65));
    assert_eq!(flow(&d), "prism-e2e");
    assert_eq!(
        d.recommendation.unwrap().scaffold.as_deref(),
        Some("rust-cli")
    );
}

#[test]
fn f12_python_cli() {
    let d = Fx::new()
        .file(
            "pyproject.toml",
            "[project]\ndependencies = [\"typer>=0.9\"]\n[project.scripts]\nx = \"x:app\"\n",
        )
        .run();
    assert_eq!(d.kind, ProjectKind::Cli);
    assert!(matches!(
        d.confidence,
        Confidence::High | Confidence::Medium
    ));
    assert_eq!(score_of(&d, ProjectKind::Cli), Some(60));
    assert_eq!(flow(&d), "prism-e2e");
}

#[test]
fn f13_rust_tui() {
    let d = Fx::new()
        .file("Cargo.toml", "[dependencies]\nratatui = \"0.26\"\n")
        .file("src/main.rs", "fn main() {}")
        .run();
    assert_eq!(d.kind, ProjectKind::TuiApp);
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(score_of(&d, ProjectKind::TuiApp), Some(70));
    // X4: the CLI score drops by 20.
    assert_eq!(score_of(&d, ProjectKind::Cli), Some(20));
    assert_eq!(flow(&d), "prism-e2e");
}

#[test]
fn f14_rust_library() {
    let d = Fx::new()
        .file("Cargo.toml", "[package]\nname = \"x\"\n")
        .file("src/lib.rs", "")
        .file("tests/api.rs", "")
        .run();
    assert_eq!(d.kind, ProjectKind::Library);
    assert_eq!(d.confidence, Confidence::Medium);
    assert_eq!(score_of(&d, ProjectKind::Library), Some(50));
    assert_eq!(flow(&d), "prism-tdd");
    let r = d.recommendation.unwrap();
    assert!(r.tdd);
    assert_eq!(r.test_strategy.as_deref(), Some("tdd"));
    assert_eq!(r.scaffold.as_deref(), Some("rust-library"));
}

#[test]
fn f15_npm_library() {
    let d = Fx::new()
        .file(
            "package.json",
            r#"{"name":"lib","exports":{".":"./dist/index.js"},"types":"./dist/index.d.ts"}"#,
        )
        .file("src/index.ts", "")
        .run();
    assert_eq!(d.kind, ProjectKind::Library);
    assert_eq!(d.confidence, Confidence::Medium);
    assert_eq!(score_of(&d, ProjectKind::Library), Some(40));
    assert_eq!(flow(&d), "prism-tdd");
}

#[test]
fn f16_platformio_firmware() {
    let d = Fx::new()
        .file("platformio.ini", "[env:native]\nplatform = native\n")
        .file("src/main.cpp", "")
        .file("test/test_a.cpp", "")
        .run();
    assert_eq!(d.kind, ProjectKind::EmbeddedFirmware);
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(flow(&d), "prism-tdd");
    assert!(d.recommendation.unwrap().tdd);
}

#[test]
fn f17_bare_metal_rust() {
    let d = Fx::new()
        .file("memory.x", "")
        .file(
            ".cargo/config.toml",
            "[build]\ntarget = \"thumbv7em-none-eabihf\"\n",
        )
        .file("src/main.rs", "#![no_std]\n#![no_main]\n")
        .run();
    assert_eq!(d.kind, ProjectKind::EmbeddedFirmware);
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(score_of(&d, ProjectKind::EmbeddedFirmware), Some(80));
    assert_eq!(flow(&d), "stripe-minions");
    assert!(!d.recommendation.unwrap().tdd);
}

fn kernel_paths(total: usize) -> Fx {
    let mut fx = Fx::new()
        .file("Kconfig", "")
        .file("MAINTAINERS", "")
        .file("scripts/checkpatch.pl", "")
        .file("Makefile", "")
        .file("include/linux/kernel.h", "");
    let mut i = 0;
    while fx.0.len() < total {
        fx.0.push((format!("drivers/net/d{}/f{i}.c", i % 400), String::new()));
        if i % 7 == 0 {
            fx.0.push((format!("arch/x86/k{}/a{i}.c", i % 50), String::new()));
        }
        i += 1;
    }
    fx
}

#[test]
fn f18_kernel_tree() {
    let d = kernel_paths(36_000).run();
    assert_eq!(d.kind, ProjectKind::KernelSubsystem);
    assert_eq!(d.subkind.as_deref(), Some("kernel_tree"));
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(flow(&d), "classic-code-review");
    let r = d.recommendation.unwrap();
    assert!(r.needs_scope);
    assert_eq!(r.note.as_deref(), Some("detect/needs-scope"));
}

#[test]
fn f19_out_of_tree_module() {
    let d = Fx::new()
        .file("Makefile", "obj-m += foo.o\n")
        .file("foo.c", "")
        .file("Kbuild", "")
        .run();
    assert_eq!(d.kind, ProjectKind::KernelSubsystem);
    assert_eq!(d.subkind.as_deref(), Some("out_of_tree_module"));
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(score_of(&d, ProjectKind::KernelSubsystem), Some(75));
    assert_eq!(flow(&d), "classic-code-review");
    assert!(!d.recommendation.unwrap().needs_scope);
}

#[test]
fn f20_kicad_board() {
    let d = Fx::new()
        .file("board.kicad_pcb", "")
        .file("board.kicad_sch", "")
        .file("board.kicad_pro", "")
        .run();
    assert_eq!(d.kind, ProjectKind::Pcb);
    assert_eq!(d.subkind.as_deref(), Some("kicad"));
    assert_eq!(d.confidence, Confidence::High);
    let r = d.recommendation.unwrap();
    assert_eq!(r.flow, "");
    assert_eq!(r.pack_state, PackState::NotAvailableYet);
    assert!(!r.usable());
}

#[test]
fn f21_openscad_models() {
    let d = Fx::new()
        .many("", "m", "scad", 3)
        .many("out", "m", "stl", 3)
        .run();
    assert_eq!(d.kind, ProjectKind::Cad3d);
    assert!(matches!(
        d.confidence,
        Confidence::High | Confidence::Medium
    ));
    assert_eq!(score_of(&d, ProjectKind::Cad3d), Some(85));
    let r = d.recommendation.unwrap();
    assert_eq!(r.flow, "");
    assert_eq!(r.pack_state, PackState::NotAvailableYet);
}

#[test]
fn f22_soc_rtl_plus_firmware() {
    let d = asic()
        .file("fw/platformio.ini", "[env:esp32]\n")
        .file("fw/src/main.c", "")
        .run();
    assert_eq!(d.kind, ProjectKind::Rtl);
    assert_eq!(d.secondary, vec![ProjectKind::EmbeddedFirmware]);
    assert_eq!(d.confidence, Confidence::Medium);
    let r = d.recommendation.unwrap();
    assert_eq!(r.flow, "sv-block");
    assert!(r.extra_flows.contains(&"stripe-minions".to_string()));
    assert!(r.extra_flows.contains(&"sv-regression".to_string()));
}

#[test]
fn f23_web_app_with_vendored_ip() {
    let d = vite_react()
        .with(Fx::new().many("third_party/ip", "x", "sv", 20))
        .run();
    assert_eq!(d.kind, ProjectKind::WebApp);
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(d.scan.vendored, 20);
    assert_eq!(flow(&d), "prism-e2e");
}

#[test]
fn f24_web_app_with_two_stray_v_files() {
    let d = vite_react().file("docs/a.v", "").file("docs/b.v", "").run();
    assert_eq!(d.kind, ProjectKind::WebApp);
    assert_eq!(d.confidence, Confidence::High);
    assert_eq!(flow(&d), "prism-e2e");
}

#[test]
fn f25_empty_folder() {
    let d = Fx::new().run();
    assert_eq!(d.kind, ProjectKind::Unknown);
    assert_eq!(d.confidence, Confidence::Low);
    assert!(d.recommendation.is_none());
    assert!(d.candidates.is_empty());
}

#[test]
fn f26_docs_only() {
    let d = Fx::new()
        .file("README.md", "")
        .file("docs/spec.md", "")
        .run();
    assert_eq!(d.kind, ProjectKind::Unknown);
    assert_eq!(d.confidence, Confidence::Low);
    assert!(d.recommendation.is_none());
}

#[test]
fn f27_rust_binary_with_a_library_no_arguments_crate() {
    let d = Fx::new()
        .file("Cargo.toml", "[package]\nname = \"x\"\n")
        .file("src/main.rs", "fn main() {}")
        .file("src/lib.rs", "")
        .run();
    assert_eq!(d.kind, ProjectKind::Cli);
    assert_eq!(score_of(&d, ProjectKind::Cli), Some(40));
    assert_eq!(d.confidence, Confidence::Medium);
    assert_eq!(flow(&d), "prism-e2e");
}

#[test]
fn f28_two_kinds_tied_asks() {
    let d = Fx::new()
        .file(
            "package.json",
            r#"{"dependencies":{"react":"^18"},"bin":{"x":"x.js"}}"#,
        )
        .run();
    assert_eq!(score_of(&d, ProjectKind::WebApp), Some(40));
    assert_eq!(score_of(&d, ProjectKind::Cli), Some(40));
    assert_eq!(d.kind, ProjectKind::WebApp);
    assert_eq!(d.confidence, Confidence::Low);
    assert!(d.recommendation.is_none());
    // The top three carry reasons, so the UI can ask well.
    assert!(d.candidates.iter().all(|c| !c.reasons.is_empty()));
}

// ---- precedence rules: each test fails without its rule ---------------------------------------

#[test]
fn x1_kernel_tree_zeroes_the_kinds_it_contains() {
    let d = kernel_paths(500)
        .file("platformio.ini", "")
        .file("src/main.rs", "")
        .file("package.json", r#"{"dependencies":{"react":"1"},"bin":{}}"#)
        .run();
    assert_eq!(d.kind, ProjectKind::KernelSubsystem);
    for k in [
        ProjectKind::EmbeddedFirmware,
        ProjectKind::Cli,
        ProjectKind::Library,
        ProjectKind::WebApp,
    ] {
        assert_eq!(score_of(&d, k), None, "{k:?}");
    }
}

#[test]
fn x2_desktop_marker_moves_web_signals() {
    let d = vite_react().with(tauri_conf()).run();
    assert_eq!(score_of(&d, ProjectKind::WebApp), None);
    let desktop = &d.candidates[0];
    assert!(desktop.reasons.iter().any(|r| r.signal == "D1"));
    assert_eq!(desktop.score, 100);
}

#[test]
fn x3_firmware_lowers_cli_and_library() {
    let fx = Fx::new()
        .file("platformio.ini", "")
        .file("Cargo.toml", "[dependencies]\nclap = \"4\"\n")
        .file("src/main.rs", "fn main() {}");
    let d = fx.run();
    assert_eq!(d.kind, ProjectKind::EmbeddedFirmware);
    // Without X3 the CLI would have 65.
    assert_eq!(score_of(&d, ProjectKind::Cli), Some(35));
}

#[test]
fn x4_tui_lowers_cli() {
    // Covered by the fixture 13 score of 20; here the same with a Python TUI.
    let d = Fx::new()
        .file(
            "pyproject.toml",
            "[project]\ndependencies = [\"textual\"]\n[project.scripts]\nx = \"x:y\"\n",
        )
        .run();
    assert_eq!(d.kind, ProjectKind::TuiApp);
    assert_eq!(score_of(&d, ProjectKind::Cli), Some(25));
}

#[test]
fn x5_apps_lower_cli_and_library() {
    let d = vite_react()
        .file("Cargo.toml", "")
        .file("src/main.rs", "")
        .run();
    assert_eq!(d.kind, ProjectKind::WebApp);
    // C1a 30 - 20; C5 does not apply (web is 20 or more).
    assert_eq!(score_of(&d, ProjectKind::Cli), Some(10));
}

#[test]
fn x6_a_cut_short_scan_with_few_paths_loses_a_fifth() {
    let paths: Vec<&str> = vec!["a.kicad_pcb", "a.kicad_sch", "a.kicad_pro"];
    let read = |_: &str| None;
    let whole = detect_inner(&paths, false, "walk", &read, &[], None);
    let cut = detect_inner(&paths, true, "walk", &read, &[], None);
    assert_eq!(whole.candidates[0].score, 100);
    assert_eq!(cut.candidates[0].score, 80);
    assert!(cut.scan.truncated);
}

// ---- other behaviour --------------------------------------------------------------------------

#[test]
fn truncation_past_the_cap_still_finds_shallow_manifests() {
    let mut fx = Fx::new();
    for i in 0..100_000 {
        fx.0.push((format!("a/b/c/d/e{}/f{i}.txt", i % 300), String::new()));
    }
    fx = fx.with(vite_react());
    let d = fx.run();
    assert!(d.scan.truncated);
    assert!(d.scan.files_classified <= MAX_FILES);
    assert_eq!(d.scan.files_listed, 100_000 + 7);
    assert_eq!(d.kind, ProjectKind::WebApp);
}

#[test]
fn same_paths_in_another_order_give_the_same_detection() {
    let mut fx = asic()
        .file("fw/platformio.ini", "")
        .file("fw/src/main.c", "")
        .file("package.json", "{}");
    let mut a = fx.run();
    fx.0.reverse();
    let mut b = fx.run();
    a.scan.elapsed_ms = 0;
    b.scan.elapsed_ms = 0;
    assert_eq!(a, b);
    fx.0.rotate_left(3);
    let mut c = fx.run();
    c.scan.elapsed_ms = 0;
    assert_eq!(a, c);
}

#[test]
fn rtl_without_the_sv_pack_says_not_installed() {
    let d = asic().run();
    assert_eq!(
        d.recommendation.as_ref().unwrap().pack_state,
        PackState::NotInstalled
    );
    assert!(!d.recommendation.unwrap().usable());
}

#[test]
fn rtl_with_an_unapproved_pack_needs_approval() {
    let d = asic().run_with(&[pack("sv", PackState::NeedsApproval)]);
    let r = d.recommendation.clone().unwrap();
    assert_eq!(r.pack_state, PackState::NeedsApproval);
    assert!(!r.usable());
    assert!(d.summary().contains("needs your approval"));
}

#[test]
fn rtl_with_an_approved_pack_is_usable() {
    let d = asic().run_with(&[pack("sv", PackState::Installed)]);
    let r = d.recommendation.clone().unwrap();
    assert!(r.usable());
    assert!(d.summary().contains("Suggested flow: sv-block"));
}

#[test]
fn fpga_and_vhdl_get_the_target_note() {
    let d = Fx::new()
        .many("rtl", "a", "sv", 3)
        .file("top.xdc", "")
        .run();
    assert_eq!(d.subkind.as_deref(), Some("fpga"));
    assert_eq!(
        d.recommendation.unwrap().note.as_deref(),
        Some("detect/hdl-target")
    );
}

#[test]
fn summary_names_kind_reasons_and_flow() {
    let s = vite_react().run().summary();
    assert!(s.starts_with("This looks like a web app project ("), "{s}");
    assert!(s.contains("Suggested flow: prism-e2e."), "{s}");
}

#[test]
fn summary_of_a_low_confidence_result_lists_guesses() {
    let d = Fx::new()
        .file(
            "package.json",
            r#"{"dependencies":{"react":"^18"},"bin":{"x":"x.js"}}"#,
        )
        .run();
    let s = d.summary();
    assert!(s.contains("cannot tell"), "{s}");
    assert!(s.contains("web app") && s.contains("command-line"), "{s}");
}

#[test]
fn summary_is_empty_for_an_unknown_kind() {
    assert_eq!(Fx::new().run().summary(), "");
}

#[test]
fn prose_does_not_count_as_a_dependency() {
    assert!(has_dep("\"react\": \"^18\"", "react"));
    assert!(has_dep("tauri = { version = \"2\" }", "tauri"));
    assert!(has_dep("[dependencies.tauri]\n", "tauri"));
    assert!(has_dep("django>=4\n", "django"));
    assert!(!has_dep("react-dom", "react"));
    assert!(!has_dep("we use react to render", "react"));
    assert!(!has_dep("\"name\": \"react-app\"", "react"));
}

#[test]
fn whole_words_only() {
    assert!(has_word("\tvcs -f x", "vcs"));
    assert!(!has_word("mycvsx", "vcs"));
    assert!(has_word("jg -tcl", "jg"));
    assert!(!has_word("jgx", "jg"));
}

#[test]
fn json_keys_are_keys() {
    assert!(json_key(r#"{"bin": {"x": 1}}"#, "bin"));
    assert!(!json_key(r#"{"scripts": {"a": "bin"}}"#, "bin"));
    assert!(json_key_true(r#"{"private": true}"#, "private"));
    assert!(!json_key_true(r#"{"private": false}"#, "private"));
}

#[test]
fn languages_are_by_file_count_at_most_three() {
    let d = Fx::new()
        .many("src", "a", "rs", 5)
        .many("web", "a", "ts", 3)
        .many("scripts", "a", "py", 2)
        .many("c", "a", "c", 1)
        .run();
    assert_eq!(d.languages, vec!["Rust", "TypeScript", "Python"]);
}

#[test]
fn at_most_24_probes_are_read() {
    let mut fx = Fx::new().file("package.json", "{}");
    for i in 0..40 {
        fx = fx.file(&format!("p{i}/package.json"), "{}");
        fx = fx.file(&format!("p{i}/Cargo.toml"), "");
    }
    let count = std::cell::Cell::new(0);
    let paths: Vec<&str> = fx.0.iter().map(|(p, _)| p.as_str()).collect();
    let read = |_: &str| {
        count.set(count.get() + 1);
        Some(Vec::new())
    };
    let d = detect_from_paths(&paths, &read, &[]);
    assert!(count.get() <= MAX_PROBES);
    assert_eq!(d.scan.probes, count.get());
}

#[test]
fn reasons_are_at_most_six_and_heaviest_first() {
    let d = asic().run();
    let reasons = &d.candidates[0].reasons;
    assert!(reasons.len() <= 6);
    assert!(reasons.windows(2).all(|w| w[0].weight >= w[1].weight));
}

#[test]
fn json_output_round_trips() {
    let d = asic().run();
    let text = serde_json::to_string(&d).unwrap();
    assert!(text.contains("\"kind\":\"rtl\""));
    assert!(text.contains("\"pack_state\":\"not_installed\""));
    let back: Detection = serde_json::from_str(&text).unwrap();
    assert_eq!(back, d);
}

// ---- real folders ----------------------------------------------------------------------------

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn a_plain_folder_is_walked_breadth_first() {
    let dir = crate::test_tmp::make("detect-walk");
    write(
        &dir,
        "package.json",
        r#"{"dependencies":{"react":"1","vite":"1"}}"#,
    );
    write(&dir, "vite.config.ts", "");
    write(&dir, "node_modules/x/index.js", "");
    for i in 0..4 {
        write(&dir, &format!("src/C{i}.tsx"), "");
    }
    let d = detect(&dir);
    assert_eq!(d.scan.source, "walk");
    assert_eq!(d.kind, ProjectKind::WebApp);
    assert_eq!(d.scan.files_listed, 6);
}

#[test]
fn a_git_repository_is_listed_from_the_index() {
    let dir = crate::test_tmp::make("detect-git");
    write(&dir, "Cargo.toml", "[dependencies]\nclap = \"4\"\n");
    write(&dir, "src/main.rs", "fn main() {}");
    crate::gitread::init_repo(&dir).unwrap();
    crate::gitread::commit_all(&dir, "init").unwrap();
    // An untracked file is not listed (the index only).
    write(&dir, "untracked.txt", "");
    let d = detect(&dir);
    assert_eq!(d.scan.source, "git_index");
    assert_eq!(d.scan.files_listed, 2);
    assert_eq!(d.kind, ProjectKind::Cli);
}

#[test]
fn a_fresh_git_init_with_an_empty_index_falls_back_to_the_walk() {
    let dir = crate::test_tmp::make("detect-fresh");
    crate::gitread::init_repo(&dir).unwrap();
    write(&dir, "board.kicad_pcb", "");
    write(&dir, "board.kicad_sch", "");
    let d = detect(&dir);
    assert_eq!(d.scan.source, "walk");
    assert_eq!(d.kind, ProjectKind::Pcb);
}

#[test]
fn a_reasons_file_in_the_folder_changes_the_wording() {
    let dir = crate::test_tmp::make("detect-words");
    write(&dir, "board.kicad_pcb", "");
    write(&dir, REASONS_REL_PATH, "P1: custom wording {{what}}\n");
    let d = detect(&dir);
    assert!(d.candidates[0].reasons[0]
        .text
        .starts_with("custom wording"));
}

// ---- speed -----------------------------------------------------------------------------------

fn big_paths(n: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(n + 8);
    out.push("package.json".to_string());
    out.push("Cargo.toml".to_string());
    out.push("src/main.rs".to_string());
    for i in 0..n {
        out.push(format!("src/m{}/sub{}/file{i}.rs", i % 200, i % 17));
    }
    out.sort();
    out
}

#[test]
#[cfg_attr(debug_assertions, ignore = "timing is only meaningful in release")]
fn classification_of_36000_paths_takes_under_60_ms() {
    let owned = big_paths(36_000);
    let paths: Vec<&str> = owned.iter().map(String::as_str).collect();
    let read = |p: &str| {
        Some(if p == "Cargo.toml" {
            b"[dependencies]\nclap = \"4\"\n".to_vec()
        } else {
            Vec::new()
        })
    };
    let _warm = detect_from_paths(&paths, &read, &[]);
    let started = Instant::now();
    let d = detect_from_paths(&paths, &read, &[]);
    let took = started.elapsed();
    assert_eq!(d.kind, ProjectKind::Cli);
    assert!(took < Duration::from_millis(60), "took {took:?}");
}

/// A 36,000-file git repository in a temp folder; `detect` under 200 ms (release, warm cache).
#[test]
#[ignore = "builds a 36,000-file repository; run with --ignored in a release build"]
fn detect_on_a_36000_file_git_repository_takes_under_200_ms() {
    let dir = crate::test_tmp::make("detect-36k");
    write(&dir, "Cargo.toml", "[dependencies]\nclap = \"4\"\n");
    write(&dir, "src/main.rs", "fn main() {}");
    for i in 0..36_000 {
        write(&dir, &format!("src/m{}/f{i}.rs", i % 300), "");
    }
    crate::gitread::init_repo(&dir).unwrap();
    crate::gitread::commit_all(&dir, "init").unwrap();
    let _warm = detect(&dir);
    let started = Instant::now();
    let d = detect(&dir);
    let took = started.elapsed();
    assert_eq!(d.scan.source, "git_index");
    assert!(d.scan.files_listed >= 36_000);
    assert_eq!(d.kind, ProjectKind::Cli);
    assert!(took < Duration::from_millis(200), "took {took:?}");
}
