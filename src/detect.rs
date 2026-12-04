//! Project-kind detection: look at a folder, guess what kind of project it is and recommend a flow.
//!
//! Path based and deterministic. The scan reads the git index (`--cached` equivalent, in process
//! with libgit2: no child process, no stat of the tree) or, outside git, a capped breadth-first
//! walk, then reads at most [`MAX_PROBES`] small files. It never calls a pack and never applies a
//! flow: it recommends, a person confirms. See `detect_from_paths` for the pure core.
//!
//! The reason texts come from `.prism/prompts/detect/reasons.md` (one line per signal id); the
//! weights, thresholds and precedence rules are the specification's.

use crate::packs::{self, Trust};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::Path;
use std::time::{Duration, Instant};

/// Paths examined; further paths are counted, not classified.
pub const MAX_FILES: usize = 40_000;
/// Path components counted; deeper paths are only counted as `deep`.
pub const MAX_DEPTH: usize = 8;
/// Components (folders) looked at for directory-name signals.
pub const DIR_DEPTH: usize = 3;
/// Files read.
pub const MAX_PROBES: usize = 24;
/// Bytes read from the start of each probe.
pub const PROBE_BYTES: usize = 32 * 1024;
/// Soft limit of the walk outside git.
pub const DEADLINE: Duration = Duration::from_millis(150);

/// A recommendation needs this score and this lead over the next kind.
pub const RECOMMEND_SCORE: u8 = 60;
pub const RECOMMEND_LEAD: u8 = 25;
/// A preselection needs this score and this lead.
pub const PRESELECT_SCORE: u8 = 40;
pub const PRESELECT_LEAD: u8 = 15;
/// Below this score the kind is unknown.
pub const UNKNOWN_BELOW: u8 = 20;
/// A kind of a second family at this score makes the project mixed.
pub const MIXED_SCORE: u8 = 40;

const VENDOR_DIRS: &[&str] = &[
    "third_party",
    "vendor",
    "external",
    "extern",
    "deps",
    "submodules",
    "node_modules",
    ".git",
    ".prism",
];

/// The flow a person gets when nothing better is recommended (the wizard's default).
pub const DEFAULT_FLOW: &str = "prism-e2e";

/// Where the reason texts live.
pub const REASONS_REL_PATH: &str = ".prism/prompts/detect/reasons.md";

// ---------------------------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectKind {
    WebApp,
    DesktopApp,
    TuiApp,
    Cli,
    Library,
    EmbeddedFirmware,
    KernelSubsystem,
    Rtl,
    Pcb,
    Cad3d,
    Unknown,
}

