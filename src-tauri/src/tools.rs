//! Herramientas MCP de Voice Studio. Las usan el modo `--mcp` (Claude, Codex…) y Voxi dentro de la app.
use crate::engine::Engine;
use crate::util::{err, iso_now, safe_name, unique_target, R};
use crate::{audio, projects, stt, tts};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Arc;

fn generation_properties() -> Value {
    json!({
        "text": { "type": "string", "description": "Texto que se pronuncia." },
        "engine": { "type": "string", "enum": ["edge", "azure", "qwen", "melo", "matxa", "clone"], "description": "Motor de voz." },
        "voice": { "type": "string", "description": "Voz del motor (p. ej. es-ES-ElviraNeural en Edge)." },
        "language": { "type": "string" }, "model": { "type": "string" }, "instruct": { "type": "string", "description": "Estilo (solo Qwen)." },
        "profile": { "type": "string", "description": "Solo con engine=clone: nombre exacto del perfil de voz guardado." }, "clone_engine": { "type": "string", "enum": ["qwen", "openvoice"], "description": "Motor que clona. No es un perfil." },
        "accent": { "type": "string" }, "speed": { "type": "number" }, "temperature": { "type": "number" }, "length_scale": { "type": "number" },
        "rate": { "type": "number", "minimum": -50, "maximum": 50, "description": "Velocidad en porcentaje." },
        "pitch": { "type": "number", "minimum": -100, "maximum": 100, "description": "Tono en Hz." },
        "volume": { "type": "number", "minimum": -50, "maximum": 50, "description": "Volumen en porcentaje." },
        "output_profile": { "type": "string" }, "output_directory": { "type": "string" }, "name": { "type": "string" },
        "cinema_project": { "type": "string" }, "scene_id": { "type": "string" }, "track_name": { "type": "string" }, "position_seconds": { "type": "number" }, "target_duration": { "type": "number" }
    })
}
fn obj(properties: Value, required: &[&str]) -> Value {
    let mut o = json!({ "type": "object", "properties": properties, "additionalProperties": false });
    if !required.is_empty() { o["required"] = json!(required); }
    o
}
const READ: (bool, bool) = (true, false);
const WRITE: (bool, bool) = (false, false);
const DESTROY: (bool, bool) = (false, true);

