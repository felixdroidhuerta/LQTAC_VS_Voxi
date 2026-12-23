//! Proyectos .tacvs en data/projects (mismo formato que VS Electron y Python).
use crate::audio;
use crate::paths::Layout;
use crate::util::{err, timestamp, R};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Default)]
pub struct Projects {
    pub current: Mutex<Option<PathBuf>>,
    cache: Mutex<HashMap<PathBuf, (std::time::SystemTime, Value)>>,
}

pub fn file_name(value: &str) -> String {
    let clean: String = value.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).collect();
    let clean = clean.trim();
    let clean = if clean.is_empty() { "mi_proyecto" } else { clean };
    if clean.to_lowercase().ends_with(".tacvs") { clean.to_string() } else { format!("{clean}.tacvs") }
}
pub fn inside(root: &Path, target: &Path) -> bool {
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let parent = target.parent().and_then(|p| std::fs::canonicalize(p).ok()).unwrap_or_else(|| target.parent().unwrap_or(target).to_path_buf());
    parent.starts_with(&root) && target.file_name().is_some() && !target.components().any(|c| matches!(c, std::path::Component::ParentDir))
}
fn audio_path(project: &Path, relative: &str) -> Option<PathBuf> {
    let dir = project.parent()?;
    let target = dir.join(relative);
    let canon = std::fs::canonicalize(&target).ok()?;
    let base = std::fs::canonicalize(dir).ok()?;
    (canon.starts_with(&base) && canon.is_file()).then_some(target)
}
fn active_take(project: &Value) -> Option<&Value> {
    let takes = project.get("takes")?.as_array()?;
    let id = project.get("active_take_id");
    takes.iter().find(|t| t.get("id") == id).or_else(|| takes.last())
}