impl ProjectKind {
    /// The snake_case name used in JSON.
    pub fn id(self) -> &'static str {
        match self {
            ProjectKind::WebApp => "web_app",
            ProjectKind::DesktopApp => "desktop_app",
            ProjectKind::TuiApp => "tui_app",
            ProjectKind::Cli => "cli",
            ProjectKind::Library => "library",
            ProjectKind::EmbeddedFirmware => "embedded_firmware",
            ProjectKind::KernelSubsystem => "kernel_subsystem",
            ProjectKind::Rtl => "rtl",
            ProjectKind::Pcb => "pcb",
            ProjectKind::Cad3d => "cad3d",
            ProjectKind::Unknown => "unknown",
        }
    }

    /// The name shown to a person ("This looks like a <label> project").
    pub fn label(self) -> &'static str {
        match self {
            ProjectKind::WebApp => "web app",
            ProjectKind::DesktopApp => "desktop app",
            ProjectKind::TuiApp => "terminal UI",
            ProjectKind::Cli => "command-line",
            ProjectKind::Library => "library",
            ProjectKind::EmbeddedFirmware => "embedded firmware",
            ProjectKind::KernelSubsystem => "kernel subsystem",
            ProjectKind::Rtl => "RTL (SystemVerilog)",
            ProjectKind::Pcb => "PCB",
            ProjectKind::Cad3d => "3D model",
            ProjectKind::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    /// The signal id, e.g. `R4`.
    pub signal: String,
    pub weight: i16,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub kind: ProjectKind,
    pub subkind: Option<String>,
    pub score: u8,
    /// Highest weight first, at most 6.
    pub reasons: Vec<Reason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackState {
    /// A built-in flow covers this kind.
    NotNeeded,
    /// Found and approved.
    Installed,
    /// Found, hash not pinned or changed.
    NeedsApproval,
    /// Exists, not on this machine.
    NotInstalled,
    /// A future pack.
    NotAvailableYet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recommendation {
    /// Workflow id of the default flow; empty when no flow exists for the kind yet.
    pub flow: String,
    pub extra_flows: Vec<String>,
    pub tdd: bool,
    pub test_strategy: Option<String>,
    pub scaffold: Option<String>,
    pub domain_profile: Option<String>,
    pub pack: Option<String>,
    pub pack_state: PackState,
    pub needs_scope: bool,
    /// Key of one caveat line in `detect/reasons.md`.
    pub note: Option<String>,
}

impl Recommendation {
    /// True when the recommended flow can be used now: it exists and its pack, if any, is
    /// installed and approved.
    pub fn usable(&self) -> bool {
        !self.flow.is_empty()
            && matches!(self.pack_state, PackState::NotNeeded | PackState::Installed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanStats {
    /// `git_index`, `walk` or `paths`.
    pub source: String,
    pub files_listed: usize,
    pub files_classified: usize,
    pub vendored: usize,
    pub truncated: bool,
    pub probes: usize,
    pub elapsed_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detection {
    pub kind: ProjectKind,
    pub subkind: Option<String>,
    pub confidence: Confidence,
    /// The top three, best first.
    pub candidates: Vec<Candidate>,
    /// Best kinds of the other families that scored 40 or more.
    pub secondary: Vec<ProjectKind>,
    /// `None` for an unknown kind or low confidence.
    pub recommendation: Option<Recommendation>,
    /// By file count, at most 3.
    pub languages: Vec<String>,
    pub scan: ScanStats,
}

/// What is installed, as far as detection cares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackStatus {
    pub id: String,
    pub state: PackState,
}

// ---------------------------------------------------------------------------------------------
// Extension and flag tables
// ---------------------------------------------------------------------------------------------

/// Index of an extension counter.
#[derive(Clone, Copy)]
#[repr(usize)]
enum X {
    Sv,
    Svh,
    V,
    Vh,
    Vhd,
    Vhdl,
    Sdc,
    Upf,
    Lib,
    Lef,
    Xdc,
    Qsf,
    Qpf,
    Xpr,
    Lpf,
    Pcf,
    F,
    Vc,
    Flist,
    Core,
    Sby,
    Tsx,
    Jsx,
    Vue,
    Svelte,
    Ld,
    Ino,
    Ioc,
    Svd,
    Vo,
    KicadPcb,
    KicadSch,
    KicadPro,
    KicadMod,
    PcbDoc,
    SchDoc,
    PrjPcb,
    Brd,
    Sch,
    Gbr,
    Gtl,
    Gbl,
    Gto,
    Drl,
    Scad,
    Fcstd,
    F3d,
    F3z,
    Step,
    Stp,
    Stl,
    Mf3,
    Md,
    Py,
    Rs,
    Ts,
    Js,
    Go,
    C,
    H,
    Cpp,
    Hpp,
    Cc,
    Java,
    Kt,
    Swift,
    Rb,
    Cs,
}

const X_COUNT: usize = X::Cs as usize + 1;

fn ext_index(ext: &str) -> Option<X> {
    Some(match ext {
        "sv" => X::Sv,
        "svh" => X::Svh,
        "v" => X::V,
        "vh" => X::Vh,
        "vhd" => X::Vhd,
        "vhdl" => X::Vhdl,
        "sdc" => X::Sdc,
        "upf" => X::Upf,
        "lib" => X::Lib,
        "lef" => X::Lef,
        "xdc" => X::Xdc,
        "qsf" => X::Qsf,
        "qpf" => X::Qpf,
        "xpr" => X::Xpr,
        "lpf" => X::Lpf,
        "pcf" => X::Pcf,
        "f" => X::F,
        "vc" => X::Vc,
        "flist" => X::Flist,
        "core" => X::Core,
        "sby" => X::Sby,
        "tsx" => X::Tsx,
        "jsx" => X::Jsx,
        "vue" => X::Vue,
        "svelte" => X::Svelte,
        "ld" => X::Ld,
        "ino" => X::Ino,
        "ioc" => X::Ioc,
        "svd" => X::Svd,
        "vo" => X::Vo,
        "kicad_pcb" => X::KicadPcb,
        "kicad_sch" => X::KicadSch,
        "kicad_pro" => X::KicadPro,
        "kicad_mod" => X::KicadMod,
        "pcbdoc" => X::PcbDoc,
        "schdoc" => X::SchDoc,
        "prjpcb" => X::PrjPcb,
        "brd" => X::Brd,
        "sch" => X::Sch,
        "gbr" => X::Gbr,
        "gtl" => X::Gtl,
        "gbl" => X::Gbl,
        "gto" => X::Gto,
        "drl" => X::Drl,
        "scad" => X::Scad,
        "fcstd" => X::Fcstd,
        "f3d" => X::F3d,
        "f3z" => X::F3z,
        "step" => X::Step,
        "stp" => X::Stp,
        "stl" => X::Stl,
        "3mf" => X::Mf3,
        "md" => X::Md,
        "py" => X::Py,
        "rs" => X::Rs,
        "ts" => X::Ts,
        "js" => X::Js,
        "go" => X::Go,
        "c" => X::C,
        "h" => X::H,
        "cpp" => X::Cpp,
        "hpp" => X::Hpp,
        "cc" => X::Cc,
        "java" => X::Java,
        "kt" => X::Kt,
        "swift" => X::Swift,
        "rb" => X::Rb,
        "cs" => X::Cs,
        _ => return None,
    })
}

/// Extensions that count as source files (signal tables and the general list). `.v` and `.vh`
/// are handled apart (Coq).
const SOURCE_EXTS: &[X] = &[
    X::Sv,
    X::Svh,
    X::Vhd,
    X::Vhdl,
    X::Tsx,
    X::Jsx,
    X::Vue,
    X::Svelte,
    X::Ino,
    X::Scad,
    X::Py,
    X::Rs,
    X::Ts,
    X::Js,
    X::Go,
    X::C,
    X::H,
    X::Cpp,
    X::Hpp,
    X::Cc,
    X::Java,
    X::Kt,
    X::Swift,
    X::Rb,
    X::Cs,
];

const CAD_EXTS: &[X] = &[
    X::Scad,
    X::Fcstd,
    X::F3d,
    X::F3z,
    X::Step,
    X::Stp,
    X::Stl,
    X::Mf3,
];

/// File counts per language name, for `languages`.
const LANGUAGES: &[(&str, &[X])] = &[
    ("Rust", &[X::Rs]),
    ("TypeScript", &[X::Ts, X::Tsx]),
    ("JavaScript", &[X::Js, X::Jsx]),
    ("Python", &[X::Py]),
    ("Go", &[X::Go]),
    ("C", &[X::C, X::H]),
    ("C++", &[X::Cpp, X::Hpp, X::Cc]),
    ("Java", &[X::Java]),
    ("Kotlin", &[X::Kt]),
    ("Swift", &[X::Swift]),
    ("Ruby", &[X::Rb]),
    ("C#", &[X::Cs]),
    ("SystemVerilog", &[X::Sv, X::Svh]),
    ("Verilog", &[X::V, X::Vh]),
    ("VHDL", &[X::Vhd, X::Vhdl]),
];

// ---------------------------------------------------------------------------------------------
// Scan
// ---------------------------------------------------------------------------------------------

/// The `cap` shallowest paths (by depth, then name) of one kind of probe file.
#[derive(Default)]
struct Shallow<'a> {
    cap: usize,
    items: Vec<(usize, &'a str)>,
}

impl<'a> Shallow<'a> {
    fn new(cap: usize) -> Self {
        Self {
            cap,
            items: Vec::new(),
        }
    }

    fn add(&mut self, path: &'a str) {
        let depth = path.bytes().filter(|b| *b == b'/').count();
        self.items.push((depth, path));
        if self.items.len() > self.cap {
            self.items.sort_unstable();
            self.items.truncate(self.cap);
        }
    }

    fn paths(&self) -> Vec<&'a str> {
        let mut items = self.items.clone();
        items.sort_unstable();
        items.into_iter().map(|(_, p)| p).collect()
    }

    fn first(&self) -> Option<&'a str> {
        self.items.iter().min().map(|(_, p)| *p)
    }
}

/// One counter per extension of [`X`].
struct Counts([u32; X_COUNT]);

impl Default for Counts {
    fn default() -> Self {
        Counts([0; X_COUNT])
    }
}

#[derive(Default)]
struct Facts<'a> {
    ext: Counts,
    classified: usize,
    vendored: usize,
    deep: usize,

    // Directory-name flags.
    d_rtl: Option<&'a str>,
    d_tb: Option<&'a str>,
    d_syn: Option<&'a str>,
    d_firmware: bool,
    d_test: bool,
    d_templates_static: bool,
    d_examples: bool,
    d_include: bool,

    // File flags.
    coq: bool,
    verible_rules: bool,
    bender: bool,
    tauri_conf: Option<&'a str>,
    root_pkg: bool,
    index_html: Option<&'a str>,
    web_config: Option<&'a str>,
    e2e_config: Option<&'a str>,
    manage_py: bool,
    gemfile: bool,
    root_main_rs: bool,
    root_lib_rs: bool,
    main_go_root: bool,
    main_go_cmd: bool,
    main_go_any: bool,
    main_py: bool,
    pkg_init: bool,
    py_typed: bool,
    py_project: bool,
    py_files: [bool; 4],
    go_mod: bool,
    cmake: bool,
    platformio: Shallow<'a>,
    west_yml: bool,
    prj_conf: bool,
    sdkconfig: bool,
    memory_x: bool,
    freertos: bool,
    openocd: bool,
    startup_asm: bool,
    kconfig: bool,
    maintainers: bool,
    checkpatch: bool,
    include_linux: bool,
    arch_dir: bool,
    kbuild: bool,
    dkms: bool,
    fp_lib: bool,
    ld_shallow: bool,

    pkg: Shallow<'a>,
    cargo: Shallow<'a>,
    makefiles: Shallow<'a>,
    filelists: Shallow<'a>,
    cargo_cfg: Shallow<'a>,
    brd: Vec<&'a str>,
    sch: Vec<&'a str>,
}

fn depth_of(path: &str) -> usize {
    path.bytes().filter(|b| *b == b'/').count() + 1
}

/// Lower-cases `s` into `buf`; `None` when it does not fit.
fn lower<'b>(s: &str, buf: &'b mut [u8; 24]) -> Option<&'b str> {
    let bytes = s.as_bytes();
    if bytes.len() > buf.len() {
        return None;
    }
    for (i, b) in bytes.iter().enumerate() {
        buf[i] = b.to_ascii_lowercase();
    }
    std::str::from_utf8(&buf[..bytes.len()]).ok()
}

fn dir_signal<'a>(f: &mut Facts<'a>, dir: &'a str, position: usize) {
    let mut buf = [0u8; 24];
    let Some(name) = lower(dir, &mut buf) else {
        return;
    };
    match name {
        "rtl" | "hdl" => f.d_rtl = f.d_rtl.or(Some(dir)),
        "tb" | "verif" | "dv" | "testbench" => f.d_tb = f.d_tb.or(Some(dir)),
        "syn" | "synth" | "formal" | "constraints" => f.d_syn = f.d_syn.or(Some(dir)),
        "firmware" => f.d_firmware = true,
        "test" | "tests" => f.d_test = true,
        "templates" | "static" => f.d_templates_static = true,
        "examples" => f.d_examples = true,
        "include" if position == 0 => f.d_include = true,
        _ => {}
    }
}

