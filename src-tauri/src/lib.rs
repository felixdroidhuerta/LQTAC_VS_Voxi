//! VS Voxi 2 · Tauri + Rust. Sin Electron, sin Node y sin Python en la base.
pub mod api;
pub mod audio;
pub mod components;
pub mod engine;
pub mod mcp_client;
pub mod mcp_clients;
pub mod mcp_server;
pub mod paths;
pub mod projects;
pub mod stt;
pub mod tools;
pub mod tts;
pub mod util;
pub mod voxi;

use engine::Engine;
use serde_json::Value;
use std::sync::Arc;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

#[tauri::command]
async fn api(app: tauri::AppHandle, engine: tauri::State<'_, Arc<Engine>>, op: String, payload: Option<Value>) -> Result<Value, String> {
    let engine = engine.inner().clone();
    api::dispatch(&app, &engine, &op, payload.unwrap_or(Value::Null)).await
}

/// Modo servidor MCP: `VS Voxi.exe --mcp` (Claude, Codex u otros clientes).
static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
/// Tiempo mínimo de la pantalla de carga, para que no sea un parpadeo.
const SPLASH_MIN: std::time::Duration = std::time::Duration::from_millis(2200);

fn show_main(app: &tauri::AppHandle) {
    if let Some(main) = app.get_webview_window("main") {
        if !main.is_visible().unwrap_or(false) { let _ = main.show(); let _ = main.set_focus(); }
    }
    // La pantalla de carga sigue encima un instante para tapar el primer pintado de la ventana principal.
    if let Some(splash) = app.get_webview_window("splash") {
        std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(350)); let _ = splash.close(); });
    }
}

/// La interfaz principal avisa de que ya está lista: se cierra la pantalla de carga.
#[tauri::command]
async fn app_ready(app: tauri::AppHandle) {
    let elapsed = STARTED.get().map(|t| t.elapsed()).unwrap_or(SPLASH_MIN);
    if elapsed < SPLASH_MIN { tokio::time::sleep(SPLASH_MIN - elapsed).await; }
    show_main(&app);
}

pub fn run_mcp() {
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime");
    runtime.block_on(async { mcp_server::run(Engine::new(paths::Layout::resolve())).await });
}

pub fn run() {
    STARTED.get_or_init(std::time::Instant::now);
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--mcp") {
        return run_mcp();
    }
    let setup_ids = args.iter().find_map(|a| a.strip_prefix("--install-components=").map(str::to_string));
    let engine = Engine::new(paths::Layout::resolve());
    let mut builder = tauri::Builder::default();
    if setup_ids.is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = app.get_webview_window("main") { let _ = w.unminimize(); let _ = w.set_focus(); }
        }));
    }
    let shutdown_engine = engine.clone();
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(engine)
        .invoke_handler(tauri::generate_handler![api, app_ready])
        .setup(move |app| {
            match &setup_ids {
                // Ventana del asistente de instalación: descarga los componentes elegidos.
                Some(ids) => {
                    WebviewWindowBuilder::new(app, "setup", WebviewUrl::App(format!("setup.html?ids={ids}").into()))
                        .title("VS Voxi · Componentes opcionales").inner_size(620.0, 520.0).resizable(false).build()?;
                }
                None => {
                    // Pantalla de carga: aparece al instante mientras la ventana principal se prepara oculta.
                    WebviewWindowBuilder::new(app, "splash", WebviewUrl::App("splash.html".into()))
                        .title("VS Voxi").inner_size(960.0, 540.0).resizable(false).decorations(false)
                        .center().always_on_top(true).background_color(tauri::window::Color(18, 12, 36, 255)).build()?;
                    let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                        .title("VS Voxi").inner_size(1500.0, 940.0).min_inner_size(1120.0, 720.0).center().visible(false).background_color(tauri::window::Color(14, 10, 26, 255)).build()?;
                    // Por si la interfaz no llega a avisar, se muestra igualmente.
                    let handle = app.handle().clone();
                    std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_secs(15)); show_main(&handle); });
                    #[cfg(debug_assertions)]
                    if let Ok(script) = std::env::var("VSVOXI_SMOKE").map(std::fs::read_to_string) {
                        // Solo en desarrollo: prueba de humo de la interfaz (test/ui-smoke.js).
                        if let Ok(script) = script {
                            let tone = std::env::var("VSVOXI_TONE").unwrap_or_default();
                            let script = format!("window.__VSVOXI_TONE__ = {};\n{script}", serde_json::to_string(&tone).unwrap());
                            let w = window.clone();
                            std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(2500)); let _ = w.eval(&script); });
                        }
                    }
                    let _ = window;
                }
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error al arrancar VS Voxi")
        .run(move |_, event| {
            if let tauri::RunEvent::Exit = event {
                shutdown_engine.voxi.stop();
                shutdown_engine.components.cancel();
            }
        });
}
