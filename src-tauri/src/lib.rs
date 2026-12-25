//! VS Voxi 2 · Tauri + Rust. Sin Electron, sin Node y sin Python en la base.
pub mod api;
pub mod audio;
pub mod components;
pub mod edge_token;
pub mod engine;
pub mod inventory;
pub mod mcp_client;
pub mod mcp_clients;
pub mod mcp_server;
pub mod paths;
pub mod projects;
pub mod qwen_profile;
pub mod stt;
pub mod tools;
pub mod tts;
pub mod util;
pub mod voxi;
pub mod voxi_args;
pub mod voxi_files;
pub mod voxi_guide;
pub mod voxi_lines;
pub mod voxi_memory;
pub mod voxi_watch;
pub mod voxi_processes;
pub mod voxi_projects;
pub mod voxi_steps;
pub mod webview2;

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

/// Una línea JSON por evento en la salida estándar: la lee el instalador.
fn emit_line(value: &Value) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}

/// `--mcp-register=claude,claude-desktop,codex` y `--mcp-unregister=…`.
fn cli_mcp(targets: &str, register: bool) {
    let exe = std::env::current_exe().unwrap_or_default();
    let mut failed = false;
    for target in targets.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let result = if register { mcp_clients::install(target, &exe) } else { mcp_clients::remove(target) };
        failed |= result.is_err();
        emit_line(&match result {
            Ok(file) => serde_json::json!({ "target": target, "ok": true, "file": file }),
            Err(error) => serde_json::json!({ "target": target, "ok": false, "error": error }),
        });
    }
    std::process::exit(if failed { 1 } else { 0 });
}

/// `--components-cli=qwen,stt`: descarga componentes sin ventana, con el avance en JSON.
fn cli_components(ids: &str) {
    let ids: Vec<String> = ids.split(',').map(str::trim).filter(|i| !i.is_empty()).map(str::to_string).collect();
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime");
    let code = runtime.block_on(async {
        let engine = Engine::new(paths::Layout::resolve());
        let progress: components::Progress = std::sync::Arc::new(|event: Value| emit_line(&event));
        match engine.components.install(ids, progress, &|_| {}).await {
            Ok(result) => {
                let ok = result["results"].as_array().map(|r| r.iter().all(|i| i["ok"] == true)).unwrap_or(false);
                emit_line(&serde_json::json!({ "phase": "result", "results": result["results"] }));
                if ok { 0 } else { 1 }
            }
            Err(error) => { emit_line(&serde_json::json!({ "phase": "fatal", "error": error })); 1 }
        }
    });
    std::process::exit(code);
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
    // Órdenes sin ventana para el instalador: registrar el MCP y descargar componentes.
    if let Some(targets) = args.iter().find_map(|a| a.strip_prefix("--mcp-register=")) {
        return cli_mcp(targets, true);
    }
    if let Some(targets) = args.iter().find_map(|a| a.strip_prefix("--mcp-unregister=")) {
        return cli_mcp(targets, false);
    }
    if let Some(ids) = args.iter().find_map(|a| a.strip_prefix("--components-cli=")) {
        return cli_components(ids);
    }
    let layout = paths::Layout::resolve();
    let bootstrapper = layout.install_root.join("tools").join("webview2").join("MicrosoftEdgeWebview2Setup.exe");
    if !webview2::ensure("VS Voxi", "VS Voxi", webview2::Bootstrapper::File(&bootstrapper)) {
        std::process::exit(1);
    }
    let setup_ids = args.iter().find_map(|a| a.strip_prefix("--install-components=").map(str::to_string));
    let engine = Engine::new(layout);
    voxi_guide::write_guides(&engine.layout.voxi_data);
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
