//! Componentes opcionales (motores locales, STT e IA de Voxi) desde las Releases de GitHub.
//! Etiqueta components-vX.Y.Z con components.json y cada ZIP en partes. Se comprueba el SHA-256 de cada parte y del
//! total, se descomprime aparte y solo entonces se sustituye lo instalado (con vuelta atrás si algo falla).
use crate::paths::Layout;
use crate::util::{err, iso_now, R};
use futures_util::StreamExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const REPOSITORY: &str = "felixdroidhuerta/LQTAC_VS_Voxi";
pub const TAG_PREFIX: &str = "components-v";
const ALLOWED_PREFIXES: [&str; 10] = ["engine/runtime/.venv_", "engine/runtime/hf_cache/", "engine/runtime/models/qwen3-base-openvino", "engine/runtime/openvoice", "engine/runtime/.nltk_data", "engine/tools/python/Python", "engine/tools/sox", "engine/app/", "data/stt/", "voxi"];

pub struct Entry { pub id: &'static str, pub title: &'static str, pub description: &'static str, pub check: &'static str, pub approx: &'static str }
pub const CATALOG: [Entry; 4] = [
    Entry { id: "qwen", title: "Qwen3 TTS y clonación de voz", description: "Motor local Qwen3-TTS (voces y estilos) y clonador Qwen3 Base con OpenVINO en CPU. Necesario para el Clonador.", check: "engine/app/qwen_local_generate.py", approx: "4,5 GB" },
    Entry { id: "melo", title: "MeloTTS y OpenVoice V2", description: "Voces locales MeloTTS y clonación OpenVoice V2.", check: "engine/app/melo_local_generate.py", approx: "3,5 GB" },
    Entry { id: "stt", title: "Transcripción local (STT)", description: "Whisper.cpp y faster-whisper con el modelo small.", check: "data/stt/bin", approx: "1 GB" },
    Entry { id: "voxi", title: "IA de Voxi", description: "llama.cpp y un modelo Qwen3 pequeño para hablar con Voxi por escrito, sin conexión.", check: "voxi/voxi.json", approx: "1,3 GB" },
];

pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |s: &str| s.split(['.', '-']).map(|n| n.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (pa, pb) = (parse(a), parse(b));
    for i in 0..pa.len().max(pb.len()) {
        let o = pa.get(i).unwrap_or(&0).cmp(pb.get(i).unwrap_or(&0));
        if o != std::cmp::Ordering::Equal { return o; }
    }
    std::cmp::Ordering::Equal
}
fn is_sha(v: &Value) -> bool { v.as_str().map(|s| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())).unwrap_or(false) }
pub fn safe_relative(value: &str) -> Option<String> {
    if value.is_empty() || value.starts_with('/') || value.starts_with('\\') || value.get(1..2) == Some(":") { return None; }
    let normal = value.replace('\\', "/").trim_end_matches('/').to_string();
    if normal.split('/').any(|p| p.is_empty() || p == "." || p == "..") { return None; }
    ALLOWED_PREFIXES.iter().any(|p| normal.starts_with(p) || format!("{normal}/") == *p).then_some(normal)
}

pub fn validate_manifest(manifest: &Value) -> R<Vec<Value>> {
    if manifest["schema"] != "vs-voxi.components.v1" || !manifest["components"].is_array() { return err("Manifiesto de componentes no válido"); }
    manifest["components"].as_array().unwrap().iter().map(|item| {
        let id = item["id"].as_str().unwrap_or("");
        let known = CATALOG.iter().find(|e| e.id == id).ok_or(format!("Componente desconocido en el manifiesto: {id}"))?;
        let size = item["size"].as_u64().filter(|s| *s > 0).ok_or(format!("Datos no válidos para {id}"))?;
        let parts = item["parts"].as_array().filter(|p| !p.is_empty() && p.len() <= 32).ok_or(format!("Datos no válidos para {id}"))?;
        if !item["version"].is_string() || !is_sha(&item["sha256"]) { return err(format!("Datos no válidos para {id}")); }
        let name_ok = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) && !n.contains("..");
        if !parts.iter().all(|p| p["name"].as_str().map(name_ok).unwrap_or(false) && is_sha(&p["sha256"]) && p["size"].as_u64().unwrap_or(0) > 0) { return err(format!("Partes no válidas para {id}")); }
        if parts.iter().map(|p| p["size"].as_u64().unwrap()).sum::<u64>() != size { return err(format!("El tamaño de {id} no coincide con sus partes")); }
        let paths: Vec<Option<String>> = item["paths"].as_array().cloned().unwrap_or_default().iter().map(|p| p.as_str().and_then(safe_relative)).collect();
        if paths.is_empty() || paths.iter().any(Option::is_none) { return err(format!("Rutas no permitidas en {id}")); }
        Ok(json!({ "id": id, "title": known.title, "version": item["version"], "size": size, "installedSize": item["installedSize"], "sha256": item["sha256"].as_str().unwrap().to_lowercase(), "parts": parts, "paths": paths }))
    }).collect()
}

