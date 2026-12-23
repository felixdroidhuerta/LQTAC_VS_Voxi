//! Generación de voz. Edge (WebSocket propio), Azure (REST) y Matxa (API de Gradio) son nativos en Rust;
//! Qwen, MeloTTS y la clonación siguen usando sus motores locales (componentes opcionales con su Python).
use crate::audio::{self, path_str};
use crate::edge_token;
use crate::paths::Layout;
use crate::util::{err, file_size, now_ms, output_file, run, safe_name, tail, R};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};

pub const QWEN_SPEAKERS: [&str; 9] = ["serena", "ryan", "dylan", "aiden", "eric", "ono_anna", "sohee", "uncle_fu", "vivian"];
pub const QWEN_LANGUAGES: [&str; 11] = ["Auto", "Spanish", "English", "Portuguese", "French", "Italian", "German", "Chinese", "Japanese", "Korean", "Russian"];
pub const MELO_LANGUAGES: [&str; 6] = ["Español", "English", "Français", "中文", "日本語", "한국어"];
pub const MATXA: [(&str, [&str; 2]); 4] = [("balear", ["quim", "olga"]), ("central", ["grau", "elia"]), ("nord-occidental", ["pere", "emma"]), ("valencia", ["lluc", "gina"])];

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| match x { Value::String(t) if !t.trim().is_empty() => Some(t.trim().to_string()), Value::Number(n) => Some(n.to_string()), _ => None })
}
fn signed(v: &Value, key: &str, unit: &str) -> String {
    match v.get(key) {
        Some(Value::String(t)) if !t.is_empty() => {
            let t = t.trim();
            if t.starts_with('+') || t.starts_with('-') { t.to_string() } else { format!("+{t}") }
        }
        Some(Value::Number(n)) => { let x = n.as_f64().unwrap_or(0.0); format!("{}{}{unit}", if x >= 0.0 { "+" } else { "" }, x.round() as i64) }
        _ => format!("+0{unit}"),
    }
}

// ================= Edge TTS =================
const TRUSTED_TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";
/// El servicio exige el prefijo «2-» en Sec-MS-GEC-Version junto con el token v2 de `edge_token.rs`.
const CHROMIUM_FULL: &str = "143.0.3650.75";
const CHROMIUM_MAJOR: &str = "143";
const WSS: &str = "wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1";
const VOICES: &str = "https://speech.platform.bing.com/consumer/speech/synthesize/readaloud/voices/list";

fn edge_user_agent() -> String {
    format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{CHROMIUM_MAJOR}.0.0.0 Safari/537.36 Edg/{CHROMIUM_MAJOR}.0.0.0")
}
fn muid() -> String {
    hex::encode_upper(rand::random::<[u8; 16]>())
}
fn js_date() -> String {
    // Formato que espera el servicio: "Mon Dec 21 2026 14:00:00 GMT+0000 (Coordinated Universal Time)".
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let days = secs.div_euclid(86400);
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][(days.rem_euclid(7)) as usize];
    let stamp = crate::util::timestamp();
    let (date, time) = stamp.split_once(' ').unwrap();
    let parts: Vec<&str> = date.split('-').collect();
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][parts[1].parse::<usize>().unwrap_or(1) - 1];
    format!("{weekday} {month} {} {} {time} GMT+0000 (Coordinated Universal Time)", parts[2], parts[0])
}
pub fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}
pub fn edge_voice_name(short: &str) -> String {
    // es-ES-ElviraNeural → Microsoft Server Speech Text to Speech Voice (es-ES, ElviraNeural)
    let parts: Vec<&str> = short.splitn(3, '-').collect();
    if parts.len() == 3 { format!("Microsoft Server Speech Text to Speech Voice ({}-{}, {})", parts[0], parts[1], parts[2]) } else { short.to_string() }
}
/// Trozos de como mucho `max` bytes, cortando en espacios: el servicio rechaza textos largos en un solo mensaje.
pub fn split_text(text: &str, max: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for word in text.split_inclusive(char::is_whitespace) {
        if current.len() + word.len() > max && !current.is_empty() {
            chunks.push(current.trim().to_string());
            current.clear();
        }
        current.push_str(word);
    }
    if !current.trim().is_empty() { chunks.push(current.trim().to_string()); }
    chunks
}

/// «VS Voxi» se lee «Uve Ese Voxi» y «LQTAC», «L Q TAC», en español. Solo cambia lo que se envía al motor de voz, no el texto del usuario.
pub fn speakable(text: &str, language: &str) -> String {
    let l = language.to_lowercase();
    // Qwen usa «Auto» y «Spanish»; MeloTTS, «Español»; Edge y Azure, el código de la voz.
    if !(l == "es" || l.starts_with("es-") || l.starts_with("esp") || l == "spanish" || l == "auto") { return text.to_string(); }
    let text = regex::Regex::new(r"(?i)\bVS[\s\u{a0}_-]*Voxi\b").unwrap().replace_all(text, "Uve Ese Voxi").to_string();
    regex::Regex::new(r"(?i)\bLQTAC\b").unwrap().replace_all(&text, "L Q TAC").to_string()
}

