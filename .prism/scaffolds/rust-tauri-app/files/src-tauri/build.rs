fn main() {
    // `tauri::generate_context!()` needs the frontend folder to exist; the UI build fills it.
    let _ = std::fs::create_dir_all("../dist");
    tauri_build::build()
}
