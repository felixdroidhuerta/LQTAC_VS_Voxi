//! Instalador y desinstalador de VS Voxi.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// El mismo código que usa VS Voxi para comprobar WebView2 (src-tauri/src/webview2.rs).
#[path = "../../../src-tauri/src/webview2.rs"]
mod webview2;
mod setup;
mod system;

fn main() {
    // Sin WebView2 no se puede mostrar la ventana: se instala antes, o no se continúa.
    if !webview2::ensure("VS Voxi", "El instalador de VS Voxi", webview2::Bootstrapper::Embedded(setup::WEBVIEW2)) {
        std::process::exit(1);
    }
    setup::run();
}
