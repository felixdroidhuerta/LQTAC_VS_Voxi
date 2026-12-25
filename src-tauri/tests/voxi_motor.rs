//! El motor de IA de Voxi puede cerrarse o quedarse colgado: la conversación tiene que seguir.
#![cfg(unix)]
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use vs_voxi_lib::{engine::Engine, paths::Layout, voxi::Emit};

/// Motor simulado: se cierra al leer «muere» (solo la primera vez) y no contesta nunca a «cuelga».
const MOTOR: &str = r#"#!/usr/bin/env python3
import json, os, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
here = os.path.dirname(os.path.abspath(__file__))
open(here + "/arranques", "a").write(os.environ.get("LLAMA_ARG_CACHE_RAM", "?") + "\n")
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def reply(self, data):
        body = json.dumps(data).encode()
        self.send_response(200); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_GET(self): self.reply({"status": "ok"})
    def do_POST(self):
        said = json.loads(self.rfile.read(int(self.headers["Content-Length"])))["messages"][-1]["content"]
        if "muere" in said and not os.path.exists(here + "/muerto"): open(here + "/muerto", "w"); os._exit(1)
        if "cuelga" in said: time.sleep(60)
        self.reply({"choices": [{"message": {"role": "assistant", "content": "Aquí estoy."}}]})
ThreadingHTTPServer(("127.0.0.1", int(sys.argv[sys.argv.index("--port") + 1])), H).serve_forever()
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn si_el_motor_se_para_la_conversacion_sigue() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new(Layout::from_root(dir.path(), true));
    let root = &engine.layout.voxi_root;
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(root.join("motor"), MOTOR).unwrap();
    std::fs::set_permissions(root.join("motor"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(root.join("modelo.gguf"), "x").unwrap();
    std::fs::write(root.join("voxi.json"), json!({ "runtime": "motor", "model": "modelo.gguf" }).to_string()).unwrap();
    let starts = || std::fs::read_to_string(root.join("arranques")).unwrap().lines().count();
    let emit: Emit = Arc::new(|_: Value| {});
    let ask = |text: &'static str| { let (engine, emit) = (engine.clone(), emit.clone()); async move { engine.voxi.send(&engine, &json!({ "text": text }), emit).await } };

    assert_eq!(ask("¿Qué es el ruido rosa?").await.unwrap()["reply"], "Aquí estoy.");
    assert_eq!(starts(), 1);
    // Se cierra a mitad de una respuesta: se arranca otra vez y contesta a la misma petición.
    assert_eq!(ask("¿Por qué muere el sonido?").await.unwrap()["reply"], "Aquí estoy.");
    assert_eq!(starts(), 2);
    // Se cierra entre dos peticiones.
    std::process::Command::new("pkill").args(["-f", &root.join("motor").to_string_lossy()]).status().unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(ask("¿Qué es el ruido blanco?").await.unwrap()["reply"], "Aquí estoy.");
    assert_eq!(starts(), 3);
    // No contesta: la persona lo para y puede seguir pidiendo cosas.
    let hung = tokio::spawn(ask("¿Por qué se cuelga?"));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(ask("¿Qué es el eco?").await.unwrap_err().contains("petición anterior"));
    engine.voxi.cancel();
    let stopped = tokio::time::timeout(Duration::from_secs(2), hung).await.expect("se para enseguida").unwrap().unwrap();
    assert_eq!(stopped["cancelled"], true);
    assert_eq!(engine.voxi.status()["busy"], false);
    assert_eq!(ask("¿Qué es el eco?").await.unwrap()["reply"], "Aquí estoy.");
    assert!(std::fs::read_to_string(root.join("arranques")).unwrap().lines().all(|l| l == "0"), "sin guardar conversaciones anteriores en memoria");
    engine.voxi.shutdown().await;
}
