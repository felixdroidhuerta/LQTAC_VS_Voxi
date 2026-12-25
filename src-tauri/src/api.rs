//! Un único comando Tauri (`api`) con las mismas operaciones que usaba la versión Electron (preload.cjs),
//! para que la interfaz no cambie. src/tauri-bridge.js expone window.voiceStudio, window.voxi y window.vsComponents.
use crate::engine::Engine;
use crate::util::{err, R};
use crate::{audio, mcp_clients, stt, tts};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

pub const AUDIO_EXT: [&str; 10] = ["mp3", "wav", "flac", "m4a", "mp4", "ogg", "aac", "ulaw", "alaw", "sln"];

async fn pick(app: &AppHandle, title: String, filters: Vec<(String, Vec<String>)>, mode: &'static str) -> Vec<PathBuf> {
    let app = app.clone();
    tokio::task::spawn_blocking(move || {
        let mut d = app.dialog().file().set_title(title);
        for (name, ext) in &filters { d = d.add_filter(name, &ext.iter().map(String::as_str).collect::<Vec<_>>()); }
        let to_path = |f: tauri_plugin_dialog::FilePath| f.into_path().ok();
        match mode {
            "many" => d.blocking_pick_files().unwrap_or_default().into_iter().filter_map(to_path).collect(),
            "folder" => d.blocking_pick_folder().and_then(to_path).into_iter().collect(),
            _ => d.blocking_pick_file().and_then(to_path).into_iter().collect(),
        }
    }).await.unwrap_or_default()
}
async fn save_dialog(app: &AppHandle, title: &str, default_name: &str, filters: Vec<(String, Vec<String>)>) -> Option<PathBuf> {
    let (app, title, name) = (app.clone(), title.to_string(), default_name.to_string());
    tokio::task::spawn_blocking(move || {
        let mut d = app.dialog().file().set_title(title).set_file_name(name);
        for (n, ext) in &filters { d = d.add_filter(n, &ext.iter().map(String::as_str).collect::<Vec<_>>()); }
        d.blocking_save_file().and_then(|f| f.into_path().ok())
    }).await.ok().flatten()
}
fn audio_filter() -> Vec<(String, Vec<String>)> { vec![("Audio".into(), AUDIO_EXT.iter().map(|s| s.to_string()).collect())] }
fn p(path: &Path) -> String { path.to_string_lossy().to_string() }
fn title(payload: &Value, fallback: &str) -> String { payload["title"].as_str().unwrap_or(fallback).to_string() }
fn pack_folder(file: &Path) -> R<PathBuf> {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let parent = file.parent().unwrap_or(Path::new("."));
    let mut folder = parent.join(format!("{stem}_pack"));
    let mut n = 2;
    while folder.exists() { folder = parent.join(format!("{stem}_pack_{n}")); n += 1; }
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    Ok(folder.join(file.file_name().unwrap()))
}
fn exe_path() -> PathBuf { std::env::current_exe().unwrap_or_default() }
fn manual_path(engine: &Engine) -> Option<PathBuf> {
    [engine.layout.install_root.join("docs").join("manual.pdf"), engine.layout.install_root.join("assets").join("manual-local.pdf")].into_iter().find(|f| f.exists())
}

