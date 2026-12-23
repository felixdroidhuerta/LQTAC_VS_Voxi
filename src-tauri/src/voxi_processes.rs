//! Procesos de Voxi: varios pasos seguidos con un nombre («cuña de radio»), en los que cada paso trabaja con el audio del
//! anterior. Los ejecuta el programa en orden, no el modelo. Se guardan en data/voxi/processes.json y se crean en la
//! ventana «Procesos» o escribiéndolos en el chat; en ese caso la persona repasa los pasos antes de guardar.
use crate::audio;
use crate::engine::Engine;
use crate::inventory;
use crate::tts::{MATXA, MELO_LANGUAGES, QWEN_SPEAKERS};
use crate::util::{err, R};
use crate::voxi::{Emit, Voxi};
use crate::voxi_args::{self, has, mentions, plain};
use crate::voxi_files;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const MAX_STEPS: usize = 12;
const MAX_PROCESSES: usize = 50;
const KINDS: [(&str, &str); 11] = [("audio", "Usar un audio"), ("generate", "Generar voz"), ("effect", "Poner efecto"), ("volume", "Cambiar volumen"), ("trim_start", "Quitar del principio"), ("trim_end", "Quitar del final"), ("cut", "Quitar un tramo"), ("convert", "Convertir formato"), ("transcribe", "Transcribir"), ("profile", "Crear perfil de voz (Qwen3)"), ("adapt", "Convertir perfil a Qwen3")];
/// Idioma en que se habla en la muestra de un perfil.
const LANGUAGES: [(&str, &str); 5] = [("es", "Español"), ("en", "Inglés"), ("fr", "Francés"), ("it", "Italiano"), ("de", "Alemán")];
const EFFECTS: [(&str, &str); 5] = [("radio", "Radio / teléfono"), ("echo", "Eco"), ("robot", "Robot"), ("bitcrusher", "Bitcrusher"), ("warm", "Voz cálida")];
const FORMATS: [(&str, &str); 14] = [("mp3", "MP3"), ("mp3_48k", "MP3 48 kHz"), ("mp3_mono_96", "MP3 mono 96 kbps"), ("mp3_8k", "MP3 8 kHz"), ("wav", "WAV"), ("wav_24k", "WAV 24 kHz mono"), ("wav_16k", "WAV 16 kHz mono"), ("wav_8k", "WAV 8 kHz mono"), ("ulaw_8k", "ULAW 8 kHz"), ("alaw_8k", "ALAW 8 kHz"), ("sln_8k", "SLN 8 kHz"), ("sln16", "SLN 16 kHz"), ("asterisk_pack", "Paquete Asterisk"), ("universal_pack", "MP3 y WAV")];

pub struct Processes { file: PathBuf, list: Mutex<Vec<Value>> }