pub struct Components {
    pub layout: Layout,
    pub app_version: String,
    pub http: reqwest::Client,
    pub repository: String,
    /// Base de la API de GitHub (las pruebas usan un servidor local).
    pub api_base: String,
    /// Solo para pruebas: permite http://127.0.0.1.
    pub allow_local: bool,
    cancel: Arc<AtomicBool>,
    busy: Mutex<Option<String>>,
}

pub type Progress = Arc<dyn Fn(Value) + Send + Sync>;

#[allow(dead_code)]
fn check_url(url: &str) -> R<String> { check_url_with(url, false) }
fn check_url_with(url: &str, allow_local: bool) -> R<String> {
    let u = url::Url::parse(url).map_err(|e| e.to_string())?;
    let host = u.host_str().unwrap_or("");
    if allow_local && u.scheme() == "http" && host == "127.0.0.1" { return Ok(u.to_string()); }
    let allowed = ["github.com", "githubusercontent.com"].iter().any(|h| host == *h || host.ends_with(&format!(".{h}")));
    if u.scheme() != "https" || !allowed { return err(format!("Origen de descarga no permitido: {host}")); }
    Ok(u.to_string())
}

impl Components {
    pub fn new(layout: Layout, app_version: &str, http: reqwest::Client) -> Self {
        Components { layout, app_version: app_version.into(), http, repository: REPOSITORY.into(), api_base: "https://api.github.com".into(), allow_local: false, cancel: Arc::new(AtomicBool::new(false)), busy: Mutex::new(None) }
    }
    fn abs(&self, relative: &str) -> PathBuf { relative.split('/').fold(self.layout.install_root.clone(), |p, s| p.join(s)) }
    fn marker(&self, id: &str) -> Option<Value> { std::fs::read_to_string(self.layout.components.join(format!("{id}.json"))).ok().and_then(|t| serde_json::from_str(&t).ok()) }

    pub fn status(&self) -> Value {
        json!({
            "busy": self.busy.lock().unwrap().clone(),
            "components": CATALOG.iter().map(|e| {
                let info = self.marker(e.id);
                json!({ "id": e.id, "title": e.title, "description": e.description, "approxSize": e.approx, "installed": self.abs(e.check).exists(), "managed": info.is_some(), "version": info.as_ref().and_then(|i| i.get("version").cloned()), "installedAt": info.as_ref().and_then(|i| i.get("installedAt").cloned()) })
            }).collect::<Vec<_>>()
        })
    }

    async fn get_json(&self, url: &str) -> R<Value> {
        let r = self.http.get(check_url_with(url, self.allow_local)?).header("Accept", "application/vnd.github+json").header("User-Agent", "VS-Voxi").send().await.map_err(|e| format!("No se pudo consultar GitHub: {e}"))?;
        if !r.status().is_success() { return err(format!("GitHub respondió {} al consultar los componentes", r.status())); }
        r.json().await.map_err(|e| e.to_string())
    }