pub async fn dispatch(app: &AppHandle, engine: &Arc<Engine>, op: &str, payload: Value) -> R<Value> {
    // Si Voxi está tomando nota, apunta lo que la persona hace y sale bien.
    let doing = op.split(':').next().is_some_and(|area| ["audio", "stt", "voice", "clone"].contains(&area)).then(|| payload.clone());
    let result = run(app, engine, op, payload).await;
    if let (Some(payload), Ok(done)) = (doing, &result) {
        if done["canceled"] != true {
            let steps = engine.voxi.watched(op, &payload);
            if !steps.is_empty() { emitter(app, "voxi:event")(json!({ "type": "watched", "steps": steps })); }
        }
    }
    result
}
async fn run(app: &AppHandle, engine: &Arc<Engine>, op: &str, payload: Value) -> R<Value> {
    let layout = &engine.layout;
    match op {
        "app:info" => Ok(json!({ "name": "VS Voxi", "version": engine.version, "sourceRoot": p(&layout.engine_root), "projectsRoot": p(&layout.projects), "installRoot": p(&layout.install_root), "native": true })),
        "voice:status" => Ok(tts::status(layout)),
        "voice:ping" => Ok(json!({ "pong": true })),
        "voice:listVoices" => Ok(json!(tts::edge_voices(&engine.http).await?)),
        "voice:generate" => { if payload["engine"] == "qwen" { engine.voxi.make_room(false).await; } tts::generate(layout, &engine.http, &payload).await }
        "voice:generateEdge" => tts::edge_generate(layout, &payload).await,
        "clone:listProfiles" => Ok(json!(tts::list_profiles(layout))),
        "clone:saveProfile" => tts::save_profile(layout, &payload).await,
        "clone:generate" => { if payload["engine"] == "qwen" { engine.voxi.make_room(false).await; } tts::clone_generate(layout, &payload).await }
        "stt:status" => Ok(stt::status(layout)),
        "stt:transcribe" => stt::transcribe(layout, &payload).await,
        "audio:analyze" => audio::analyze(layout, &payload).await,
        "audio:render" => audio::render(layout, &payload).await,
        "audio:merge" => audio::merge(layout, &payload).await,
        "audio:idtag" => audio::idtag(layout, &payload).await,
        "audio:readTags" => audio::read_tags(layout, &payload).await,
        "app:zoom" => {
            let level = payload.as_f64().unwrap_or(1.0).clamp(0.6, 2.0);
            if let Some(w) = app.get_webview_window("main") { w.set_zoom(level).map_err(|e| e.to_string())?; }
            Ok(json!(level))
        }
        "audio:split" => audio::split(layout, &payload).await,
        "audio:convert" => {
            let profile = payload["profile"].as_str().unwrap_or("mp3").to_string();
            let name = format!("{}{}", payload["name"].as_str().unwrap_or("audio_convertido"), audio::extension_for(&profile));
            let Some(file) = save_dialog(app, "Guardar audio convertido", &name, vec![]).await else { return Ok(json!({ "canceled": true })) };
            let output = if audio::pack(&profile).is_some() { pack_folder(&file)? } else { file };
            let mut msg = payload.clone();
            msg["output_path"] = json!(p(&output));
            audio::convert(layout, &msg).await
        }
        "audio:export" => {
            let profile = payload["profile"].as_str().unwrap_or("").to_string();
            if audio::profile(&profile).is_none() && audio::pack(&profile).is_none() { return err("Selecciona un formato de exportación válido."); }
            let ext = audio::extension_for(&profile).trim_start_matches('.').to_string();
            let Some(file) = save_dialog(app, "Exportar audio renderizado", &format!("VS Voxi.{ext}"), vec![(profile.clone(), vec![ext])]).await else { return Ok(json!({ "canceled": true })) };
            let output = if audio::pack(&profile).is_some() { pack_folder(&file)? } else { file };
            let mut msg = payload.clone();
            msg["output_path"] = json!(p(&output));
            let mut result = audio::export(layout, &msg).await?;
            result["canceled"] = json!(false);
            Ok(result)
        }
        "audio:batch" => batch(app, engine, payload).await,
        "audio:selectFiles" => { let files = pick(app, title(&payload, "Seleccionar audios"), if payload["images"] == true { let all = AUDIO_EXT.iter().chain(&crate::voxi_files::IMAGE_EXT).map(|s| s.to_string()).collect(); vec![("Audio e imágenes".into(), all)] } else { audio_filter() }, "many").await; Ok(json!({ "canceled": files.is_empty(), "filePaths": files.iter().map(|f| p(f)).collect::<Vec<_>>() })) }
        "audio:selectFile" => { let f = pick(app, title(&payload, "Seleccionar audio"), audio_filter(), "one").await; Ok(json!({ "canceled": f.is_empty(), "filePath": f.first().map(|x| p(x)) })) }
        "audio:selectImageFile" => { let f = pick(app, title(&payload, "Seleccionar carátula"), vec![("Imágenes".into(), vec!["jpg".into(), "jpeg".into(), "png".into(), "webp".into()])], "one").await; Ok(json!({ "canceled": f.is_empty(), "filePath": f.first().map(|x| p(x)) })) }
        "stt:selectModel" => { let f = pick(app, title(&payload, "Seleccionar modelo STT"), vec![("Modelo Whisper.cpp".into(), vec!["bin".into(), "gguf".into()])], "one").await; Ok(json!({ "canceled": f.is_empty(), "filePath": f.first().map(|x| p(x)) })) }
        "stt:selectRuntime" => { let f = pick(app, title(&payload, "Seleccionar whisper-cli"), vec![], "one").await; Ok(json!({ "canceled": f.is_empty(), "filePath": f.first().map(|x| p(x)) })) }
        "stt:export" => {
            let Some(file) = save_dialog(app, "Guardar transcripción", "Transcripción.docx", vec![("Documento Word (.docx)".into(), vec!["docx".into()]), ("Texto sin formato (.txt)".into(), vec!["txt".into()])]).await else { return Ok(json!({ "canceled": true })) };
            let mut msg = payload.clone();
            msg["format"] = json!(if file.extension().map(|e| e.eq_ignore_ascii_case("txt")).unwrap_or(false) { "txt" } else { "docx" });
            msg["output_path"] = json!(p(&file));
            stt::export(&msg)
        }
        "project:reset" => { *engine.projects.current.lock().unwrap() = None; set_title(app, "VS Voxi — Proyecto nuevo"); Ok(json!(true)) }
        "project:save" => { let r = engine.projects.save(layout, payload)?; if let Some(f) = r["filePath"].as_str().filter(|_| r["conflict"] != true) { set_title(app, &format!("{} — VS Voxi", Path::new(f).file_name().unwrap_or_default().to_string_lossy())); } Ok(r) }
        "project:list" => Ok(json!(engine.projects.list(layout).await?)),
        "project:open" => { let r = engine.projects.open(layout, payload.as_str().unwrap_or(""))?; set_title(app, &format!("{} — VS Voxi", Path::new(r["filePath"].as_str().unwrap_or("")).file_name().unwrap_or_default().to_string_lossy())); Ok(r) }
        "project:delete" => engine.projects.delete(layout, payload.as_str().unwrap_or("")),
        "project:audioInfo" => engine.projects.audio_info(payload.as_str().unwrap_or("")),
        "project:export" => {
            let folder = pick(app, "Carpeta de destino del proyecto".into(), vec![], "folder").await;
            let Some(dir) = folder.first() else { return Ok(json!({ "canceled": true })) };
            engine.projects.export(payload, dir)
        }
        "voice:revealOutput" => { let f = PathBuf::from(payload.as_str().unwrap_or("")); if !f.exists() { return err("No se encuentra el archivo de audio."); } app.opener().reveal_item_in_dir(&f).map_err(|e| e.to_string())?; Ok(json!(true)) }
        "help:manual" => { let f = manual_path(engine).ok_or("No se encuentra el manual.")?; app.opener().open_path(p(&f), None::<&str>).map_err(|e| e.to_string())?; Ok(Value::Null) }
        "app:openExternal" => {
            let url = payload.as_str().unwrap_or("");
            let allowed = ["https://portal.azure.com/#create/Microsoft.CognitiveServicesSpeechServices", "https://learn.microsoft.com/azure/ai-services/speech-service/overview", "https://github.com/felixdroidhuerta/LQTAC_VS_Voxi/releases"];
            if !allowed.contains(&url) { return err("Enlace externo no permitido."); }
            app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())?;
            Ok(json!(true))
        }
        "azure:environment" => Ok(json!({ "key": std::env::var("SPEECH_KEY").or_else(|_| std::env::var("AZURE_SPEECH_KEY")).unwrap_or_default(), "region": std::env::var("SPEECH_REGION").or_else(|_| std::env::var("AZURE_SPEECH_REGION")).unwrap_or_default(), "voice": std::env::var("AZURE_SPEECH_VOICE").unwrap_or_else(|_| "es-ES-ElviraNeural".into()) })),
        "mcp:config" => {
            let exe = exe_path();
            let mut cfg = mcp_clients::config(&exe);
            let dir = layout.mcp.join("clients");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let saved = json!({ "json": p(&dir.join("mcp-client.json")), "codex": p(&dir.join("codex-config.toml")), "claude": p(&dir.join("claude-code.txt")) });
            let _ = std::fs::write(dir.join("mcp-client.json"), serde_json::to_string_pretty(&cfg["configuration"]).unwrap());
            let _ = std::fs::write(dir.join("codex-config.toml"), cfg["codex"].as_str().unwrap_or(""));
            let _ = std::fs::write(dir.join("claude-code.txt"), format!("{}\n", cfg["claudeCommand"].as_str().unwrap_or("")));
            cfg["saved"] = saved;
            cfg["files"] = json!({ "claude": p(&mcp_clients::claude_file()), "claudeDesktop": p(&mcp_clients::claude_desktop_file()), "codex": p(&mcp_clients::codex_file()) });
            cfg["status"] = mcp_clients::status(&exe);
            Ok(cfg)
        }
        "mcp:install" => { let target = payload.as_str().unwrap_or(""); let file = mcp_clients::install(target, &exe_path())?; Ok(json!({ "file": p(&file), "status": mcp_clients::status(&exe_path()) })) }

        // ---------- Voxi ----------
        "voxi:status" => Ok(engine.voxi.status()),
        "voxi:start" => engine.voxi.start(&engine.http).await,
        "voxi:stop" => { engine.voxi.stop(); Ok(engine.voxi.status()) }
        "voxi:send" => engine.voxi.send(engine, &payload, emitter(app, "voxi:event")).await,
        "voxi:confirm" => engine.voxi.confirm(engine, &payload, emitter(app, "voxi:event")).await,
        "voxi:cancel" => Ok(engine.voxi.cancel()),
        "voxi:reset" => Ok(engine.voxi.reset()),
        "voxi:saveSettings" => engine.voxi.save_settings(&payload),
        "voxi:memory" => Ok(engine.voxi.learned(engine.voxi.memory.view())),
        "voxi:memoryEnabled" => engine.voxi.memory.set_enabled(payload == true).map(|v| engine.voxi.learned(v)),
        "voxi:memoryDelete" => engine.voxi.forget(crate::voxi_memory::valid_id(&payload)?),
        "voxi:memoryClear" => engine.voxi.memory.forget(None).map(|v| engine.voxi.learned(v)),
        "voxi:watch" => Ok(engine.voxi.watch(payload.as_str())),
        "voxi:watchEnd" => engine.voxi.watch_end(),
        "voxi:learnWord" => engine.voxi.teach(&payload),
        "voxi:attach" => crate::voxi_files::check(engine, &payload).await,
        "voxi:processes" => Ok(crate::voxi_processes::view(engine).await),
        "voxi:processSave" => { engine.voxi.processes.save(&payload)?; Ok(crate::voxi_processes::view(engine).await) }
        "voxi:processDelete" => { engine.voxi.processes.delete(payload.as_str().unwrap_or(""))?; Ok(crate::voxi_processes::view(engine).await) }
        "voxi:servers" => Ok(json!(engine.voxi.servers_text())),
        "voxi:saveServers" => engine.voxi.save_servers(payload.as_str().unwrap_or("")).await,
        "voxi:importClaudeServers" => import_claude(payload.as_str().unwrap_or("{}")),
        "voxi:speak" => {
            let text: String = payload.as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(600).collect();
            if text.is_empty() { return Ok(Value::Null); }
            let voice = engine.voxi.settings()["voice"].as_str().unwrap_or("es-ES-ElviraNeural").to_string();
            let result = tts::edge_generate(layout, &json!({ "text": text, "voice": voice, "rate": "+6%", "pitch": "+18Hz", "name": "voxi_voz" })).await?;
            // Solo se conserva la última frase leída.
            let mut last = LAST_SPEECH.lock().unwrap();
            if let Some(old) = last.replace(result["path"].as_str().unwrap_or("").to_string()) { let _ = std::fs::remove_file(old); }
            Ok(result)
        }

        // ---------- componentes ----------
        "components:status" => Ok(engine.components.status()),
        "components:check" => engine.components.check().await,
        "components:install" => {
            let ids: Vec<String> = payload.as_array().map(|l| l.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
            let progress = emitter(app, "components:progress");
            let voxi_engine = engine.clone();
            let before = move |id: &str| { if id == "voxi" { voxi_engine.voxi.stop(); } };
            engine.components.install(ids, progress, &before).await
        }
        "components:cancel" => { engine.components.cancel(); Ok(json!(true)) }
        "components:uninstall" => { let id = payload.as_str().unwrap_or(""); if id == "voxi" { engine.voxi.stop(); } engine.components.uninstall(id) }
        "components:revealRoot" => { app.opener().open_path(p(&layout.install_root), None::<&str>).map_err(|e| e.to_string())?; Ok(json!(true)) }
        #[cfg(debug_assertions)]
        "test:log" => { eprintln!("[ui] {}", payload); Ok(Value::Null) }
        #[cfg(debug_assertions)]
        "test:shot" => {
            // Solo en desarrollo: captura de pantalla para la prueba de humo (necesita ImageMagick y VSVOXI_SHOTS).
            let dir = std::env::var("VSVOXI_SHOTS").map_err(|_| "sin VSVOXI_SHOTS".to_string())?;
            let name = crate::util::safe_name(payload.as_str().unwrap_or("captura"), "captura");
            let out = std::process::Command::new("import").args(["-window", "root", &format!("{dir}/{name}.png")]).status().map_err(|e| e.to_string())?;
            Ok(json!(out.success()))
        }
        _ => err(format!("Operación no soportada: {op}")),
    }
}