fn classify<'a>(paths: &[&'a str]) -> Facts<'a> {
    let mut f = Facts {
        pkg: Shallow::new(3),
        cargo: Shallow::new(4),
        makefiles: Shallow::new(6),
        filelists: Shallow::new(4),
        cargo_cfg: Shallow::new(1),
        platformio: Shallow::new(1),
        ..Facts::default()
    };
    let mut last_dir = "\u{0}";
    let mut last_vendored = false;
    for &path in paths {
        let (dir, base) = match path.rfind('/') {
            Some(i) => (&path[..i], &path[i + 1..]),
            None => ("", path),
        };
        let comps = depth_of(path);
        // Folder checks are done once per run of files in the same folder (the lists are sorted).
        if dir != last_dir {
            last_vendored = dir.split('/').any(|c| VENDOR_DIRS.contains(&c));
            if !last_vendored && comps <= MAX_DEPTH {
                for (i, c) in dir.split('/').take(DIR_DEPTH).enumerate() {
                    if !c.is_empty() {
                        dir_signal(&mut f, c, i);
                    }
                }
            }
            last_dir = dir;
        }
        if last_vendored {
            f.vendored += 1;
            continue;
        }
        if comps > MAX_DEPTH {
            f.deep += 1;
            continue;
        }
        f.classified += 1;
        let ext = base.rfind('.').filter(|i| *i > 0).map(|i| &base[i + 1..]);
        let mut ext_buf = [0u8; 24];
        let ext_lower = ext.and_then(|e| lower(e, &mut ext_buf));
        if let Some(x) = ext_lower.and_then(ext_index) {
            f.ext.0[x as usize] += 1;
            match x {
                X::F | X::Vc | X::Flist => f.filelists.add(path),
                X::Brd => {
                    if f.brd.len() < 512 {
                        f.brd.push(&path[..path.len() - 4]);
                    }
                }
                X::Sch => {
                    if f.sch.len() < 512 {
                        f.sch.push(&path[..path.len() - 4]);
                    }
                }
                X::Ld if comps <= 3 => f.ld_shallow = true,
                _ => {}
            }
        }
        if comps == 1 {
            match base {
                "package.json" => {
                    f.root_pkg = true;
                    f.pkg.add(path);
                }
                "pyproject.toml" => {
                    f.py_project = true;
                    f.py_files[0] = true;
                }
                "setup.cfg" => {
                    f.py_project = true;
                    f.py_files[1] = true;
                }
                "setup.py" => {
                    f.py_project = true;
                    f.py_files[2] = true;
                }
                "requirements.txt" => f.py_files[3] = true,
                "go.mod" => f.go_mod = true,
                "CMakeLists.txt" => f.cmake = true,
                "Gemfile" => f.gemfile = true,
                "manage.py" => f.manage_py = true,
                "main.go" => {
                    f.main_go_root = true;
                    f.main_go_any = true;
                }
                "Kconfig" => f.kconfig = true,
                "MAINTAINERS" => f.maintainers = true,
                "index.html" => f.index_html = f.index_html.or(Some(path)),
                _ => {}
            }
        } else if base == "package.json" {
            f.pkg.add(path);
        }
        match base {
            "Cargo.toml" => f.cargo.add(path),
            "Makefile" | "makefile" | "GNUmakefile"
                if matches!(
                    dir,
                    "" | "rtl" | "sim" | "tb" | "verif" | "dv" | "syn" | "scripts"
                ) =>
            {
                f.makefiles.add(path)
            }
            "platformio.ini" => f.platformio.add(path),
            "west.yml" => f.west_yml = true,
            "prj.conf" => f.prj_conf = true,
            "sdkconfig" | "sdkconfig.defaults" => f.sdkconfig = true,
            "memory.x" => f.memory_x = true,
            "FreeRTOSConfig.h" => f.freertos = true,
            "openocd.cfg" => f.openocd = true,
            "Kbuild" => f.kbuild = true,
            "dkms.conf" => f.dkms = true,
            "fp-lib-table" | "sym-lib-table" => f.fp_lib = true,
            "_CoqProject" | "v.mod" => f.coq = true,
            "Bender.yml" => f.bender = true,
            ".rules.verible_lint" => f.verible_rules = true,
            "main.go" => {
                f.main_go_any = true;
                let mut parts = path.split('/');
                if parts.next() == Some("cmd") && parts.count() == 2 {
                    f.main_go_cmd = true;
                }
            }
            "__main__.py" => f.main_py = true,
            "__init__.py" if comps <= 3 => f.pkg_init = true,
            "py.typed" => f.py_typed = true,
            "tauri.conf.json" | "tauri.conf.json5" if comps <= 3 => {
                f.tauri_conf = f.tauri_conf.or(Some(path))
            }
            "index.html" if path == "public/index.html" || path == "src/index.html" => {
                f.index_html = f.index_html.or(Some(path))
            }
            "config.toml" if path.ends_with(".cargo/config.toml") && comps <= 3 => {
                f.cargo_cfg.add(path)
            }
            "main.rs" if path == "src/main.rs" => f.root_main_rs = true,
            "lib.rs" if path == "src/lib.rs" => f.root_lib_rs = true,
            "checkpatch.pl" if path == "scripts/checkpatch.pl" => f.checkpatch = true,
            "angular.json" => f.web_config = f.web_config.or(Some(path)),
            _ => {
                if base.starts_with("vite.config.")
                    || base.starts_with("next.config.")
                    || base.starts_with("svelte.config.")
                    || base.starts_with("nuxt.config.")
                {
                    f.web_config = f.web_config.or(Some(path));
                } else if base.starts_with("playwright.config.")
                    || base.starts_with("cypress.config.")
                {
                    f.e2e_config = f.e2e_config.or(Some(path));
                } else if ext_lower == Some("s")
                    && base.len() > 8
                    && base.as_bytes()[..8].eq_ignore_ascii_case(b"startup_")
                {
                    f.startup_asm = true;
                }
            }
        }
        if path.starts_with("include/linux/") {
            f.include_linux = true;
        }
        if path.starts_with("arch/") {
            f.arch_dir = true;
        }
    }
    f
}

// ---------------------------------------------------------------------------------------------
// Probes
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct ProbeData {
    /// The root package.json.
    pkg_root: String,
    pkg_all: String,
    cargo_all: String,
    cargo_cfg: String,
    py_all: String,
    go_mod: String,
    cmake: String,
    gemfile: String,
    makefiles: String,
    filelists: String,
    main_rs: String,
    platformio: String,
    count: usize,
}

fn run_probes(f: &Facts<'_>, read: &dyn Fn(&str) -> Option<Vec<u8>>) -> ProbeData {
    let mut d = ProbeData::default();
    let mut budget = MAX_PROBES;
    let fetch = |path: &str, budget: &mut usize| -> Option<String> {
        if *budget == 0 {
            return None;
        }
        *budget -= 1;
        let bytes = read(path)?;
        let cut = bytes.len().min(PROBE_BYTES);
        Some(String::from_utf8_lossy(&bytes[..cut]).into_owned())
    };
    for p in f.pkg.paths() {
        if let Some(t) = fetch(p, &mut budget) {
            if p == "package.json" {
                d.pkg_root = t.clone();
            }
            d.pkg_all.push_str(&t);
            d.pkg_all.push('\n');
        }
    }
    for p in f.cargo.paths() {
        if let Some(t) = fetch(p, &mut budget) {
            d.cargo_all.push_str(&t);
            d.cargo_all.push('\n');
        }
    }
    for (i, name) in [
        "pyproject.toml",
        "setup.cfg",
        "setup.py",
        "requirements.txt",
    ]
    .iter()
    .enumerate()
    {
        if f.py_files[i] {
            if let Some(t) = fetch(name, &mut budget) {
                d.py_all.push_str(&t.to_ascii_lowercase());
                d.py_all.push('\n');
            }
        }
    }
    if f.go_mod {
        d.go_mod = fetch("go.mod", &mut budget).unwrap_or_default();
    }
    if f.cmake {
        d.cmake = fetch("CMakeLists.txt", &mut budget)
            .unwrap_or_default()
            .to_ascii_lowercase();
    }
    if f.gemfile {
        d.gemfile = fetch("Gemfile", &mut budget)
            .unwrap_or_default()
            .to_ascii_lowercase();
    }
    for p in f.makefiles.paths() {
        if let Some(t) = fetch(p, &mut budget) {
            d.makefiles.push_str(&t.to_ascii_lowercase());
            d.makefiles.push('\n');
        }
    }
    if let Some(p) = f.cargo_cfg.first() {
        d.cargo_cfg = fetch(p, &mut budget).unwrap_or_default();
    }
    for p in f.filelists.paths() {
        if let Some(t) = fetch(p, &mut budget) {
            d.filelists.push_str(&t.to_ascii_lowercase());
            d.filelists.push('\n');
        }
    }
    if f.root_main_rs {
        d.main_rs = fetch("src/main.rs", &mut budget).unwrap_or_default();
    }
    if let Some(p) = f.platformio.first() {
        d.platformio = fetch(p, &mut budget).unwrap_or_default();
    }
    d.count = MAX_PROBES - budget;
    d
}

// ---------------------------------------------------------------------------------------------
// Text helpers
// ---------------------------------------------------------------------------------------------

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// `word` as a whole word of `text`.
fn has_word(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    text.match_indices(word).any(|(at, _)| {
        let end = at + word.len();
        (at == 0 || !is_word_byte(bytes[at - 1]))
            && (end >= bytes.len() || !is_word_byte(bytes[end]))
    })
}

/// A dependency named `name`: a quoted key (`"react"`) or a table or list key (`tauri = `, a
/// `[dependencies.tauri]` header, `django>=4` at the start of a line). Prose does not match.
fn has_dep(text: &str, name: &str) -> bool {
    let bytes = text.as_bytes();
    text.match_indices(name).any(|(at, _)| {
        let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let prefix = &text[line_start..at];
        let before_ok = prefix.trim().is_empty()
            || prefix.ends_with('"')
            || prefix.ends_with('\'')
            || (prefix.trim_start().starts_with('[') && prefix.ends_with('.'));
        if !before_ok {
            return false;
        }
        let mut end = at + name.len();
        while end < bytes.len() && (bytes[end] == b' ' || bytes[end] == b'\t') {
            end += 1;
        }
        match bytes.get(end) {
            None => true,
            Some(c) => b"\"'=<>!~;[].,@:\n\r".contains(c),
        }
    })
}