fn named<'a>(table: &[(&'a str, &'a str)], id: &str) -> Option<&'a str> { table.iter().find(|(k, _)| *k == id).map(|(_, v)| *v) }
fn amount(step: &Value) -> f64 { step["value"].as_f64().or_else(|| step["value"].as_str().and_then(|s| s.trim().replace(',', ".").parse().ok())).unwrap_or(0.0) }
fn span(step: &Value) -> Option<[f64; 2]> { let (a, b) = step["value"].as_str()?.split_once('-')?; let n = |t: &str| t.trim().replace(',', ".").parse::<f64>().ok(); let (a, b) = (n(a)?, n(b)?); (a >= 0.0 && b > a).then_some([a, b]) }
fn voice_label(value: &str) -> String {
    let (engine, voice) = value.split_once('|').unwrap_or(("edge", value));
    let short = if engine == "edge" { voice.rsplit('-').next().unwrap_or(voice).trim_end_matches("Neural").to_string() } else { voice.to_string() };
    if engine == "clone" { format!("la voz clonada «{short}»") } else { format!("{short} ({})", inventory::engine_name(engine)) }
}
/// El paso contado con palabras.
pub fn label(step: &Value) -> String {
    let text = step["value"].as_str().unwrap_or("");
    match step["kind"].as_str().unwrap_or("") {
        "audio" => if text.is_empty() { "Usar el audio que adjuntes".into() } else { format!("Usar «{}»", voxi_files::file_name(text)) },
        "profile" => if text.is_empty() { "Crear un perfil de voz para Qwen3".into() } else { format!("Crear el perfil de voz «{text}» para Qwen3") },
        "generate" => { let rate = step["rate"].as_f64().filter(|r| *r != 0.0).map(|r| format!(", velocidad {r:+} %")).unwrap_or_default(); format!("Generar con {}{rate}", voice_label(text)) }
        "effect" => format!("Poner efecto {}", named(&EFFECTS, text).unwrap_or(text)),
        "volume" => format!("Volumen {:+} %", amount(step)),
        "trim_start" => format!("Quitar los primeros {} s", amount(step)),
        "trim_end" => format!("Quitar los últimos {} s", amount(step)),
        "cut" => span(step).map(|[a, b]| format!("Quitar de {a} a {b} s")).unwrap_or_default(),
        "convert" => format!("Convertir a {}", named(&FORMATS, text).unwrap_or(text)),
        "transcribe" => "Transcribir".into(),
        "adapt" => if text.is_empty() { "Convertir a Qwen3 el perfil que digas".into() } else { format!("Convertir a Qwen3 el perfil «{text}»") },
        _ => String::new(),
    }
}
fn is(step: &Value, kind: &str) -> bool { step["kind"] == kind }
fn steps(process: &Value) -> Vec<Value> { process["steps"].as_array().cloned().unwrap_or_default() }
/// Hay que decir el texto al pedirlo.
pub fn needs_text(process: &Value) -> bool { steps(process).iter().any(|s| is(s, "generate") && s["text"].as_str().unwrap_or("").trim().is_empty()) }
pub fn needs_profile(process: &Value) -> bool { steps(process).iter().any(|s| is(s, "adapt") && s["value"].as_str().unwrap_or("").is_empty()) }
fn asks_audio(step: &Value) -> bool { is(step, "audio") && step["value"].as_str().unwrap_or("").is_empty() }
/// Un paso pide el audio al lanzarlo, o el primero que toca un audio ni lo genera ni lo trae: hace falta uno.
pub fn needs_audio(process: &Value) -> bool {
    let steps = steps(process);
    steps.iter().any(asks_audio) || steps.iter().find(|s| !is(s, "adapt")).is_some_and(|s| !is(s, "generate") && !is(s, "audio"))
}
/// Nombre que se propone para el perfil que crea el proceso, si no lo lleva ya puesto: el que se ha dicho o el del
/// archivo del que sale. None si no hay que preguntarlo.
pub fn profile_name(engine: &Engine, process: &Value, input: Option<&str>, said: &str) -> Option<String> {
    let steps = steps(process);
    let at = steps.iter().position(|s| is(s, "profile") && s["value"].as_str().unwrap_or("").is_empty())?;
    if !said.is_empty() { return Some(voxi_files::free_name(&said.chars().take(40).collect::<String>(), &profile_names(engine))); }
    let source = steps[..at].iter().rev().find(|s| is(s, "audio") || is(s, "generate"));
    let base = match source {
        Some(s) if is(s, "generate") => process["name"].as_str(),
        Some(s) if !asks_audio(s) => s["value"].as_str(),
        _ => input,
    };
    Some(voxi_files::name_from_file(base.unwrap_or(""), &profile_names(engine)))
}
fn profile_names(engine: &Engine) -> Vec<String> { crate::tts::list_profiles(&engine.layout).iter().filter_map(|p| p["name"].as_str().map(str::to_string)).collect() }