static LAST_SPEECH: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn emitter(app: &AppHandle, channel: &'static str) -> Arc<dyn Fn(Value) + Send + Sync> {
    let app = app.clone();
    Arc::new(move |data: Value| { let _ = app.emit(channel, data); })
}
fn set_title(app: &AppHandle, text: &str) { if let Some(w) = app.get_webview_window("main") { let _ = w.set_title(text); } }

/// Copia al editor (sin guardar) los servidores stdio de Claude Code, salvo el propio VS Voxi.
fn import_claude(text: &str) -> R<Value> {
    let mut current: Value = serde_json::from_str(text).map_err(|_| "Corrige primero el JSON del editor.".to_string())?;
    if !current["mcpServers"].is_object() { current = json!({ "mcpServers": {} }); }
    let claude: Value = std::fs::read_to_string(mcp_clients::claude_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).ok_or("No se encuentra la configuración de Claude Code en este equipo.")?;
    let mut added = Vec::new();
    for (name, entry) in claude["mcpServers"].as_object().cloned().unwrap_or_default() {
        if [mcp_clients::NAME, "voice-studio"].contains(&name.as_str()) || !current["mcpServers"][&name].is_null() || !entry["command"].is_string() { continue; }
        let mut e = json!({ "command": entry["command"] });
        if entry["args"].is_array() { e["args"] = entry["args"].clone(); }
        if entry["env"].is_object() { e["env"] = entry["env"].clone(); }
        current["mcpServers"][&name] = e;
        added.push(name);
    }
    Ok(json!({ "text": serde_json::to_string_pretty(&current).unwrap(), "added": added }))
}