    pub async fn check(&self) -> R<Value> {
        let releases = self.get_json(&format!("{}/repos/{}/releases?per_page=50", self.api_base, self.repository)).await?;
        let mut candidates: Vec<&Value> = releases.as_array().map(|l| l.iter().filter(|r| r["draft"] != true && r["prerelease"] != true && r["tag_name"].as_str().map(|t| t.starts_with(TAG_PREFIX)).unwrap_or(false)).collect()).unwrap_or_default();
        candidates.sort_by(|a, b| compare_versions(&b["tag_name"].as_str().unwrap()[TAG_PREFIX.len()..], &a["tag_name"].as_str().unwrap()[TAG_PREFIX.len()..]));
        for release in candidates {
            let assets = release["assets"].as_array().cloned().unwrap_or_default();
            let Some(manifest_asset) = assets.iter().find(|a| a["name"] == "components.json") else { continue };
            let manifest = self.get_json(manifest_asset["browser_download_url"].as_str().unwrap_or("")).await?;
            let mut components = validate_manifest(&manifest)?;
            for item in components.iter_mut() {
                for part in item["parts"].as_array_mut().unwrap() {
                    let found = assets.iter().find(|a| a["name"] == part["name"]).ok_or(format!("La publicación no contiene {}", part["name"]))?;
                    if found["size"] != part["size"] { return err(format!("El tamaño publicado de {} no coincide con el manifiesto", part["name"])); }
                    part["url"] = found["browser_download_url"].clone();
                }
            }
            let min = manifest["minAppVersion"].as_str().unwrap_or("0");
            return Ok(json!({ "available": true, "tag": release["tag_name"], "compatible": compare_versions(&self.app_version, min) != std::cmp::Ordering::Less, "minAppVersion": manifest["minAppVersion"], "components": components }));
        }
        Ok(json!({ "available": false, "reason": "Todavía no hay componentes publicados en GitHub." }))
    }

    pub fn cancel(&self) { self.cancel.store(true, Ordering::SeqCst); }

    async fn install_one(&self, item: &Value, tag: &str, progress: &Progress, before_replace: &(dyn Fn(&str) + Sync)) -> R<()> {
        let id = item["id"].as_str().unwrap();
        let temp = self.layout.install_root.join(format!(".component-{id}.download"));
        let zip_path = temp.with_extension("download.zip");
        let extracted = temp.join("files");
        let _ = std::fs::remove_dir_all(&temp);
        let _ = std::fs::remove_file(&zip_path);
        std::fs::create_dir_all(&extracted).map_err(|e| e.to_string())?;
        let result: R<()> = async {
            let mut out = std::fs::File::create(&zip_path).map_err(|e| e.to_string())?;
            let mut total = Sha256::new();
            let size = item["size"].as_u64().unwrap();
            let mut received = 0u64;
            let mut last_report = 0u64;
            for part in item["parts"].as_array().unwrap() {
                let response = self.http.get(check_url_with(part["url"].as_str().unwrap_or(""), self.allow_local)?).header("User-Agent", "VS-Voxi").send().await.map_err(|e| format!("La descarga falló: {e}"))?;
                if !response.status().is_success() { return err(format!("La descarga respondió {}", response.status())); }
                let mut hash = Sha256::new();
                let mut got = 0u64;
                let mut stream = response.bytes_stream();
                while let Some(chunk) = stream.next().await {
                    if self.cancel.load(Ordering::SeqCst) { return err("Instalación cancelada"); }
                    let chunk = chunk.map_err(|e| e.to_string())?;
                    got += chunk.len() as u64;
                    if got > part["size"].as_u64().unwrap() { return err("La descarga supera el tamaño publicado"); }
                    hash.update(&chunk); total.update(&chunk);
                    out.write_all(&chunk).map_err(|e| e.to_string())?;
                    received += chunk.len() as u64;
                    if received - last_report > 4 << 20 || received == size { last_report = received; progress(json!({ "id": id, "phase": "download", "received": received, "total": size })); }
                }
                if got != part["size"].as_u64().unwrap() { return err(format!("Descarga incompleta de {}", part["name"])); }
                if hex::encode(hash.finalize()) != part["sha256"].as_str().unwrap().to_lowercase() { return err(format!("La comprobación SHA-256 de {} no coincide; se ha descartado", part["name"].as_str().unwrap_or(""))); }
            }
            drop(out);
            if hex::encode(total.finalize()) != item["sha256"].as_str().unwrap() { return err(format!("La comprobación SHA-256 de {} no coincide; se ha descartado", item["title"].as_str().unwrap_or(id))); }
            progress(json!({ "id": id, "phase": "extract" }));
            let (zip_c, dest_c, cancel) = (zip_path.clone(), extracted.clone(), self.cancel.clone());
            tokio::task::spawn_blocking(move || extract_zip(&zip_c, &dest_c, &cancel)).await.map_err(|e| e.to_string())??;
            let _ = std::fs::remove_file(&zip_path);
            let paths: Vec<String> = item["paths"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()).collect();
            for p in &paths { if !p.split('/').fold(extracted.clone(), |a, s| a.join(s)).exists() { return err(format!("El paquete de {} no contiene {p}", item["title"].as_str().unwrap_or(id))); } }
            progress(json!({ "id": id, "phase": "activate" }));
            before_replace(id);
            let mut moved: Vec<String> = Vec::new();
            let swap: R<()> = (|| {
                for p in &paths {
                    let target = self.abs(p);
                    let old = PathBuf::from(format!("{}.old", target.display()));
                    if let Some(parent) = target.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
                    remove_any(&old);
                    if target.exists() { std::fs::rename(&target, &old).map_err(|e| format!("No se pudo sustituir {p}: {e}"))?; }
                    std::fs::rename(p.split('/').fold(extracted.clone(), |a, s| a.join(s)), &target).map_err(|e| format!("No se pudo activar {p}: {e}"))?;
                    moved.push(p.clone());
                }
                Ok(())
            })();
            if let Err(e) = swap {
                for p in moved.iter().rev() { let target = self.abs(p); remove_any(&target); let old = PathBuf::from(format!("{}.old", target.display())); if old.exists() { let _ = std::fs::rename(&old, &target); } }
                return Err(e);
            }
            for p in &paths { remove_any(&PathBuf::from(format!("{}.old", self.abs(p).display()))); }
            std::fs::create_dir_all(&self.layout.components).map_err(|e| e.to_string())?;
            std::fs::write(self.layout.components.join(format!("{id}.json")), serde_json::to_string_pretty(&json!({ "id": id, "version": item["version"], "tag": tag, "paths": paths, "installedAt": iso_now() })).unwrap()).map_err(|e| e.to_string())?;
            crate::paths::repair_venv_homes(&self.layout.engine_root);
            progress(json!({ "id": id, "phase": "done" }));
            Ok(())
        }.await;
        let _ = std::fs::remove_dir_all(&temp);
        let _ = std::fs::remove_file(&zip_path);
        result
    }