pub fn definitions() -> Vec<Value> {
    let g = generation_properties();
    let t = |name: &str, title: &str, description: &str, schema: Value, hints: (bool, bool)| json!({ "name": name, "title": title, "description": description, "inputSchema": schema, "annotations": { "readOnlyHint": hints.0, "destructiveHint": hints.1 } });
    vec![
        t("voice_studio_status", "Estado del motor", "Dice qué hay instalado en este equipo: motores de voz, clonación y transcripción con sus modelos, perfiles, componentes, FFmpeg y carpetas.", obj(json!({}), &[]), READ),
        t("voice_catalog", "Catálogo de voces", "Consulta motores, modelos, idiomas, voces, perfiles y formatos realmente disponibles. Debe usarse antes de elegir una voz.", obj(json!({ "engine": { "type": "string" }, "include_voices": { "type": "boolean", "default": true }, "locale": { "type": "string", "description": "Filtra las voces Edge por idioma, p. ej. es-ES." } }), &[]), READ),
        t("voice_generate_audition", "Prueba de voz", "Genera una prueba corta para que el usuario pueda escoger narrador.", obj(g.clone(), &["text", "engine", "voice"]), WRITE),
        t("voice_generate_narration", "Generar narración", "Genera una narración y un manifiesto con metadatos listos para Cinema Studio.", obj(g.clone(), &["text", "engine"]), WRITE),
        t("voice_generate_batch", "Narraciones por escenas", "Inicia la generación asíncrona de narraciones por escenas.", obj(json!({ "defaults": { "type": "object", "properties": g }, "scenes": { "type": "array", "minItems": 1, "items": { "type": "object", "required": ["text"], "properties": generation_properties() } } }), &["scenes"]), WRITE),
        t("voice_job_status", "Progreso de un lote", "Consulta progreso y resultados de una generación por escenas.", obj(json!({ "job_id": { "type": "string" } }), &["job_id"]), READ),
        t("voice_analyze_audio", "Analizar audio", "Analiza duración y forma de onda de un audio y, si se pide, su volumen percibido y sus silencios.", obj(json!({ "path": { "type": "string" }, "loudness": { "type": "boolean" }, "silence": { "type": "object", "properties": { "where": { "type": "string", "enum": ["all", "ends", "start", "end"] }, "min": { "type": "number" }, "keep": { "type": "number" } } } }), &["path"]), READ),
        t("voice_list_clone_profiles", "Perfiles de clonación", "Lista los perfiles de clonación: voces guardadas por el usuario, con su nombre. No son motores. Una lista vacía significa que no hay ninguno.", obj(json!({}), &[]), READ),
        t("voice_save_clone_profile", "Guardar perfil de clonación", "Crea un perfil local autorizado a partir de un WAV y su transcripción exacta.", obj(json!({ "name": { "type": "string" }, "sample_path": { "type": "string" }, "reference_text": { "type": "string" }, "language": { "type": "string", "default": "es" } }), &["name", "sample_path", "reference_text"]), WRITE),
        t("voice_adapt_profile_to_qwen", "Convertir perfil a Qwen3", "Crea un perfil nuevo para Qwen3 a partir de un perfil con muestra larga: elige sus 12 segundos más limpios, los guarda en WAV a 24 kHz y los transcribe. El original no cambia.", obj(json!({ "profile": { "type": "string" } }), &["profile"]), WRITE),
        t("voice_profile_from_audio", "Crear perfil de voz", "Crea un perfil de voz clonada a partir de cualquier audio con voz: elige sus 12 segundos más limpios, los guarda en WAV a 24 kHz y los transcribe.", obj(json!({ "input_path": { "type": "string" }, "name": { "type": "string", "description": "Nombre del perfil" }, "language": { "type": "string", "default": "es" } }), &["input_path", "name"]), WRITE),
        t("voice_transcribe", "Transcribir audio", "Transcribe un audio con Whisper.cpp o faster-whisper.", obj(json!({ "input_path": { "type": "string" }, "engine": { "type": "string", "enum": ["whispercpp", "fasterwhisper"] }, "language": { "type": "string", "default": "auto" }, "translate": { "type": "boolean" }, "model": { "type": "string" }, "executable": { "type": "string" } }), &["input_path", "engine"]), WRITE),
        t("voice_convert_audio", "Convertir audio", "Convierte un audio a uno de los perfiles devueltos por voice_catalog.", obj(json!({ "input_path": { "type": "string" }, "profile": { "type": "string" }, "name": { "type": "string" } }), &["input_path", "profile"]), WRITE),
        t("voice_merge_audio", "Fusionar audios", "Fusiona varios audios en secuencia o mezcla.", obj(json!({ "input_paths": { "type": "array", "minItems": 2, "items": { "type": "string" } }, "mode": { "type": "string", "enum": ["append", "mix", "stereo"], "default": "append", "description": "append: uno tras otro. mix: a la vez. stereo: dos audios, uno en cada canal." }, "cross": { "type": "number", "minimum": 0, "description": "Segundos de fundido entre un audio y el siguiente, con append." }, "lufs": { "type": "number", "minimum": -40, "maximum": -5, "description": "Iguala el volumen de cada audio antes de unirlos." }, "name": { "type": "string" } }), &["input_paths"]), WRITE),
        t("voice_split_audio", "Dividir audio", "Divide un audio en los puntos indicados en segundos.", obj(json!({ "input_path": { "type": "string" }, "split_points": { "type": "array", "items": { "type": "number" } }, "duration": { "type": "number" }, "name": { "type": "string" } }), &["input_path", "split_points"]), WRITE),
        t("voice_render_audio", "Editar audio", "Aplica recortes, volumen, efectos, fundidos, volumen igualado y quita silencios.", obj(json!({ "input_path": { "type": "string" }, "duration": { "type": "number" }, "cuts": { "type": "array", "items": { "type": "array", "minItems": 2, "maxItems": 2, "items": { "type": "number" } } }, "volume": { "type": "number" }, "effect": { "type": "string", "enum": ["none", "radio", "echo", "robot", "bitcrusher", "warm"] }, "fx": { "type": "object" }, "fade_in": { "type": "number", "minimum": 0, "description": "Segundos de fundido de entrada." }, "fade_out": { "type": "number", "minimum": 0, "description": "Segundos de fundido de salida." }, "lufs": { "type": "number", "minimum": -40, "maximum": -5, "description": "Iguala el volumen percibido: -16 voz y podcast, -14 redes, -23 radio y televisión." }, "level": { "type": "boolean", "description": "Nivela las partes flojas y las fuertes antes de igualar." }, "like": { "type": "string", "description": "Ruta de otro audio: se copia su volumen." }, "silence": { "type": "object", "description": "Quita los silencios.", "properties": { "where": { "type": "string", "enum": ["all", "ends", "start", "end"] }, "min": { "type": "number", "description": "Segundos a partir de los que sobra una pausa; 0.5 si no se dice." }, "keep": { "type": "number", "description": "Segundos que se dejan de cada pausa; 0.25 si no se dice." } } }, "name": { "type": "string" } }), &["input_path"]), WRITE),
        t("voice_write_tags", "Escribir etiquetas", "Escribe el título, el artista y otras etiquetas (IDTAG) de un audio, y su carátula si es un MP3.", obj(json!({ "input_path": { "type": "string" }, "tags": { "type": "object", "properties": { "title": { "type": "string" }, "artist": { "type": "string" }, "album": { "type": "string" }, "album_artist": { "type": "string" }, "track": { "type": "string", "description": "Número de pista: 3 o 3/12." }, "genre": { "type": "string" }, "date": { "type": "string" }, "comment": { "type": "string" } } }, "cover_path": { "type": "string", "description": "Imagen JPG, PNG o WebP para la carátula." }, "in_place": { "type": "boolean", "default": false, "description": "true: en el mismo archivo. false: en una copia." } }), &["input_path"]), WRITE),
        t("voice_project_list", "Lista de proyectos", "Lista proyectos TACVS locales.", obj(json!({}), &[]), READ),
        t("voice_project_read", "Leer proyecto", "Lee un proyecto TACVS local completo.", obj(json!({ "project": { "type": "string" } }), &["project"]), READ),
        t("voice_project_save", "Guardar proyecto", "Guarda un proyecto TACVS local. No sobrescribe salvo overwrite=true.", obj(json!({ "name": { "type": "string" }, "project": { "type": "object" }, "overwrite": { "type": "boolean", "default": false } }), &["name", "project"]), WRITE),
        t("voice_project_delete", "Borrar proyecto", "Borra un proyecto local solo con confirm=\"BORRAR\".", obj(json!({ "project": { "type": "string" }, "confirm": { "type": "string", "enum": ["BORRAR"] } }), &["project", "confirm"]), DESTROY),
    ]
}