fn checked(process: &Value) -> R<Value> {
    let name = process["name"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    if !(3..=40).contains(&name.chars().count()) || plain(&name).is_empty() { return err("Pon un nombre de 3 a 40 letras."); }
    if key_words(&name).is_empty() { return err("Ese nombre es demasiado corriente; añade alguna palabra propia."); }
    let given = steps(process);
    if given.is_empty() { return err("Añade al menos un paso."); }
    if given.len() > MAX_STEPS { return err(format!("Un proceso puede tener {MAX_STEPS} pasos como máximo.")); }
    let mut clean = Vec::new();
    for (i, step) in given.iter().enumerate() {
        let text = step["value"].as_str().unwrap_or("").trim().to_string();
        let kind = step["kind"].as_str().unwrap_or("");
        let bad = |why: &str| err(format!("Paso {}: {why}", i + 1));
        let value = match kind {
            "generate" if text.contains('|') => json!(text),
            "generate" => return bad("elige una voz."),
            "effect" if named(&EFFECTS, &text).is_some() => json!(text),
            "convert" if named(&FORMATS, &text).is_some() => json!(text),
            "volume" if amount(step) != 0.0 => json!(amount(step).clamp(-90.0, 100.0)),
            "volume" => return bad("indica cuánto cambia el volumen."),
            "trim_start" | "trim_end" if amount(step) > 0.0 => json!(amount(step)),
            "trim_start" | "trim_end" => return bad("indica cuántos segundos."),
            "cut" if span(step).is_some() => json!(text),
            "cut" => return bad("escribe el tramo así: 1-2,5."),
            "transcribe" => Value::Null,
            "adapt" | "audio" => json!(text),
            "profile" => json!(text.chars().take(40).collect::<String>()),
            _ => return bad("no se reconoce."),
        };
        let mut out = json!({ "kind": kind, "value": value });
        if kind == "generate" {
            out["text"] = json!(step["text"].as_str().unwrap_or("").trim().chars().take(5000).collect::<String>());
            out["rate"] = json!(step["rate"].as_f64().or_else(|| step["rate"].as_str().and_then(|s| s.parse().ok())).unwrap_or(0.0).clamp(-50.0, 50.0));
        }
        if kind == "profile" { out["language"] = json!(step["language"].as_str().filter(|l| named(&LANGUAGES, l).is_some()).unwrap_or("es")); }
        clean.push(out);
    }
    Ok(json!({ "id": process["id"].as_str().filter(|i| !i.is_empty()).map(str::to_string).unwrap_or_else(|| uuid::Uuid::new_v4().to_string()), "name": name, "ask": process["ask"] != false, "steps": clean }))
}

/// Palabras que acompañan al nombre al pedirlo y no lo distinguen de otra cosa.
const EXTRA: [&str; 38] = ["haz", "hazme", "ejecuta", "lanza", "aplica", "aplicale", "usa", "pon", "ponme", "proceso", "quiero", "necesito", "genera", "generame", "crea", "creame", "el", "la", "un", "una", "lo", "mi", "me", "a", "al", "con", "de", "del", "este", "ese", "audio", "activo", "voxi", "por", "favor", "porfa", "ahora", "otra"];
fn key_words(text: &str) -> Vec<String> { plain(text).split(' ').filter(|w| !w.is_empty() && !EXTRA.contains(w)).map(str::to_string).collect() }

impl Processes {
    pub fn new(dir: &Path) -> Processes {
        let file = dir.join("processes.json");
        let list = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Vec<Value>>(&t).ok()).unwrap_or_default().iter().filter_map(|p| checked(p).ok()).collect();
        Processes { file, list: Mutex::new(list) }
    }
    fn store(&self, list: &[Value]) -> R<()> {
        if let Some(dir) = self.file.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
        let temporary = self.file.with_extension("tmp");
        std::fs::write(&temporary, serde_json::to_string_pretty(list).unwrap()).map_err(|e| e.to_string())?;
        std::fs::rename(&temporary, &self.file).map_err(|e| format!("No se pudo guardar el proceso: {e}"))
    }
    pub fn all(&self) -> Vec<Value> { self.list.lock().unwrap().clone() }
    pub fn get(&self, id: &str) -> Option<Value> { self.list.lock().unwrap().iter().find(|p| p["id"] == id).cloned() }
    pub fn save(&self, process: &Value) -> R<()> {
        let process = checked(process)?;
        let mut list = self.list.lock().unwrap();
        let mut next = list.clone();
        let same = |p: &Value| key_words(p["name"].as_str().unwrap_or("")) == key_words(process["name"].as_str().unwrap());
        if next.iter().any(|p| p["id"] != process["id"] && same(p)) { return err("Ya tienes un proceso con ese nombre."); }
        match next.iter_mut().find(|p| p["id"] == process["id"]) { Some(p) => *p = process, None => next.push(process) }
        if next.len() > MAX_PROCESSES { return err(format!("Puedes guardar {MAX_PROCESSES} procesos como máximo.")); }
        self.store(&next)?;
        *list = next;
        Ok(())
    }
    pub fn delete(&self, id: &str) -> R<()> { let mut list = self.list.lock().unwrap(); let next: Vec<Value> = list.iter().filter(|p| p["id"] != id).cloned().collect(); self.store(&next)?; *list = next; Ok(()) }

    /// Proceso que pide la frase, con el perfil que nombre si le hace falta. Tiene que ser solo el nombre (y palabras
    /// de relleno): «ponle efecto radio» no lanza un proceso llamado «radio nocturna».
    pub fn requested(&self, said: &str, profiles: &[String]) -> Option<(Value, Option<String>)> {
        if said.contains('?') { return None; }
        let request = said.split([':', '«', '"', '“', '\n']).next().unwrap_or("");
        let words = key_words(request);
        self.all().into_iter().filter_map(|p| {
            let name = key_words(p["name"].as_str().unwrap_or(""));
            let at = words.windows(name.len()).position(|w| w == name.as_slice())?;
            let rest: Vec<String> = words[..at].iter().chain(&words[at + name.len()..]).cloned().collect();
            if rest.is_empty() { return Some((name.len(), p, None)); }
            let profile = profiles.iter().find(|x| key_words(x) == rest).cloned()?;
            needs_profile(&p).then_some((name.len(), p, Some(profile)))
        }).max_by_key(|(size, _, _)| *size).map(|(_, p, profile)| (p, profile))
    }
}

