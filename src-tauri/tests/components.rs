//! Instalación y desinstalación de un componente desde un «GitHub» local, con SHA-256 y partes.
mod common;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::sync::Arc;
use vs_voxi_lib::components::Components;
use vs_voxi_lib::paths::Layout;

fn sha(b: &[u8]) -> String { hex::encode(Sha256::digest(b)) }

async fn release(corrupt: bool) -> String {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in [("voxi/voxi.json", b"{\"version\":\"1.0.0\"}".to_vec()), ("voxi/models/m.gguf", vec![7u8; 6000])] {
        zip.start_file(name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();
        zip.write_all(&data).unwrap();
    }
    let data = zip.finish().unwrap().into_inner();
    let half = data.len() / 2;
    let parts = vec![data[..half].to_vec(), data[half..].to_vec()];
    let state: Arc<std::sync::Mutex<String>> = Arc::new(std::sync::Mutex::new(String::new()));
    let s2 = state.clone();
    let parts2 = parts.clone();
    let data2 = data.clone();
    let handler: common::Handler = Arc::new(move |_m, path, _b| {
        let base = s2.lock().unwrap().clone();
        let manifest = json!({ "schema": "vs-voxi.components.v1", "minAppVersion": "2.0.0", "components": [{ "id": "voxi", "version": "1.0.0", "size": data2.len(), "sha256": sha(&data2), "paths": ["voxi"], "parts": parts2.iter().enumerate().map(|(i, p)| json!({ "name": format!("voxi.zip.00{}", i + 1), "size": p.len(), "sha256": sha(p) })).collect::<Vec<_>>() }] });
        if path.starts_with("/repos/") {
            let mut assets = vec![json!({ "name": "components.json", "size": 1, "browser_download_url": format!("{base}/dl/components.json") })];
            for (i, p) in parts2.iter().enumerate() { assets.push(json!({ "name": format!("voxi.zip.00{}", i + 1), "size": p.len(), "browser_download_url": format!("{base}/dl/voxi.zip.00{}", i + 1) })); }
            return (200, json!([{ "tag_name": "components-v1.0.0", "draft": false, "prerelease": false, "assets": assets }]).to_string().into_bytes());
        }
        if path == "/dl/components.json" { return (200, manifest.to_string().into_bytes()); }
        if let Some(i) = path.strip_prefix("/dl/voxi.zip.00").and_then(|n| n.parse::<usize>().ok()) {
            let mut part = parts2[i - 1].clone();
            if corrupt && i == 2 { part.iter_mut().for_each(|b| *b = 1); }
            return (200, part);
        }
        (404, Vec::new())
    });
    let base = common::serve(handler).await;
    *state.lock().unwrap() = base.clone();
    base
}

fn service(dir: &std::path::Path, base: &str) -> Components {
    let mut c = Components::new(Layout::from_root(dir, true), "2.0.0", reqwest::Client::new());
    c.api_base = base.to_string();
    c.allow_local = true;
    c
}

#[tokio::test]
async fn instala_y_desinstala() {
    let dir = tempfile::tempdir().unwrap();
    let c = service(dir.path(), &release(false).await);
    let phases = Arc::new(std::sync::Mutex::new(Vec::new()));
    let p2 = phases.clone();
    let progress: vs_voxi_lib::components::Progress = Arc::new(move |v| p2.lock().unwrap().push(v["phase"].as_str().unwrap_or("").to_string()));
    let stopped = std::sync::Mutex::new(Vec::new());
    let r = c.install(vec!["voxi".into()], progress, &|id: &str| stopped.lock().unwrap().push(id.to_string())).await.unwrap();
    assert_eq!(r["results"][0]["ok"], true, "{r}");
    assert!(dir.path().join("voxi/models/m.gguf").exists());
    assert_eq!(*stopped.lock().unwrap(), vec!["voxi".to_string()]);
    assert!(phases.lock().unwrap().contains(&"done".to_string()));
    let st = c.status();
    let voxi = st["components"].as_array().unwrap().iter().find(|x| x["id"] == "voxi").unwrap().clone();
    assert_eq!(voxi["installed"], true);
    assert_eq!(voxi["version"], "1.0.0");
    assert!(!std::fs::read_dir(dir.path()).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains(".download")));
    c.uninstall("voxi").unwrap();
    assert!(!dir.path().join("voxi").exists());
}

#[tokio::test]
async fn parte_alterada_no_toca_nada() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("voxi")).unwrap();
    std::fs::write(dir.path().join("voxi/voxi.json"), "anterior").unwrap();
    let c = service(dir.path(), &release(true).await);
    let r = c.install(vec!["voxi".into()], Arc::new(|_| {}), &|_: &str| {}).await.unwrap();
    assert_eq!(r["results"][0]["ok"], false);
    assert!(r["results"][0]["error"].as_str().unwrap().contains("SHA-256"));
    assert_eq!(std::fs::read_to_string(dir.path().join("voxi/voxi.json")).unwrap(), "anterior");
}

#[tokio::test]
async fn version_minima() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = service(dir.path(), &release(false).await);
    c.app_version = "1.9.0".into();
    let e = c.install(vec!["voxi".into()], Arc::new(|_| {}), &|_: &str| {}).await.unwrap_err();
    assert!(e.contains("2.0.0"), "{e}");
}