fn sha256_file(path: &std::path::Path) -> String {
    use std::io::Read;
    let mut hasher = Sha256::new();
    if let Ok(mut f) = std::fs::File::open(path) {
        let mut buf = vec![0u8; 1 << 16];
        while let Ok(n) = f.read(&mut buf) { if n == 0 { break; } hasher.update(&buf[..n]); }
    }
    hex::encode(hasher.finalize())
}
fn signed(v: &Value, unit: &str) -> String { let x = v.as_f64().unwrap_or(0.0); format!("{}{}{unit}", if x >= 0.0 { "+" } else { "" }, x) }

async fn finalize(engine: &Engine, result: Value, args: &Value, kind: &str) -> R<Value> {
    let layout = &engine.layout;
    let name = safe_name(args["name"].as_str().unwrap_or(kind), kind);
    let profile = args["output_profile"].as_str().filter(|p| !["original", "source", ""].contains(p));
    let mut source = PathBuf::from(result["path"].as_str().unwrap_or_default());
    if let Some(p) = profile {
        let converted = audio::convert(layout, &json!({ "input_path": source.to_string_lossy(), "profile": p, "name": name })).await?;
        source = PathBuf::from(converted["files"][0]["path"].as_str().unwrap_or_default());
    }
    let dir = args["output_directory"].as_str().map(PathBuf::from).unwrap_or_else(|| layout.outputs.join("mcp"));
    let ext = source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_else(|| ".mp3".into());
    let target = unique_target(&dir, &name, &ext);
    std::fs::copy(&source, &target).map_err(|e| e.to_string())?;
    let duration = audio::duration(layout, &target).await;
    let manifest = json!({
        "schema": "lqtac.voice-asset.v1", "id": uuid::Uuid::new_v4().to_string(), "created_at": iso_now(), "kind": kind,
        "audio_path": target.to_string_lossy(), "duration": duration, "sha256": sha256_file(&target), "text": args["text"],
        "engine": args["engine"], "model": args.get("model").cloned().unwrap_or(Value::Null), "language": args.get("language").cloned().unwrap_or(Value::Null),
        "voice": args.get("voice").or(args.get("profile")).cloned().unwrap_or(Value::Null), "accent": args.get("accent").cloned().unwrap_or(Value::Null),
        "style": args.get("instruct").cloned().unwrap_or(Value::Null),
        "adjustments": { "rate": args.get("rate").cloned().unwrap_or(json!(0)), "pitch_hz": args.get("pitch").cloned().unwrap_or(json!(0)), "volume": args.get("volume").cloned().unwrap_or(json!(0)) },
        "output_profile": profile.unwrap_or("original"),
        "cinema": { "project": args.get("cinema_project").cloned().unwrap_or(Value::Null), "scene_id": args.get("scene_id").cloned().unwrap_or(Value::Null), "track_name": args["track_name"].as_str().unwrap_or("Narración"), "position_seconds": args.get("position_seconds").cloned().unwrap_or(Value::Null), "target_duration": args.get("target_duration").cloned().unwrap_or(Value::Null) }
    });
    let manifests = layout.mcp.join("manifests");
    std::fs::create_dir_all(&manifests).map_err(|e| e.to_string())?;
    let manifest_path = manifests.join(format!("{}.json", manifest["id"].as_str().unwrap()));
    std::fs::write(&manifest_path, serde_json::to_string_pretty(&manifest).unwrap()).map_err(|e| e.to_string())?;
    let mut out = manifest;
    out["manifest_path"] = json!(manifest_path.to_string_lossy());
    // Datos del panel «Última locución»: motor real, dónde se ejecutó y cuánto tardó.
    if result["elapsed_seconds"].is_number() {
        out["generation"] = json!({ "engine": result["engine_label"], "voice": result["voice"], "backend": result["backend"], "elapsed_seconds": result["elapsed_seconds"], "note": result["note"] });
    }
    Ok(out)
}

