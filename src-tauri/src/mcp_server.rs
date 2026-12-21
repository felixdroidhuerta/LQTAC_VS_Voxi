//! Servidor MCP stdio: `VS Voxi.exe --mcp`. No abre ventana ni necesita Node ni Python.
use crate::engine::Engine;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub const MANUAL: [(&str, &str); 7] = [
    ("index", include_str!("../../mcp/manual/index.md")),
    ("autonomous-policy", include_str!("../../mcp/manual/autonomous-policy.md")),
    ("cinema-studio-integration", include_str!("../../mcp/manual/cinema-studio-integration.md")),
    ("engine-selection", include_str!("../../mcp/manual/engine-selection.md")),
    ("generation", include_str!("../../mcp/manual/generation.md")),
    ("tool-reference", include_str!("../../mcp/manual/tool-reference.md")),
    ("troubleshooting", include_str!("../../mcp/manual/troubleshooting.md")),
];
const PROMPT: &str = "crear_narracion_para_cinema";

fn content(value: Value) -> Value {
    let text = value.as_str().map(str::to_string).unwrap_or_else(|| serde_json::to_string_pretty(&value).unwrap());
    let mut out = json!({ "content": [{ "type": "text", "text": text }] });
    if value.is_object() { out["structuredContent"] = value; }
    out
}

pub async fn handle(engine: &Arc<Engine>, message: &Value) -> Result<Option<Value>, (i64, String)> {
    let method = message["method"].as_str().unwrap_or("");
    let params = &message["params"];
    let resources = || {
        let mut list: Vec<Value> = MANUAL.iter().map(|(n, _)| json!({ "uri": format!("voice-studio://manual/{n}"), "name": n.replace('-', " "), "mimeType": "text/markdown" })).collect();
        list.push(json!({ "uri": "voice-studio://capabilities", "name": "Capacidades actuales de VS Voxi", "mimeType": "application/json" }));
        list
    };
    Ok(Some(match method {
        "initialize" => json!({ "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"), "capabilities": { "tools": { "listChanged": false }, "resources": { "subscribe": false, "listChanged": false }, "prompts": { "listChanged": false } }, "serverInfo": { "name": "voice-studio-mcp", "version": engine.version, "title": "VS Voxi · Voice Studio by LQTAC" }, "instructions": "Consulta voice_catalog antes de generar. Usa los manuales MCP para coordinar narraciones con Cinema Studio." }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": crate::tools::definitions() }),
        "tools/call" => match crate::tools::call(engine, params["name"].as_str().unwrap_or(""), params["arguments"].clone()).await {
            Ok(value) => content(value),
            Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
        },
        "resources/list" => json!({ "resources": resources() }),
        "resources/read" => {
            let uri = params["uri"].as_str().unwrap_or("");
            let text = if uri == "voice-studio://capabilities" {
                serde_json::to_string_pretty(&crate::tts::catalog(&engine.layout, &engine.http, &json!({ "include_voices": false })).await).unwrap()
            } else {
                MANUAL.iter().find(|(n, _)| uri == format!("voice-studio://manual/{n}")).map(|(_, t)| t.to_string()).ok_or((-32002, "Recurso no encontrado.".to_string()))?
            };
            json!({ "contents": [{ "uri": uri, "mimeType": if uri.ends_with("capabilities") { "application/json" } else { "text/markdown" }, "text": text }] })
        }
        "prompts/list" => json!({ "prompts": [{ "name": PROMPT, "description": "Planifica y genera una narración coordinada con Cinema Studio.", "arguments": [{ "name": "objetivo", "required": true }, { "name": "idioma", "required": false }, { "name": "estilo", "required": false }] }] }),
        "prompts/get" => {
            if params["name"] != PROMPT { return Err((-32602, "Prompt no encontrado.".into())); }
            let a = &params["arguments"];
            json!({ "description": "Planifica y genera una narración coordinada con Cinema Studio.", "messages": [{ "role": "user", "content": { "type": "text", "text": format!("Objetivo: {}\nIdioma preferido: {}\nEstilo: {}\n\nLee primero voice-studio://manual/cinema-studio-integration. Consulta voice_catalog antes de proponer voces. Si hay varias opciones creativamente distintas, genera pruebas y pide al usuario que elija. Lee el proyecto de Cinema Studio antes de editar, guarda una copia LQTS y coloca las narraciones en una pista Narración respetando posiciones y escenas.", a["objetivo"].as_str().unwrap_or(""), a["idioma"].as_str().unwrap_or("preguntar si no se deduce"), a["estilo"].as_str().unwrap_or("preguntar")) } }] })
        }
        m if m.starts_with("notifications/") => return Ok(None),
        _ => return Err((-32601, format!("Método no soportado: {method}"))),
    }))
}

pub async fn run(engine: Arc<Engine>) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        let mut out = tokio::io::stdout();
        while let Some(line) = rx.recv().await { if out.write_all(line.as_bytes()).await.is_err() { break; } let _ = out.flush().await; }
    });
    let mut tasks = tokio::task::JoinSet::new();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(message) = serde_json::from_str::<Value>(line.trim()) else { continue };
        let (engine, tx) = (engine.clone(), tx.clone());
        tasks.spawn(async move {
            let id = message.get("id").cloned();
            let reply = match handle(&engine, &message).await {
                Ok(Some(result)) => id.map(|id| json!({ "jsonrpc": "2.0", "id": id, "result": result })),
                Ok(None) => None,
                Err((code, text)) => id.map(|id| json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": text } })),
            };
            if let Some(reply) = reply { let _ = tx.send(reply.to_string() + "\n"); }
        });
    }
    // Fin de la entrada: se terminan las peticiones en curso y se envían sus respuestas antes de salir.
    while tasks.join_next().await.is_some() {}
    drop(tx);
    let _ = writer.await;
    engine.voxi.shutdown().await;
}
