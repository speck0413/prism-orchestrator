//! Lists every file under `.prism/scaffolds/`, `.prism/workflows/` and `.prism/design/` so the
//! factory scaffolds, workflow templates and design kit are compiled into the binary without a hand-kept list (they are data; Rust
//! only embeds them).

use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn emit(
    manifest: &Path,
    out_dir: &Path,
    folder: &str,
    const_name: &str,
    file_name: &str,
    folders_only: bool,
) {
    let root = manifest.join(".prism").join(folder);
    println!("cargo:rerun-if-changed=.prism/{folder}");
    let mut files = Vec::new();
    walk(&root, &mut files);
    let mut code = format!("pub static {const_name}: &[(&str, &[u8])] = &[\n");
    for file in files {
        let rel = file
            .strip_prefix(&root)
            .expect("under root")
            .to_string_lossy()
            .replace('\\', "/");
        // Workflows: user backups and anything else that is not a template folder is not embedded.
        if folders_only && !rel.contains('/') {
            continue;
        }
        code.push_str(&format!(
            "    ({rel:?}, include_bytes!({:?})),\n",
            file.to_string_lossy()
        ));
    }
    code.push_str("];\n");
    std::fs::write(out_dir.join(file_name), code).expect("write factory file list");
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("out dir"));
    println!("cargo:rerun-if-changed=build.rs");
    emit(
        &manifest,
        &out_dir,
        "scaffolds",
        "FACTORY_SCAFFOLD_FILES",
        "factory_scaffolds.rs",
        false,
    );
    emit(
        &manifest,
        &out_dir,
        "workflows",
        "FACTORY_WORKFLOW_FILES",
        "factory_workflows.rs",
        true,
    );
    emit(
        &manifest,
        &out_dir,
        "design",
        "FACTORY_DESIGN_FILES",
        "factory_design.rs",
        false,
    );
}