pub async fn generate(engine: &Engine, args: &Value, kind: &str) -> R<Value> {
    let text = args["text"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or("Falta el texto que debe pronunciarse.")?;
    let which = args["engine"].as_str().ok_or("Falta engine. Consulta primero voice_catalog.")?;
    let mut payload = args.clone();
    payload["text"] = json!(text);
    payload["name"] = json!(safe_name(args["name"].as_str().unwrap_or(kind), kind));
    for (key, unit) in [("rate", "%"), ("pitch", "Hz"), ("volume", "%")] { payload[key] = json!(signed(&args[key], unit)); }
    if which == "qwen" || (which == "clone" && args["clone_engine"].as_str().unwrap_or("qwen") == "qwen") { engine.voxi.make_room(true).await; }
    let result = if which == "clone" {
        payload["engine"] = json!(args["clone_engine"].as_str().unwrap_or("qwen"));
        tts::clone_generate(&engine.layout, &payload).await?
    } else {
        tts::generate(&engine.layout, &engine.http, &payload).await?
    };
    finalize(engine, result, args, kind).await
}

fn start_batch(engine: &Arc<Engine>, args: &Value) -> R<Value> {
    let scenes = args["scenes"].as_array().filter(|s| !s.is_empty()).cloned().ok_or("scenes debe contener al menos una escena.")?;
    let id = uuid::Uuid::new_v4().to_string();
    let job = json!({ "id": id, "state": "queued", "created_at": iso_now(), "total": scenes.len(), "completed": 0, "results": [], "errors": [] });
    engine.jobs.lock().unwrap().insert(id.clone(), job.clone());
    let engine = engine.clone();
    let defaults = args["defaults"].clone();
    tokio::spawn(async move {
        let update = |f: &dyn Fn(&mut Value)| { if let Some(j) = engine.jobs.lock().unwrap().get_mut(&id) { f(j); } };
        update(&|j| { j["state"] = json!("running"); j["started_at"] = json!(iso_now()); });
        for (i, scene) in scenes.iter().enumerate() {
            let mut merged = defaults.as_object().cloned().unwrap_or_default();
            for (k, v) in scene.as_object().cloned().unwrap_or_default() { merged.insert(k, v); }
            merged.entry("name").or_insert(json!(format!("escena_{}", i + 1)));
            merged.entry("scene_id").or_insert(json!((i + 1).to_string()));
            let scene_id = merged["scene_id"].clone();
            match generate(&engine, &Value::Object(merged), "scene_narration").await {
                Ok(r) => update(&|j| j["results"].as_array_mut().unwrap().push(r.clone())),
                Err(e) => update(&|j| j["errors"].as_array_mut().unwrap().push(json!({ "index": i, "scene_id": scene_id, "error": e }))),
            }
            update(&|j| j["completed"] = json!(i + 1));
        }
        update(&|j| {
            let errors = j["errors"].as_array().unwrap().len();
            let ok = j["results"].as_array().unwrap().len();
            j["state"] = json!(if errors == 0 { "completed" } else if ok > 0 { "completed_with_errors" } else { "failed" });
            j["finished_at"] = json!(iso_now());
        });
    });
    Ok(job)
}

pub async fn call(engine: &Arc<Engine>, name: &str, args: Value) -> R<Value> {
    let layout = &engine.layout;
    match name {
        "voice_studio_status" => { let mut s = tts::status(layout); s["installed"] = crate::inventory::collect(engine); s["mcp"] = json!({ "output_root": layout.outputs.to_string_lossy() }); Ok(s) }
        "voice_catalog" => {
            let mut result = tts::catalog(layout, &engine.http, &args).await;
            if let Some(locale) = args["locale"].as_str().map(str::to_lowercase) {
                for e in result["engines"].as_array_mut().unwrap() {
                    if e["id"] == "edge" { if let Some(v) = e["voices"].as_array_mut() { v.retain(|x| x["locale"].as_str().unwrap_or("").to_lowercase().starts_with(&locale)); } }
                }
            }
            Ok(result)
        }
        "voice_generate_audition" => { let mut a = args.clone(); a["text"] = json!(args["text"].as_str().unwrap_or("").chars().take(600).collect::<String>()); if a["name"].is_null() { a["name"] = json!("prueba_voz"); } generate(engine, &a, "audition").await }
        "voice_generate_narration" => generate(engine, &args, "narration").await,
        "voice_generate_batch" => start_batch(engine, &args),
        "voice_job_status" => engine.jobs.lock().unwrap().get(args["job_id"].as_str().unwrap_or("")).cloned().ok_or_else(|| "Trabajo no encontrado en esta sesión.".to_string()),
        "voice_analyze_audio" => audio::analyze(layout, &json!({ "input_path": args["path"], "loudness": args["loudness"], "silence": args["silence"] })).await,
        "voice_list_clone_profiles" => Ok(json!(tts::list_profiles(layout))),
        "voice_save_clone_profile" => tts::save_profile(layout, &args).await,
        "voice_adapt_profile_to_qwen" => crate::qwen_profile::create(engine, &args).await,
        "voice_profile_from_audio" => crate::qwen_profile::from_audio(engine, &args).await,
        "voice_transcribe" => stt::transcribe(layout, &args).await,
        "voice_convert_audio" => audio::convert(layout, &args).await,
        "voice_merge_audio" => audio::merge(layout, &args).await,
        "voice_split_audio" => audio::split(layout, &args).await,
        "voice_write_tags" => audio::idtag(layout, &args).await,
        "voice_render_audio" => audio::render(layout, &args).await,
        "voice_project_list" => Ok(json!({ "projects": engine.projects.list(layout).await?, "root": layout.projects.to_string_lossy() })),
        "voice_project_read" => {
            let file = projects::mcp_file(layout, args["project"].as_str().unwrap_or(""))?;
            let text = std::fs::read_to_string(&file).map_err(|_| "Proyecto no encontrado.".to_string())?;
            Ok(json!({ "path": file.to_string_lossy(), "project": serde_json::from_str::<Value>(&text).map_err(|e| e.to_string())? }))
        }
        "voice_project_save" => {
            let file = projects::mcp_file(layout, args["name"].as_str().unwrap_or(""))?;
            if file.exists() && args["overwrite"] != true { return err("El proyecto ya existe. Confirma overwrite=true para sustituirlo."); }
            let mut data = args["project"].clone();
            if !data.is_object() { return err("project debe ser un objeto."); }
            data["project_format"] = json!("tacvs");
            if data["project_name"].is_null() { data["project_name"] = args["name"].clone(); }
            data["updated_at"] = json!(iso_now());
            std::fs::create_dir_all(&layout.projects).map_err(|e| e.to_string())?;
            std::fs::write(&file, serde_json::to_string_pretty(&data).unwrap()).map_err(|e| e.to_string())?;
            Ok(json!({ "path": file.to_string_lossy(), "project": data }))
        }
        "voice_project_delete" => {
            if args["confirm"] != "BORRAR" { return err("Confirmación no válida."); }
            let file = projects::mcp_file(layout, args["project"].as_str().unwrap_or(""))?;
            if !file.exists() { return err("Proyecto no encontrado."); }
            std::fs::remove_file(&file).map_err(|e| e.to_string())?;
            Ok(json!({ "deleted": true, "path": file.to_string_lossy() }))
        }
        _ => err(format!("Herramienta desconocida: {name}")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn las_herramientas_con_anotaciones() {
        let tools = super::definitions();
        assert_eq!(tools.len(), 21);
        assert!(tools.iter().all(|t| t["annotations"]["readOnlyHint"].is_boolean()));
        assert_eq!(tools.iter().filter(|t| t["annotations"]["destructiveHint"] == true).count(), 1);
    }
}
