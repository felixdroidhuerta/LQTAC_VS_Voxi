//! Utilidades de las pruebas de integración: un servidor HTTP mínimo y un tono de prueba.
#![allow(dead_code)]
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub type Handler = Arc<dyn Fn(&str, &str, &[u8]) -> (u16, Vec<u8>) + Send + Sync>;

/// Servidor HTTP/1.1 de una petición por conexión. Devuelve la dirección base (http://127.0.0.1:puerto).
pub async fn serve(handler: Handler) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { break };
            let handler = handler.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                let (head_end, length) = loop {
                    let n = socket.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 { return; }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                        let length = head.lines().find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                        break (pos + 4, length);
                    }
                };
                while buf.len() < head_end + length { let n = socket.read(&mut chunk).await.unwrap_or(0); if n == 0 { break; } buf.extend_from_slice(&chunk[..n]); }
                let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                let mut first = head.lines().next().unwrap_or("").split_whitespace();
                let (method, path) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
                let (status, body) = handler(&method, &path, &buf[head_end..]);
                let response = format!("HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            });
        }
    });
    base
}

pub fn tone(dir: &Path, name: &str, seconds: u32) -> PathBuf {
    let out = dir.join(name);
    let ok = std::process::Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", &format!("sine=frequency=440:duration={seconds}"), "-ar", "22050"]).arg(&out).status().map(|s| s.success()).unwrap_or(false);
    assert!(ok, "las pruebas necesitan ffmpeg en el PATH");
    out
}

pub fn scripted(responses: Vec<serde_json::Value>) -> (Handler, Arc<Mutex<Vec<serde_json::Value>>>) {
    let queue = Arc::new(Mutex::new(responses));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let (q, r) = (queue.clone(), requests.clone());
    let handler: Handler = Arc::new(move |_m, path, body| {
        if path.starts_with("/health") { return (200, br#"{"status":"ok"}"#.to_vec()); }
        let parsed: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        r.lock().unwrap().push(parsed);
        let mut q = q.lock().unwrap();
        if q.is_empty() { return (500, br#"{"error":{"message":"guion agotado"}}"#.to_vec()); }
        let message = q.remove(0);
        (200, serde_json::json!({ "choices": [{ "message": message }] }).to_string().into_bytes())
    });
    let _: HashMap<(), ()> = HashMap::new();
    (handler, requests)
}
