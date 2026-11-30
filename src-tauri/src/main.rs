// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Work around WebKitGTK DMA-BUF blank/white screen and GVFS D-Bus startup stalls on Linux
    // unless the user explicitly overrides these environment variables.
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
        if std::env::var_os("GIO_USE_VFS").is_none() {
            std::env::set_var("GIO_USE_VFS", "local");
        }
        // Bridge tauri-driver's legacy TAURI_AUTOMATION=true flag to wry/tauri-runtime-wry 2.13+'s
        // TAURI_WEBVIEW_AUTOMATION=true so WebKitWebDriver automation connects out of the box.
        if std::env::var("TAURI_AUTOMATION").as_deref() == Ok("true")
            && std::env::var_os("TAURI_WEBVIEW_AUTOMATION").is_none()
        {
            std::env::set_var("TAURI_WEBVIEW_AUTOMATION", "true");
        }
    }

    prism_desktop_lib::run();
}