async fn edge_chunk(text: &str, voice: &str, rate: &str, pitch: &str) -> R<Vec<u8>> {
    let connection = uuid::Uuid::new_v4().simple().to_string();
    let url = format!("{WSS}?TrustedClientToken={TRUSTED_TOKEN}&ConnectionId={connection}&Sec-MS-GEC={}&Sec-MS-GEC-Version=2-{CHROMIUM_FULL}", edge_token::generate_sec_ms_gec());
    let mut request = url.into_client_request().map_err(|e| e.to_string())?;
    let h = request.headers_mut();
    for (k, v) in [("Pragma", "no-cache".to_string()), ("Cache-Control", "no-cache".to_string()), ("Origin", "chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold".to_string()), ("User-Agent", edge_user_agent()), ("Accept-Encoding", "gzip, deflate, br".to_string()), ("Accept-Language", "en-US,en;q=0.9".to_string()), ("Cookie", format!("muid={};", muid()))] {
        h.insert(k, v.parse().map_err(|_| "cabecera no válida".to_string())?);
    }
    let (mut ws, _) = tokio::time::timeout(std::time::Duration::from_secs(20), tokio_tungstenite::connect_async(request)).await
        .map_err(|_| "Edge TTS no responde (¿hay conexión a Internet?).".to_string())?
        .map_err(|e| format!("No se pudo conectar con Edge TTS: {e}"))?;
    let date = js_date();
    let config = format!("X-Timestamp:{date}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n{{\"context\":{{\"synthesis\":{{\"audio\":{{\"metadataoptions\":{{\"sentenceBoundaryEnabled\":\"false\",\"wordBoundaryEnabled\":\"false\"}},\"outputFormat\":\"audio-24khz-48kbitrate-mono-mp3\"}}}}}}}}\r\n");
    ws.send(Message::Text(config)).await.map_err(|e| e.to_string())?;
    let ssml = format!("<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='en-US'><voice name='{}'><prosody pitch='{}' rate='{}' volume='+0%'>{}</prosody></voice></speak>", edge_voice_name(voice), pitch, rate, xml_escape(text));
    let request_id = uuid::Uuid::new_v4().simple().to_string();
    ws.send(Message::Text(format!("X-RequestId:{request_id}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{date}Z\r\nPath:ssml\r\n\r\n{ssml}"))).await.map_err(|e| e.to_string())?;
    let mut audio = Vec::new();
    let mut finished = false;
    loop {
        let next = tokio::time::timeout(std::time::Duration::from_secs(60), ws.next()).await.map_err(|_| "Edge TTS dejó de responder.".to_string())?;
        match next {
            Some(Ok(Message::Text(t))) if t.contains("Path:turn.end") => { finished = true; break; }
            Some(Ok(Message::Binary(data))) if data.len() >= 2 => {
                let header_len = u16::from_be_bytes([data[0], data[1]]) as usize;
                if data.len() < 2 + header_len { continue; }
                let headers = String::from_utf8_lossy(&data[2..2 + header_len]);
                if headers.contains("Path:audio") { audio.extend_from_slice(&data[2 + header_len..]); }
            }
            Some(Ok(Message::Close(_))) | None => break,
            Some(Err(e)) => return err(format!("Edge TTS: {e}")),
            _ => {}
        }
    }
    let _ = ws.close(None).await;
    if !finished { return err("Edge TTS cortó la conexión antes de terminar el audio. Vuelve a intentarlo."); }
    if audio.is_empty() { return err("Edge TTS no devolvió audio. Comprueba la voz y la conexión."); }
    Ok(audio)
}

pub async fn edge_generate(layout: &Layout, msg: &Value) -> R<Value> {
    let text = s(msg, "text").ok_or("Escribe un texto antes de generar audio.")?;
    if text.chars().count() > 100_000 { return err("El texto supera el límite de 100.000 caracteres."); }
    let voice = s(msg, "voice").unwrap_or_else(|| "es-ES-ElviraNeural".into());
    if !regex::Regex::new(r"^[A-Za-z]{2,3}-[A-Za-z]{2,4}-[A-Za-z0-9-]+$").unwrap().is_match(&voice) { return err("Voz Edge no válida."); }
    let text = speakable(&text, &voice);
    let rate = signed(msg, "rate", "%");
    let pitch = signed(msg, "pitch", "Hz");
    let mut audio = Vec::new();
    for chunk in split_text(&text, 3000) { audio.extend(edge_chunk(&chunk, &voice, &rate, &pitch).await?); }
    let mut output = output_file(&layout.outputs, &s(msg, "name").unwrap_or_else(|| "edge_render".into()), ".mp3");
    std::fs::write(&output, &audio).map_err(|e| e.to_string())?;
    let volume = audio::parse_percent(msg, "volume");
    if volume.abs() > 0.01 {
        let adjusted = audio::render(layout, &json!({ "input_path": path_str(&output), "volume": volume, "effect": "none", "name": "edge_volume" })).await?;
        let _ = std::fs::remove_file(&output);
        output = PathBuf::from(adjusted["path"].as_str().unwrap_or_default());
    }
    Ok(json!({ "path": path_str(&output), "voice": voice, "engine": "edge", "volume": volume, "bytes": file_size(&output) }))
}

pub async fn edge_voices(http: &reqwest::Client) -> R<Vec<Value>> {
    let url = format!("{VOICES}?trustedclienttoken={TRUSTED_TOKEN}&Sec-MS-GEC={}&Sec-MS-GEC-Version=2-{CHROMIUM_FULL}", edge_token::generate_sec_ms_gec());
    let response = http.get(url).header("User-Agent", edge_user_agent()).header("Authority", "speech.platform.bing.com").send().await.map_err(|e| format!("No se pudo consultar las voces de Edge: {e}"))?;
    if !response.status().is_success() { return err(format!("Edge respondió {} al pedir las voces.", response.status())); }
    let list: Vec<Value> = response.json().await.map_err(|e| e.to_string())?;
    Ok(list.iter().filter_map(|v| {
        let short = v.get("ShortName")?.as_str()?;
        Some(json!({ "short_name": short, "locale": v.get("Locale"), "gender": v.get("Gender"), "friendly_name": v.get("FriendlyName") }))
    }).collect())
}