    pub async fn install(&self, ids: Vec<String>, progress: Progress, before_replace: &(dyn Fn(&str) + Sync)) -> R<Value> {
        {
            let mut busy = self.busy.lock().unwrap();
            if busy.is_some() { return err("Ya hay una instalación en curso"); }
            *busy = Some(ids.join(","));
        }
        self.cancel.store(false, Ordering::SeqCst);
        let result = async {
            let mut ids: Vec<String> = ids.into_iter().filter(|id| CATALOG.iter().any(|e| e.id == id)).collect();
            ids.dedup();
            if ids.is_empty() { return err("No se ha elegido ningún componente"); }
            progress(json!({ "phase": "check" }));
            let release = self.check().await?;
            if release["available"] != true { return err(release["reason"].as_str().unwrap_or("No hay componentes").to_string()); }
            if release["compatible"] != true { return err(format!("Estos componentes necesitan VS Voxi {} o superior", release["minAppVersion"].as_str().unwrap_or("?"))); }
            let tag = release["tag"].as_str().unwrap_or("").to_string();
            let mut results = Vec::new();
            for id in ids {
                if self.cancel.load(Ordering::SeqCst) { return err("Instalación cancelada"); }
                let Some(item) = release["components"].as_array().unwrap().iter().find(|c| c["id"] == id.as_str()).cloned() else { results.push(json!({ "id": id, "ok": false, "error": "No está publicado en esta versión de componentes" })); continue };
                *self.busy.lock().unwrap() = Some(id.clone());
                match self.install_one(&item, &tag, &progress, before_replace).await {
                    Ok(()) => results.push(json!({ "id": id, "ok": true, "version": item["version"] })),
                    Err(e) if self.cancel.load(Ordering::SeqCst) => return err(e),
                    Err(e) => { progress(json!({ "id": id, "phase": "error", "error": e })); results.push(json!({ "id": id, "ok": false, "error": e })); }
                }
            }
            Ok(json!({ "results": results }))
        }.await;
        *self.busy.lock().unwrap() = None;
        let mut result = result?;
        result["status"] = self.status();
        Ok(result)
    }