fn has_any_dep(text: &str, names: &[&str]) -> Option<String> {
    names
        .iter()
        .find(|n| has_dep(text, n))
        .map(|n| (*n).to_string())
}

/// `"key"` followed by `:` in JSON text.
fn json_key(text: &str, key: &str) -> bool {
    let needle = format!("\"{key}\"");
    text.match_indices(&needle)
        .any(|(at, _)| text[at + needle.len()..].trim_start().starts_with(':'))
}

fn json_key_true(text: &str, key: &str) -> bool {
    let needle = format!("\"{key}\"");
    text.match_indices(&needle).any(|(at, _)| {
        text[at + needle.len()..]
            .trim_start()
            .strip_prefix(':')
            .is_some_and(|rest| rest.trim_start().starts_with("true"))
    })
}

fn mentions_hdl(filelist: &str) -> bool {
    if filelist.contains(".sv") || filelist.contains("+incdir+") {
        return true;
    }
    filelist.match_indices(".v").any(|(at, _)| {
        filelist
            .as_bytes()
            .get(at + 2)
            .is_none_or(|c| c.is_ascii_whitespace() || *c == b'"' || *c == b'\'')
    })
}

// ---------------------------------------------------------------------------------------------
// Scoring
// ---------------------------------------------------------------------------------------------

/// Tie-break order, most specific first; also the accumulator index.
const ORDER: [ProjectKind; 10] = [
    ProjectKind::KernelSubsystem,
    ProjectKind::Rtl,
    ProjectKind::EmbeddedFirmware,
    ProjectKind::Pcb,
    ProjectKind::Cad3d,
    ProjectKind::DesktopApp,
    ProjectKind::WebApp,
    ProjectKind::TuiApp,
    ProjectKind::Cli,
    ProjectKind::Library,
];
const KERNEL: usize = 0;
const RTL: usize = 1;
const FIRMWARE: usize = 2;
const PCB: usize = 3;
const CAD: usize = 4;
const DESKTOP: usize = 5;
const WEB: usize = 6;
const TUI: usize = 7;
const CLI: usize = 8;
const LIBRARY: usize = 9;

fn is_software(index: usize) -> bool {
    index >= DESKTOP
}

fn same_family(a: usize, b: usize) -> bool {
    a == b || (is_software(a) && is_software(b))
}

#[derive(Clone)]
struct Raw {
    signal: &'static str,
    weight: i16,
    what: String,
}

#[derive(Default)]
struct Acc {
    score: i32,
    reasons: Vec<Raw>,
    subkind: Option<&'static str>,
}

impl Acc {
    fn add(&mut self, signal: &'static str, weight: i16, what: impl Into<String>) {
        self.score += i32::from(weight);
        self.reasons.push(Raw {
            signal,
            weight,
            what: what.into(),
        });
    }

    fn fired(&self, signal: &str) -> bool {
        self.reasons.iter().any(|r| r.signal == signal)
    }

    fn clamp(&self) -> i32 {
        self.score.clamp(0, 100)
    }
}

fn count(f: &Facts<'_>, x: X) -> u32 {
    f.ext.0[x as usize]
}

