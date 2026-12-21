//! Cliente MCP stdio mínimo para que Voxi use servidores externos (por ejemplo Cinema Studio).
use crate::util::{err, R};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{oneshot, Mutex};

type Pending = Arc<std::sync::Mutex<HashMap<u64, oneshot::Sender<R<Value>>>>>;

pub struct McpClient {
    pub name: String,
    child: Mutex<tokio::process::Child>,
    stdin: Mutex<tokio::process::ChildStdin>,
    pending: Pending,
    next: AtomicU64,
}

impl McpClient {
    pub async fn connect(name: &str, config: &Value) -> R<Arc<McpClient>> {
        let command = config["command"].as_str().filter(|c| !c.trim().is_empty()).ok_or(format!("El servidor MCP «{name}» no tiene command."))?;
        let mut cmd = tokio::process::Command::new(command);
        if let Some(args) = config["args"].as_array() { cmd.args(args.iter().map(|a| a.as_str().map(str::to_string).unwrap_or_else(|| a.to_string()))); }
        if let Some(env) = config["env"].as_object() { for (k, v) in env { cmd.env(k, v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())); } }
        if let Some(cwd) = config["cwd"].as_str() { cmd.current_dir(cwd); }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
        crate::util::no_window(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| format!("No se pudo arrancar «{name}»: {e}"))?;
        let stdin = child.stdin.take().ok_or("sin stdin")?;
        let stdout = child.stdout.take().ok_or("sin stdout")?;
        let pending: Pending = Arc::new(std::sync::Mutex::new(HashMap::new()));
        let reader_pending = pending.clone();
        let server = name.to_string();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
                let Some(id) = message["id"].as_u64() else { continue };
                if let Some(sender) = reader_pending.lock().unwrap().remove(&id) {
                    let _ = sender.send(if message["error"].is_object() { err(message["error"]["message"].as_str().unwrap_or("Error del servidor MCP").to_string()) } else { Ok(message["result"].clone()) });
                }
            }
            for (_, sender) in reader_pending.lock().unwrap().drain() { let _ = sender.send(err(format!("El servidor MCP «{server}» se ha cerrado."))); }
        });
        let client = Arc::new(McpClient { name: name.into(), child: Mutex::new(child), stdin: Mutex::new(stdin), pending, next: AtomicU64::new(1) });
        client.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "voxi", "version": env!("CARGO_PKG_VERSION") } }), 20).await?;
        client.notify("notifications/initialized").await;
        Ok(client)
    }

    pub async fn request(&self, method: &str, params: Value, timeout: u64) -> R<Value> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string() + "\n";
        self.stdin.lock().await.write_all(line.as_bytes()).await.map_err(|e| format!("«{}» no acepta mensajes: {e}", self.name))?;
        match tokio::time::timeout(Duration::from_secs(timeout), rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => err(format!("«{}» se cerró.", self.name)),
            Err(_) => { self.pending.lock().unwrap().remove(&id); err(format!("«{}» no respondió a {method} a tiempo.", self.name)) }
        }
    }
    async fn notify(&self, method: &str) {
        let line = json!({ "jsonrpc": "2.0", "method": method }).to_string() + "\n";
        let _ = self.stdin.lock().await.write_all(line.as_bytes()).await;
    }
    pub async fn list_tools(&self) -> R<Vec<Value>> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..10 {
            let result = self.request("tools/list", cursor.as_ref().map(|c| json!({ "cursor": c })).unwrap_or(json!({})), 20).await?;
            tools.extend(result["tools"].as_array().cloned().unwrap_or_default());
            cursor = result["nextCursor"].as_str().map(str::to_string);
            if cursor.is_none() { break; }
        }
        Ok(tools)
    }
    pub async fn call_tool(&self, name: &str, args: Value) -> R<Value> {
        let result = self.request("tools/call", json!({ "name": name, "arguments": args }), 600).await?;
        let text: String = result["content"].as_array().map(|c| c.iter().filter_map(|i| i["text"].as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default();
        if result["isError"] == true { return err(if text.is_empty() { "La herramienta devolvió un error.".into() } else { text }); }
        Ok(if result["structuredContent"].is_object() { result["structuredContent"].clone() } else { json!(text) })
    }
    pub async fn close(&self) { let _ = self.child.lock().await.kill().await; }
}