    pub fn uninstall(&self, id: &str) -> R<Value> {
        if self.busy.lock().unwrap().is_some() { return err("Hay una instalación en curso"); }
        let entry = CATALOG.iter().find(|e| e.id == id).ok_or("Componente desconocido")?;
        let info = self.marker(id).ok_or(format!("{} no se instaló desde VS Voxi: bórralo a mano o reinstálalo desde aquí para poder gestionarlo.", entry.title))?;
        for p in info["paths"].as_array().cloned().unwrap_or_default().iter().filter_map(|p| p.as_str().and_then(safe_relative)) { remove_any(&self.abs(&p)); }
        let _ = std::fs::remove_file(self.layout.components.join(format!("{id}.json")));
        Ok(self.status())
    }
}

fn remove_any(path: &Path) {
    if path.is_dir() { let _ = std::fs::remove_dir_all(path); } else if path.exists() { let _ = std::fs::remove_file(path); }
}

/// Descomprime sin salir de la carpeta de destino (rechaza rutas con .. o absolutas).
pub fn extract_zip(zip_path: &Path, destination: &Path, cancel: &AtomicBool) -> R<()> {
    let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("No se pudo leer el paquete: {e}"))?;
    for i in 0..archive.len() {
        if cancel.load(Ordering::SeqCst) { return err("Instalación cancelada"); }
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(relative) = entry.enclosed_name() else { return err("El paquete contiene rutas no permitidas."); };
        let target = destination.join(relative);
        if entry.is_dir() { std::fs::create_dir_all(&target).map_err(|e| e.to_string())?; continue; }
        if let Some(parent) = target.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
        let mut out = std::fs::File::create(&target).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("No se pudo descomprimir: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rutas_permitidas() {
        for bad in ["../fuera", "data/projects", "data/voices/profiles.json", "C:/Windows", "/etc", "voxi/../../x", "engine/config/voice_profiles.json", "tools/ffmpeg"] { assert!(safe_relative(bad).is_none(), "{bad}"); }
        for good in ["voxi", "data/stt/bin", "engine/runtime/.venv_qwen", "engine/runtime/hf_cache/hub/models--Qwen--x", "engine/tools/python/Python312", "engine/app/qwen_local_generate.py"] { assert_eq!(safe_relative(good).as_deref(), Some(good)); }
    }
    #[test]
    fn manifiestos() {
        let base = json!({ "schema": "vs-voxi.components.v1", "components": [{ "id": "voxi", "version": "1", "size": 10, "sha256": "a".repeat(64), "paths": ["voxi"], "parts": [{ "name": "p1", "size": 10, "sha256": "b".repeat(64) }] }] });
        assert_eq!(validate_manifest(&base).unwrap().len(), 1);
        let mut bad = base.clone(); bad["components"][0]["id"] = json!("virus"); assert!(validate_manifest(&bad).is_err());
        let mut bad = base.clone(); bad["components"][0]["paths"] = json!(["../x"]); assert!(validate_manifest(&bad).is_err());
        let mut bad = base.clone(); bad["components"][0]["size"] = json!(11); assert!(validate_manifest(&bad).is_err());
        let mut bad = base; bad["components"][0]["parts"][0]["name"] = json!("../p"); assert!(validate_manifest(&bad).is_err());
        assert!(check_url("https://ejemplo.com/x").is_err());
        assert!(check_url("https://objects.githubusercontent.com/x").is_ok());
    }
    #[test]
    fn zip_sin_escapes() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("a.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        w.start_file("voxi/voxi.json", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(b"{}").unwrap();
        w.start_file("../fuera.txt", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(b"x").unwrap();
        w.finish().unwrap();
        let dest = dir.path().join("out");
        assert!(extract_zip(&zip_path, &dest, &AtomicBool::new(false)).is_err());
        assert!(!dir.path().join("fuera.txt").exists());
    }
}