// ================= Azure (REST) =================
pub async fn azure_generate(layout: &Layout, http: &reqwest::Client, msg: &Value) -> R<Value> {
    let text = s(msg, "text").ok_or("Escribe un texto antes de generar audio.")?;
    let key = s(msg, "key").or_else(|| std::env::var("SPEECH_KEY").ok()).or_else(|| std::env::var("AZURE_SPEECH_KEY").ok()).unwrap_or_default();
    let region = s(msg, "region").or_else(|| std::env::var("SPEECH_REGION").ok()).or_else(|| std::env::var("AZURE_SPEECH_REGION").ok()).unwrap_or_default();
    if key.is_empty() || region.is_empty() { return err("Azure Speech necesita la clave y la región."); }
    if !region.chars().all(|c| c.is_ascii_alphanumeric()) { return err("Región de Azure no válida."); }
    let voice = s(msg, "voice").unwrap_or_else(|| "es-ES-ElviraNeural".into());
    let locale: String = voice.splitn(3, '-').take(2).collect::<Vec<_>>().join("-");
    let text = speakable(&text, &voice);
    let ssml = format!("<speak version=\"1.0\" xmlns=\"http://www.w3.org/2001/10/synthesis\" xml:lang=\"{}\"><voice name=\"{}\"><prosody rate=\"{}\" pitch=\"{}\" volume=\"{}\">{}</prosody></voice></speak>", xml_escape(&locale), xml_escape(&voice), xml_escape(&signed(msg, "rate", "%")), xml_escape(&signed(msg, "pitch", "Hz")), xml_escape(&signed(msg, "volume", "%")), xml_escape(&text));
    let response = http.post(format!("https://{region}.tts.speech.microsoft.com/cognitiveservices/v1"))
        .header("Ocp-Apim-Subscription-Key", key).header("Content-Type", "application/ssml+xml")
        .header("X-Microsoft-OutputFormat", "riff-24khz-16bit-mono-pcm").header("User-Agent", "VS-Voxi")
        .body(ssml).send().await.map_err(|e| format!("Azure Speech no responde: {e}"))?;
    if !response.status().is_success() { return err(format!("Azure Speech respondió {}: revisa la clave, la región y la voz.", response.status())); }
    let bytes = response.bytes().await.map_err(|e| e.to_string())?;
    let output = output_file(&layout.outputs, &s(msg, "name").unwrap_or_else(|| "azure_render".into()), ".wav");
    std::fs::write(&output, &bytes).map_err(|e| e.to_string())?;
    Ok(json!({ "path": path_str(&output), "voice": voice, "engine": "azure", "bytes": file_size(&output) }))
}

// ================= Matxa (Gradio en Hugging Face) =================
const MATXA_SPACE: &str = "https://projecte-aina-matxa-alvocat-tts-ca.hf.space";
const MATXA_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);
/// Sesión con la cola de Gradio. El Space recuerda por sesión las voces del acento elegido con `rs_change`:
/// sin una sesión común, `predict` solo acepta las voces del acento inicial (balear).
struct MatxaSession { base: String, session: String, functions: std::collections::HashMap<String, i64> }
impl MatxaSession {
    async fn open(http: &reqwest::Client) -> R<MatxaSession> {
        let response = http.get(format!("{MATXA_SPACE}/config")).timeout(MATXA_TIMEOUT).send().await.map_err(|_| "Matxa no responde (¿hay conexión?).".to_string())?;
        if !response.status().is_success() { return err(format!("Matxa respondió {}", response.status())); }
        let config: Value = response.json().await.map_err(|e| e.to_string())?;
        let functions = config["dependencies"].as_array().into_iter().flatten().filter_map(|d| Some((d["api_name"].as_str()?.to_string(), d["id"].as_i64()?))).collect();
        // Gradio 5 cuelga su API de /gradio_api; Gradio 4 no tiene prefijo.
        let base = format!("{MATXA_SPACE}{}", config["api_prefix"].as_str().unwrap_or(""));
        Ok(MatxaSession { base, session: uuid::Uuid::new_v4().simple().to_string(), functions })
    }
    async fn call(&self, http: &reqwest::Client, api: &str, data: Value) -> R<Value> {
        let id = self.functions.get(api).ok_or(format!("Matxa ya no ofrece la función {api}."))?;
        let joined = http.post(format!("{}/queue/join", self.base)).timeout(MATXA_TIMEOUT).json(&json!({ "data": data, "fn_index": id, "session_hash": self.session })).send().await.map_err(|e| format!("Matxa no responde: {e}"))?;
        if !joined.status().is_success() { return err(format!("Matxa respondió {}", joined.status())); }
        let body = http.get(format!("{}/queue/data?session_hash={}", self.base, self.session)).timeout(MATXA_TIMEOUT).send().await.map_err(|e| format!("Matxa no responde: {e}"))?.text().await.map_err(|e| format!("Matxa no terminó la generación: {e}"))?;
        queue_result(&body)
    }
}
/// Resultado de un trabajo en los eventos de la cola de Gradio.
fn queue_result(body: &str) -> R<Value> {
    for event in body.lines().filter_map(|l| l.strip_prefix("data:")).filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok()) {
        if event["msg"] != "process_completed" { continue; }
        if event["success"] == true { return Ok(event["output"]["data"].clone()); }
        return err(format!("Matxa devolvió un error: {}", event["output"]["error"].as_str().unwrap_or("sin detalle")));
    }
    err("Matxa no terminó la generación.")
}
pub async fn matxa_generate(layout: &Layout, http: &reqwest::Client, msg: &Value) -> R<Value> {
    let text = s(msg, "text").ok_or("Escribe un texto antes de generar audio.")?;
    if text.chars().count() > 500 { return err("Matxa limita el texto a 500 caracteres por generación."); }
    let accent = s(msg, "accent").unwrap_or_else(|| "balear".into());
    let speakers = MATXA.iter().find(|(a, _)| *a == accent).map(|(_, v)| *v).ok_or("Acento Matxa no válido.")?;
    let speaker = s(msg, "voice").filter(|v| speakers.contains(&v.as_str())).unwrap_or_else(|| speakers[0].to_string());
    let temperature: f64 = s(msg, "temperature").and_then(|v| v.parse().ok()).unwrap_or(0.2);
    let length: f64 = s(msg, "length_scale").and_then(|v| v.parse().ok()).unwrap_or(0.89);
    let session = MatxaSession::open(http).await?;
    session.call(http, "rs_change", json!([accent])).await?;
    let result = session.call(http, "predict", json!([text, accent, speaker, temperature, length])).await?;
    let file = result.get(0).cloned().unwrap_or(Value::Null);
    let url = file.get("url").and_then(Value::as_str).map(str::to_string)
        .or_else(|| file.get("path").and_then(Value::as_str).map(|p| format!("{}/file={p}", session.base)))
        .ok_or("Matxa no devolvió un audio.")?;
    if !url.starts_with(MATXA_SPACE) { return err("Matxa devolvió un enlace inesperado."); }
    let response = http.get(&url).send().await.map_err(|e| e.to_string())?;
    if !response.status().is_success() { return err(format!("Matxa respondió {} al descargar el audio.", response.status())); }
    let bytes = response.bytes().await.map_err(|e| e.to_string())?;
    let output = output_file(&layout.outputs, &s(msg, "name").unwrap_or_else(|| "matxa_render".into()), ".wav");
    std::fs::write(&output, &bytes).map_err(|e| e.to_string())?;
    let output = audio::adjust(layout, output, msg, "matxa_adjusted").await?;
    Ok(json!({ "path": path_str(&output), "voice": speaker, "engine": "matxa", "bytes": file_size(&output) }))
}

