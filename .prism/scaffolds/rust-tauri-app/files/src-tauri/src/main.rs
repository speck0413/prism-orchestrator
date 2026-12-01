// The thin shell: every call goes through the registry, so features never add commands here.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde_json::Value;

use {{project_snake}}_core::Registry;

#[tauri::command]
fn list_features(registry: tauri::State<'_, Registry>) -> Vec<String> {
    registry.ids().into_iter().map(String::from).collect()
}

#[tauri::command]
fn call_feature(
    registry: tauri::State<'_, Registry>,
    feature: String,
    command: String,
    args: Option<Value>,
) -> Result<Value, String> {
    registry.call(&feature, &command, args.unwrap_or(Value::Null))
}

/// WebKitGTK's DMA-BUF renderer leaves the window blank, or hangs the app, on many Linux
/// GPU/driver combinations and under Xvfb. Turn it off unless the person who runs the app chose
/// otherwise; this must happen before the webview starts. Without it the app looks "broken on this
/// machine" and tests are tempted to avoid the real window.
#[cfg(target_os = "linux")]
fn disable_dmabuf_renderer_unless_set() {
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    disable_dmabuf_renderer_unless_set();
    tauri::Builder::default()
        .manage({{project_snake}}_registry::build())
        .invoke_handler(tauri::generate_handler![list_features, call_feature])
        .run(tauri::generate_context!())
        .expect("error while running the app");
}
