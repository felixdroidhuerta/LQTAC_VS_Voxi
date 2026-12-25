//! Voxi: asistente con un modelo pequeño local (llama.cpp + Qwen3) que usa las herramientas MCP de Voice Studio y
//! las de servidores MCP externos. Lo que solo lee se ejecuta solo; lo que crea o cambia algo espera al «Hacer» del
//! usuario. Borrar proyectos y guardarlos no están disponibles para Voxi.
//!
//! Módulo (componente «voxi»): <raíz>/voxi/voxi.json {version, engine, runtime, model, context?}, runtime/, models/.
//! VOXI_LLAMA_URL permite usar en su lugar un servidor compatible con OpenAI ya en marcha (p. ej. otro llama-server).
use crate::engine::Engine;
use crate::mcp_client::McpClient;
use crate::util::{err, R};
use crate::voxi_files::{self, Files};
use crate::voxi_memory::Memory;
use crate::voxi_processes::{self, Processes};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type Emit = Arc<dyn Fn(Value) + Send + Sync>;

/// Lo máximo que se espera una respuesta del modelo.
const ANSWER_LIMIT: Duration = Duration::from_secs(300);
const MAX_ROUNDS: usize = 6;
const RESULT_LIMIT: usize = 1800;
const ADAPT: &str = "voice_adapt_profile_to_qwen";
const PROFILE: &str = "voice_profile_from_audio";
/// Lo que se puede pedir de una vez para varios adjuntos.
const PER_FILE: [&str; 6] = ["voice_write_tags", "voice_convert_audio", "voice_transcribe", "voice_render_audio", PROFILE, PROCESS];
/// Proceso guardado por la persona. Lo lanza el programa; el modelo no ve esta herramienta.
const PROCESS: &str = "voxi_process";
const HIDDEN: [&str; 3] = ["voice_project_delete", "voice_save_clone_profile", "voice_project_save"];
const TRIMMED: [&str; 24] = ["cover_path", "cinema_project", "scene_id", "track_name", "position_seconds", "target_duration", "output_directory", "model", "temperature", "length_scale", "speed", "accent", "executable", "duration", "fx", "in_place", "loudness", "silence", "lufs", "level", "like", "fade_in", "fade_out", "cross"];

pub const SYSTEM_PROMPT: &str = "Eres Voxi, el asistente de VS Voxi (Voice Studio by LQTAC): un pajarito robot con cascos, amable y breve.
Hablas en español salvo que te escriban en otro idioma. Respondes en una a tres frases cortas, sin listas largas.
Ayudas con todo lo de VS Voxi: generar voces (Edge, Azure, Qwen, MeloTTS, Matxa), clonar voces con perfiles, transcribir (STT), editar, convertir, fusionar y dividir audio, y los proyectos .tacvs.
Reglas:
- ESTE EQUIPO, al final, dice qué motores, modelos y perfiles hay de verdad. Responde con esos datos cuando pregunten qué hay, qué falta o qué se puede usar.
- Si te piden hacer algo (generar, decir, transcribir, convertir, cortar, unir…), llama a la herramienta. No digas que lo haces sin llamarla, ni inventes resultados.
- Nunca menciones nombres internos de funciones ni de parámetros: habla con palabras normales.
- Pon solo los parámetros que te pidan. En text, exactamente lo que quieren que se diga.
- Si no te dicen motor ni voz, usa engine \"edge\" y voice \"es-ES-ElviraNeural\".
- Un perfil de clonación es una voz que el usuario ha guardado con un nombre. Los motores de clonación son \"qwen\" y \"openvoice\": no son perfiles, nunca los des como tales.
- Los perfiles que existen son solo los de PERFILES. Si preguntan por ellos, responde con esos nombres. Si no hay ninguno, dilo y explica que basta con adjuntar un audio con el botón 📎 y pedirte que crees el perfil.
- Para hablar con una voz clonada usa engine \"clone\" y pon en profile el nombre exacto del perfil.
- \"Este audio\" es la ruta que aparece en CONTEXTO: el audio adjunto o, si no hay, el audio activo.
- Para crear un perfil de voz con un audio usa voice_profile_from_audio.
- Las herramientas que crean archivos piden permiso al usuario: llámalas directamente, la app se lo pregunta.
- Para guardar o abrir un proyecto basta con que te digan «guarda el proyecto como…» o «abre el proyecto…». Borrarlos no puedes: se hace en Proyectos.
- Si te piden algo ajeno a VS Voxi, dilo con amabilidad en una frase.
- Para lo que hace el usuario a mano (botones, menús), explícalo sin herramientas: Generación de voz, Clonador de voz, STT / Transcripción, Proyectos, Editor de audio (FX, Fusión, Conversión, IDTAG) y Configuración (Componentes, MCP).";

#[derive(Clone)]
struct ToolInfo { name: String, title: String, description: String, parameters: Value, read_only: bool, destructive: bool, external: Option<(String, String)> }
struct Toolset { list: Vec<ToolInfo>, errors: Vec<String> }
impl Toolset { fn get(&self, name: &str) -> Option<&ToolInfo> { self.list.iter().find(|t| t.name == name) } }

#[derive(Clone)]
struct Call {
    id: String,
    name: String,
    args: Option<Value>,
    /// Parte de una misma petición para varios adjuntos: se pide permiso una vez.
    batch: bool,
    /// La ha entendido el programa con el vocabulario: también cuenta el resultado, sin usar el modelo.
    direct: bool,
}
/// Algo que Voxi no ha entendido y ha preguntado: lo que se dijo y lo que se va sabiendo.
struct Doubt { said: String, so_far: String }
struct Paused { id: String, calls: Vec<Call>, index: usize, rounds: usize, toolset: Arc<Toolset> }

#[derive(Default)]
struct Server { child: Option<tokio::process::Child>, port: u16, state: String, error: String }

/// Marca a Voxi como ocupada y la suelta siempre, también si la petición se para a medias.
struct Busy<'a>(&'a AtomicBool);
impl Drop for Busy<'_> { fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); } }

pub struct Voxi {
    root: PathBuf,
    data: PathBuf,
    server: Mutex<Server>,
    starting: tokio::sync::Mutex<()>,
    messages: Mutex<Vec<Value>>,
    paused: Mutex<Option<Paused>>,
    allow: Mutex<HashSet<String>>,
    busy: AtomicBool,
    /// Avisa a la petición en marcha de que la persona la ha parado.
    cancel: tokio::sync::Notify,
    external: tokio::sync::Mutex<HashMap<String, Arc<McpClient>>>,
    toolset: tokio::sync::Mutex<Option<Arc<Toolset>>>,
    pub memory: Memory,
    pub processes: Processes,
    /// Lo último que ha dicho la persona y los audios con los que lo ha dicho.
    turn: Mutex<(String, Files)>,
    edge_names: tokio::sync::Mutex<Vec<String>>,
    /// El mensaje tal como se escribió, sin traducir.
    raw: Mutex<String>,
    doubt: Mutex<Option<Doubt>>,
    /// Lo que se preguntó y su explicación, si el programa la entiende sin el modelo. Se propone apuntarla cuando sale bien.
    explained: Mutex<Option<(String, Option<String>)>>,
    lesson: Mutex<Option<(String, String)>>,
    /// Toma nota de lo que hace la persona en el programa.
    watch: Mutex<Option<crate::voxi_watch::Watch>>,
}

fn clip(text: &str, size: usize) -> String { if text.chars().count() > size { text.chars().take(size).collect::<String>() + "…" } else { text.to_string() } }
fn base_name(p: &Value) -> String { Path::new(p.as_str().unwrap_or("?")).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "?".into()) }

impl Voxi {
    pub fn new(layout: &crate::paths::Layout) -> Voxi {
        Voxi { root: layout.voxi_root.clone(), data: layout.voxi_data.clone(), server: Mutex::new(Server { state: "stopped".into(), ..Default::default() }), starting: tokio::sync::Mutex::new(()), messages: Mutex::new(Vec::new()), paused: Mutex::new(None), allow: Mutex::new(HashSet::new()), busy: AtomicBool::new(false), cancel: tokio::sync::Notify::new(), external: tokio::sync::Mutex::new(HashMap::new()), toolset: tokio::sync::Mutex::new(None), memory: Memory::new(&layout.voxi_data), processes: Processes::new(&layout.voxi_data), turn: Mutex::new(Default::default()), edge_names: tokio::sync::Mutex::new(Vec::new()), raw: Mutex::new(String::new()), doubt: Mutex::new(None), explained: Mutex::new(None), lesson: Mutex::new(None), watch: Mutex::new(None) }
    }