// ================= Motores locales (componentes) =================
fn local_env(layout: &Layout) -> Vec<(String, String)> {
    let mut env = vec![("PYTHONUTF8".to_string(), "1".to_string()), ("PYTHONDONTWRITEBYTECODE".into(), "1".into())];
    if let Some(hf) = layout.hf_home() {
        env.push(("HF_HOME".into(), path_str(&hf)));
        env.push(("HF_HUB_CACHE".into(), path_str(&hf.join("hub"))));
    }
    if let Some(ff) = layout.ffmpeg().and_then(|p| p.parent().map(Path::to_path_buf)) {
        let path = std::env::var("PATH").unwrap_or_default();
        env.push(("PATH".into(), format!("{}{}{}", path_str(&ff), if cfg!(windows) { ";" } else { ":" }, path)));
    }
    env
}
async fn run_local(layout: &Layout, python: &Path, args: Vec<String>, label: &str) -> R<String> {
    let out = run(python, &args, Some(&layout.engine_root), &local_env(layout), 1800).await?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    if out.status != 0 {
        let detail = if out.stderr.trim().is_empty() { stdout } else { out.stderr };
        let detail = if detail.trim().is_empty() { format!("{label} falló sin detalle.") } else { python_error(&detail) };
        return err(tail(&detail, 4000));
    }
    Ok(stdout)
}

/// De un error de Python se muestra la última línea útil (el mensaje), no toda la traza.
fn python_error(detail: &str) -> String {
    let last = detail.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    match last.split_once(": ") {
        Some((kind, message)) if kind.ends_with("Error") || kind.ends_with("Exception") => message.to_string(),
        _ => detail.to_string(),
    }
}

/// Los scripts locales indican en qué se han ejecutado con una línea `LQTAC_BACKEND=…`.
pub fn backend_line(stdout: &str) -> Option<String> {
    stdout.lines().rev().find_map(|l| l.trim().strip_prefix("LQTAC_BACKEND=").map(|v| v.trim().to_string())).filter(|v| !v.is_empty())
}

/// Modelo Qwen3 Base exportado a OpenVINO (lo prepara el componente Qwen).
pub fn qwen_openvino_model(layout: &Layout) -> PathBuf {
    std::env::var_os("LQTAC_QWEN_OV_MODEL").map(PathBuf::from).unwrap_or_else(|| layout.engine_root.join("runtime").join("models").join("qwen3-base-openvino"))
}

/// Qwen3 CustomVoice (voces predefinidas) exportado a OpenVINO.
pub fn qwen_customvoice_model(layout: &Layout) -> PathBuf {
    std::env::var_os("LQTAC_QWEN_OV_CUSTOMVOICE").map(PathBuf::from).unwrap_or_else(|| layout.engine_root.join("runtime").join("models").join("qwen3-customvoice-openvino"))
}

fn missing_qwen_model() -> String {
    "El componente «Qwen3 TTS y clonación» no tiene los modelos de OpenVINO. Reinstálalo en Configuración → Componentes.".into()
}
/// El script de Qwen va con el programa: así una mejora no obliga a volver a descargar el componente (2,7 GB).
fn qwen_script(layout: &Layout) -> R<PathBuf> {
    const SCRIPT: &str = include_str!("../../engine-src/qwen/qwen_local_generate.py");
    let path = layout.data_root.join("engine").join("qwen_local_generate.py");
    if std::fs::read_to_string(&path).ok().as_deref() != Some(SCRIPT) {
        std::fs::create_dir_all(path.parent().unwrap()).and_then(|_| std::fs::write(&path, SCRIPT)).map_err(|e| format!("No se pudo preparar el motor Qwen3: {e}"))?;
    }
    Ok(path)
}

/// Memoria libre (GB) con la que Qwen3 trabaja sin apuros: llega a ocupar unos 5.
pub const QWEN_MEMORY: f64 = 6.0;