/// Todo lo que necesita la ventana «Procesos».
pub async fn view(engine: &Engine) -> Value {
    let pairs = |t: &[(&str, &str)]| t.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>();
    let profiles = profile_names(engine);
    let ready = |id: &str| inventory::engine_ready(&engine.layout, id);
    let mut voices: Vec<String> = engine.voxi.edge_voices(&engine.http).await.into_iter().filter(|v| ["es-", "ca-", "en-"].iter().any(|l| v.starts_with(l))).map(|v| format!("edge|{v}")).collect();
    voices.sort_by_key(|v| (!v.contains("es-ES"), !v.contains("|es-"), v.clone()));
    let mut all: Vec<String> = if ready("clone") { profiles.iter().map(|p| format!("clone|{p}")).collect() } else { Vec::new() };
    all.append(&mut voices);
    if ready("qwen") { all.extend(QWEN_SPEAKERS.iter().map(|v| format!("qwen|{v}"))); }
    if ready("melo") { all.extend(["ES", "EN", "FR", "ZH", "JP", "KR"].iter().map(|v| format!("melo|{v}"))); }
    all.extend(MATXA.iter().flat_map(|(_, v)| v.iter()).map(|v| format!("matxa|{v}")));
    let voices: Vec<Value> = all.iter().map(|v| { let code = v.split_once("edge|").map(|(_, c)| format!(" · {}", c.rsplit_once('-').map_or(c, |x| x.0))).unwrap_or_default(); json!([v, format!("{}{code}", voice_label(v).replace("la voz clonada ", "Voz clonada "))]) }).collect();
    let list: Vec<Value> = engine.voxi.processes.all().into_iter().map(|mut p| { p["labels"] = json!(steps(&p).iter().map(label).collect::<Vec<_>>()); p["needs_text"] = json!(needs_text(&p)); p["needs_profile"] = json!(needs_profile(&p)); p["needs_audio"] = json!(needs_audio(&p)); p["asks_audio"] = json!(steps(&p).iter().any(asks_audio)); p }).collect();
    json!({ "list": list, "options": { "kinds": pairs(&KINDS), "effects": pairs(&EFFECTS), "formats": pairs(&FORMATS), "voices": voices, "languages": pairs(&LANGUAGES), "profiles": profiles, "max": MAX_STEPS } })
}

/// Argumentos de voz completos y comprobados (motor instalado, perfil existente).
async fn voice_args(engine: &Engine, step: &Value) -> R<Value> {
    let value = step["value"].as_str().unwrap_or("");
    let (id, voice) = value.split_once('|').unwrap_or(("edge", value));
    let mut a = json!({ "engine": id, "voice": voice });
    if id == "clone" { a = json!({ "engine": "clone", "profile": voice }); }
    if id == "melo" { a["language"] = json!(MELO_LANGUAGES[["ES", "EN", "FR", "ZH", "JP", "KR"].iter().position(|v| *v == voice).unwrap_or(0)]); }
    let spoken = if id == "clone" { format!("perfil {voice}") } else { format!("{id} {}", voice.rsplit('-').next().unwrap_or(voice).trim_end_matches("Neural")) };
    voxi_args::voice(engine, &mut a, &plain(&spoken)).await?;
    if id != "clone" && a["engine"] != id { return err(inventory::why_not(id)); }
    if step["rate"].as_f64().unwrap_or(0.0) != 0.0 { a["rate"] = step["rate"].clone(); }
    Ok(a)
}