fn score_all(f: &Facts<'_>, p: &ProbeData) -> [Acc; 10] {
    let mut a: [Acc; 10] = Default::default();

    // ---- rtl ----
    {
        let r = &mut a[RTL];
        let sv = count(f, X::Sv) + count(f, X::Svh);
        let v = count(f, X::V) + count(f, X::Vh);
        let vhdl = count(f, X::Vhd) + count(f, X::Vhdl);
        if sv >= 3 {
            r.add("R1", 30, sv.to_string());
        } else if sv >= 1 {
            r.add("R1", 12, sv.to_string());
        }
        if v >= 3 && !f.coq && count(f, X::Vo) == 0 {
            r.add("R2", 20, v.to_string());
        }
        if vhdl >= 3 {
            r.add("R3", 20, vhdl.to_string());
            r.subkind = Some("vhdl");
        }
        if mentions_hdl(&p.filelists) {
            r.add("R4", 20, "filelist");
        }
        if let Some(d) = f.d_rtl {
            r.add("R5a", 15, d);
        }
        if let Some(d) = f.d_tb {
            r.add("R5b", 10, d);
        }
        if let Some(d) = f.d_syn {
            r.add("R5c", 5, d);
        }
        if count(f, X::Sdc) > 0 {
            r.add("R6", 10, ".sdc");
        }
        if count(f, X::Upf) + count(f, X::Lib) + count(f, X::Lef) > 0 {
            r.add("R6b", 5, ".upf, .lib or .lef");
        }
        const TOOLS: &[&str] = &[
            "vcs",
            "xrun",
            "irun",
            "vsim",
            "vlog",
            "verilator",
            "iverilog",
            "qverify",
            "spyglass",
            "sg_shell",
            "jg",
            "dc_shell",
            "genus",
            "yosys",
        ];
        if let Some(t) = TOOLS.iter().find(|t| has_word(&p.makefiles, t)) {
            r.add("R7", 15, *t);
        }
        if f.bender || count(f, X::Core) > 0 || count(f, X::Sby) > 0 || f.verible_rules {
            let what = if f.bender {
                "Bender.yml"
            } else if count(f, X::Core) > 0 {
                ".core"
            } else if count(f, X::Sby) > 0 {
                ".sby"
            } else {
                ".rules.verible_lint"
            };
            r.add("R8", 15, what);
        }
        if has_dep(&p.py_all, "cocotb") || p.makefiles.contains("toplevel_lang") {
            r.add("R9", 10, "cocotb");
        }
        let hdl = sv + vhdl + if f.coq { 0 } else { v };
        let source = source_files(f);
        if source > 0 && u64::from(hdl) * 100 >= 30 * u64::from(source) {
            r.add("R10", 15, format!("{hdl} of {source}"));
        }
        if [X::Xdc, X::Qsf, X::Qpf, X::Xpr, X::Lpf, X::Pcf]
            .iter()
            .any(|x| count(f, *x) > 0)
        {
            r.add("R11", 5, "fpga");
            r.subkind = Some("fpga");
        }
    }

    // ---- desktop ----
    {
        let d = &mut a[DESKTOP];
        if let Some(c) = f.tauri_conf {
            d.add("D1", 60, c);
            d.subkind = Some("tauri");
        }
        if has_dep(&p.cargo_all, "tauri") {
            d.add("D2", 20, "Cargo.toml");
        }
        if has_dep(&p.pkg_all, "@tauri-apps/api") || has_dep(&p.pkg_all, "@tauri-apps/cli") {
            d.add("D3", 15, "");
        }
        if has_dep(&p.pkg_all, "electron") {
            d.add("D4", 60, "");
            d.subkind = d.subkind.or(Some("electron"));
        }
        let native = has_any_dep(&p.cargo_all, &["egui", "eframe", "iced", "slint", "gtk4"])
            .or_else(|| {
                has_any_dep(
                    &p.py_all,
                    &[
                        "pyqt5", "pyqt6", "pyqt", "pyside2", "pyside6", "pyside", "tkinter",
                    ],
                )
            });
        if let Some(n) = native {
            d.add("D5", 35, n);
            d.subkind = d.subkind.or(Some("native_gui"));
        }
    }

    // ---- web ----
    {
        let w = &mut a[WEB];
        if f.root_pkg {
            w.add("W1", 10, "");
        }
        if let Some(n) = has_any_dep(
            &p.pkg_all,
            &[
                "react",
                "vue",
                "svelte",
                "@angular/core",
                "next",
                "nuxt",
                "solid-js",
                "astro",
                "vite",
                "webpack",
            ],
        ) {
            w.add("W2", 30, n);
        }
        if let Some(i) = f.index_html {
            w.add("W3", 10, i);
        }
        if let Some(c) = f.web_config {
            w.add("W4", 20, c);
        }
        let comps = count(f, X::Tsx) + count(f, X::Jsx) + count(f, X::Vue) + count(f, X::Svelte);
        if comps >= 3 {
            w.add("W5", 15, comps.to_string());
        }
        if let Some(c) = f.e2e_config {
            w.add("W6", 5, c);
        }
        if f.manage_py && has_dep(&p.py_all, "django") {
            w.add("W7", 45, "Django");
        } else if f.gemfile && has_dep(&p.gemfile, "rails") {
            w.add("W7", 45, "Rails");
        } else if f.d_templates_static
            && (has_dep(&p.py_all, "flask") || has_dep(&p.py_all, "fastapi"))
        {
            w.add("W7", 45, "Flask or FastAPI");
        }
    }

    // ---- tui, cli ----
    let c1a = f.root_main_rs || p.cargo_all.contains("[[bin]]");
    let c2a = p.py_all.contains("[project.scripts]")
        || p.py_all.contains("console_scripts")
        || p.py_all.contains("[tool.poetry.scripts]");
    let c3a = f.main_go_root || f.main_go_cmd;
    let c4a = json_key(&p.pkg_root, "bin");
    {
        let t1 = has_any_dep(&p.cargo_all, &["ratatui", "cursive", "tui"])
            .or_else(|| has_any_dep(&p.py_all, &["textual", "urwid", "blessed"]))
            .or_else(|| {
                ["bubbletea", "tview"]
                    .iter()
                    .find(|n| p.go_mod.contains(**n))
                    .map(|n| (*n).to_string())
            });
        if let Some(n) = t1 {
            let t = &mut a[TUI];
            t.add("T1", 55, n);
            if c1a || c2a || c3a || c4a {
                t.add("T2", 15, "");
            }
        }
    }
    {
        let c = &mut a[CLI];
        if c1a {
            c.add(
                "C1a",
                30,
                if f.root_main_rs {
                    "src/main.rs"
                } else {
                    "[[bin]]"
                },
            );
        }
        if let Some(n) = has_any_dep(&p.cargo_all, &["clap", "argh", "lexopt", "structopt"]) {
            c.add("C1b", 25, n);
        }
        if c2a {
            c.add("C2a", 35, "pyproject.toml");
        }
        let c2b = has_any_dep(&p.py_all, &["click", "typer"]);
        if c2b.is_some() || f.main_py {
            c.add("C2b", 15, c2b.unwrap_or_else(|| "__main__.py".to_string()));
        }
        if c3a {
            c.add(
                "C3a",
                30,
                if f.main_go_root {
                    "main.go"
                } else {
                    "cmd/*/main.go"
                },
            );
        }
        if p.go_mod.contains("spf13/cobra") || p.go_mod.contains("urfave/cli") {
            c.add("C3b", 20, "go.mod");
        }
        if c4a {
            c.add("C4a", 40, "");
        }
        if let Some(n) = has_any_dep(&p.pkg_all, &["commander", "yargs"]) {
            c.add("C4b", 15, n);
        }
    }

    // ---- library ----
    {
        let l = &mut a[LIBRARY];
        let has_scripts = c2a;
        if f.root_lib_rs && !f.root_main_rs && !p.cargo_all.contains("[[bin]]") {
            l.add("L1", 50, "");
        }
        if f.py_project && !has_scripts && f.pkg_init {
            l.add("L2", 40, "");
        }
        if f.root_pkg
            && (json_key(&p.pkg_root, "main")
                || json_key(&p.pkg_root, "exports")
                || json_key(&p.pkg_root, "types"))
            && !json_key(&p.pkg_root, "bin")
            && f.web_config.is_none()
        {
            l.add("L3", 40, "");
        }
        if f.go_mod && !f.main_go_any {
            l.add("L4", 45, "");
        }
        if f.d_include && p.cmake.contains("add_library") && !p.cmake.contains("add_executable") {
            l.add("L5", 40, "");
        }
        if f.py_typed || f.d_examples {
            l.add("L6", 5, "");
        }
        if json_key_true(&p.pkg_root, "private") {
            l.add("L7", -15, "");
        }
        if source_files(f) == 0 && count(f, X::Md) > 0 {
            l.subkind = Some("spec_only");
        }
    }

    // ---- embedded firmware ----
    {
        let e = &mut a[FIRMWARE];
        if let Some(p) = f.platformio.first() {
            e.add("E1", 60, p);
        }
        if f.west_yml {
            e.add("E2", 40, "west.yml");
            e.subkind = Some("zephyr");
        }
        if f.prj_conf {
            e.add("E2", 30, "prj.conf");
            e.subkind = Some("zephyr");
        }
        if f.sdkconfig {
            e.add("E3", 40, "sdkconfig");
            e.subkind = Some("esp_idf");
        }
        if p.cmake.contains("idf_component_register") || p.cmake.contains("idf_path") {
            e.add("E3", 30, "CMakeLists.txt");
            e.subkind = Some("esp_idf");
        }
        if p.cmake.contains("pico_sdk_init") || p.cmake.contains("pico_sdk_import") {
            e.add("E4", 50, "");
        }
        if f.ld_shallow {
            e.add("E5", 20, "linker script");
        }
        if f.startup_asm {
            e.add("E5", 15, "startup file");
        }
        if f.memory_x {
            e.add("E6", 30, "memory.x");
        }
        if ["thumbv", "riscv32", "avr-"]
            .iter()
            .any(|t| p.cargo_cfg.contains(t))
        {
            e.add("E6", 30, ".cargo/config.toml");
        }
        if p.main_rs.contains("#![no_std]") && p.main_rs.contains("#![no_main]") {
            e.add("E6", 20, "src/main.rs");
        }
        if count(f, X::Ino) > 0 {
            e.add("E7", 40, ".ino");
        }
        if count(f, X::Ioc) > 0 {
            e.add("E7", 40, ".ioc");
        }
        if f.freertos {
            e.add("E7", 25, "FreeRTOSConfig.h");
        }
        const CROSS: &[&str] = &[
            "arm-none-eabi",
            "avr-gcc",
            "riscv32-unknown-elf-",
            "riscv64-unknown-elf-",
            "xtensa-",
        ];
        if CROSS
            .iter()
            .any(|c| p.makefiles.contains(c) || p.cmake.contains(c))
        {
            e.add("E7", 30, "cross-compiler");
        }
        if f.openocd || count(f, X::Svd) > 0 {
            e.add("E8", 10, "openocd.cfg or .svd");
        }
        if f.d_firmware {
            e.add("E8", 10, "firmware/");
        }
    }

    // ---- kernel ----
    {
        let k = &mut a[KERNEL];
        let parts = [
            (f.kconfig, "Kconfig"),
            (f.maintainers, "MAINTAINERS"),
            (f.checkpatch, "scripts/checkpatch.pl"),
            (f.include_linux, "include/linux/"),
            (f.arch_dir, "arch/"),
        ];
        let hits: Vec<&str> = parts
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, n)| *n)
            .collect();
        for n in &hits {
            k.add("K1", 18, *n);
        }
        if hits.len() == 5 {
            k.subkind = Some("kernel_tree");
        }
        if p.makefiles.contains("obj-m") {
            k.add("K2", 45, "");
            k.subkind = k.subkind.or(Some("out_of_tree_module"));
        }
        if f.kbuild {
            k.add("K3", 30, "Kbuild");
        }
        if f.dkms {
            k.add("K3", 20, "dkms.conf");
        }
    }

    // ---- pcb ----
    {
        let b = &mut a[PCB];
        if count(f, X::KicadPcb) > 0 {
            b.add("P1", 50, ".kicad_pcb");
            b.subkind = Some("kicad");
        }
        if count(f, X::KicadSch) > 0 {
            b.add("P1", 30, ".kicad_sch");
            b.subkind = Some("kicad");
        }
        if count(f, X::KicadPro) > 0 {
            b.add("P1", 20, ".kicad_pro");
            b.subkind = Some("kicad");
        }
        if count(f, X::PcbDoc) > 0 {
            b.add("P2", 50, ".PcbDoc");
            b.subkind = b.subkind.or(Some("altium"));
        }
        if count(f, X::SchDoc) > 0 {
            b.add("P2", 30, ".SchDoc");
            b.subkind = b.subkind.or(Some("altium"));
        }
        if count(f, X::PrjPcb) > 0 {
            b.add("P2", 20, ".PrjPcb");
            b.subkind = b.subkind.or(Some("altium"));
        }
        let mut sch = f.sch.clone();
        sch.sort_unstable();
        if f.brd.iter().any(|stem| sch.binary_search(stem).is_ok()) {
            b.add("P3", 50, ".brd and .sch");
            b.subkind = b.subkind.or(Some("eagle"));
        }
        let gerber = count(f, X::Gbr)
            + count(f, X::Gtl)
            + count(f, X::Gbl)
            + count(f, X::Gto)
            + count(f, X::Drl);
        if gerber >= 3 {
            b.add("P4", 15, gerber.to_string());
        }
        if f.fp_lib || count(f, X::KicadMod) > 0 {
            b.add("P5", 10, "footprint or symbol libraries");
        }
    }

    // ---- cad3d ----
    {
        let m = &mut a[CAD];
        if count(f, X::Scad) > 0 {
            m.add("M1", 50, ".scad");
            m.subkind = Some("openscad");
        }
        if let Some(n) = has_any_dep(&p.py_all, &["cadquery", "build123d", "solidpython"]) {
            m.add("M2", 50, n);
            m.subkind = m.subkind.or(Some("code_cad"));
        }
        if count(f, X::Fcstd) > 0 {
            m.add("M3", 50, ".FCStd");
        } else if count(f, X::F3d) + count(f, X::F3z) > 0 {
            m.add("M3", 40, ".f3d");
        }
        if count(f, X::Step) + count(f, X::Stp) > 0 {
            m.add("M4", 25, ".step");
        }
        if count(f, X::Stl) + count(f, X::Mf3) >= 2 {
            m.add("M4", 20, ".stl or .3mf");
        }
        let cad: u32 = CAD_EXTS.iter().map(|x| count(f, *x)).sum();
        if f.classified > 0 && u64::from(cad) * 100 >= 30 * f.classified as u64 && cad > 0 {
            m.add("M5", 15, format!("{cad} of {}", f.classified));
        }
    }

    // C5 needs the raw scores of web and desktop.
    if a[CLI].score > 0 && a[WEB].clamp() < 20 && a[DESKTOP].clamp() < 20 {
        a[CLI].add("C5", 10, "");
    }
    a
}