/// Conversión por lotes: 3 archivos a la vez.
async fn batch(app: &AppHandle, engine: &Arc<Engine>, options: Value) -> R<Value> {
    let folder = options["folder"] == true;
    let selected: Vec<PathBuf> = match options["inputs"].as_array() {
        Some(list) => list.iter().filter_map(|v| v.as_str().map(PathBuf::from)).collect(),
        None => pick(app, if folder { "Seleccionar carpeta de audio".into() } else { "Seleccionar audios".into() }, if folder { vec![] } else { vec![("Audio".into(), ["mp3", "wav", "flac", "ogg", "m4a", "aac", "wma"].iter().map(|s| s.to_string()).collect())] }, if folder { "folder" } else { "many" }).await,
    };
    if selected.is_empty() { return Ok(json!({ "canceled": true })); }
    let re = regex::Regex::new(r"(?i)\.(mp3|wav|flac|ogg|m4a|aac|wma)$").unwrap();
    let mut inputs = Vec::new();
    fn scan(dir: &Path, re: &regex::Regex, out: &mut Vec<PathBuf>) { if let Ok(rd) = std::fs::read_dir(dir) { for e in rd.flatten() { let path = e.path(); if path.is_dir() { scan(&path, re, out); } else if re.is_match(&path.to_string_lossy()) { out.push(path); } } } }
    if folder && options["inputs"].is_null() { scan(&selected[0], &re, &mut inputs); } else { inputs = selected.clone(); }
    if inputs.is_empty() { return err("No se encontraron archivos de audio."); }
    if options["selectOnly"] == true { return Ok(json!({ "inputs": inputs.iter().map(|i| p(i)).collect::<Vec<_>>(), "folder": if folder { json!(p(&selected[0])) } else { Value::Null } })); }
    let Some(destination) = pick(app, "Carpeta de salida de los audios convertidos".into(), vec![], "folder").await.into_iter().next() else { return Ok(json!({ "canceled": true })) };
    let total = inputs.len();
    let profile = options["profile"].clone();
    let queue = Arc::new(std::sync::Mutex::new(inputs.into_iter().enumerate().collect::<Vec<_>>()));
    let errors = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let send = emitter(app, "audio:batchProgress");
    let mut workers = Vec::new();
    for _ in 0..3.min(total) {
        let (queue, errors, count, send, engine, profile, destination) = (queue.clone(), errors.clone(), count.clone(), send.clone(), engine.clone(), profile.clone(), destination.clone());
        workers.push(tokio::spawn(async move {
            loop {
                let next = { let mut q = queue.lock().unwrap(); if q.is_empty() { None } else { Some(q.remove(0)) } };
                let Some((index, input)) = next else { break };
                send(json!({ "index": index, "total": total, "input": p(&input), "state": "converting", "directory": p(&destination) }));
                let stem = input.file_stem().unwrap_or_default().to_string_lossy().to_string();
                let result = audio::convert(&engine.layout, &json!({ "input_path": p(&input), "profile": profile, "name": format!("{stem}_convertido") })).await;
                match result {
                    Ok(r) => {
                        for file in r["files"].as_array().cloned().unwrap_or_default() {
                            let src = PathBuf::from(file["path"].as_str().unwrap_or(""));
                            let ext = src.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
                            let target = crate::util::unique_target(&destination, &stem, &ext);
                            let _ = std::fs::copy(&src, &target);
                        }
                        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        send(json!({ "index": index, "total": total, "input": p(&input), "state": "done" }));
                    }
                    Err(e) => { errors.lock().unwrap().push(format!("{}: {e}", input.file_name().unwrap_or_default().to_string_lossy())); send(json!({ "index": index, "total": total, "input": p(&input), "state": "error", "error": e })); }
                }
            }
        }));
    }
    for w in workers { let _ = w.await; }
    let errors = errors.lock().unwrap().clone();
    Ok(json!({ "count": count.load(std::sync::atomic::Ordering::SeqCst), "total": total, "errors": errors, "directory": p(&destination) }))
}