/// Ejecuta los pasos en orden. Antes de empezar comprueba que no falte nada, para no quedarse a medias.
pub async fn run(engine: &Arc<Engine>, args: &Value, emit: &Emit) -> R<Value> {
    let layout = &engine.layout;
    let process = engine.voxi.processes.get(args["process"].as_str().unwrap_or("")).ok_or("Ese proceso ya no existe.")?;
    let steps = steps(&process);
    let given = args["input_path"].as_str().map(str::to_string).filter(|p| Path::new(p).is_file());
    let mut audio = given.clone();
    if needs_audio(&process) && audio.is_none() { return err("Este proceso necesita un audio. Adjúntalo en el chat con 📎 o ábrelo en el Editor de audio."); }
    let mut voices = Vec::new();
    for step in &steps {
        voices.push(if is(step, "generate") { voice_args(engine, step).await? } else { Value::Null });
        if let Some(path) = step["value"].as_str().filter(|p| is(step, "audio") && !p.is_empty() && !Path::new(p).is_file()) { return err(format!("No encuentro el audio «{}» que usa este proceso. Elige otro en «Procesos» → «Editar».", voxi_files::file_name(path))); }
        if ["transcribe", "adapt", "profile"].iter().any(|k| is(step, k)) {
            let state = crate::stt::status(layout);
            if state["whispercpp"]["ready"] != true && state["faster_whisper"]["ready"] != true { return err("Este proceso necesita la transcripción, y no está instalada; se instala en Configuración → Componentes opcionales."); }
        }
    }
    let last_audio = steps.iter().rposition(|s| !["transcribe", "adapt", "profile", "audio"].iter().any(|k| is(s, k)));
    // De un MP3 saldría un perfil peor.
    let final_format = if last_audio.is_some_and(|at| steps[at..].iter().any(|s| is(s, "profile"))) { "wav" } else { "mp3" };
    let (mut notes, mut generation) = (Vec::new(), Value::Null);
    for (i, step) in steps.iter().enumerate() {
        let (id, title) = (format!("process_{i}"), format!("{}/{} · {}", i + 1, steps.len(), label(step)));
        emit(json!({ "type": "tool-start", "name": id, "title": title }));
        let input = audio.clone().unwrap_or_default();
        let result = async {
            let kind = step["kind"].as_str().unwrap_or("");
            let render = |extra: Value| { let mut a = json!({ "input_path": input, "effect": "none", "name": "proceso", "profile": "wav" }); for (k, v) in extra.as_object().unwrap() { a[k] = v.clone(); } a };
            // Los pasos intermedios van en WAV para no perder calidad; el último queda en MP3 salvo que se convierta.
            let render = |extra: Value| { let mut a = render(extra); if Some(i) == last_audio { a["profile"] = json!(final_format); } a };
            match kind {
                "audio" => { let path = step["value"].as_str().filter(|p| !p.is_empty()).map(str::to_string).or(given.clone()).ok_or("falta el audio")?; Ok(json!({ "path": path })) }
                "profile" => {
                    let name = match step["value"].as_str().filter(|n| !n.is_empty()).or(args["name"].as_str()) {
                        Some(name) => voxi_files::free_name(name, &profile_names(engine)),
                        None => profile_name(engine, &process, given.as_deref(), "").unwrap_or_default(),
                    };
                    crate::qwen_profile::from_audio(engine, &json!({ "input_path": input, "name": name, "language": step["language"] })).await
                }
                "generate" => {
                    let mut a = voices[i].clone();
                    a["text"] = json!(step["text"].as_str().filter(|t| !t.is_empty()).or(args["text"].as_str()).unwrap_or(""));
                    a["name"] = json!(crate::util::safe_name(process["name"].as_str().unwrap_or("proceso"), "proceso"));
                    crate::tools::generate(engine, &a, "narration").await
                }
                "adapt" => crate::qwen_profile::create(engine, &json!({ "profile": step["value"].as_str().filter(|v| !v.is_empty()).or(args["profile"].as_str()).unwrap_or("") })).await,
                "transcribe" => { let ready = crate::stt::status(layout)["whispercpp"]["ready"] == true; crate::stt::transcribe(layout, &json!({ "input_path": input, "engine": if ready { "whispercpp" } else { "fasterwhisper" }, "language": "auto" })).await }
                "convert" => audio::convert(layout, &json!({ "input_path": input, "profile": step["value"] })).await,
                "effect" => audio::render(layout, &render(json!({ "effect": step["value"] }))).await,
                "volume" => audio::render(layout, &render(json!({ "volume": step["value"] }))).await,
                _ => {
                    let duration = audio::duration(layout, Path::new(&input)).await;
                    let [from, to] = match kind { "trim_start" => [0.0, amount(step)], "trim_end" => [(duration - amount(step)).max(0.0), duration], _ => span(step).unwrap_or_default() };
                    if from >= duration || to - from >= duration - 0.05 { return err(format!("el audio dura {duration:.1} segundos y no quedaría nada")); }
                    audio::render(layout, &render(json!({ "cuts": [[from, to]], "duration": duration }))).await
                }
            }
        }.await;
        match result {
            Ok(value) => {
                if is(step, "transcribe") { notes.push(format!("Transcripción: «{}»", value["text"].as_str().unwrap_or("").trim())); }
                else if is(step, "adapt") || is(step, "profile") { notes.push(crate::qwen_profile::report(&value)); }
                else {
                    audio = Some(Voxi::audio_of(&value).ok_or_else(|| format!("El paso {} no ha dejado ningún audio.", i + 1))?);
                    if value["generation"].is_object() { generation = value["generation"].clone(); }
                }
                let shown = if Some(i) == last_audio { audio.clone() } else { None };
                emit(json!({ "type": "tool-end", "name": id, "title": title, "ok": true, "profiles": is(step, "adapt") || is(step, "profile"), "audio": shown.map(|p| json!({ "path": p })), "generation": if is(step, "generate") { generation.clone() } else { Value::Null } }));
            }
            Err(e) => { emit(json!({ "type": "tool-end", "name": id, "title": title, "ok": false, "error": e })); return err(format!("«{}» se ha parado en el paso {} ({}): {e}", process["name"].as_str().unwrap_or(""), i + 1, label(step))); }
        }
    }
    Ok(json!({ "name": process["name"], "path": audio, "steps": steps.len(), "notes": notes }))
}
pub fn report(result: &Value) -> String {
    let notes: Vec<&str> = result["notes"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    format!("«{}» terminado: {} {}.{}{}", result["name"].as_str().unwrap_or(""), result["steps"], if result["steps"] == 1 { "paso hecho" } else { "pasos hechos" }, if notes.is_empty() { "" } else { "\n" }, notes.join("\n"))
}
pub fn summary(process: &Value, args: &Value) -> String {
    let list: Vec<String> = steps(process).iter().enumerate().map(|(i, s)| format!("{}. {}", i + 1, label(s))).collect();
    let text = args["text"].as_str().filter(|t| !t.is_empty()).map(|t| format!(" · Texto: «{}»", t.chars().take(120).collect::<String>())).unwrap_or_default();
    let audio = args["input_path"].as_str().filter(|_| needs_audio(process)).map(|p| format!(" · Audio: {}", voxi_files::file_name(p))).unwrap_or_default();
    format!("Ejecutar «{}» — {}{text}{audio}", process["name"].as_str().unwrap_or(""), list.join(" "))
}

/// «Cuando te diga cuña de radio: genera con Álvaro, ponle efecto radio y pásalo a MP3» → nombre y texto de los pasos.
/// El segundo valor dice si ha nombrado un proceso expresamente.
fn taught(said: &str) -> Option<(String, String, bool)> {
    let re = regex::Regex::new(r#"(?is)^\s*(?:voxi[, ]+)?(?:(cuando (?:yo )?(?:te )?(?:diga|digo|pida|pido)|si te (?:digo|pido))|(?:crea|creame|créame|guarda|aprende|añade|nuevo|haz)?\s*(?:un |el )?(?:nuevo )?proceso(?: nuevo)?(?: llamado| que se llame| de nombre)?)\s+[«"“']?([^:»"”\n]{3,60}?)[»"”']?\s*[:,\n]\s*(.+)$"#).unwrap();
    let c = re.captures(said)?;
    Some((c[2].trim().to_string(), c[3].to_string(), c.get(1).is_none()))
}

/// Borrador del proceso que describe la frase y los trozos que no se han entendido. None si no describe un proceso.
pub async fn draft(engine: &Engine, said: &str) -> Option<(Value, Vec<String>)> {
    if plain(said).split(' ').count() < 7 && ["crea un proceso", "crear un proceso", "nuevo proceso", "crea proceso", "crear proceso", "abre los procesos", "abre procesos", "quiero crear un proceso"].iter().any(|w| plain(said).ends_with(w)) { return Some((json!({ "name": "", "steps": [] }), Vec::new())); }
    let (name, body, explicit) = taught(said)?;
    // Los números con coma y «entre 1 y 2» no separan pasos.
    let body = regex::Regex::new(r"(\d),(\d)").unwrap().replace_all(&body, "$1.$2").to_string();
    let body = regex::Regex::new(r"(\d)\s+y\s+(\d)").unwrap().replace_all(&body, "$1 al $2").to_string();
    let parts: Vec<String> = regex::Regex::new(r"(?i)\s*(?:[,;\n]|\.(?:\s|$)|\d+[.)]\s|\b(?:y|e|luego|después|despues|entonces|finalmente|por último|por ultimo)\b)\s*").unwrap().split(&body).map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    let (mut steps, mut unknown): (Vec<Value>, Vec<String>) = (Vec::new(), Vec::new());
    for part in parts {
        let text = plain(&part);
        let mut found = Vec::new();
        if voxi_files::asks_for_profile(&part) {
            found.push(json!({ "kind": "profile", "value": voxi_files::profile_name(&part).unwrap_or_default(), "language": voxi_files::language(&text) }));
        } else if mentions(&text, "audio") && has(&text, &["adjunt", "abre", "abrir", "carg"]) || regex::Regex::new(r"^(?:usa|usar|toma|coge|con) (?:el|un|este|mi) (?:audio|archivo)\b").unwrap().is_match(&text) {
            found.push(json!({ "kind": "audio", "value": "" }));
        } else if (has(&text, &["convert", "conviert", "pas", "adapt"]) && mentions(&text.replace("qwen3", "qwen"), "qwen")) && !has(&text, &["gener"]) {
            let profile = crate::tts::list_profiles(&engine.layout).iter().filter_map(|p| p["name"].as_str().map(str::to_string)).find(|p| mentions(&text, &plain(p)));
            found.push(json!({ "kind": "adapt", "value": profile.unwrap_or_default() }));
        } else if has(&text, &["transcri"]) || mentions(&text, "a texto") { found.push(json!({ "kind": "transcribe", "value": null })); }
        else if has(&text, &["gener", "locut", "narr", "lee", "clon"]) || mentions(&text, "di") || mentions(&text, "con la voz de") {
            let mut a = json!({});
            match voxi_args::voice(engine, &mut a, &text).await {
                Ok(()) => {
                    voxi_args::adjustments(&mut a, &text, &part);
                    let voice = if a["engine"] == "clone" { &a["profile"] } else { &a["voice"] };
                    found.push(json!({ "kind": "generate", "value": format!("{}|{}", a["engine"].as_str().unwrap_or("edge"), voice.as_str().unwrap_or("")), "text": "", "rate": a["rate"].as_f64().unwrap_or(0.0) }));
                    if let Some(f) = voxi_args::format("", &part) { found.push(json!({ "kind": "convert", "value": f })); }
                }
                Err(e) => unknown.push(format!("{part} ({e})")),
            }
            if found.is_empty() { continue; }
        } else if let Some([a, b]) = voxi_args::spoken_cut(&part, 1e6).filter(|_| has(&text, &["quit", "cort", "recort", "elimin", "borr"])) {
            found.push(if a == 0.0 { json!({ "kind": "trim_start", "value": b }) } else if b == 1e6 { json!({ "kind": "trim_end", "value": ((1e6 - a) * 100.0).round() / 100.0 }) } else { json!({ "kind": "cut", "value": format!("{a}-{b}") }) });
        } else if mentions(&text, "volumen") {
            let n = voxi_args::percent(&part).unwrap_or(20.0);
            found.push(json!({ "kind": "volume", "value": if has(&text, &["baj", "reduc", "menos"]) { -n } else { n } }));
        } else if let Some(e) = voxi_args::effect_in(&text) { found.push(json!({ "kind": "effect", "value": e })); }
        else if let Some(f) = voxi_args::format("", &part) { found.push(json!({ "kind": "convert", "value": f })); }
        if found.is_empty() { unknown.push(part); } else { steps.extend(found); }
    }
    // «Cuando te diga la de siempre: la voz de Álvaro» es una nota, no un proceso.
    if steps.len() < if explicit { 1 } else { 2 } { return None; }
    steps.truncate(MAX_STEPS);
    Some((json!({ "name": name.chars().take(40).collect::<String>(), "steps": steps }), unknown))
}

/// «¿Qué procesos tengo?»
pub fn answer(list: &[Value], said: &str) -> Option<String> {
    let text = plain(said);
    if !mentions(&text, "procesos") || !(said.contains('?') || has(&text, &["dime", "lista", "muestra", "ensena"])) || has(&text, &["como"]) { return None; }
    if list.is_empty() { return Some("Todavía no tienes procesos. Créalos con el botón 📋 o escríbeme, por ejemplo: «Cuando te diga cuña de radio: genera con Álvaro, ponle efecto radio y pásalo a MP3».".into()); }
    Some(format!("Tienes {}: {}.", if list.len() == 1 { "un proceso".into() } else { format!("{} procesos", list.len()) }, list.iter().map(|p| format!("«{}»", p["name"].as_str().unwrap_or(""))).collect::<Vec<_>>().join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::Layout;

    #[tokio::test]
    async fn entiende_guarda_y_reconoce() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(Layout::from_root(dir.path(), true));
        let kinds = |d: &Value| steps(d).iter().map(|s| s["kind"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let (d, unknown) = draft(&engine, "Cuando te diga cuña de radio: genera con Álvaro un 10% más rápido, quita los primeros 1,5 segundos, ponle efecto radio y pásalo a mp3").await.unwrap();
        assert_eq!(kinds(&d), ["generate", "trim_start", "effect", "convert"], "{unknown:?}");
        assert!(unknown.is_empty());
        assert_eq!((d["name"].as_str().unwrap(), &d["steps"][0]["value"], &d["steps"][0]["rate"], &d["steps"][1]["value"]), ("cuña de radio", &json!("edge|es-ES-AlvaroNeural"), &json!(10.0), &json!(1.5)));
        let (d2, unknown) = draft(&engine, "crea un proceso llamado aviso centralita: sube el volumen un 20%, súbelo a la web y conviértelo a ulaw").await.unwrap();
        assert_eq!((kinds(&d2), unknown), (vec!["volume".to_string(), "convert".into()], vec!["súbelo a la web".to_string()]));
        assert!(draft(&engine, "cuando te diga la de siempre: la voz de Álvaro").await.is_none());
        assert!(draft(&engine, "genera con Elvira: cuando te diga hola, adiós").await.is_none());
        let (d3, unknown) = draft(&engine, "Cuando te diga voz nueva: usa el audio que adjunte, quita los primeros 2 segundos y crea un perfil de voz en inglés").await.unwrap();
        assert_eq!((kinds(&d3), unknown.len()), (vec!["audio".to_string(), "trim_start".into(), "profile".into()], 0));
        assert_eq!(d3["steps"][2]["language"], "en");
        let (d4, _) = draft(&engine, "crea un proceso llamado a qwen: convierte el perfil Marta a Qwen3").await.unwrap();
        assert_eq!(kinds(&d4), ["adapt"]);
        assert_eq!(draft(&engine, "crea un proceso").await.unwrap().0["steps"], json!([]));

        let store = &engine.voxi.processes;
        store.save(&d).unwrap(); store.save(&d2).unwrap();
        assert!(store.save(&d).unwrap_err().contains("con ese nombre"));
        assert!(store.save(&json!({ "name": "otro", "steps": [{ "kind": "volume", "value": 0 }] })).unwrap_err().starts_with("Paso 1"));
        assert_eq!(Processes::new(&engine.layout.voxi_data).all().len(), 2, "siguen tras reabrir");
        let asked = |t: &str| store.requested(t, &["Marta".into()]).map(|(p, x)| (p["name"].as_str().unwrap().to_string(), x));
        assert_eq!(asked("Voxi, hazme una cuña de radio: rebajas de enero").unwrap().0, "cuña de radio");
        assert_eq!(asked("aplica aviso centralita a este audio").unwrap().0, "aviso centralita");
        for other in ["ponle efecto radio", "¿qué es cuña de radio?", "genera con Elvira: cuña de radio", "transcribe la cuña de radio"] { assert_eq!(asked(other), None, "{other}"); }
        store.save(&json!({ "name": "perfil rápido", "steps": [{ "kind": "adapt", "value": "" }] })).unwrap();
        assert_eq!(asked("perfil rápido marta"), Some(("perfil rápido".into(), Some("Marta".into()))));
        let id = store.all()[0]["id"].as_str().unwrap().to_string();
        store.delete(&id).unwrap();
        assert_eq!(store.all().len(), 2);
    }

    #[tokio::test]
    async fn encadena_los_pasos() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(Layout::from_root(dir.path(), true));
        let tone = dir.path().join("tono.wav").to_string_lossy().to_string();
        audio::ffmpeg_run(&engine.layout, vec!["-f".into(), "lavfi".into(), "-i".into(), "sine=duration=4".into(), tone.clone()], 60, "crear").await.unwrap();
        engine.voxi.processes.save(&json!({ "id": "p", "name": "centralita", "steps": [{ "kind": "trim_start", "value": 1 }, { "kind": "trim_end", "value": "0,5" }, { "kind": "effect", "value": "radio" }, { "kind": "convert", "value": "wav_16k" }] })).unwrap();
        let events: Arc<Mutex<Vec<Value>>> = Default::default();
        let seen = events.clone();
        let emit: Emit = Arc::new(move |v| seen.lock().unwrap().push(v));
        assert!(run(&engine, &json!({ "process": "p" }), &emit).await.unwrap_err().contains("necesita un audio"));
        let result = run(&engine, &json!({ "process": "p", "input_path": tone }), &emit).await.unwrap();
        let path = result["path"].as_str().unwrap();
        assert!(path.ends_with(".wav") && (audio::duration(&engine.layout, Path::new(path)).await - 2.5).abs() < 0.1, "{path}");
        assert_eq!(report(&result), "«centralita» terminado: 4 pasos hechos.");
        let events = events.lock().unwrap();
        assert_eq!(events.iter().filter(|e| e["type"] == "tool-end").count(), 4);
        assert_eq!(events.iter().filter(|e| e["audio"].is_object()).count(), 1, "solo se enseña el resultado final");
        drop(events);
        // Un audio fijo no necesita ninguno abierto; el que se pide al lanzarlo, sí.
        let fixed = json!({ "id": "f", "name": "careta fija", "steps": [{ "kind": "audio", "value": tone }, { "kind": "trim_start", "value": 1 }] });
        engine.voxi.processes.save(&fixed).unwrap();
        assert!(!needs_audio(&fixed));
        assert!(run(&engine, &json!({ "process": "f" }), &emit).await.unwrap()["path"].as_str().unwrap().ends_with(".mp3"));
        engine.voxi.processes.save(&json!({ "id": "f", "name": "careta fija", "steps": [{ "kind": "audio", "value": "/no/esta.wav" }] })).unwrap();
        assert!(run(&engine, &json!({ "process": "f" }), &emit).await.unwrap_err().contains("esta.wav"));
        let asked = json!({ "id": "a", "name": "voz nueva", "steps": [{ "kind": "generate", "value": "edge|x", "text": "hola" }, { "kind": "audio", "value": "" }, { "kind": "profile", "value": "" }] });
        engine.voxi.processes.save(&asked).unwrap();
        assert!(needs_audio(&asked));
        assert_eq!(profile_name(&engine, &asked, Some("/x/ana_01.wav"), "").as_deref(), Some("Ana 01"));
        assert_eq!(profile_name(&engine, &asked, Some("/x/ana_01.wav"), "Leo").as_deref(), Some("Leo"));
        assert_eq!(profile_name(&engine, &fixed, None, ""), None);
        engine.voxi.processes.save(&json!({ "id": "q", "name": "demasiado corte", "steps": [{ "kind": "trim_start", "value": 9 }] })).unwrap();
        assert!(run(&engine, &json!({ "process": "q", "input_path": tone }), &emit).await.unwrap_err().contains("paso 1"));
    }
}