impl Projects {
    pub async fn list(&self, layout: &Layout) -> R<Vec<Value>> {
        std::fs::create_dir_all(&layout.projects).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&layout.projects).map_err(|e| e.to_string())?.flatten() {
            let path = entry.path();
            if !path.extension().map(|e| e.eq_ignore_ascii_case("tacvs")).unwrap_or(false) { continue; }
            if let Ok(summary) = self.summary(layout, &path).await { out.push(summary); }
        }
        out.sort_by(|a, b| b["updatedAt"].as_str().unwrap_or("").cmp(a["updatedAt"].as_str().unwrap_or("")));
        Ok(out)
    }

    /// Resumen con caché por fecha de modificación: no se analiza el audio cada vez que se abre la lista.
    async fn summary(&self, layout: &Layout, path: &Path) -> R<Value> {
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).map_err(|e| e.to_string())?;
        if let Some((when, value)) = self.cache.lock().unwrap().get(path) { if *when == modified { return Ok(value.clone()); } }
        let project: Value = serde_json::from_str(&std::fs::read_to_string(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        if project["project_format"] != "tacvs" { return err("Formato no válido."); }
        let active = active_take(&project);
        let mut duration = active.and_then(|t| t["duration"].as_f64()).unwrap_or(0.0);
        if duration == 0.0 {
            if let Some(file) = active.and_then(|t| t["clean_audio"].as_str()).and_then(|rel| audio_path(path, rel)) { duration = audio::duration(layout, &file).await; }
        }
        let tts = active.and_then(|t| t.get("tts")).cloned().unwrap_or(json!({}));
        let creation = project.get("creation").cloned().unwrap_or(json!({}));
        let pick = |values: &[&Value]| values.iter().find_map(|v| v.as_str().filter(|s| !s.is_empty())).unwrap_or("—").to_string();
        let summary = json!({
            "filePath": path.to_string_lossy(),
            "projectName": project["project_name"].as_str().map(str::to_string).unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().to_string()),
            "updatedAt": project["updated_at"].as_str().or(project["created_at"].as_str()).unwrap_or(""),
            "duration": (duration * 1000.0).round() / 1000.0,
            "system": pick(&[&creation["system"], &tts["mode"], &tts["engine"]]),
            "voice": pick(&[&creation["voice"], &tts["voice"], &tts["profile"], &tts["engine"]]),
            "takes": project["takes"].as_array().map(Vec::len).unwrap_or(0),
        });
        self.cache.lock().unwrap().insert(path.to_path_buf(), (modified, summary.clone()));
        Ok(summary)
    }

    pub fn save(&self, layout: &Layout, mut data: Value) -> R<Value> {
        if data["project_format"] != "tacvs" { return err("Formato de proyecto no válido."); }
        let overwrite = data.get("__overwrite").and_then(Value::as_bool).unwrap_or(false);
        // El nombre se acaba de escribir a mano: se pregunta aunque sea el del proyecto abierto.
        let ask = data.get("__ask").and_then(Value::as_bool).unwrap_or(false);
        if let Some(map) = data.as_object_mut() { map.remove("__overwrite"); map.remove("__ask"); }
        std::fs::create_dir_all(&layout.projects).map_err(|e| e.to_string())?;
        let name = data["project_name"].as_str().unwrap_or("mi_proyecto").to_string();
        let requested = layout.projects.join(file_name(&name));
        let mut current = self.current.lock().unwrap();
        if requested.exists() && !overwrite && (ask || current.as_deref() != Some(requested.as_path())) {
            return Ok(json!({ "canceled": false, "conflict": true, "filePath": requested.to_string_lossy(), "projectName": name }));
        }
        // Con otro nombre se guarda un proyecto nuevo; el que estaba abierto no se toca.
        let previous = current.clone().filter(|p| *p != requested);
        let project_path = requested.clone();
        let dir = project_path.parent().unwrap().to_path_buf();
        let assets = dir.join(format!("{}_assets", project_path.file_stem().unwrap().to_string_lossy()));
        let active = data["active_take_id"].clone();
        let mut skipped: Vec<String> = Vec::new();
        if let Some(takes) = data.get_mut("takes").and_then(Value::as_array_mut) {
            // Una toma antigua cuyo archivo ya no existe (se movió o se borró) no debe impedir guardar las demás.
            let origin = |take: &Value| take["_source_path"].as_str().map(PathBuf::from)
                .or_else(|| previous.as_ref().zip(take["clean_audio"].as_str()).and_then(|(p, rel)| audio_path(p, rel).or_else(|| Some(p.with_file_name(rel)))));
            if let Some(lost) = takes.iter().find(|t| t["id"] == active).and_then(origin).filter(|p| !p.exists()) {
                return err(format!("No se encuentra el audio que tienes abierto: {}. Vuelve a generarlo o abre otra toma.", lost.display()));
            }
            takes.retain(|t| { let ok = origin(t).map(|p| p.exists()).unwrap_or(true); if !ok { skipped.push(t["name"].as_str().unwrap_or("Toma sin nombre").to_string()); } ok });
            for take in takes {
                let Some(source) = origin(take) else { continue };
                let take_dir = assets.join("takes").join(take["id"].as_str().unwrap_or("take_001"));
                std::fs::create_dir_all(&take_dir).map_err(|e| e.to_string())?;
                let ext = source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_else(|| ".mp3".into());
                let clean = take_dir.join(format!("clean{ext}"));
                if clean != source { std::fs::copy(&source, &clean).map_err(|e| e.to_string())?; }
                let relative = clean.strip_prefix(&dir).unwrap_or(&clean).to_string_lossy().replace('\\', "/");
                take["clean_audio"] = json!(relative);
                take.as_object_mut().unwrap().remove("_source_path");
            }
        }
        data["updated_at"] = json!(timestamp());
        std::fs::write(&project_path, serde_json::to_string_pretty(&data).unwrap()).map_err(|e| e.to_string())?;
        *current = Some(project_path.clone());
        Ok(json!({ "canceled": false, "filePath": project_path.to_string_lossy(), "data": data, "skipped": skipped }))
    }

    pub fn open(&self, layout: &Layout, requested: &str) -> R<Value> {
        let path = PathBuf::from(requested);
        if !inside(&layout.projects, &path) || !requested.to_lowercase().ends_with(".tacvs") || !path.exists() { return err("El proyecto debe estar dentro de la carpeta local de proyectos."); }
        let data: Value = serde_json::from_str(&std::fs::read_to_string(&path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        if data["project_format"] != "tacvs" { return err("El archivo no parece un proyecto .tacvs válido."); }
        *self.current.lock().unwrap() = Some(path.clone());
        Ok(json!({ "canceled": false, "filePath": requested, "data": data }))
    }

    pub fn delete(&self, layout: &Layout, requested: &str) -> R<Value> {
        let path = PathBuf::from(requested);
        if !inside(&layout.projects, &path) || !requested.to_lowercase().ends_with(".tacvs") { return err("Proyecto no válido."); }
        if !path.exists() { return Ok(json!({ "deleted": false })); }
        std::fs::remove_file(&path).map_err(|e| e.to_string())?;
        self.cache.lock().unwrap().remove(&path);
        let assets = layout.projects.join(format!("{}_assets", path.file_stem().unwrap().to_string_lossy()));
        if assets.exists() { let _ = std::fs::remove_dir_all(&assets); }
        let mut current = self.current.lock().unwrap();
        if current.as_deref() == Some(path.as_path()) { *current = None; }
        Ok(json!({ "deleted": true, "filePath": requested }))
    }

    pub fn audio_info(&self, relative: &str) -> R<Value> {
        let current = self.current.lock().unwrap().clone().ok_or("No hay un proyecto abierto.")?;
        let file = audio_path(&current, relative).ok_or("No se encuentra el audio de la toma.")?;
        Ok(json!({ "path": file.to_string_lossy() }))
    }

    /// Copia el proyecto y sus audios a una carpeta elegida por el usuario.
    pub fn export(&self, mut data: Value, destination: &Path) -> R<Value> {
        if data["project_format"] != "tacvs" { return err("Formato de proyecto no válido."); }
        let name = file_name(data["project_name"].as_str().unwrap_or("mi_proyecto")).trim_end_matches(".tacvs").to_string();
        let mut root = destination.join(&name);
        let mut n = 2;
        while root.exists() { root = destination.join(format!("{name}_{n}")); n += 1; }
        std::fs::create_dir_all(root.join("assets")).map_err(|e| e.to_string())?;
        let current = self.current.lock().unwrap().clone();
        if let Some(takes) = data.get_mut("takes").and_then(Value::as_array_mut) {
            for (i, take) in takes.iter_mut().enumerate() {
                let source = take.get("_source_path").and_then(Value::as_str).map(PathBuf::from)
                    .or_else(|| take["clean_audio"].as_str().zip(current.as_ref()).map(|(rel, p)| p.parent().unwrap().join(rel)));
                let source = source.filter(|p| p.exists()).ok_or(format!("No se encuentra el audio de la toma {}.", i + 1))?;
                let relative = format!("assets/take_{}{}", i + 1, source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default());
                std::fs::copy(&source, root.join(&relative)).map_err(|e| e.to_string())?;
                take["clean_audio"] = json!(relative);
                take.as_object_mut().unwrap().remove("_source_path");
            }
        }
        let file = root.join(format!("{name}.tacvs"));
        std::fs::write(&file, serde_json::to_string_pretty(&data).unwrap()).map_err(|e| e.to_string())?;
        Ok(json!({ "filePath": file.to_string_lossy() }))
    }
}

/// Proyectos para el MCP: nombres relativos a data/projects, nunca fuera.
pub fn mcp_file(layout: &Layout, value: &str) -> R<PathBuf> {
    let requested = value.trim();
    let path = if Path::new(requested).is_absolute() { PathBuf::from(requested) } else { layout.projects.join(format!("{}.tacvs", crate::util::safe_name(requested, "proyecto"))) };
    if !inside(&layout.projects, &path) || !path.to_string_lossy().to_lowercase().ends_with(".tacvs") { return err("El proyecto debe estar dentro de la carpeta local de proyectos y usar .tacvs."); }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn guardar_abrir_borrar() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::from_root(dir.path(), true);
        layout.ensure_dirs();
        let take = dir.path().join("toma.mp3");
        std::fs::write(&take, b"mp3").unwrap();
        let projects = Projects::default();
        let data = json!({ "project_format": "tacvs", "project_name": "Mi: proyecto", "takes": [{ "id": "take_001", "_source_path": take.to_string_lossy(), "duration": 2.5 }], "active_take_id": "take_001" });
        let saved = projects.save(&layout, data.clone()).unwrap();
        let path = saved["filePath"].as_str().unwrap().to_string();
        assert!(path.ends_with("Mi_ proyecto.tacvs"));
        assert_eq!(saved["data"]["takes"][0]["clean_audio"], "Mi_ proyecto_assets/takes/take_001/clean.mp3");
        let list = projects.list(&layout).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["duration"], 2.5);
        *projects.current.lock().unwrap() = None;
        assert_eq!(projects.save(&layout, json!({ "project_format": "tacvs", "project_name": "Mi: proyecto" })).unwrap()["conflict"], true);
        assert!(projects.open(&layout, "/etc/passwd.tacvs").is_err());
        projects.open(&layout, &path).unwrap();
        // Con el proyecto abierto se guarda sin preguntar, salvo que se acabe de escribir ese nombre.
        let mut typed = saved["data"].clone();
        typed["__ask"] = json!(true);
        assert_eq!(projects.save(&layout, typed).unwrap()["conflict"], true);
        // Otro nombre: proyecto nuevo con sus audios, y el primero sigue en su sitio.
        let mut renamed = saved["data"].clone();
        renamed["project_name"] = json!("Copia");
        let copy = projects.save(&layout, renamed).unwrap();
        assert!(copy["filePath"].as_str().unwrap().ends_with("Copia.tacvs"));
        assert!(layout.projects.join("Copia_assets/takes/take_001/clean.mp3").exists());
        assert!(layout.projects.join("Mi_ proyecto_assets/takes/take_001/clean.mp3").exists());
        projects.delete(&layout, copy["filePath"].as_str().unwrap()).unwrap();
        // Una toma antigua sin archivo se omite; si es la activa, se explica.
        *projects.current.lock().unwrap() = None;
        let lost = json!({ "id": "take_002", "name": "Perdida", "_source_path": dir.path().join("no.mp3").to_string_lossy() });
        let mut two = data.clone();
        two["project_name"] = json!("Dos");
        two["takes"].as_array_mut().unwrap().push(lost);
        let r = projects.save(&layout, two.clone()).unwrap();
        assert_eq!(r["skipped"], json!(["Perdida"]));
        assert_eq!(r["data"]["takes"].as_array().unwrap().len(), 1);
        two["project_name"] = json!("Tres");
        two["active_take_id"] = json!("take_002");
        assert!(projects.save(&layout, two).unwrap_err().contains("que tienes abierto"));
        projects.delete(&layout, r["filePath"].as_str().unwrap()).unwrap();
        projects.open(&layout, &path).unwrap();
        assert!(projects.audio_info("../../toma.mp3").is_err());
        assert!(projects.audio_info("Mi_ proyecto_assets/takes/take_001/clean.mp3").is_ok());
        assert_eq!(projects.delete(&layout, &path).unwrap()["deleted"], true);
        assert!(!dir.path().join("data/projects/Mi_ proyecto_assets").exists());
        assert!(mcp_file(&layout, "../fuera").unwrap().starts_with(&layout.projects));
    }
}