    /// Nombres de las voces de Edge, consultados una vez por sesión. Sin conexión quedan las españolas y mexicanas habituales.
    pub async fn edge_voices(&self, http: &reqwest::Client) -> Vec<String> {
        let mut known = self.edge_names.lock().await;
        if known.is_empty() {
            if let Ok(Ok(list)) = tokio::time::timeout(Duration::from_secs(6), crate::tts::edge_voices(http)).await { *known = list.iter().filter_map(|v| v["short_name"].as_str().map(str::to_string)).collect(); }
        }
        if known.is_empty() { return ["es-ES-ElviraNeural", "es-ES-AlvaroNeural", "es-ES-XimenaNeural", "es-MX-DaliaNeural", "es-MX-JorgeNeural"].map(String::from).to_vec(); }
        known.clone()
    }

    fn remote_url() -> Option<String> { std::env::var("VOXI_LLAMA_URL").ok().filter(|u| !u.is_empty()).map(|u| u.trim_end_matches('/').to_string()) }

    fn manifest(&self) -> Option<(Value, Option<PathBuf>, Option<PathBuf>)> {
        let text = std::fs::read_to_string(self.root.join("voxi.json")).ok()?;
        let info: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
        let inside = |v: &Value| v.as_str().filter(|s| !s.is_empty() && !Path::new(s).is_absolute() && !s.split(['/', '\\']).any(|p| p == "..")).map(|s| self.root.join(s)).filter(|p| p.exists());
        let runtime = inside(&info["runtime"]);
        let model = inside(&info["model"]);
        Some((info, runtime, model))
    }

    pub fn status(&self) -> Value {
        let m = self.manifest();
        let installed = Self::remote_url().is_some() || m.as_ref().map(|(_, r, mo)| r.is_some() && mo.is_some()).unwrap_or(false);
        let server = self.server.lock().unwrap();
        let paused = self.paused.lock().unwrap().as_ref().map(|p| self.public_pending(p));
        json!({ "installed": installed, "broken": m.is_some() && !installed, "version": m.as_ref().map(|x| x.0["version"].clone()), "engine": m.as_ref().map(|x| x.0["engine"].clone()), "state": server.state, "error": server.error, "busy": self.busy.load(Ordering::SeqCst), "paused": paused, "settings": self.settings(), "path": self.root.to_string_lossy() })
    }

    fn base_url(&self) -> String { Self::remote_url().unwrap_or_else(|| format!("http://127.0.0.1:{}", self.server.lock().unwrap().port)) }