/// Ejecuta el script de Qwen y explica el tiempo que ha tardado: cuánto fue cargar y si faltaba memoria.
async fn run_qwen(layout: &Layout, python: &Path, args: Vec<String>, label: &str) -> R<(String, String)> {
    let free = crate::util::free_memory_gb();
    let stdout = run_local(layout, python, args, label).await?;
    Ok((qwen_note(&stdout, free), stdout))
}
fn qwen_note(stdout: &str, free: Option<f64>) -> String {
    let decimal = |n: f64| format!("{n:.1}").replace('.', ",");
    let load = stdout.lines().find_map(|l| l.trim().strip_prefix("LQTAC_LOAD_SECONDS=")?.parse::<f64>().ok()).map(|s| format!("Cargar el motor: {} s.", decimal(s)));
    let memory = free.filter(|f| *f < QWEN_MEMORY - 1.0).map(|f| format!("Había poca memoria libre ({} GB) y eso lo hace más lento: cierra otros programas.", decimal(f)));
    [load, memory].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

fn need(layout: &Layout, venv: &str, script: &str, component: &str) -> R<(PathBuf, PathBuf)> {
    let python = layout.venv_python(venv);
    let script = layout.engine_script(script);
    match python {
        Some(p) if script.exists() => Ok((p, script)),
        _ => err(format!("Este motor necesita el componente «{component}». Instálalo en Configuración → Componentes.")),
    }
}

pub async fn local_generate(layout: &Layout, engine: &str, msg: &Value) -> R<Value> {
    let text = s(msg, "text").ok_or("Escribe un texto antes de generar audio.")?;
    let text = speakable(&text, &s(msg, "language").unwrap_or_else(|| "Spanish".into()));
    let output = output_file(&layout.outputs, &s(msg, "name").unwrap_or_else(|| engine.into()), ".wav");
    let (python, script, args) = match engine {
        "qwen" => {
            let (p, _) = need(layout, ".venv_qwen", "qwen_local_generate.py", "Qwen3 TTS y clonación")?;
            let sc = qwen_script(layout)?;
            // Voces predefinidas también con OpenVINO en CPU, sin PyTorch.
            let model = qwen_customvoice_model(layout);
            if !model.join("openvino_talker_model.xml").is_file() { return err(missing_qwen_model()); }
            let mut a = vec![path_str(&sc), "--text".into(), text, "--output".into(), path_str(&output), "--speaker".into(), s(msg, "voice").unwrap_or_else(|| "serena".into()), "--language".into(), s(msg, "language").unwrap_or_else(|| "Spanish".into()), "--model".into(), s(msg, "model").unwrap_or_else(|| "Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice".into()), "--backend".into(), "openvino-cpu".into(), "--ov-model-dir".into(), path_str(&model)];
            if let Some(i) = s(msg, "instruct") { a.extend(["--instruct".into(), i]); }
            (p, sc, a)
        }
        "melo" => {
            let (p, sc) = need(layout, ".venv_melo", "melo_local_generate.py", "MeloTTS y OpenVoice V2")?;
            let speed: f64 = s(msg, "speed").and_then(|v| v.parse().ok()).unwrap_or(1.0);
            let a = vec![path_str(&sc), "--text".into(), text, "--output".into(), path_str(&output), "--language".into(), s(msg, "language").unwrap_or_else(|| "Español".into()), "--speaker".into(), s(msg, "voice").unwrap_or_else(|| "ES".into()), "--speed".into(), format!("{}", speed.clamp(0.5, 2.0))];
            (p, sc, a)
        }
        _ => return err("Motor de voz no válido."),
    };
    let _ = script;
    let (note, stdout) = if engine == "qwen" { run_qwen(layout, &python, args, engine).await? } else { (String::new(), run_local(layout, &python, args, engine).await?) };
    if file_size(&output) == 0 { return err(format!("{engine} terminó sin generar audio.")); }
    let output = audio::adjust(layout, output, msg, &format!("{engine}_adjusted")).await?;
    let voice = s(msg, "voice").unwrap_or_else(|| if engine == "qwen" { "serena".into() } else { "ES".into() });
    Ok(json!({ "path": path_str(&output), "voice": voice, "engine": engine, "bytes": file_size(&output), "backend": backend_line(&stdout).unwrap_or_else(|| "PyTorch".into()), "note": note }))
}

/// Nombre del motor y dónde se ejecuta, para el panel «Última locución».
pub fn engine_info(engine: &str) -> (&'static str, &'static str) {
    match engine {
        "edge" => ("Edge TTS", "En línea · Microsoft Edge"),
        "azure" => ("Azure Speech", "En línea · Azure"),
        "matxa" => ("Matxa", "En línea · Gradio"),
        "qwen" => ("Qwen3 TTS", "OpenVINO · CPU"),
        "melo" => ("MeloTTS", "PyTorch"),
        "qwen3_base" => ("Qwen3 Base", "OpenVINO · CPU"),
        "openvoice" => ("OpenVoice V2", "PyTorch"),
        _ => ("Desconocido", "—"),
    }
}

/// Completa el resultado con el motor, la voz, dónde se ejecutó y el tiempo que ha tardado.
fn report(mut result: Value, engine: &str, voice: Option<String>, started: std::time::Instant) -> Value {
    let (label, backend) = engine_info(engine);
    result["engine_label"] = json!(label);
    if result["backend"].as_str().unwrap_or("").is_empty() { result["backend"] = json!(backend); }
    if result["voice"].as_str().unwrap_or("").is_empty() { result["voice"] = json!(voice.unwrap_or_default()); }
    result["elapsed_seconds"] = json!((started.elapsed().as_secs_f64() * 10.0).round() / 10.0);
    result
}

pub async fn generate(layout: &Layout, http: &reqwest::Client, msg: &Value) -> R<Value> {
    let started = std::time::Instant::now();
    let engine = s(msg, "engine").unwrap_or_else(|| "edge".into()).to_lowercase();
    let result = match engine.as_str() {
        "edge" => edge_generate(layout, msg).await,
        "azure" => azure_generate(layout, http, msg).await,
        "matxa" => matxa_generate(layout, http, msg).await,
        "qwen" => local_generate(layout, "qwen", msg).await,
        "melo" => local_generate(layout, "melo", msg).await,
        _ => err("Motor de voz no válido."),
    }?;
    Ok(report(result, &engine, s(msg, "voice"), started))
}

// ================= Perfiles de clonación =================
pub fn profiles_file(layout: &Layout) -> PathBuf { layout.voices.join("profiles.json") }
fn legacy_profiles_file(layout: &Layout) -> PathBuf { layout.engine_root.join("config").join("voice_profiles.json") }

pub fn read_profiles(layout: &Layout) -> serde_json::Map<String, Value> {
    for file in [profiles_file(layout), legacy_profiles_file(layout)] {
        if let Ok(text) = std::fs::read_to_string(&file) {
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) { return map; }
        }
    }
    serde_json::Map::new()
}
fn sample_path(layout: &Layout, value: &str) -> PathBuf {
    let p = PathBuf::from(value);
    if p.is_absolute() { return p; }
    let in_voices = layout.voices.join(&p);
    if in_voices.exists() { in_voices } else { layout.engine_root.join(p) }
}
pub fn list_profiles(layout: &Layout) -> Vec<Value> {
    let mut list: Vec<Value> = read_profiles(layout).into_iter().map(|(name, p)| {
        let sample = p.get("sample").or_else(|| p.get("reference_audio")).and_then(Value::as_str).unwrap_or("");
        json!({ "name": name, "language": p.get("language").and_then(Value::as_str).unwrap_or("es"), "sample": if sample.is_empty() { String::new() } else { path_str(&sample_path(layout, sample)) }, "reference_text": p.get("ref_text").or_else(|| p.get("reference_text")).and_then(Value::as_str).unwrap_or("") })
    }).collect();
    list.sort_by_key(|v| v["name"].as_str().unwrap_or("").to_lowercase());
    list
}
/// Copia de la muestra para Qwen3 Base con OpenVINO: mono, 24 kHz, PCM de 16 bits y de 3 a 12,5 s.
async fn qwen_reference(layout: &Layout, sample: &Path, name: &str) -> R<PathBuf> {
    let seconds = audio::duration(layout, sample).await;
    if !(3.0..=12.5).contains(&seconds) {
        return err(format!("Para clonar con Qwen3 Base (OpenVINO) usa un WAV de 3 a 12 segundos con la transcripción exacta de ese fragmento (este dura {seconds:.1} s)."));
    }
    let target = layout.voices.join("samples").join(format!("{}_Qwen_OpenVINO_12s.wav", safe_name(name, "voz")));
    let temporary = target.with_extension("tmp.wav");
    audio::ffmpeg_run(layout, vec!["-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(), "-i".into(), path_str(sample), "-ac".into(), "1".into(), "-ar".into(), "24000".into(), "-c:a".into(), "pcm_s16le".into(), path_str(&temporary)], 120, "preparar la muestra para OpenVINO").await?;
    std::fs::rename(&temporary, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

pub async fn save_profile(layout: &Layout, msg: &Value) -> R<Value> {
    let name = s(msg, "name").ok_or("Falta el nombre del perfil.")?;
    let sample = crate::util::existing_file(s(msg, "sample_path").as_deref())?;
    if !sample.extension().map(|e| e.eq_ignore_ascii_case("wav")).unwrap_or(false) { return err("La muestra de clonación debe ser un archivo WAV."); }
    let reference = s(msg, "reference_text").ok_or("Falta la transcripción exacta de la muestra WAV.")?;
    let language = s(msg, "language").unwrap_or_else(|| "es".into()).to_lowercase();
    let samples = layout.voices.join("samples");
    std::fs::create_dir_all(&samples).map_err(|e| e.to_string())?;
    let target = samples.join(format!("{}.wav", safe_name(&name, "voz")));
    if target != sample { std::fs::copy(&sample, &target).map_err(|e| e.to_string())?; }
    let relative = format!("samples/{}", target.file_name().unwrap().to_string_lossy());
    let mut entry = json!({ "sample": relative, "reference_audio": relative, "language": language, "ref_text": reference, "reference_text": reference, "updated_at": crate::util::timestamp() });
    // Qwen3 Base clona con OpenVINO en CPU y necesita su propia copia de la muestra. Si la muestra no
    // sirve (por ejemplo, es larga), el perfil se guarda igual para OpenVoice y se avisa.
    let warning = match qwen_reference(layout, &target, &name).await {
        Ok(qwen) => {
            let qwen = format!("samples/{}", qwen.file_name().unwrap().to_string_lossy());
            entry["engines"] = json!({ "qwen3_base": { "enabled": true, "model": "Qwen/Qwen3-TTS-12Hz-0.6B-Base", "sample": qwen, "ref_audio": qwen, "ref_text": reference, "backend": "openvino-cpu" } });
            None
        }
        Err(e) => Some(e),
    };
    let mut profiles = read_profiles(layout);
    profiles.insert(name.clone(), entry);
    std::fs::write(profiles_file(layout), serde_json::to_string_pretty(&Value::Object(profiles)).unwrap()).map_err(|e| e.to_string())?;
    Ok(json!({ "name": name, "sample": path_str(&target), "language": language, "reference_text": reference, "qwen_openvino": warning.is_none(), "warning": warning }))
}

pub async fn clone_generate(layout: &Layout, msg: &Value) -> R<Value> {
    let started = std::time::Instant::now();
    let profile_name = s(msg, "profile").ok_or("Selecciona un perfil de voz clonada.")?;
    let text = s(msg, "text").ok_or("Escribe el texto que quieres generar con la voz clonada.")?;
    let profiles = read_profiles(layout);
    let profile = profiles.get(&profile_name).ok_or("Selecciona un perfil de voz clonada.")?;
    let sample = sample_path(layout, profile.get("sample").or_else(|| profile.get("reference_audio")).and_then(Value::as_str).unwrap_or(""));
    if !sample.exists() { return err(format!("No existe la muestra del perfil: {}", sample.display())); }
    let reference = profile.get("ref_text").or_else(|| profile.get("reference_text")).and_then(Value::as_str).unwrap_or("").to_string();
    if reference.is_empty() { return err("El perfil no tiene transcripción de referencia."); }
    let language = profile.get("language").and_then(Value::as_str).unwrap_or("es").to_lowercase();
    let text = speakable(&text, &language);
    let engine = s(msg, "engine").unwrap_or_else(|| "qwen".into()).to_lowercase();
    let temp = output_file(&layout.outputs, "clone_source", ".wav");
    let mut note = String::new();
    let (engine_id, stdout) = if engine == "openvoice" || engine == "openvoice_v2" {
        let (python, script) = need(layout, ".venv_melo", "openvoice_local_generate.py", "MeloTTS y OpenVoice V2")?;
        let speed = (1.0 + audio::parse_percent(msg, "rate") / 100.0).clamp(0.5, 2.0);
        ("openvoice", run_local(layout, &python, vec![path_str(&script), "--text".into(), text, "--output".into(), path_str(&temp), "--language".into(), language, "--ref-audio".into(), path_str(&sample), "--checkpoints".into(), path_str(&layout.engine_root.join("runtime").join("openvoice").join("checkpoints_v2")), "--speed".into(), format!("{speed}")], "OpenVoice").await?)
    } else {
        // Qwen3 Base clona siempre con OpenVINO en CPU, nunca con PyTorch.
        let (python, _) = need(layout, ".venv_qwen", "qwen_local_generate.py", "Qwen3 TTS y clonación")?;
        let script = qwen_script(layout)?;
        let model = qwen_openvino_model(layout);
        if !model.join("openvino_talker_model.xml").is_file() { return err(missing_qwen_model()); }
        // La copia a 24 kHz del perfil; los perfiles antiguos usan la muestra original.
        let qwen = profile.get("engines").and_then(|e| e.get("qwen3_base"));
        let reference_audio = qwen.and_then(|q| q.get("ref_audio").or_else(|| q.get("sample"))).and_then(Value::as_str).map(|p| sample_path(layout, p)).filter(|p| p.exists()).unwrap_or_else(|| sample.clone());
        let seconds = audio::duration(layout, &reference_audio).await;
        if seconds > 0.0 && !(3.0..=12.5).contains(&seconds) {
            return err(format!("Qwen3 Base con OpenVINO necesita una muestra de 3 a 12 segundos y este perfil tiene {seconds:.1} s. Guarda el perfil con un fragmento más corto y su transcripción exacta."));
        }
        // Mono a 24 kHz, como lo espera OpenVINO (los perfiles antiguos guardan la muestra original).
        let prepared = output_file(&layout.outputs, "clone_reference", ".wav");
        audio::ffmpeg_run(layout, vec!["-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(), "-i".into(), path_str(&reference_audio), "-ac".into(), "1".into(), "-ar".into(), "24000".into(), "-c:a".into(), "pcm_s16le".into(), path_str(&prepared)], 120, "preparar la muestra").await?;
        // La voz ya analizada se guarda junto a la muestra; si la muestra cambia, el script la repite.
        let voice_cache = reference_audio.with_extension("npz");
        let reference_audio = prepared;
        let names = [("es", "Spanish"), ("en", "English"), ("fr", "French"), ("it", "Italian"), ("de", "German"), ("pt", "Portuguese"), ("zh", "Chinese"), ("ja", "Japanese"), ("ko", "Korean"), ("ru", "Russian")];
        let lang = names.iter().find(|(k, _)| *k == language).map(|(_, v)| *v).unwrap_or("Spanish");
        let (detail, stdout) = run_qwen(layout, &python, vec![path_str(&script), "--text".into(), text, "--output".into(), path_str(&temp), "--language".into(), lang.into(), "--model".into(), "Qwen/Qwen3-TTS-12Hz-0.6B-Base".into(), "--ref-audio".into(), path_str(&reference_audio), "--ref-text".into(), reference, "--backend".into(), "openvino-cpu".into(), "--ov-model-dir".into(), path_str(&model), "--voice-cache".into(), path_str(&voice_cache)], "Qwen3 Base").await?;
        note = detail;
        ("qwen3_base", stdout)
    };
    if !temp.exists() { return err("El motor de clonación no generó el WAV esperado."); }
    let rendered = audio::render(layout, &json!({ "input_path": path_str(&temp), "volume": audio::parse_percent(msg, "volume"), "effect": "none", "name": "clone_render" })).await?;
    let _ = std::fs::remove_file(&temp);
    for leftover in std::fs::read_dir(&layout.outputs).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("clone_reference")) { let _ = std::fs::remove_file(leftover.path()); }
    let result = json!({ "path": rendered["path"], "bytes": rendered["bytes"], "profile": profile_name, "engine": engine, "backend": backend_line(&stdout), "note": note });
    let result = report(result, engine_id, Some(profile_name.clone()), started);
    Ok(result)
}

// ================= Catálogo y estado =================
pub async fn catalog(layout: &Layout, http: &reqwest::Client, msg: &Value) -> Value {
    let requested = s(msg, "engine").unwrap_or_default().to_lowercase();
    let include_voices = msg.get("include_voices").and_then(Value::as_bool).unwrap_or(true);
    let ready = |id: &str| crate::inventory::engine_ready(layout, id);
    let (qwen, melo, azure) = (ready("qwen"), ready("melo"), ready("azure"));
    let mut edge = json!({ "id": "edge", "name": "Edge TTS", "available": true, "local": false, "requires_internet": true, "languages": [], "voices": [], "limits": { "max_characters": 100000 } });
    if include_voices && (requested.is_empty() || requested == "edge") {
        match edge_voices(http).await {
            Ok(voices) => {
                let mut locales: Vec<String> = voices.iter().filter_map(|v| v["locale"].as_str().map(str::to_string)).collect();
                locales.sort(); locales.dedup();
                edge["voices"] = json!(voices);
                edge["languages"] = json!(locales);
            }
            Err(e) => edge["catalog_error"] = json!(e),
        }
    }
    let profiles: Vec<Value> = list_profiles(layout).iter().map(|p| p["name"].clone()).collect();
    let mut engines = vec![
        edge,
        json!({ "id": "azure", "name": "Azure Speech", "available": azure, "local": false, "requires_internet": true, "languages": ["es-ES"], "voices": [std::env::var("AZURE_SPEECH_VOICE").unwrap_or_else(|_| "es-ES-ElviraNeural".into())], "limits": { "credentials_required": true } }),
        json!({ "id": "qwen", "name": "Qwen TTS", "available": qwen, "local": true, "requires_internet": false, "languages": QWEN_LANGUAGES, "voices": QWEN_SPEAKERS, "models": ["Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice", "Qwen/Qwen3-TTS-12Hz-0.6B-Base"], "component": "qwen" }),
        json!({ "id": "melo", "name": "MeloTTS", "available": melo, "local": true, "requires_internet": false, "languages": MELO_LANGUAGES, "voices": ["ES", "EN", "FR", "ZH", "JP", "KR"], "limits": { "model_speed_min": 0.5, "model_speed_max": 2.0 }, "component": "melo" }),
        json!({ "id": "matxa", "name": "Matxa alVoCat CA", "available": true, "local": false, "requires_internet": true, "languages": ["Català"], "accents": MATXA.iter().map(|(a, v)| (a.to_string(), json!(v))).collect::<serde_json::Map<_, _>>(), "voices": ["elia", "emma", "gina", "grau", "lluc", "olga", "pere", "quim"], "limits": { "max_characters": 500 } }),
        json!({ "id": "clone", "name": "Clonador de voz", "available": ready("clone"), "local": true, "requires_internet": false, "engines": ["qwen", "openvoice"], "profiles": profiles }),
    ];
    if !requested.is_empty() { engines.retain(|e| e["id"] == requested.as_str()); }
    let mut output_profiles: Vec<&str> = audio::PROFILES.to_vec();
    output_profiles.extend(["universal_pack", "asterisk_pack"]);
    json!({ "engines": engines, "output_profiles": output_profiles, "adjustments": { "rate": [-50, 50], "pitch_hz": [-100, 100], "volume": [-50, 50] } })
}

pub fn status(layout: &Layout) -> Value {
    let ffmpeg = layout.ffmpeg();
    json!({
        "ready": ffmpeg.is_some(),
        "ffmpeg": ffmpeg.map(|p| path_str(&p)),
        "engine_root": path_str(&layout.engine_root),
        "output_root": path_str(&layout.outputs),
        "engines": [
            { "id": "edge", "name": "Edge TTS", "state": "ready" },
            { "id": "azure", "name": "Azure Speech", "state": "ready" },
            { "id": "matxa", "name": "Matxa alVoCat CA", "state": "ready" },
            { "id": "qwen", "name": "Qwen TTS", "state": if layout.venv_python(".venv_qwen").is_some() { "available" } else { "component" } },
            { "id": "melo", "name": "MeloTTS", "state": if layout.venv_python(".venv_melo").is_some() { "available" } else { "component" } },
        ],
        "time": now_ms() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cola_de_gradio() {
        let ok = "data: {\"msg\":\"estimation\"}\n\ndata: {\"msg\":\"process_completed\",\"success\":true,\"output\":{\"data\":[{\"path\":\"/tmp/a.wav\"}]}}\n\n";
        assert_eq!(queue_result(ok).unwrap()[0]["path"], "/tmp/a.wav");
        let fallo = "data: {\"msg\":\"process_completed\",\"success\":false,\"output\":{\"error\":null}}\n\n";
        assert_eq!(queue_result(fallo).unwrap_err(), "Matxa devolvió un error: sin detalle");
        assert!(queue_result("data: {\"msg\":\"estimation\"}\n\n").is_err());
    }
    #[test]
    fn voz_y_textos() {
        assert_eq!(edge_voice_name("es-ES-ElviraNeural"), "Microsoft Server Speech Text to Speech Voice (es-ES, ElviraNeural)");
        assert_eq!(xml_escape("a<b & 'c'"), "a&lt;b &amp; &apos;c&apos;");
        let chunks = split_text(&"palabra ".repeat(1000), 3000);
        assert!(chunks.len() == 3 && chunks.iter().all(|c| c.len() <= 3000));
        assert_eq!(signed(&json!({ "rate": 5 }), "rate", "%"), "+5%");
        assert_eq!(signed(&json!({ "pitch": "-3Hz" }), "pitch", "Hz"), "-3Hz");
    }
}

#[cfg(test)]
mod backend_tests {
    use super::*;
    #[test]
    fn vs_voxi_se_lee_uve_ese_voxi() {
        assert_eq!(speakable("Bienvenido a VS Voxi, soy Voxi. vs-voxi", "es-ES-ElviraNeural"), "Bienvenido a Uve Ese Voxi, soy Voxi. Uve Ese Voxi");
        assert_eq!(speakable("VSVoxi", "Español"), "Uve Ese Voxi");
        assert_eq!(speakable("VS Voxi, de LQTAC Solutions", "Spanish"), "Uve Ese Voxi, de L Q TAC Solutions");
        assert_eq!(speakable("Welcome to VS Voxi", "en-US-AriaNeural"), "Welcome to VS Voxi");
    }
    #[test]
    fn linea_de_ejecucion_y_errores_de_python() {
        assert_eq!(backend_line("cargando\nLQTAC_BACKEND=OpenVINO · CPU\nOK OpenVINO CPU x.wav\n").as_deref(), Some("OpenVINO · CPU"));
        assert_eq!(backend_line("OK x.wav"), None);
        let trace = "Traceback (most recent call last):\n  File \"x.py\", line 3\nRuntimeError: Falta el modelo Qwen3 Base exportado a OpenVINO en C:/m\n";
        assert_eq!(python_error(trace), "Falta el modelo Qwen3 Base exportado a OpenVINO en C:/m");
        assert_eq!(python_error("algo raro"), "algo raro");
        assert_eq!(qwen_note("LQTAC_LOAD_SECONDS=41.27\nOK", Some(12.0)), "Cargar el motor: 41,3 s.");
        assert!(qwen_note("OK", Some(2.14)).starts_with("Había poca memoria libre (2,1 GB)"));
        assert_eq!(engine_info("qwen3_base"), ("Qwen3 Base", "OpenVINO · CPU"));
    }
}