fn source_files(f: &Facts<'_>) -> u32 {
    let mut n: u32 = SOURCE_EXTS.iter().map(|x| count(f, *x)).sum();
    if !f.coq {
        n += count(f, X::V) + count(f, X::Vh);
    }
    n
}

fn languages(f: &Facts<'_>) -> Vec<String> {
    let mut rows: Vec<(u32, &str)> = LANGUAGES
        .iter()
        .map(|(name, xs)| (xs.iter().map(|x| count(f, *x)).sum::<u32>(), *name))
        .filter(|(n, _)| *n > 0)
        .collect();
    rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    rows.into_iter()
        .take(3)
        .map(|(_, n)| n.to_string())
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Reasons text
// ---------------------------------------------------------------------------------------------

/// The text of `detect/reasons.md`: the workspace's file when it has one, else the factory text.
fn reasons_template(root: Option<&Path>) -> String {
    if let Some(text) = root
        .and_then(|r| std::fs::read_to_string(r.join(REASONS_REL_PATH)).ok())
        .filter(|t| !t.trim().is_empty())
    {
        return text;
    }
    crate::prompts::template_def(REASONS_REL_PATH)
        .map(|d| d.default.to_string())
        .unwrap_or_default()
}

/// One caveat line (`detect/...` key) rendered from the reasons file.
pub fn note_text(root: Option<&Path>, key: &str) -> String {
    crate::prompts::phrase_in(&reasons_template(root), key, &[])
}

fn render_reasons(template: &str, raw: &[Raw]) -> Vec<Reason> {
    let mut sorted: Vec<&Raw> = raw.iter().collect();
    sorted.sort_by(|a, b| b.weight.cmp(&a.weight).then(a.signal.cmp(b.signal)));
    sorted
        .into_iter()
        .take(6)
        .map(|r| Reason {
            signal: r.signal.to_string(),
            weight: r.weight,
            text: crate::prompts::phrase_in(template, r.signal, &[("what", r.what.clone())]),
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Recommendation table
// ---------------------------------------------------------------------------------------------

/// One row of the recommendation table (section 2 of the catalogue). The most specific matching
/// row wins: a subkind match counts 2, a language match 1.
struct Row {
    kind: ProjectKind,
    subkind: Option<&'static str>,
    lang: Option<&'static str>,
    flow: &'static str,
    tdd: bool,
    strategy: Option<&'static str>,
    scaffold: Option<&'static str>,
    profile: Option<&'static str>,
    pack: Option<&'static str>,
}

const E2E: Option<&str> = Some("e2e_only");

const TABLE: &[Row] = &[
    Row {
        kind: ProjectKind::WebApp,
        subkind: None,
        lang: None,
        flow: "prism-e2e",
        tdd: false,
        strategy: E2E,
        scaffold: None,
        profile: Some("ui_ux_app"),
        pack: None,
    },
    Row {
        kind: ProjectKind::WebApp,
        subkind: None,
        lang: Some("TypeScript"),
        flow: "prism-e2e",
        tdd: false,
        strategy: E2E,
        scaffold: Some("typescript-web-app"),
        profile: Some("ui_ux_app"),
        pack: None,
    },
    Row {
        kind: ProjectKind::WebApp,
        subkind: None,
        lang: Some("JavaScript"),
        flow: "prism-e2e",
        tdd: false,
        strategy: E2E,
        scaffold: Some("typescript-web-app"),
        profile: Some("ui_ux_app"),
        pack: None,
    },
    Row {
        kind: ProjectKind::DesktopApp,
        subkind: None,
        lang: None,
        flow: "prism-e2e",
        tdd: false,
        strategy: E2E,
        scaffold: None,
        profile: Some("ui_ux_app"),
        pack: None,
    },
    Row {
        kind: ProjectKind::DesktopApp,
        subkind: Some("tauri"),
        lang: None,
        flow: "prism-e2e",
        tdd: false,
        strategy: E2E,
        scaffold: Some("rust-tauri-app"),
        profile: Some("ui_ux_app"),
        pack: None,
    },
    Row {
        kind: ProjectKind::TuiApp,
        subkind: None,
        lang: None,
        flow: "prism-e2e",
        tdd: false,
        strategy: E2E,
        scaffold: None,
        profile: Some("tui_app"),
        pack: None,
    },
    Row {
        kind: ProjectKind::TuiApp,
        subkind: None,
        lang: Some("Rust"),
        flow: "prism-e2e",
        tdd: false,
        strategy: E2E,
        scaffold: Some("rust-tui"),
        profile: Some("tui_app"),
        pack: None,
    },
    Row {
        kind: ProjectKind::Cli,
        subkind: None,
        lang: None,
        flow: "prism-e2e",
        tdd: false,
        strategy: E2E,
        scaffold: None,
        profile: Some("cli_script"),
        pack: None,
    },
    Row {
        kind: ProjectKind::Cli,
        subkind: None,
        lang: Some("Rust"),
        flow: "prism-e2e",
        tdd: false,
        strategy: E2E,
        scaffold: Some("rust-cli"),
        profile: Some("cli_script"),
        pack: None,
    },
    Row {
        kind: ProjectKind::Cli,
        subkind: None,
        lang: Some("Python"),
        flow: "prism-e2e",
        tdd: false,
        strategy: E2E,
        scaffold: Some("python-cli"),
        profile: Some("cli_script"),
        pack: None,
    },
    Row {
        kind: ProjectKind::Library,
        subkind: None,
        lang: None,
        flow: "prism-tdd",
        tdd: true,
        strategy: Some("tdd"),
        scaffold: None,
        profile: Some("library_full_repo"),
        pack: None,
    },
    Row {
        kind: ProjectKind::Library,
        subkind: None,
        lang: Some("Rust"),
        flow: "prism-tdd",
        tdd: true,
        strategy: Some("tdd"),
        scaffold: Some("rust-library"),
        profile: Some("library_full_repo"),
        pack: None,
    },
    Row {
        kind: ProjectKind::Library,
        subkind: None,
        lang: Some("Python"),
        flow: "prism-tdd",
        tdd: true,
        strategy: Some("tdd"),
        scaffold: Some("python-library"),
        profile: Some("library_full_repo"),
        pack: None,
    },
    Row {
        kind: ProjectKind::Library,
        subkind: Some("spec_only"),
        lang: None,
        flow: "prism-tdd",
        tdd: true,
        strategy: Some("tdd"),
        scaffold: None,
        profile: Some("library_spec_only"),
        pack: None,
    },
    // Embedded firmware: the flow depends on host tests, see `flow_for`.
    Row {
        kind: ProjectKind::EmbeddedFirmware,
        subkind: None,
        lang: None,
        flow: "stripe-minions",
        tdd: false,
        strategy: None,
        scaffold: None,
        profile: None,
        pack: None,
    },
    Row {
        kind: ProjectKind::KernelSubsystem,
        subkind: None,
        lang: None,
        flow: "classic-code-review",
        tdd: false,
        strategy: None,
        scaffold: None,
        profile: None,
        pack: None,
    },
    Row {
        kind: ProjectKind::Rtl,
        subkind: None,
        lang: None,
        flow: "sv-block",
        tdd: false,
        strategy: None,
        scaffold: Some("sv-asic-block"),
        profile: None,
        pack: Some("sv"),
    },
    Row {
        kind: ProjectKind::Pcb,
        subkind: None,
        lang: None,
        flow: "",
        tdd: false,
        strategy: None,
        scaffold: None,
        profile: None,
        pack: Some("pcb"),
    },
    Row {
        kind: ProjectKind::Cad3d,
        subkind: None,
        lang: None,
        flow: "",
        tdd: false,
        strategy: None,
        scaffold: None,
        profile: None,
        pack: Some("cad3d"),
    },
];

const SV_FLOWS: &[&str] = &[
    "sv-spec",
    "sv-block-mc",
    "sv-bugfix",
    "sv-coverage",
    "sv-integration",
    "sv-regression",
    "sv-signoff",
];

fn row_for(kind: ProjectKind, subkind: Option<&str>, lang: Option<&str>) -> Option<&'static Row> {
    TABLE
        .iter()
        .filter(|r| {
            r.kind == kind
                && r.subkind.is_none_or(|s| Some(s) == subkind)
                && r.lang.is_none_or(|l| Some(l) == lang)
        })
        .max_by_key(|r| u8::from(r.subkind.is_some()) * 2 + u8::from(r.lang.is_some()))
}

/// The default flow and the extra flows of a kind, with whether it is test-first.
fn flow_for(kind: ProjectKind, host_tests: bool) -> (String, Vec<String>) {
    match kind {
        ProjectKind::Rtl => (
            "sv-block".to_string(),
            SV_FLOWS.iter().map(|s| (*s).to_string()).collect(),
        ),
        ProjectKind::EmbeddedFirmware => (
            if host_tests {
                "prism-tdd"
            } else {
                "stripe-minions"
            }
            .to_string(),
            Vec::new(),
        ),
        other => (
            row_for(other, None, None)
                .map(|r| r.flow.to_string())
                .unwrap_or_default(),
            Vec::new(),
        ),
    }
}

fn pack_state_for(pack: Option<&str>, kind: ProjectKind, packs: &[PackStatus]) -> PackState {
    match pack {
        None => PackState::NotNeeded,
        Some(id) => match packs.iter().find(|p| p.id == id) {
            Some(p) => p.state,
            None => match kind {
                ProjectKind::Pcb | ProjectKind::Cad3d => PackState::NotAvailableYet,
                _ => PackState::NotInstalled,
            },
        },
    }
}

fn recommend(
    kind: ProjectKind,
    subkind: Option<&str>,
    languages: &[String],
    secondary: &[ProjectKind],
    host_tests: bool,
    packs: &[PackStatus],
) -> Option<Recommendation> {
    let lang = languages.first().map(String::as_str);
    let row = row_for(kind, subkind, lang)?;
    let (flow, mut extra) = flow_for(kind, host_tests);
    let mut tdd = row.tdd;
    let mut strategy = row.strategy.map(str::to_string);
    if kind == ProjectKind::EmbeddedFirmware && host_tests {
        tdd = true;
        strategy = Some("tdd".to_string());
    }
    for other in secondary {
        let (f2, e2) = flow_for(*other, host_tests);
        // The primary's flow stays the default; the other kind's flows are extra.
        if !f2.is_empty() && f2 != flow {
            extra.push(f2);
        }
        extra.extend(e2);
    }
    extra.retain(|f| *f != flow);
    let mut seen = std::collections::HashSet::new();
    extra.retain(|f| !f.is_empty() && seen.insert(f.clone()));
    let pack_state = pack_state_for(row.pack, kind, packs);
    let note = match (kind, subkind) {
        (ProjectKind::Rtl, Some("vhdl" | "fpga")) => Some("detect/hdl-target".to_string()),
        (ProjectKind::Pcb | ProjectKind::Cad3d, _) => Some("detect/pack-not-available".to_string()),
        (ProjectKind::KernelSubsystem, Some("kernel_tree")) => {
            Some("detect/needs-scope".to_string())
        }
        _ => None,
    };
    let profile = if kind == ProjectKind::Library && subkind == Some("spec_only") {
        Some("library_spec_only".to_string())
    } else {
        row.profile.map(str::to_string)
    };
    Some(Recommendation {
        flow,
        extra_flows: extra,
        tdd,
        test_strategy: strategy,
        scaffold: row.scaffold.map(str::to_string),
        domain_profile: profile,
        pack: row.pack.map(str::to_string),
        pack_state,
        needs_scope: kind == ProjectKind::KernelSubsystem && subkind == Some("kernel_tree"),
        note,
    })
}

// ---------------------------------------------------------------------------------------------
// The pure core
// ---------------------------------------------------------------------------------------------

/// Detect the kind of a project from its workspace-relative paths (forward slashes). `read`
/// returns at most [`PROBE_BYTES`] of a file (more is cut). `packs` says what is installed.
pub fn detect_from_paths(
    paths: &[&str],
    read: &dyn Fn(&str) -> Option<Vec<u8>>,
    packs: &[PackStatus],
) -> Detection {
    detect_inner(paths, false, "paths", read, packs, None)
}

fn detect_inner(
    paths: &[&str],
    listing_truncated: bool,
    source: &str,
    read: &dyn Fn(&str) -> Option<Vec<u8>>,
    packs: &[PackStatus],
    root: Option<&Path>,
) -> Detection {
    let started = Instant::now();
    let listed = paths.len();
    // Past the cap, the shallow paths (manifests, top folders) are looked at first.
    let capped: Vec<&str>;
    let view: &[&str] = if listed > MAX_FILES {
        let mut shallow: Vec<&str> = paths
            .iter()
            .copied()
            .filter(|p| depth_of(p) <= DIR_DEPTH)
            .collect();
        if shallow.len() < MAX_FILES {
            let room = MAX_FILES - shallow.len();
            shallow.extend(
                paths
                    .iter()
                    .copied()
                    .filter(|p| depth_of(p) > DIR_DEPTH)
                    .take(room),
            );
        } else {
            shallow.truncate(MAX_FILES);
        }
        capped = shallow;
        &capped
    } else {
        paths
    };
    let truncated = listing_truncated || listed > MAX_FILES;
    let facts = classify(view);
    let probes = run_probes(&facts, read);
    let mut acc = score_all(&facts, &probes);
    let langs = languages(&facts);

    // Raw scores, clamped.
    let mut score: [i32; 10] = [0; 10];
    for (i, a) in acc.iter().enumerate() {
        score[i] = a.clamp();
    }
    // X1: a kernel tree contains everything.
    if acc[KERNEL].subkind == Some("kernel_tree") {
        for i in [FIRMWARE, CLI, LIBRARY, WEB] {
            score[i] = 0;
        }
    }
    // X2: Tauri or Electron: the web signals belong to the desktop app.
    if acc[DESKTOP].fired("D1") || acc[DESKTOP].fired("D4") {
        let moved = std::mem::take(&mut acc[WEB].reasons);
        for r in moved {
            score[DESKTOP] += i32::from(r.weight);
            acc[DESKTOP].reasons.push(r);
        }
        score[DESKTOP] = score[DESKTOP].clamp(0, 100);
        score[WEB] = 0;
    }
    // X3
    if score[FIRMWARE] >= 50 {
        score[CLI] -= 30;
        score[LIBRARY] -= 30;
    }
    // X4
    if score[TUI] >= 50 {
        score[CLI] -= 20;
    }
    // X5
    if score[DESKTOP] >= 50 || score[WEB] >= 50 {
        score[CLI] -= 20;
        score[LIBRARY] -= 20;
    }
    for s in &mut score {
        *s = (*s).clamp(0, 100);
    }
    // X6
    if truncated && facts.classified < 2_000 {
        for s in &mut score {
            *s = *s * 8 / 10;
        }
    }

    // Rank: score descending, then the fixed tie-break order.
    let mut rank: Vec<usize> = (0..10).collect();
    rank.sort_by(|a, b| score[*b].cmp(&score[*a]).then(a.cmp(b)));
    let top_i = rank[0];
    let top = score[top_i] as u8;
    let next = score[rank[1]] as u8;

    let template = reasons_template(root);
    let candidates: Vec<Candidate> = rank
        .iter()
        .filter(|i| score[**i] > 0)
        .take(3)
        .map(|i| Candidate {
            kind: ORDER[*i],
            subkind: acc[*i].subkind.map(str::to_string),
            score: score[*i] as u8,
            reasons: render_reasons(&template, &acc[*i].reasons),
        })
        .collect();

    let scan = |elapsed: Instant| ScanStats {
        source: source.to_string(),
        files_listed: listed,
        files_classified: facts.classified,
        vendored: facts.vendored,
        truncated,
        probes: probes.count,
        elapsed_ms: elapsed.elapsed().as_millis().min(u128::from(u32::MAX)) as u32,
    };

    if top < UNKNOWN_BELOW {
        return Detection {
            kind: ProjectKind::Unknown,
            subkind: None,
            confidence: Confidence::Low,
            candidates,
            secondary: Vec::new(),
            recommendation: None,
            languages: langs,
            scan: scan(started),
        };
    }

    let secondary: Vec<ProjectKind> = {
        let mut out = Vec::new();
        let mut families_seen: Vec<usize> = vec![top_i];
        for i in &rank {
            if same_family(*i, top_i) || score[*i] < i32::from(MIXED_SCORE) {
                continue;
            }
            if families_seen.iter().any(|s| same_family(*s, *i)) {
                continue;
            }
            families_seen.push(*i);
            out.push(ORDER[*i]);
        }
        out
    };
    let mixed = !secondary.is_empty();
    let lead = top.saturating_sub(next);
    let confidence = if top >= RECOMMEND_SCORE && lead >= RECOMMEND_LEAD && !mixed {
        Confidence::High
    } else if (top >= PRESELECT_SCORE && lead >= PRESELECT_LEAD)
        || (top >= RECOMMEND_SCORE && lead >= RECOMMEND_LEAD && mixed)
    {
        Confidence::Medium
    } else {
        Confidence::Low
    };
    let kind = ORDER[top_i];
    let subkind = acc[top_i].subkind.map(str::to_string);
    let host_tests = probes.platformio.contains("[env:native]") || facts.d_test;
    let recommendation = if confidence == Confidence::Low {
        None
    } else {
        recommend(
            kind,
            subkind.as_deref(),
            &langs,
            &secondary,
            host_tests,
            packs,
        )
    };
    Detection {
        kind,
        subkind,
        confidence,
        candidates,
        secondary,
        recommendation,
        languages: langs,
        scan: scan(started),
    }
}

// ---------------------------------------------------------------------------------------------
// Listing and the folder entry point
// ---------------------------------------------------------------------------------------------

/// The paths of the git index of `root` (what `git ls-files --cached` lists), in process.
fn index_paths(root: &Path) -> Option<Vec<String>> {
    if !root.join(".git").exists() {
        return None;
    }
    let repo = git2::Repository::open(root).ok()?;
    let index = repo.index().ok()?;
    let mut out: Vec<String> = Vec::with_capacity(index.len());
    for entry in index.iter() {
        // 0o160000 is a submodule (a folder in the working tree).
        if entry.mode & 0o170000 == 0o160000 {
            continue;
        }
        let Ok(path) = String::from_utf8(entry.path) else {
            continue;
        };
        if out.last() != Some(&path) {
            out.push(path);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// A breadth-first walk of `root`, shallow files first. Returns the paths and whether the walk
/// was cut short.
fn walk_paths(root: &Path) -> (Vec<String>, bool) {
    let started = Instant::now();
    let mut out: Vec<String> = Vec::new();
    let mut queue: VecDeque<(String, usize)> = VecDeque::new();
    queue.push_back((String::new(), 0));
    let mut truncated = false;
    while let Some((rel, depth)) = queue.pop_front() {
        if out.len() >= MAX_FILES || started.elapsed() > DEADLINE {
            truncated = true;
            break;
        }
        let dir = if rel.is_empty() {
            root.to_path_buf()
        } else {
            root.join(&rel)
        };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let child = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if kind.is_dir() {
                if crate::import::SKIP_DIRS.contains(&name.as_str())
                    || VENDOR_DIRS.contains(&name.as_str())
                {
                    continue;
                }
                if depth + 1 < MAX_DEPTH {
                    queue.push_back((child, depth + 1));
                } else {
                    truncated = true;
                }
            } else if kind.is_file() {
                if out.len() >= MAX_FILES {
                    truncated = true;
                    break;
                }
                out.push(child);
            }
        }
    }
    if !queue.is_empty() {
        truncated = true;
    }
    (out, truncated)
}

/// What is installed among the packs detection cares about (no process is started).
pub fn pack_statuses(root: &Path) -> Vec<PackStatus> {
    let discovery = packs::discover_standard(Some(root));
    let store = packs::TrustStore::standard();
    ["sv", "pcb", "cad3d"]
        .iter()
        .filter_map(|id| {
            let pack = discovery.get(id)?;
            let state = match store.as_ref().map(|s| s.check(pack)) {
                Some(Trust::Trusted) => PackState::Installed,
                _ => PackState::NeedsApproval,
            };
            Some(PackStatus {
                id: (*id).to_string(),
                state,
            })
        })
        .collect()
}

/// Detect the kind of the project in `root`.
pub fn detect(root: &Path) -> Detection {
    let started = Instant::now();
    let (paths, truncated, source) = match index_paths(root) {
        Some(p) => (p, false, "git_index"),
        None => {
            let (p, t) = walk_paths(root);
            (p, t, "walk")
        }
    };
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let read = |rel: &str| -> Option<Vec<u8>> {
        use std::io::Read;
        let file = std::fs::File::open(root.join(rel)).ok()?;
        let mut buf = Vec::new();
        file.take(PROBE_BYTES as u64).read_to_end(&mut buf).ok()?;
        Some(buf)
    };
    let mut detection = detect_inner(
        &refs,
        truncated,
        source,
        &read,
        &pack_statuses(root),
        Some(root),
    );
    detection.scan.elapsed_ms = started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
    detection
}

// ---------------------------------------------------------------------------------------------
// Text for people
// ---------------------------------------------------------------------------------------------

impl Detection {
    /// "This looks like a <kind> project (reasons). Suggested flow: <flow>." or, when unsure,
    /// the best guesses. Empty for an unknown kind (the project is treated as new).
    pub fn summary(&self) -> String {
        if self.kind == ProjectKind::Unknown {
            return String::new();
        }
        let names = |c: &Candidate| {
            let reasons: Vec<&str> = c.reasons.iter().take(3).map(|r| r.text.as_str()).collect();
            format!("{} ({})", c.kind.label(), reasons.join("; "))
        };
        let Some(rec) = &self.recommendation else {
            let guesses: Vec<String> = self.candidates.iter().map(names).collect();
            return format!(
                "PRISM cannot tell what kind of project this is. Best guesses: {}.",
                guesses.join(" or ")
            );
        };
        let why_kind = self
            .candidates
            .first()
            .map(|c| {
                c.reasons
                    .iter()
                    .take(3)
                    .map(|r| r.text.as_str())
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .unwrap_or_default();
        let label = self.kind.label();
        let article = if label.starts_with(['a', 'e', 'i', 'o', 'u']) || label.starts_with("RTL") {
            "an"
        } else {
            "a"
        };
        let mut line = format!("This looks like {article} {label} project ({why_kind}).");
        if rec.flow.is_empty() {
            line.push_str(&format!(" There is no flow for it yet, so PRISM continues with the default flow ({DEFAULT_FLOW})."));
        } else if rec.usable() {
            line.push_str(&format!(" Suggested flow: {}.", rec.flow));
        } else {
            let pack = rec.pack.as_deref().unwrap_or("");
            let why = match rec.pack_state {
                PackState::NeedsApproval => format!("the {pack} pack needs your approval"),
                PackState::NotAvailableYet => format!("there is no {pack} pack yet"),
                _ => format!("the {pack} pack is not installed"),
            };
            line.push_str(&format!(
                " The flow for it ({}) needs a pack, and {why}, so PRISM continues with the default flow ({DEFAULT_FLOW}).",
                rec.flow
            ));
        }
        line
    }
}

impl Detection {
    /// The multi-line text of `prism detect`.
    pub fn report(&self, root: Option<&Path>) -> String {
        let mut out = String::new();
        let summary = self.summary();
        if summary.is_empty() {
            out.push_str("PRISM cannot tell what kind of project this is; it will be treated as a new project.\n");
        } else {
            out.push_str(&summary);
            out.push('\n');
        }
        let sub = self
            .subkind
            .as_deref()
            .map(|s| format!(" ({s})"))
            .unwrap_or_default();
        out.push_str(&format!(
            "kind: {}{sub}, confidence: {}\n",
            self.kind.id(),
            match self.confidence {
                Confidence::High => "high",
                Confidence::Medium => "medium",
                Confidence::Low => "low",
            }
        ));
        if !self.languages.is_empty() {
            out.push_str(&format!("languages: {}\n", self.languages.join(", ")));
        }
        for c in &self.candidates {
            let reasons: Vec<String> = c
                .reasons
                .iter()
                .map(|r| format!("{} {:+} {}", r.signal, r.weight, r.text))
                .collect();
            out.push_str(&format!(
                "  {:<18} {:>3}  {}\n",
                c.kind.id(),
                c.score,
                reasons.join("; ")
            ));
        }
        if let Some(r) = &self.recommendation {
            let flow = if r.flow.is_empty() { "none" } else { &r.flow };
            out.push_str(&format!("flow: {flow}"));
            if !r.extra_flows.is_empty() {
                out.push_str(&format!(" (also: {})", r.extra_flows.join(", ")));
            }
            out.push('\n');
            if let Some(s) = &r.scaffold {
                out.push_str(&format!("scaffold for a new project: {s}\n"));
            }
            if let Some(p) = &r.pack {
                out.push_str(&format!("pack: {p} ({:?})\n", r.pack_state));
            }
            if let Some(n) = &r.note {
                out.push_str(&format!("{}\n", note_text(root, n)));
            }
        }
        out.push_str(&format!(
            "scan: {}, {} files listed, {} read as signals, {} probes, {} ms{}\n",
            self.scan.source,
            self.scan.files_listed,
            self.scan.files_classified,
            self.scan.probes,
            self.scan.elapsed_ms,
            if self.scan.truncated {
                ", cut short"
            } else {
                ""
            }
        ));
        out
    }
}

#[cfg(test)]
#[path = "detect_tests.rs"]
mod tests;