    fn running(&self) -> bool {
        let mut s = self.server.lock().unwrap();
        s.state == "ready" && (Self::remote_url().is_some() || s.child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))))
    }

    pub async fn start(&self, http: &reqwest::Client) -> R<Value> {
        if Self::remote_url().is_some() { self.server.lock().unwrap().state = "ready".into(); return Ok(json!({ "state": "ready" })); }
        let _guard = self.starting.lock().await;
        // Puede haberse cerrado por su cuenta (falta de memoria, antivirus…): entonces se arranca otra vez.
        if self.running() { return Ok(json!({ "state": "ready" })); }
        self.stop();
        let (info, runtime, model) = self.manifest().ok_or("La IA de Voxi no está instalada. Instálala en Configuración → Componentes.")?;
        let (runtime, model) = match (runtime, model) { (Some(r), Some(m)) => (r, m), _ => return err("La IA de Voxi no está instalada. Instálala en Configuración → Componentes.") };
        let port = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map(|a| a.port()).map_err(|e| e.to_string())?;
        let context = info["context"].as_u64().unwrap_or(8192).clamp(4096, 32768).to_string();
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).saturating_sub(1).clamp(2, 8).to_string();
        let mut cmd = tokio::process::Command::new(&runtime);
        cmd.args(["-m", &model.to_string_lossy(), "--host", "127.0.0.1", "--port", &port.to_string(), "-c", &context, "-np", "1", "-t", &threads, "--jinja", "--no-webui"])
            .current_dir(runtime.parent().unwrap()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(self.engine_log()).kill_on_drop(true)
            // Por defecto puede guardar en memoria hasta 8 GB de conversaciones anteriores, que aquí no se usan.
            .env("LLAMA_ARG_CACHE_RAM", "0");
        crate::util::no_window(&mut cmd);
        let child = cmd.spawn().map_err(|e| format!("No se pudo arrancar el motor de Voxi: {e}"))?;
        { let mut s = self.server.lock().unwrap(); s.child = Some(child); s.port = port; s.state = "starting".into(); s.error.clear(); }
        let deadline = std::time::Instant::now() + Duration::from_secs(120);
        loop {
            let exited = { let mut s = self.server.lock().unwrap(); s.child.as_mut().map(|c| c.try_wait().ok().flatten().is_some()).unwrap_or(true) };
            if exited { self.stop(); let e = "El motor de Voxi se cerró al arrancar (¿falta alguna DLL o memoria?)".to_string(); self.server.lock().unwrap().error = e.clone(); return err(e); }
            if let Ok(r) = http.get(format!("http://127.0.0.1:{port}/health")).send().await {
                if r.status().is_success() && r.json::<Value>().await.map(|v| v["status"] == "ok").unwrap_or(false) { break; }
            }
            if std::time::Instant::now() > deadline { self.stop(); let e = "El motor de Voxi no respondió a tiempo".to_string(); self.server.lock().unwrap().error = e.clone(); return err(e); }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        self.server.lock().unwrap().state = "ready".into();
        Ok(json!({ "state": "ready" }))
    }

    /// Lo que cuenta el motor, para saber por qué se ha parado: `motor.log` y, de la vez anterior, `motor-anterior.log`.
    fn engine_log(&self) -> Stdio {
        let path = self.data.join("motor.log");
        let _ = std::fs::create_dir_all(&self.data);
        let _ = std::fs::rename(&path, self.data.join("motor-anterior.log"));
        std::fs::File::create(&path).map(Stdio::from).unwrap_or_else(|_| Stdio::null())
    }

    pub fn stop(&self) {
        let mut s = self.server.lock().unwrap();
        s.state = "stopped".into();
        if let Some(mut c) = s.child.take() { let _ = c.start_kill(); }
    }

    /// Qwen3 necesita unos 5 GB. Si no los hay, se cierra la IA de Voxi, que vuelve a cargarse sola al hablar con ella.
    /// `own`: lo pide la propia Voxi, que en ese momento no está usando su IA.
    pub async fn make_room(&self, own: bool) {
        let busy = self.busy.load(Ordering::SeqCst) && !own;
        let running = { let s = self.server.lock().unwrap(); s.state == "ready" && s.child.is_some() };
        if busy || !running || crate::util::free_memory_gb().is_none_or(|free| free >= crate::tts::QWEN_MEMORY) { return; }
        self.stop();
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    pub async fn shutdown(&self) {
        for (_, c) in self.external.lock().await.drain() { c.close().await; }
        self.stop();
    }

    // ---------- ajustes ----------
    pub fn settings(&self) -> Value {
        let mut base = json!({ "speak": false, "voice": "es-ES-ElviraNeural" });
        if let Ok(Value::Object(saved)) = std::fs::read_to_string(self.data.join("settings.json")).map(|t| serde_json::from_str(&t).unwrap_or(Value::Null)) { for (k, v) in saved { base[k] = v; } }
        base
    }
    pub fn save_settings(&self, patch: &Value) -> R<Value> {
        let mut next = self.settings();
        if let Some(b) = patch["speak"].as_bool() { next["speak"] = json!(b); }
        if let Some(v) = patch["voice"].as_str().filter(|v| regex::Regex::new(r"^[A-Za-z]{2,3}-[A-Za-z]{2,4}-[A-Za-z0-9-]+$").unwrap().is_match(v)) { next["voice"] = json!(v); }
        std::fs::create_dir_all(&self.data).map_err(|e| e.to_string())?;
        std::fs::write(self.data.join("settings.json"), serde_json::to_string_pretty(&next).unwrap()).map_err(|e| e.to_string())?;
        Ok(next)
    }
    fn servers(&self) -> Value {
        std::fs::read_to_string(self.data.join("mcp-servers.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(|v| v["mcpServers"].is_object()).unwrap_or(json!({ "mcpServers": {} }))
    }
    pub fn servers_text(&self) -> String { serde_json::to_string_pretty(&self.servers()).unwrap() }
    pub async fn save_servers(&self, text: &str) -> R<Value> {
        let data: Value = serde_json::from_str(text).map_err(|e| format!("El JSON no es válido: {e}"))?;
        let servers = data["mcpServers"].as_object().ok_or("Falta el objeto \"mcpServers\".")?;
        let name_ok = regex::Regex::new(r"^[A-Za-z0-9_-]{1,40}$").unwrap();
        for (name, config) in servers {
            if !name_ok.is_match(name) { return err(format!("Nombre de servidor no válido: {name}")); }
            if name == "vs-voxi" || name == "voice-studio" { return err("Voice Studio ya está conectado a Voxi; no hace falta añadirlo."); }
            if config["command"].as_str().map(|c| c.trim().is_empty()).unwrap_or(true) { return err(format!("«{name}» necesita \"command\".")); }
            if !config["args"].is_null() && !config["args"].is_array() { return err(format!("\"args\" de «{name}» debe ser una lista.")); }
        }
        std::fs::create_dir_all(&self.data).map_err(|e| e.to_string())?;
        std::fs::write(self.data.join("mcp-servers.json"), serde_json::to_string_pretty(&data).unwrap()).map_err(|e| e.to_string())?;
        for (_, c) in self.external.lock().await.drain() { c.close().await; }
        *self.toolset.lock().await = None;
        Ok(json!({ "saved": true, "servers": servers.keys().collect::<Vec<_>>() }))
    }

    // ---------- herramientas ----------
    fn compact(schema: &Value, local: bool) -> Value {
        fn visit(node: &mut Value, local: bool) {
            if let Some(props) = node.get_mut("properties").and_then(Value::as_object_mut) {
                if local { props.retain(|k, _| !TRIMMED.contains(&k.as_str())); }
                for v in props.values_mut() { visit(v, local); }
            }
            let keys: Option<HashSet<String>> = node.get("properties").and_then(Value::as_object).map(|p| p.keys().cloned().collect());
            if let (Some(keys), Some(req)) = (keys, node.get_mut("required").and_then(Value::as_array_mut)) { req.retain(|k| k.as_str().map(|k| keys.contains(k)).unwrap_or(false)); }
            if let Some(items) = node.get_mut("items") { visit(items, local); }
            if let Some(d) = node.get("description").and_then(Value::as_str).map(|d| clip(d, 160)) { node["description"] = json!(d); }
            if let Some(o) = node.as_object_mut() { o.remove("additionalProperties"); o.remove("default"); }
        }
        let mut copy = if schema.is_object() { schema.clone() } else { json!({ "type": "object", "properties": {} }) };
        visit(&mut copy, local);
        copy
    }

    /// El esquema completo del lote repite dos veces todos los ajustes; a un modelo pequeño le basta con esto.
    fn scenes_schema() -> Value {
        let text = json!({ "type": "string" });
        json!({ "type": "object", "properties": { "scenes": { "type": "array", "items": { "type": "object", "properties": { "text": text, "voice": text }, "required": ["text"] } }, "engine": text, "voice": text, "profile": text }, "required": ["scenes"] })
    }

    async fn tools(&self) -> Arc<Toolset> {
        if let Some(t) = self.toolset.lock().await.clone() { return t; }
        let mut list: Vec<ToolInfo> = crate::tools::definitions().into_iter().filter(|t| !HIDDEN.contains(&t["name"].as_str().unwrap_or(""))).map(|t| ToolInfo {
            name: t["name"].as_str().unwrap().into(), title: t["title"].as_str().unwrap_or("").into(), description: t["description"].as_str().unwrap_or("").into(),
            parameters: if t["name"] == "voice_generate_batch" { Self::scenes_schema() } else { Self::compact(&t["inputSchema"], true) }, read_only: t["annotations"]["readOnlyHint"] == true, destructive: t["annotations"]["destructiveHint"] == true, external: None,
        }).collect();
        list.push(ToolInfo { name: PROCESS.into(), title: "Ejecutar proceso".into(), description: String::new(), parameters: Value::Null, read_only: false, destructive: false, external: None });
        let mut errors = Vec::new();
        let name_ok = regex::Regex::new(r"^[A-Za-z0-9_.-]{1,48}$").unwrap();
        for (server, config) in self.servers()["mcpServers"].as_object().cloned().unwrap_or_default() {
            let client = { let map = self.external.lock().await; map.get(&server).cloned() };
            let client = match client { Some(c) => Ok(c), None => McpClient::connect(&server, &config).await };
            match client {
                Ok(client) => {
                    self.external.lock().await.insert(server.clone(), client.clone());
                    match client.list_tools().await {
                        Ok(tools) => for tool in tools.into_iter().take(25) {
                            let Some(original) = tool["name"].as_str().filter(|n| name_ok.is_match(n)) else { continue };
                            let read_only = tool["annotations"]["readOnlyHint"] == true;
                            let safe: String = format!("{server}__{original}").chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).take(64).collect();
                            list.push(ToolInfo { name: safe, title: format!("{} ({server})", tool["title"].as_str().unwrap_or(original)), description: clip(tool["description"].as_str().unwrap_or(""), 200), parameters: Self::compact(&tool["inputSchema"], false), read_only, destructive: !read_only && tool["annotations"]["destructiveHint"] != false, external: Some((server.clone(), original.into())) });
                        },
                        Err(e) => errors.push(format!("{server}: {e}")),
                    }
                }
                Err(e) => errors.push(format!("{server}: {e}")),
            }
        }
        let set = Arc::new(Toolset { list, errors });
        *self.toolset.lock().await = Some(set.clone());
        set
    }

    fn describe(tool: &ToolInfo, a: &Value) -> String {
        let voice = if a["engine"] == "clone" { format!("voz clonada «{}» ({})", a["profile"].as_str().unwrap_or("?"), if a["clone_engine"] == "openvoice" { "OpenVoice V2" } else { "Qwen" }) } else { format!("{}{}", crate::inventory::engine_name(a["engine"].as_str().unwrap_or("edge")), a["voice"].as_str().map(|v| format!(" · {v}")).unwrap_or_default()) };
        match tool.name.as_str() {
            "voice_generate_audition" => format!("Generar una prueba de voz con {voice}: «{}»", clip(a["text"].as_str().unwrap_or(""), 120)),
            "voice_generate_narration" => format!("Generar una narración con {voice}{}: «{}»", a["output_profile"].as_str().map(|p| format!(" en {p}")).unwrap_or_default(), clip(a["text"].as_str().unwrap_or(""), 160)),
            "voice_generate_batch" => format!("Generar {} narraciones por escenas", a["scenes"].as_array().map(Vec::len).unwrap_or(0)),
            PROFILE => format!("Crear el perfil de voz «{}» con {}", a["name"].as_str().unwrap_or("?"), base_name(&a["input_path"])),
            ADAPT => format!("Crear el perfil «{}» para Qwen3", crate::qwen_profile::new_name(a["profile"].as_str().unwrap_or("?"))),
            "voice_transcribe" => format!("Transcribir {} con {}", base_name(&a["input_path"]), if a["engine"] == "fasterwhisper" { "faster-whisper" } else { "Whisper.cpp" }),
            "voice_convert_audio" => format!("Convertir {} a {}", base_name(&a["input_path"]), a["profile"].as_str().unwrap_or("?")),
            "voice_merge_audio" => format!("{} {}", if a["mode"] == "mix" { "Mezclar" } else if a["mode"] == "stereo" { "Poner en dos canales" } else { "Unir uno tras otro" }, a["input_paths"].as_array().map(|l| l.iter().map(base_name).collect::<Vec<_>>().join(", ")).unwrap_or_default()),
            "voice_split_audio" => format!("Dividir {} en {} s", base_name(&a["input_path"]), a["split_points"].as_array().map(|l| l.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" s, ")).unwrap_or_default()),
            "voice_render_audio" => format!("Editar {}{}{}{}", base_name(&a["input_path"]), Self::describe_effect(a), a["cuts"].as_array().filter(|c| !c.is_empty()).map(|c| format!(", quitar {}", c.iter().map(|x| format!("de {} a {} s", x[0], x[1])).collect::<Vec<_>>().join(" y "))).unwrap_or_default(), a["volume"].as_f64().filter(|v| *v != 0.0).map(|v| format!(", volumen {v:+} %")).unwrap_or_default()),
            "voice_write_tags" => {
                let mut parts = Vec::new();
                if a["tags"].as_object().is_some_and(|t| !t.is_empty()) { parts.push(voxi_processes::tags_in_words(&a["tags"])); }
                if a["cover_path"].is_string() { parts.push(format!("carátula {}", base_name(&a["cover_path"]))); }
                format!("Escribir en {}: {}", base_name(&a["input_path"]), parts.join(", "))
            }
            _ => format!("{}: {}", tool.title, clip(&a.as_object().map(|o| o.iter().map(|(k, v)| format!("{k}={}", v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))).collect::<Vec<_>>().join(", ")).unwrap_or_default(), 220)),
        }
    }

    fn describe_effect(a: &Value) -> String {
        let fx = &a["fx"];
        let mut out = a["effect"].as_str().filter(|e| *e != "none").map(|e| format!(" con efecto {}", match e { "echo" => "eco", "warm" => "cálida", e => e })).unwrap_or_default();
        for (key, name, unit) in [("intensity", "intensidad", " %"), ("echo_delay", "retardo", " ms"), ("bits", "", " bits"), ("metal", "brillo metálico", " dB")] { if let Some(v) = fx[key].as_f64() { out += &format!(", {}{v}{unit}", if name.is_empty() { String::new() } else { format!("{name} ") }); } }
        for band in crate::voxi_steps::bands_in_words(&fx["eq_bands"]) { out += &format!(", {band}"); }
        out
    }

    fn summarize(name: &str, result: &Value) -> String {
        if name == "voice_catalog" {
            let engines: Vec<Value> = result["engines"].as_array().cloned().unwrap_or_default().iter().map(|e| json!({ "id": e["id"], "available": e["available"], "voices": e["voices"].as_array().map(|v| v.iter().take(24).map(|x| x["short_name"].as_str().map(|s| json!(format!("{s} ({})", x["gender"].as_str().unwrap_or("")))).unwrap_or(x.clone())).collect::<Vec<_>>()), "total_voices": e["voices"].as_array().map(Vec::len), "profiles": e["profiles"] })).collect();
            return json!({ "engines": engines, "output_profiles": result["output_profiles"] }).to_string();
        }
        if name == "voice_studio_status" { return crate::inventory::describe(&result["installed"]); }
        if name == "voice_analyze_audio" { return json!({ "path": result["path"], "duration": result["duration"] }).to_string(); }
        let text = result.as_str().map(str::to_string).unwrap_or_else(|| result.to_string());
        if text.chars().count() > RESULT_LIMIT { text.chars().take(RESULT_LIMIT).collect::<String>() + "… (recortado)" } else { text }
    }

    pub fn audio_of(result: &Value) -> Option<String> {
        let re = regex::Regex::new(r"(?i)\.(mp3|wav|flac|ogg|m4a|aac|ulaw|alaw|sln|sln16)$").unwrap();
        let mut candidates = vec![result["audio_path"].clone(), result["path"].clone()];
        if let Some(files) = result["files"].as_array() { candidates.extend(files.iter().map(|f| f["path"].clone())); }
        candidates.into_iter().filter_map(|c| c.as_str().map(str::to_string)).find(|p| re.is_match(p) && Path::new(p).exists())
    }

    fn read_calls(message: &Value) -> (String, Vec<Call>) {
        let think = regex::Regex::new(r"(?s)<think>.*?</think>").unwrap();
        let tagged = regex::Regex::new(r"(?s)<tool_call>\s*(.*?)\s*</tool_call>").unwrap();
        let named = regex::Regex::new(r"(?s)^`*(voice_[a-z_]+)`*[\s:(]*(\{.*\})[\s)`]*$").unwrap();
        let mut content = think.replace_all(message["content"].as_str().unwrap_or(""), "").trim().to_string();
        let mut raw: Vec<(String, String, Value)> = message["tool_calls"].as_array().map(|l| l.iter().map(|c| (c["id"].as_str().map(str::to_string).unwrap_or_else(|| uuid::Uuid::new_v4().to_string()), c["function"]["name"].as_str().unwrap_or("").to_string(), c["function"]["arguments"].clone())).collect()).unwrap_or_default();
        if raw.is_empty() {
            for cap in tagged.captures_iter(&content.clone()) {
                if let Ok(data) = serde_json::from_str::<Value>(&cap[1]) { raw.push((uuid::Uuid::new_v4().to_string(), data["name"].as_str().unwrap_or("").to_string(), data["arguments"].clone())); }
            }
            if !raw.is_empty() { content = tagged.replace_all(&content, "").trim().to_string(); }
            // A veces escribe la llamada como texto, sin las etiquetas o con el nombre delante: «voice_transcribe {…}».
            else if let Some(data) = serde_json::from_str::<Value>(content.trim_matches('`').trim_start_matches("json").trim()).ok().filter(|d| d["name"].is_string() && d["arguments"].is_object()) {
                raw.push((uuid::Uuid::new_v4().to_string(), data["name"].as_str().unwrap().to_string(), data["arguments"].clone()));
                content.clear();
            }
            else if let Some((name, args)) = named.captures(&content).and_then(|c| Some((c[1].to_string(), serde_json::from_str::<Value>(&c[2]).ok()?))) {
                raw.push((uuid::Uuid::new_v4().to_string(), name, args));
                content.clear();
            }
        }
        let calls = raw.into_iter().take(4).map(|(id, name, args)| {
            let args = match args { Value::String(s) => serde_json::from_str::<Value>(if s.is_empty() { "{}" } else { &s }).ok(), other => Some(other) }.filter(Value::is_object);
            Call { id, name, args, batch: false, direct: false }
        }).collect();
        (content, calls)
    }

    /// Quita los identificadores internos que el modelo copia de sus instrucciones: «Edge (engine edge)».
    fn without_ids(text: &str) -> String {
        let ids = regex::Regex::new(r"\s*\((?:engine\s+)?(?:edge|azure|qwen|melo|matxa|whispercpp|fasterwhisper|openvoice)\)").unwrap();
        ids.replace_all(text, "").replace("ESTE EQUIPO", "Este equipo").trim().to_string()
    }

    /// Lo que se cuenta al terminar una petición que no ha pasado por el modelo.
    fn done(name: &str, result: &Value) -> String {
        match name {
            "voice_transcribe" => format!("Esto es lo que se oye: «{}»", result["text"].as_str().unwrap_or("").trim()),
            "voice_split_audio" => "Listo, ya tienes las partes.".into(),
            "voice_write_tags" => "Listo, ya están escritas las etiquetas.".into(),
            "voice_convert_audio" => "Listo, ya está convertido.".into(),
            "voice_generate_audition" => "Listo, ya tienes la locución.".into(),
            _ => "Listo, ya tienes el audio nuevo.".into(),
        }
    }

    fn trim_history(messages: &mut Vec<Value>) {
        while messages.len() > 14 {
            messages.remove(0);
            while !messages.is_empty() && messages[0]["role"] != "user" { messages.remove(0); }
        }
    }

    fn seal_dangling(&self, reason: &str) {
        *self.paused.lock().unwrap() = None;
        let mut messages = self.messages.lock().unwrap();
        for i in (0..messages.len()).rev() {
            if messages[i]["role"] == "user" { return; }
            if messages[i]["role"] != "assistant" || !messages[i]["tool_calls"].is_array() { continue; }
            let answered: HashSet<String> = messages[i + 1..].iter().filter(|m| m["role"] == "tool").filter_map(|m| m["tool_call_id"].as_str().map(str::to_string)).collect();
            let missing: Vec<String> = messages[i]["tool_calls"].as_array().unwrap().iter().filter_map(|c| c["id"].as_str().map(str::to_string)).filter(|id| !answered.contains(id)).collect();
            for id in missing { messages.push(json!({ "role": "tool", "tool_call_id": id, "content": reason })); }
            return;
        }
    }

    fn process_summary(&self, call: &Call) -> Option<String> {
        let args = call.args.as_ref().filter(|_| call.name == PROCESS)?;
        voxi_processes::resolve(&self.processes, args).map(|p| voxi_processes::summary(&p, args))
    }

    fn public_pending(&self, p: &Paused) -> Value {
        let call = &p.calls[p.index];
        let tool = p.toolset.get(&call.name).cloned().unwrap();
        let mut summary = self.process_summary(call).unwrap_or_else(|| Self::describe(&tool, call.args.as_ref().unwrap_or(&json!({}))));
        let more: Vec<String> = p.calls[p.index + 1..].iter().filter(|_| call.batch).map(|c| base_name(&c.args.as_ref().unwrap()["input_path"])).collect();
        if !more.is_empty() { summary = format!("{summary}, y lo mismo con {}", more.join(", ")); }
        let rename = if [PROFILE, PROCESS].contains(&call.name.as_str()) && !call.batch { call.args.as_ref().unwrap()["name"].clone() } else { Value::Null };
        json!({ "id": p.id, "name": call.name, "title": tool.title, "summary": summary, "rename": rename, "external": tool.external.map(|e| e.0), "destructive": tool.destructive, "process": call.name == PROCESS, "args": call.args })
    }

    /// Lo instalado y los perfiles van siempre en las instrucciones: el modelo pequeño no suele consultarlos por su
    /// cuenta y respondía de memoria. Lo aprendido va con el último mensaje, para no volver a leer todo al cambiar.
    async fn complete(&self, engine: &Arc<Engine>, toolset: &Toolset, must_act: bool) -> R<Value> {
        // Puede haberse cerrado para dejar memoria a Qwen3.
        self.start(&engine.http).await?;
        let mut messages = vec![json!({ "role": "system", "content": format!("{SYSTEM_PROMPT}\n\n{}", crate::inventory::describe(&crate::inventory::collect(engine))) })];
        messages.extend(self.messages.lock().unwrap().iter().cloned());
        let learned = { let said = self.turn.lock().unwrap().0.clone(); self.memory.instructions() + &self.memory.similar(&said) + &crate::voxi_guide::help(&said) };
        if let Some(last) = messages.iter_mut().rev().find(|m| m["role"] == "user") { last["content"] = json!(format!("{}{learned}", last["content"].as_str().unwrap_or(""))); }
        let tools: Vec<Value> = toolset.list.iter().filter(|t| t.name != PROCESS).map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.parameters } })).collect();
        let body = json!({ "messages": messages, "tools": tools, "tool_choice": if must_act { "required" } else { "auto" }, "temperature": 0.3, "max_tokens": 700, "cache_prompt": true, "chat_template_kwargs": { "enable_thinking": false } });
        let mut again = true;
        let response = loop {
            // Una conexión nueva cada vez: el motor cierra pronto las que no se usan y reutilizarlas falla.
            let error = match engine.http.post(format!("{}/v1/chat/completions", self.base_url())).header("Connection", "close").json(&body).timeout(ANSWER_LIMIT).send().await { Ok(r) => break r, Err(e) => e };
            // Si se queda colgado, se cierra para que la siguiente petición empiece con un motor nuevo.
            self.stop();
            if error.is_timeout() { return err("He tardado demasiado en pensar la respuesta y lo he dejado. Pídemelo otra vez, con una frase más corta si puedes."); }
            if !again { return err("Mi motor de IA se ha parado dos veces seguidas. Puede faltar memoria: cierra otros programas y vuelve a pedírmelo."); }
            again = false;
            self.start(&engine.http).await?;
        };
        let ok = response.status().is_success();
        let json: Value = response.json().await.unwrap_or(Value::Null);
        if !ok || !json["choices"].is_array() { return err(format!("El motor de Voxi respondió con un error{}", json["error"]["message"].as_str().map(|m| format!(": {m}")).unwrap_or_default())); }
        Ok(json["choices"][0]["message"].clone())
    }

    async fn run_call(&self, engine: &Arc<Engine>, call: &Call, toolset: &Toolset, emit: &Emit) -> Option<String> {
        // Lo que se le dice tal cual a la persona, sin otra vuelta del modelo.
        let mut reply = None;
        let content = match (toolset.get(&call.name), &call.args) {
            (None, _) => format!("Error: la herramienta {} no existe.", call.name),
            (_, None) => "Error: argumentos no válidos (deben ser un objeto JSON).".into(),
            (Some(tool), Some(args)) => {
                if tool.name == PROCESS {
                    // Cada paso avisa por su cuenta; aquí solo queda contar cómo ha acabado.
                    let said = match voxi_processes::run(engine, args, emit).await { Ok(v) => { self.propose_lesson(PROCESS, args); voxi_processes::report(&v) } Err(e) => e };
                    self.messages.lock().unwrap().push(json!({ "role": "tool", "tool_call_id": call.id, "content": clip(&said, RESULT_LIMIT) }));
                    return Some(said);
                }
                let file = base_name(&args["input_path"]);
                let title = if call.batch { format!("{} · {file}", tool.title) } else { tool.title.clone() };
                emit(json!({ "type": "tool-start", "name": tool.name, "title": title }));
                let result = match &tool.external {
                    None => crate::tools::call(engine, &tool.name, args.clone()).await,
                    Some((server, original)) => match self.external.lock().await.get(server).cloned() { Some(c) => c.call_tool(original, args.clone()).await, None => err("El servidor MCP ya no está conectado.") },
                };
                match result {
                    Ok(value) => {
                        let audio = if tool.read_only { None } else { Self::audio_of(&value) };
                        if !tool.read_only && tool.external.is_none() && tool.name != PROFILE { self.memory.learn(&self.turn.lock().unwrap().0, &tool.name, args); }
                        self.propose_lesson(&tool.name, args);
                        emit(json!({ "type": "tool-end", "name": tool.name, "title": title, "ok": true, "audio": audio.map(|p| json!({ "path": p })), "generation": value.get("generation").cloned().unwrap_or(Value::Null) }));
                        if tool.name == ADAPT || tool.name == PROFILE { reply = Some(crate::qwen_profile::report(&value)); }
                        else if call.direct && !call.batch { reply = Some(Self::done(&tool.name, &value)); }
                        // Con varios archivos el resultado se cuenta aquí: las transcripciones juntas no caben en el modelo.
                        else if call.batch { reply = Some(if tool.name == "voice_transcribe" { format!("{file}: «{}»", value["text"].as_str().unwrap_or("").trim()) } else { format!("{file}: hecho.") }); }
                        Self::summarize(&tool.name, &value)
                    }
                    Err(e) => { emit(json!({ "type": "tool-end", "name": tool.name, "title": title, "ok": false, "error": e })); if tool.name == ADAPT || tool.name == PROFILE || (call.direct && !call.batch) { reply = Some(e.clone()); } else if call.batch { reply = Some(format!("{file}: {e}")); } format!("Error: {e}") }
                }
            }
        };
        self.messages.lock().unwrap().push(json!({ "role": "tool", "tool_call_id": call.id, "content": if call.batch { clip(&content, 300) } else { content } }));
        reply
    }

    async fn proceed(&self, engine: &Arc<Engine>, toolset: Arc<Toolset>, mut calls: Vec<Call>, mut index: usize, mut rounds: usize, mut replies: Vec<String>, emit: &Emit) -> R<Value> {
        loop {
            while index < calls.len() {
                if let Some(right) = crate::voxi_args::right_tool(&calls[index].name, &self.turn.lock().unwrap().0) { calls[index].name = right.into(); }
                if let (Some(tool), Some(args)) = (toolset.get(&calls[index].name), calls[index].args.clone()) {
                    if tool.external.is_none() {
                        let (said, files) = self.turn.lock().unwrap().clone();
                        match crate::voxi_args::prepare(engine, &tool.name, args, &said, &files).await {
                            // Un lote se hace aquí, paso a paso, para enseñar cada audio al terminar.
                            Ok(ready) if tool.name == "voice_generate_batch" => { calls[index].name = PROCESS.into(); calls[index].args = Some(json!({ "process": { "steps": [voxi_processes::batch(&ready)] } })); }
                            Ok(ready) => calls[index].args = Some(ready),
                            // El motivo ya está escrito para la persona: se le dice tal cual, sin otra vuelta del modelo.
                            Err(reason) => {
                                if reason.starts_with("¿Qué quieres cambiar?") && self.memory.enabled() {
                                    let said = self.explained.lock().unwrap().take().map(|e| e.0).unwrap_or_else(|| self.raw.lock().unwrap().clone());
                                    *self.doubt.lock().unwrap() = Some(Doubt { said, so_far: String::new() });
                                }
                                replies.push(reason.clone());
                                let told = replies.join("\n");
                                let mut m = self.messages.lock().unwrap();
                                for (i, c) in calls[index..].iter().enumerate() { m.push(json!({ "role": "tool", "tool_call_id": c.id, "content": if i == 0 { format!("No se ha hecho: {reason}") } else { "No se ha hecho.".into() } })); }
                                m.push(json!({ "role": "assistant", "content": told }));
                                Self::trim_history(&mut m);
                                return Ok(json!({ "reply": told, "pending": null }));
                            }
                        }
                    }
                }
                let call = calls[index].clone();
                if let (Some(tool), Some(_)) = (toolset.get(&call.name), &call.args) {
                    // El modelo no puede saltarse el permiso: solo vale si lo ha pedido la persona con sus palabras.
                    let ordered = tool.name == ADAPT && crate::voxi_args::asks_to_adapt(&self.turn.lock().unwrap().0);
                    let ordered = ordered || (tool.name == PROCESS && self.processes.get(call.args.as_ref().unwrap()["process"].as_str().unwrap_or("")).is_some_and(|p| p["ask"] == false));
                    let ordered = ordered || (call.batch && index > 0);
                    if !tool.read_only && !ordered && !self.allow.lock().unwrap().contains(&tool.name) {
                        let paused = Paused { id: uuid::Uuid::new_v4().to_string(), calls, index, rounds, toolset: toolset.clone() };
                        let pending = self.public_pending(&paused);
                        *self.paused.lock().unwrap() = Some(paused);
                        emit(json!({ "type": "state", "state": "waiting" }));
                        return Ok(json!({ "reply": null, "pending": pending }));
                    }
                }
                index += 1;
                replies.extend(self.run_call(engine, &call, &toolset, emit).await);
                if index == calls.len() && !replies.is_empty() {
                    let reply = replies.join("\n");
                    self.messages.lock().unwrap().push(json!({ "role": "assistant", "content": reply }));
                    return Ok(json!({ "reply": reply, "pending": null }));
                }
            }
            if rounds >= MAX_ROUNDS { return Ok(json!({ "reply": "He llegado al límite de pasos para esta petición. ¿Seguimos con otra?", "pending": null })); }
            emit(json!({ "type": "state", "state": "thinking" }));
            let (mut content, mut new_calls) = Self::read_calls(&self.complete(engine, &toolset, false).await?);
            // El modelo pequeño a veces dice «lo estoy generando» sin hacerlo. Si le han pedido una acción, se le exige.
            if rounds == 0 && new_calls.is_empty() && !content.contains('?') && { let said = self.turn.lock().unwrap().0.clone(); crate::voxi_args::asks_for_action(&said) || (!said.contains('?') && crate::voxi_args::only_announces(&content)) } {
                if let Ok(message) = self.complete(engine, &toolset, true).await { let second = Self::read_calls(&message); if !second.1.is_empty() { (content, new_calls) = second; } }
            }
            rounds += 1;
            if new_calls.is_empty() {
                let (said, files) = self.turn.lock().unwrap().clone();
                let raw = self.raw.lock().unwrap().clone();
                if rounds == 1 && crate::voxi_guide::guesses_length(&content) { if let Some(real) = crate::voxi_guide::real_length(engine, &said, &files).await { content = real; } }
                else if rounds == 1 && self.memory.enabled() && crate::voxi_guide::missed(&raw, &said, &content, &files) {
                    let explained = self.explained.lock().unwrap().take().map(|e| e.0);
                    let again = explained.is_some();
                    let said = explained.unwrap_or(raw);
                    content = crate::voxi_guide::question(&said, again);
                    *self.doubt.lock().unwrap() = Some(Doubt { said, so_far: String::new() });
                }
                let reply = if content.is_empty() { "Listo.".to_string() } else { Self::without_ids(&content) };
                let mut m = self.messages.lock().unwrap();
                m.push(json!({ "role": "assistant", "content": reply }));
                Self::trim_history(&mut m);
                return Ok(json!({ "reply": reply, "pending": null }));
            }
            let new_calls = self.for_each_file(new_calls);
            self.messages.lock().unwrap().push(json!({ "role": "assistant", "content": content, "tool_calls": new_calls.iter().map(|c| json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.args.clone().unwrap_or(json!({})).to_string() } })).collect::<Vec<_>>() }));
            calls = new_calls;
            index = 0;
            replies.clear();
        }
    }

    /// «Transcríbelos»: la misma acción para cada adjunto.
    fn for_each_file(&self, calls: Vec<Call>) -> Vec<Call> {
        let (said, files) = self.turn.lock().unwrap().clone();
        let same = calls.first().is_some_and(|f| PER_FILE.contains(&f.name.as_str()) && f.args.is_some() && calls.iter().all(|c| c.name == f.name));
        if !same || files.attached.len() < 2 || !voxi_files::about_all(&crate::voxi_args::plain(&said)) { return calls; }
        files.attached.iter().map(|path| {
            let mut args = calls[0].args.clone().unwrap();
            args.as_object_mut().unwrap().remove("name");
            args["input_path"] = json!(path);
            Call { id: uuid::Uuid::new_v4().to_string(), name: calls[0].name.clone(), args: Some(args), batch: true, direct: false }
        }).collect()
    }

    async fn guarded<F: std::future::Future<Output = R<Value>>>(&self, engine: &Arc<Engine>, emit: &Emit, needs_model: bool, task: F) -> R<Value> {
        if self.busy.swap(true, Ordering::SeqCst) { return err("Voxi todavía está con la petición anterior."); }
        let busy = Busy(&self.busy);
        let result = async {
            if needs_model && !self.running() { emit(json!({ "type": "state", "state": "starting" })); self.start(&engine.http).await?; }
            task.await
        }.await;
        if result.is_err() { self.seal_dangling("No se ha ejecutado por un error."); emit(json!({ "type": "state", "state": "error" })); }
        drop(busy);
        result
    }

    /// Respuesta sin modelo; queda en la conversación para que la tenga en cuenta después.
    fn answer_directly(&self, text: &str, reply: &str) -> Value {
        let mut m = self.messages.lock().unwrap();
        m.push(json!({ "role": "user", "content": clip(text, 1500) }));
        m.push(json!({ "role": "assistant", "content": reply }));
        Self::trim_history(&mut m);
        json!({ "reply": reply, "pending": null })
    }

    /// Lo explicado ha salido bien: se prepara la línea del vocabulario, que solo se guarda si la persona dice que sí.
    fn propose_lesson(&self, tool: &str, args: &Value) {
        let Some((said, means)) = self.explained.lock().unwrap().take() else { return };
        let now = self.turn.lock().unwrap().0.clone();
        let means = means.or_else(|| crate::voxi_guide::in_words(tool, args)).unwrap_or(now);
        *self.lesson.lock().unwrap() = crate::voxi_guide::lesson(&said, &means, &crate::voxi_guide::own(&self.data)).filter(|_| self.memory.enabled());
    }
    /// Añade a la respuesta la propuesta de apuntar algo, cuando no queda nada por autorizar.
    fn with_lesson(&self, mut result: Value) -> Value {
        if result["pending"].is_null() { if let Some((from, to)) = self.lesson.lock().unwrap().take() { result["lesson"] = json!({ "from": from, "to": to }); } }
        // Para ofrecer «Te lo enseño».
        if let Some(d) = self.doubt.lock().unwrap().as_ref() { result["doubt"] = json!(d.said); }
        result
    }
    /// Empieza a tomar nota (o lo deja, sin nada que enseñar).
    pub fn watch(&self, said: Option<&str>) -> Value { *self.watch.lock().unwrap() = said.map(crate::voxi_watch::Watch::new); if said.is_some() { *self.doubt.lock().unwrap() = None; } json!(true) }
    /// Algo hecho en la ventana del programa. Devuelve los pasos apuntados, si está tomando nota.
    pub fn watched(&self, op: &str, payload: &Value) -> Vec<String> { self.watch.lock().unwrap().as_mut().map(|w| w.note(op, payload)).unwrap_or_default() }
    pub fn watch_end(&self) -> R<Value> {
        let watch = self.watch.lock().unwrap().take().ok_or("No estaba tomando nota.")?;
        Ok(watch.finish(&crate::voxi_guide::own(&self.data)))
    }
    pub fn teach(&self, payload: &Value) -> R<Value> {
        crate::voxi_guide::teach(&self.data, payload["from"].as_str().unwrap_or(""), payload["to"].as_str().unwrap_or(""))?;
        Ok(self.learned(self.memory.view()))
    }
    /// Lo aprendido, con las expresiones propias del vocabulario.
    pub fn learned(&self, mut view: Value) -> Value { view["words"] = json!(crate::voxi_guide::own_list(&self.data)); view }
    pub fn forget(&self, id: &str) -> R<Value> {
        let Some(word) = id.strip_prefix("palabra:") else { return Ok(self.learned(self.memory.forget(Some(id))?)) };
        crate::voxi_guide::unteach(&self.data, word)?;
        Ok(self.learned(self.memory.view()))
    }

    /// Para la petición en marcha. Al soltarla se cierran también los programas que estuviera usando.
    pub fn cancel(&self) -> Value { self.cancel.notify_waiters(); json!(true) }
    async fn cancellable(&self, task: std::pin::Pin<Box<dyn std::future::Future<Output = R<Value>> + Send + '_>>) -> R<Value> {
        let stopped = self.cancel.notified();
        // Al salir de aquí la petición ya se ha soltado, y con ella la marca de ocupada.
        let result = tokio::select! { r = task => Some(r), _ = stopped => None };
        match result {
            Some(r) => r.map(|r| self.with_lesson(r)),
            None => { self.seal_dangling("La persona lo ha parado."); Ok(json!({ "reply": "Vale, lo dejo.", "pending": null, "cancelled": true })) }
        }
    }

    pub async fn send(&self, engine: &Arc<Engine>, payload: &Value, emit: Emit) -> R<Value> { self.cancellable(Box::pin(self.reply_to(engine, payload, emit))).await }
    async fn reply_to(&self, engine: &Arc<Engine>, payload: &Value, emit: Emit) -> R<Value> {
        let text = payload["text"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or("Escribe un mensaje para Voxi.")?.to_string();
        if self.busy.load(Ordering::SeqCst) { return err("Voxi todavía está con la petición anterior."); }
        // Si pide otra cosa sin contestar a la tarjeta, lo propuesto se retira.
        if self.paused.lock().unwrap().is_some() { self.seal_dangling("No se ha hecho: la persona ha pedido otra cosa."); }
        *self.raw.lock().unwrap() = text.clone();
        *self.explained.lock().unwrap() = None;
        *self.lesson.lock().unwrap() = None;
        let doubt = self.doubt.lock().unwrap().take();
        if doubt.is_some() && crate::voxi_guide::gives_up(&text) { return Ok(self.answer_directly(&text, "Vale, lo dejamos.")); }
        if self.watch.lock().unwrap().is_some() && crate::voxi_watch::finishes(&text) { return self.watch_end(); }
        if self.memory.enabled() && crate::voxi_watch::asks(&text) {
            self.watch(Some(doubt.as_ref().map_or("", |d| &d.said)));
            let mut out = self.answer_directly(&text, "Hazlo tú en el programa y yo apunto los pasos. Cuando acabes, pulsa «Ya está».");
            out["watching"] = json!(true);
            return Ok(out);
        }
        let doubt = doubt.filter(|_| !text.contains('?'));
        let context = &payload["context"];
        let mut parts = Vec::new();
        let said = crate::voxi_args::plain(&text);
        let mut files = Files::from_context(context);
        files.fresh = !files.attached.is_empty() && files.attached != self.turn.lock().unwrap().1.attached;
        parts.extend(files.context(&said));
        if let Some(s) = context["screen"].as_str() { parts.push(format!("pantalla = {s}")); }
        if let Some(p) = context["project"].as_str().filter(|p| !p.is_empty()) { parts.push(format!("proyecto = {p}")); }
        let line = if parts.is_empty() { String::new() } else { format!("\n\nCONTEXTO: {}", parts.join(" · ")) };
        *self.turn.lock().unwrap() = (text.clone(), files.clone());
        // Enseñar un proceso: se abre la ventana con los pasos entendidos para que los repase antes de guardar.
        if let Some((draft, unknown)) = voxi_processes::draft(engine, &text).await {
            let mut reply = if draft["steps"] == json!([]) { "Te abro la ventana de procesos. Ponle un nombre y añade los pasos.".to_string() } else { "He entendido estos pasos. Repásalos y pulsa «Guardar»; después bastará con que me digas el nombre del proceso.".into() };
            if !unknown.is_empty() { reply += &format!(" No he sabido convertir en un paso: {}.", unknown.iter().map(|u| format!("«{u}»")).collect::<Vec<_>>().join(", ")); }
            let mut out = self.answer_directly(&text, &reply);
            out["process"] = draft;
            return Ok(out);
        }
        if let Some(reply) = voxi_processes::answer(&self.processes.all(), &text) { return Ok(self.answer_directly(&text, &reply)); }
        let profiles: Vec<String> = crate::tts::list_profiles(&engine.layout).iter().filter_map(|p| p["name"].as_str().map(str::to_string)).collect();
        let requested = self.processes.requested(&text, &profiles);
        let mut process_args = None;
        if let Some((process, profile)) = &requested {
            let name = process["name"].as_str().unwrap_or("");
            let spoken = text.find([':', '«', '"', '“', '\n']).map(|i| text[i..].trim_start_matches(|c: char| ":«\"“\n ".contains(c)).trim_end_matches(['»', '"', '”']).trim().to_string()).unwrap_or_default();
            if voxi_processes::needs_text(process) && spoken.is_empty() { return Ok(self.answer_directly(&text, &format!("¿Qué texto digo? Escríbemelo así: «{name}: tu texto»."))); }
            if voxi_processes::needs_profile(process) && profile.is_none() { return Ok(self.answer_directly(&text, &format!("¿Con qué perfil? Escríbemelo así: «{name} con» y el nombre del perfil."))); }
            let all = files.attached.len() > 1 && voxi_files::about_all(&said);
            let audio = files.active(&said).map(str::to_string);
            if voxi_processes::needs_files(process) && files.attached.len() < 2 { return Ok(self.answer_directly(&text, &format!("«{name}» une varios audios: adjúntalos con 📎 en el orden en que deben sonar y vuelve a pedírmelo."))); }
            if voxi_processes::needs_audio(process) && audio.is_none() && !all { return Ok(self.answer_directly(&text, &files.missing())); }
            let new_name = voxi_processes::profile_name(engine, process, audio.as_deref(), if voxi_processes::needs_text(process) { "" } else { &spoken });
            process_args = Some(json!({ "process": process["id"], "text": spoken, "profile": profile, "input_path": audio, "input_paths": files.attached, "name": new_name }));
        }
        // Los proyectos los guarda y los abre la ventana, que tiene las tomas.
        if let Some(ask) = requested.is_none().then(|| crate::voxi_projects::asks(&text)).flatten() {
            if let Some((reply, project)) = crate::voxi_projects::answer(ask, &text, &engine.projects.list(&engine.layout).await.unwrap_or_default()) {
                let mut out = self.answer_directly(&text, &reply);
                if let Some(p) = project { out["project"] = p; }
                return Ok(out);
            }
        }
        // Crear un perfil con un audio es un encargo inequívoco: no hace falta el modelo.
        let new_profile = requested.is_none() && voxi_files::asks_for_profile(&text) && (!crate::voxi_args::asks_to_adapt(&text) || !files.attached.is_empty() && !profiles.iter().any(|p| crate::voxi_args::mentions(&said, &crate::voxi_args::plain(p))));
        if new_profile && files.attached.is_empty() && files.open.is_none() { return Ok(self.answer_directly(&text, "Adjúntame el audio con 📎, o arrástralo hasta aquí, y vuelve a pedírmelo. Vale cualquier grabación de más de 3 segundos en la que se oiga bien a una sola persona.")); }
        // Un procedimiento que ya es una herramienta no se apunta: se explica cómo pedirlo.
        if crate::voxi_args::asks_to_adapt(&text) && ["cuando", "recuerda", "a partir", "desde ahora", "si te"].iter().any(|s| crate::voxi_args::plain(&text).starts_with(s)) {
            return Ok(self.answer_directly(&text, "Eso ya sé hacerlo, no hace falta que lo apunte. Dime «Convierte el perfil … a Qwen3» con el nombre del perfil: elijo sus 12 segundos más limpios, los guardo en WAV a 24 kHz, los transcribo y creo un perfil nuevo con «Qwen» al final del nombre. Lo hago sin pedirte permiso y el original no cambia."));
        }
        let size = text.chars().count();
        if size > crate::voxi_memory::NOTE_SIZE && self.memory.would_note(&text) {
            return Ok(self.answer_directly(&text, &format!("Es demasiado largo para apuntarlo: tiene {size} caracteres y puedo guardar {} en cada nota. Divídelo en varias.", crate::voxi_memory::NOTE_SIZE)));
        }
        if let Some(note) = self.memory.note_in(&text) {
            // Si solo era algo que recordar, no hace falta el modelo.
            if !note.contains(':') { return Ok(self.answer_directly(&text, if size > 200 { "Apuntado entero. Si son varios pasos seguidos, mejor créalos con el botón 📋 «Procesos», que los ejecuta en orden. Puedes verlo o borrarlo en «Lo que he aprendido»." } else { "Apuntado. Lo tendré en cuenta a partir de ahora; puedes verlo o borrarlo en «Lo que he aprendido»." })); }
        }
        // Qué hay instalado se contesta con los datos, sin que el modelo pueda equivocarse.
        if let Some(reply) = crate::inventory::answer(&crate::inventory::collect(engine), &text) { return Ok(self.answer_directly(&text, &reply)); }
        // Con las palabras del vocabulario. Si se entiende entera, se resuelve aquí; si no, decide el modelo.
        let mut text = if process_args.is_none() && !new_profile && !crate::voxi_args::asks_to_adapt(&text) { crate::voxi_guide::interpret(&text, &crate::voxi_guide::own(&self.data)) } else { text };
        self.turn.lock().unwrap().0 = text.clone();
        let mut understood = None;
        let free = process_args.is_none() && !new_profile && !crate::voxi_args::asks_to_adapt(&text);
        if let Some(d) = doubt.filter(|_| free) {
            // Está explicando algo que no se entendió: vale por sí solo, unido a lo que ya había aclarado, o con el texto que dio.
            let (_, spoken) = crate::voxi_guide::split_text(&d.said);
            let whole = |t: &str| if crate::voxi_guide::split_text(t).1.is_empty() { format!("{t}{spoken}") } else { t.to_string() };
            let joined = format!("{} {text}", d.so_far).trim().to_string();
            let mut found = None;
            for t in [&text, &joined] { if found.is_none() { let t = whole(t); found = crate::voxi_guide::direct(engine, &t, &files).await.map(|x| (t, x)); } }
            let ask = [&text, &joined].into_iter().find_map(|t| crate::voxi_guide::missing(t).map(|q| (t.clone(), q)));
            if let Some((t, x)) = found {
                *self.explained.lock().unwrap() = Some((d.said, Some(t.clone())));
                self.turn.lock().unwrap().0 = t.clone();
                match x {
                    crate::voxi_guide::Direct::Say(reply) => { self.propose_lesson("", &Value::Null); return Ok(self.answer_directly(&text, &reply)); }
                    crate::voxi_guide::Direct::Call(name, args) => { text = t; understood = Some((name, args)); }
                }
            } else if let Some((t, ask)) = ask {
                *self.doubt.lock().unwrap() = Some(Doubt { said: d.said, so_far: t });
                return Ok(self.answer_directly(&text, ask));
            } else if crate::voxi_guide::help(&text).is_empty() {
                let ask = crate::voxi_guide::question(&d.said, true);
                *self.doubt.lock().unwrap() = Some(d);
                return Ok(self.answer_directly(&text, &ask));
            } else {
                text = whole(&text);
                self.turn.lock().unwrap().0 = text.clone();
                *self.explained.lock().unwrap() = Some((d.said, None));
            }
        } else if free && !self.memory.about(&text) {
            let raw = self.raw.lock().unwrap().clone();
            let own = crate::voxi_guide::own(&self.data);
            let by_tags = match Box::pin(crate::voxi_guide::lines(engine, &raw, &files, &own)).await { Some(x) => Some(x), None => Box::pin(crate::voxi_guide::tags(engine, &raw, &files, &own)).await };
            let found = match by_tags { Some(x) => Some(x), None => Box::pin(crate::voxi_guide::direct(engine, &text, &files)).await };
            match found {
                Some(crate::voxi_guide::Direct::Say(reply)) => return Ok(self.answer_directly(&text, &reply)),
                Some(crate::voxi_guide::Direct::Call(name, args)) => understood = Some((name, args)),
                // Mejor preguntar que dejar que el modelo se lo invente.
                None => {
                    let raw = self.raw.lock().unwrap().clone();
                    // Se parece a un proceso guardado: se propone ese, con su tarjeta de permiso.
                    let close = if text.contains('?') || !crate::voxi_guide::split_text(&text).1.is_empty() || !crate::voxi_guide::help(&text).is_empty() { None } else { self.processes.similar(&raw) };
                    if let Some(p) = close { understood = Some((PROCESS, json!({ "process": p["id"], "input_path": files.active(&said) }))); }
                    else if self.memory.enabled() && crate::voxi_guide::unknown(&raw, &text) && self.memory.similar(&text).is_empty() {
                        let ask = crate::voxi_guide::question(&raw, false);
                        *self.doubt.lock().unwrap() = Some(Doubt { said: raw, so_far: String::new() });
                        return Ok(self.answer_directly(&text, &ask));
                    }
                }
            }
        }
        let emit2 = emit.clone();
        let needs_model = process_args.is_none() && !new_profile && understood.is_none();
        self.guarded(engine, &emit, needs_model, async move {
            let toolset = self.tools().await;
            self.messages.lock().unwrap().push(json!({ "role": "user", "content": clip(&text, 1500) + &line }));
            // Convertir un perfil a Qwen3 es un encargo inequívoco: va directo a su herramienta.
            let mut calls = Vec::new();
            let direct = process_args.map(|a| (PROCESS, a)).or_else(|| new_profile.then(|| (PROFILE, json!({})))).or_else(|| crate::voxi_args::asks_to_adapt(&text).then(|| (ADAPT, json!({}))));
            let by_words = understood.is_some();
            let direct = direct.or(understood);
            if let Some((name, args)) = direct {
                calls = self.for_each_file(vec![Call { id: uuid::Uuid::new_v4().to_string(), name: name.into(), args: Some(args), batch: false, direct: by_words }]);
                self.messages.lock().unwrap().push(json!({ "role": "assistant", "content": "", "tool_calls": calls.iter().map(|c| json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.args.as_ref().unwrap().to_string() } })).collect::<Vec<_>>() }));
            }
            let mut result = self.proceed(engine, toolset.clone(), calls, 0, 0, Vec::new(), &emit2).await?;
            if !toolset.errors.is_empty() { result["warnings"] = json!(toolset.errors); }
            Ok(result)
        }).await
    }

    pub async fn confirm(&self, engine: &Arc<Engine>, payload: &Value, emit: Emit) -> R<Value> { self.cancellable(Box::pin(self.settle(engine, payload, emit))).await }
    async fn settle(&self, engine: &Arc<Engine>, payload: &Value, emit: Emit) -> R<Value> {
        let id = payload["id"].as_str().unwrap_or("");
        let paused = { let mut p = self.paused.lock().unwrap(); if p.as_ref().map(|x| x.id != id).unwrap_or(true) { return err("Esa propuesta ya no está disponible."); } p.take().unwrap() };
        let approve = payload["approve"] == true;
        let remember = payload["remember"] == true;
        let emit2 = emit.clone();
        let needs_model = payload["approve"] == true && !paused.calls[paused.index].direct && ![PROCESS, PROFILE].contains(&paused.calls[paused.index].name.as_str());
        self.guarded(engine, &emit, needs_model, async move {
            let mut call = paused.calls[paused.index].clone();
            let tool = paused.toolset.get(&call.name).cloned().unwrap();
            // El nombre del perfil se puede corregir en la propia tarjeta.
            if let (true, Some(name), Some(args)) = ([PROFILE, PROCESS].contains(&call.name.as_str()) && !call.batch, payload["name"].as_str().map(str::trim).filter(|n| !n.is_empty()), call.args.as_mut()) { args["name"] = json!(clip(name, 40)); }
            let mut replies = Vec::new();
            if approve {
                if remember && !tool.destructive && tool.name != PROCESS { self.allow.lock().unwrap().insert(tool.name.clone()); }
                replies.extend(self.run_call(engine, &call, &paused.toolset, &emit2).await);
                if paused.index + 1 == paused.calls.len() && !replies.is_empty() {
                    let reply = replies.join("\n");
                    self.messages.lock().unwrap().push(json!({ "role": "assistant", "content": reply }));
                    return Ok(json!({ "reply": reply, "pending": null }));
                }
            } else {
                if let Some(args) = &call.args { self.memory.unlearn(&self.turn.lock().unwrap().0, &tool.name, args); }
                // Un «No» vale para toda la petición cuando era para varios archivos.
                for c in paused.calls[paused.index..].iter().take_while(|c| c.id == call.id || call.batch) { self.messages.lock().unwrap().push(json!({ "role": "tool", "tool_call_id": c.id, "content": "El usuario no ha autorizado esta acción. No la repitas salvo que te lo pida." })); }
                if call.batch || paused.index + 1 == paused.calls.len() {
                    // Si lo propuso el modelo, puede que no lo haya entendido: lo siguiente que diga se toma como la explicación.
                    let explained = self.explained.lock().unwrap().take();
                    let guessed = !call.direct && !call.batch && tool.external.is_none() && ![PROCESS, PROFILE, ADAPT].contains(&tool.name.as_str()) && self.memory.enabled();
                    if guessed { *self.doubt.lock().unwrap() = Some(Doubt { said: explained.map(|e| e.0).unwrap_or_else(|| self.raw.lock().unwrap().clone()), so_far: String::new() }); }
                    let reply = if tool.name == PROCESS { "Vale, no lo ejecuto." } else if guessed { "Vale, no lo hago. Si te he entendido mal, dímelo de otra forma." } else { "Vale, no lo hago." };
                    self.messages.lock().unwrap().push(json!({ "role": "assistant", "content": reply }));
                    return Ok(json!({ "reply": reply, "pending": null }));
                }
            }
            self.proceed(engine, paused.toolset.clone(), paused.calls.clone(), paused.index + 1, paused.rounds, replies, &emit2).await
        }).await
    }

    pub fn reset(&self) -> Value {
        self.cancel();
        self.messages.lock().unwrap().clear();
        *self.paused.lock().unwrap() = None;
        self.allow.lock().unwrap().clear();
        *self.turn.lock().unwrap() = Default::default();
        *self.doubt.lock().unwrap() = None;
        *self.explained.lock().unwrap() = None;
        *self.lesson.lock().unwrap() = None;
        *self.watch.lock().unwrap() = None;
        self.status()
    }

    #[cfg(test)]
    pub fn history(&self) -> Vec<Value> { self.messages.lock().unwrap().clone() }
}
