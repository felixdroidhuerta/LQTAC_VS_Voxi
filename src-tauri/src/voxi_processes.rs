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
use crate::voxi_steps::{self, effect_args, keep_span, split_points};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const MAX_STEPS: usize = 12;
const MAX_PROCESSES: usize = 50;
const KINDS: [(&str, &str); 19] = [("audio", "Usar un audio"), ("generate", "Generar voz"), ("effect", "Poner efecto"), ("eq", "Ecualizar"), ("volume", "Cambiar volumen"), ("normalize", "Igualar volumen"), ("fade", "Fundido de entrada o salida"), ("silence", "Quitar silencios"), ("trim_start", "Quitar del principio"), ("trim_end", "Quitar del final"), ("cut", "Quitar un tramo"), ("keep", "Quedarse con un tramo"), ("split", "Dividir en partes"), ("merge", "Unir o mezclar audios"), ("convert", "Convertir formato"), ("tags", "Poner etiquetas (título, artista…)"), ("transcribe", "Transcribir"), ("profile", "Crear perfil de voz (Qwen3)"), ("adapt", "Convertir perfil a Qwen3")];
/// Idioma en que se habla en la muestra de un perfil.
const LANGUAGES: [(&str, &str); 5] = [("es", "Español"), ("en", "Inglés"), ("fr", "Francés"), ("it", "Italiano"), ("de", "Alemán")];
const EFFECTS: [(&str, &str); 5] = [("radio", "Radio / teléfono"), ("echo", "Eco"), ("robot", "Robot"), ("bitcrusher", "Bitcrusher"), ("warm", "Voz cálida")];
const FORMATS: [(&str, &str); 14] = [("mp3", "MP3"), ("mp3_48k", "MP3 48 kHz"), ("mp3_mono_96", "MP3 mono 96 kbps"), ("mp3_8k", "MP3 8 kHz"), ("wav", "WAV"), ("wav_24k", "WAV 24 kHz mono"), ("wav_16k", "WAV 16 kHz mono"), ("wav_8k", "WAV 8 kHz mono"), ("ulaw_8k", "ULAW 8 kHz"), ("alaw_8k", "ALAW 8 kHz"), ("sln_8k", "SLN 8 kHz"), ("sln16", "SLN 16 kHz"), ("asterisk_pack", "Paquete Asterisk"), ("universal_pack", "MP3 y WAV")];

const MERGES: [(&str, &str); 3] = [("append", "Uno tras otro"), ("mix", "A la vez"), ("stereo", "Uno en cada canal")];

const SILENCES: [(&str, &str); 4] = [("all", "Todos"), ("ends", "Principio y final"), ("start", "Solo el principio"), ("end", "Solo el final")];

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
        "generate" => { let rate = step["rate"].as_f64().filter(|r| *r != 0.0).map(|r| format!(", velocidad {r:+} %")).unwrap_or_default(); let pitch = step["pitch"].as_f64().filter(|r| *r != 0.0).map(|r| format!(", tono {r:+}")).unwrap_or_default(); let volume = step["volume"].as_f64().filter(|r| *r != 0.0).map(|r| format!(", volumen {r:+} %")).unwrap_or_default(); let said = step["text"].as_str().filter(|t| !t.is_empty()).map(|t| format!(": «{}»", t.chars().take(80).collect::<String>())).unwrap_or_default(); format!("Generar con {}{rate}{pitch}{volume}{said}", voice_label(text)) }
        "batch" => {
            let lines = lines(step);
            let clip = |t: &str| if t.chars().count() > 60 { format!("{}…", t.chars().take(60).collect::<String>()) } else { t.to_string() };
            let voice = |l: &Value| voice_label(l["value"].as_str().unwrap_or(""));
            let same = lines.windows(2).all(|w| w[0]["value"] == w[1]["value"]);
            let rate = lines.first().and_then(|l| l["rate"].as_f64()).filter(|r| *r != 0.0).map(|r| format!(", velocidad {r:+} %")).unwrap_or_default();
            let list: Vec<String> = lines.iter().take(6).map(|l| { let t = clip(l["text"].as_str().unwrap_or("")); if same { format!("«{t}»") } else { format!("{}: «{t}»", voice(l)) } }).collect();
            format!("Generar {} locuciones{}{rate}: {}{}", lines.len(), if same { format!(" con {}", lines.first().map(voice).unwrap_or_default()) } else { String::new() }, list.join(", "), if lines.len() > 6 { format!(" y {} más", lines.len() - 6) } else { String::new() })
        }
        "effect" => {
            let mut detail = Vec::new();
            if let Some(i) = step["intensity"].as_f64() { detail.push(format!("intensidad {i} %")); }
            if let Some(d) = step["echo_delay"].as_f64() { detail.push(format!("retardo {d} ms")); }
            if let Some(b) = step["bits"].as_f64() { detail.push(format!("{b} bits")); }
            format!("Poner efecto {}{}", named(&EFFECTS, text).unwrap_or(text), if detail.is_empty() { String::new() } else { format!(" ({})", detail.join(", ")) })
        }
        "eq" => {
            let mut parts: Vec<String> = voxi_steps::bands_in_words(&step["bands"]);
            if let Some(m) = step["metal"].as_f64().filter(|m| *m != 0.0) { parts.push(format!("brillo metálico {m:+} dB")); }
            format!("Ecualizar: {}", parts.join(", "))
        }
        "keep" => match text.split_once('-') { Some(("", b)) => format!("Dejar solo los últimos {b} s"), Some((a, b)) if a.contains('%') || b.contains('%') => format!("Dejar solo del {a} al {b} del audio"), Some((a, b)) => format!("Dejar solo de {a} a {b} s"), None => String::new() },
        "split" => if let Some(t) = text.strip_prefix("cada ") { format!("Dividir cada {t} s") } else if text.ends_with("partes") { format!("Dividir en {text} iguales") } else { format!("Dividir en los segundos {text}") },
        "merge" if merge_files(step) == [""] => format!("Unirlas en un solo audio{}", joined(step)),
        "merge" => { let files: Vec<String> = merge_files(step).iter().map(|f| if f.is_empty() { "el audio de ese momento".into() } else { voxi_files::file_name(f).to_string() }).collect(); format!("{}{}", match text { "mix" => "Mezclar", "stereo" => "Poner uno en cada canal", _ => "Unir" }, if files.is_empty() { " los audios que adjuntes".into() } else { format!(": {}", files.join(if text == "append" { " → " } else { ", " })) }) + &joined(step) }
        "tags" => {
            let (tags, cover) = (tags_in_words(&step["tags"]), step["cover"].as_str().map(|c| format!("la carátula {}", voxi_files::file_name(c))));
            match cover { Some(c) if tags.is_empty() => format!("Poner {c}"), Some(c) => format!("Escribir {tags} y poner {c}"), None => format!("Escribir {tags}") }
        }
        "volume" => format!("Volumen {:+} %", amount(step)),
        "normalize" => match step["like"].as_str() { Some(f) => format!("Igualar el volumen al de «{}»", voxi_files::file_name(f)), None => format!("{} el volumen a {} LUFS", if step["level"] == true { "Nivelar las partes e igualar" } else { "Igualar" }, amount(step)) },
        "fade" => { let side = |key: &str, name: &str| step[key].as_f64().filter(|v| *v > 0.0).map(|v| format!("de {name} de {v} s")); format!("Fundido {}", [side("in", "entrada"), side("out", "salida")].into_iter().flatten().collect::<Vec<_>>().join(" y ")) }
        "silence" => format!("Quitar los silencios{}{}{}", match text { "start" => " del principio", "end" => " del final", "ends" => " del principio y del final", _ => "" }, step["min"].as_f64().map(|m| format!(" de más de {m} s")).unwrap_or_default(), step["keep"].as_f64().map(|k| format!(", dejando {k} s")).unwrap_or_default()),
        "trim_start" => format!("Quitar los primeros {} s", amount(step)),
        "trim_end" => format!("Quitar los últimos {} s", amount(step)),
        "cut" => span(step).map(|[a, b]| format!("Quitar de {a} a {b} s")).unwrap_or_default(),
        "convert" => format!("Convertir a {}", named(&FORMATS, text).unwrap_or(text)),
        "transcribe" => if text == "en" { "Transcribir y traducir al inglés".into() } else { "Transcribir".into() },
        "adapt" => if text.is_empty() { "Convertir a Qwen3 el perfil que digas".into() } else { format!("Convertir a Qwen3 el perfil «{text}»") },
        _ => String::new(),
    }
}
/// El fundido y el volumen con los que se unen los audios.
fn joined(step: &Value) -> String {
    format!("{}{}", step["cross"].as_f64().filter(|v| *v > 0.0).map(|v| format!(", con un fundido de {v} s entre ellos")).unwrap_or_default(), step["lufs"].as_f64().map(|v| format!(", con el volumen igualado a {v} LUFS")).unwrap_or_default())
}
pub fn tags_in_words(tags: &Value) -> String { tags.as_object().into_iter().flatten().filter_map(|(k, v)| Some(format!("{} «{}»", voxi_steps::tag_name(k), v.as_str().filter(|v| !v.is_empty())?))).collect::<Vec<_>>().join(", ") }
/// Los audios de un paso «unir». Uno vacío es el que lleve el proceso en ese momento; sin ninguno, los que se adjunten.
fn merge_files(step: &Value) -> Vec<String> { step["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(str::to_string)).collect() }
/// Las locuciones de un lote.
fn lines(step: &Value) -> Vec<Value> { step["lines"].as_array().cloned().unwrap_or_default() }
fn is(step: &Value, kind: &str) -> bool { step["kind"] == kind }
fn steps(process: &Value) -> Vec<Value> { process["steps"].as_array().cloned().unwrap_or_default() }
/// Hay que decir el texto al pedirlo.
pub fn needs_text(process: &Value) -> bool { steps(process).iter().any(|s| is(s, "generate") && s["text"].as_str().unwrap_or("").trim().is_empty()) }
pub fn needs_profile(process: &Value) -> bool { steps(process).iter().any(|s| is(s, "adapt") && s["value"].as_str().unwrap_or("").is_empty()) }
fn asks_audio(step: &Value) -> bool { is(step, "audio") && step["value"].as_str().unwrap_or("").is_empty() }
/// Une los audios que se adjunten al lanzarlo.
pub fn needs_files(process: &Value) -> bool { steps(process).iter().any(|s| is(s, "merge") && merge_files(s).is_empty()) }
/// Un paso pide el audio al lanzarlo, o el primero que toca un audio ni lo genera ni lo trae: hace falta uno.
pub fn needs_audio(process: &Value) -> bool {
    let steps = steps(process);
    steps.iter().any(asks_audio) || steps.iter().find(|s| !is(s, "adapt")).is_some_and(|s| if is(s, "merge") { merge_files(s).iter().any(String::is_empty) } else { !is(s, "generate") && !is(s, "batch") && !is(s, "audio") })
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
            "normalize" => json!(if amount(step) == 0.0 { audio::USUAL_LUFS } else { -amount(step).abs().clamp(5.0, 40.0) }),
            "silence" => json!(if named(&SILENCES, &text).is_some() { text.as_str() } else { "all" }),
            "fade" => Value::Null,
            "trim_start" | "trim_end" if amount(step) > 0.0 => json!(amount(step)),
            "trim_start" | "trim_end" => return bad("indica cuántos segundos."),
            "cut" if span(step).is_some() => json!(text),
            "cut" => return bad("escribe el tramo así: 1-2,5."),
            "transcribe" => if text == "en" { json!("en") } else { Value::Null },
            "eq" => Value::Null,
            "keep" if keep_span(&text, 3600.0).is_some() => json!(text),
            "keep" => return bad("escribe el tramo así: 10-20."),
            "split" if !split_points(&text, 36000.0).is_empty() => json!(text),
            "split" => return bad("escribe «4 partes», «cada 10» o los segundos separados por punto y coma: «10; 25»."),
            "merge" if named(&MERGES, &text).is_some() => json!(text),
            "tags" | "batch" => Value::Null,
            "adapt" | "audio" => json!(text),
            "profile" => json!(text.chars().take(40).collect::<String>()),
            _ => return bad("no se reconoce."),
        };
        let mut out = json!({ "kind": kind, "value": value });
        let given = |key: &str| step[key].as_f64().or_else(|| step[key].as_str().and_then(|s| s.trim().replace(',', ".").parse().ok()));
        let mut keep = |key: &str, low: f64, high: f64, usual: f64| if let Some(v) = given(key).filter(|v| *v != usual) { out[key] = json!(v.clamp(low, high)); };
        match kind {
            "effect" => { keep("intensity", 0.0, 150.0, 100.0); if text == "echo" { keep("echo_delay", 20.0, 1600.0, 650.0); } if text == "bitcrusher" { keep("bits", 3.0, 16.0, 4.0); } }
            "fade" => { keep("in", 0.0, 60.0, 0.0); keep("out", 0.0, 60.0, 0.0); if out["in"].is_null() && out["out"].is_null() { return bad("indica cuántos segundos dura el fundido."); } }
            "silence" => { keep("min", 0.1, 60.0, 0.5); keep("keep", 0.0, 10.0, 0.25); }
            "normalize" => { if step["level"] == true { out["level"] = json!(true); } if let Some(p) = step["like"].as_str().filter(|p| !p.is_empty()) { out["like"] = json!(p); } }
            "eq" => {
                keep("metal", -12.0, 12.0, 0.0);
                let bands: serde_json::Map<String, Value> = voxi_steps::BANDS.iter().filter_map(|hz| { let key = format!("eq_{hz}"); let v = &step["bands"][&key]; v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().replace(',', ".").parse().ok())).filter(|v| v.abs() >= 0.1).map(|v| (key, json!(v.clamp(-12.0, 12.0)))) }).collect();
                if bands.is_empty() && out["metal"].is_null() { return bad("sube o baja alguna banda."); }
                out["bands"] = Value::Object(bands);
            }
            "merge" => {
                if text == "append" { keep("cross", 0.0, 30.0, 0.0); }
                keep("lufs", -40.0, -5.0, 0.0);
                let files = merge_files(step);
                if (files.len() == 1 && !files[0].is_empty()) || (text == "stereo" && !files.is_empty() && files.len() != 2) || files.len() > 20 { return bad(if text == "stereo" { "para dos canales hacen falta dos audios." } else { "hacen falta al menos dos audios." }); }
                out["files"] = json!(files);
            }
            "tags" => {
                let tags: serde_json::Map<String, Value> = step["tags"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), json!(v.as_str()?.trim().chars().take(200).collect::<String>())))).filter(|(k, v)| voxi_steps::tag_name(k) != k && v != "").collect();
                // La carátula solo se pone al momento: un proceso guardado no la lleva.
                if let Some(cover) = step["cover"].as_str().filter(|c| voxi_files::is_image(c) && Path::new(c).is_file()) { out["cover"] = json!(cover); }
                if tags.is_empty() && out["cover"].is_null() { return bad("escribe alguna etiqueta."); }
                out["tags"] = Value::Object(tags);
            }
            "batch" => {
                let list: Vec<Value> = lines(step).iter().filter_map(|l| {
                    let mut line = json!({ "value": l["value"].as_str().filter(|v| v.contains('|'))?, "text": l["text"].as_str().map(|t| t.trim().chars().take(5000).collect::<String>()).filter(|t| !t.is_empty())? });
                    for (key, limit) in [("rate", 50.0), ("pitch", 100.0), ("volume", 50.0)] { if let Some(v) = l[key].as_f64().filter(|v| *v != 0.0) { line[key] = json!(v.clamp(-limit, limit)); } }
                    for key in ["instruct", "clone_engine"] { if let Some(t) = l[key].as_str().filter(|t| !t.is_empty()) { line[key] = json!(t.chars().take(200).collect::<String>()); } }
                    Some(line)
                }).take(crate::voxi_lines::MAX_LINES).collect();
                if list.is_empty() { return bad("falta el texto de las locuciones."); }
                out["lines"] = json!(list);
            }
            "generate" => { keep("pitch", -100.0, 100.0, 0.0); keep("volume", -50.0, 50.0, 0.0); for key in ["instruct", "clone_engine"] { if let Some(t) = step[key].as_str().filter(|t| !t.is_empty()) { out[key] = json!(t.chars().take(200).collect::<String>()); } } }
            _ => {}
        }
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

impl Processes {
    /// El proceso que más se parece a lo que se ha dicho, si comparte al menos dos palabras propias de su nombre y la mitad
    /// de ellas. Se propone, no se lanza: por eso no valen los que se ejecutan sin preguntar.
    pub fn similar(&self, said: &str) -> Option<Value> {
        let words = key_words(said);
        self.all().into_iter().filter(|p| p["ask"] != false && !needs_text(p) && !needs_profile(p) && !needs_files(p)).filter_map(|p| {
            let name: Vec<String> = key_words(p["name"].as_str().unwrap_or("")).into_iter().filter(|w| w.len() > 3).collect();
            let shared = name.iter().filter(|w| words.contains(w)).count();
            (shared >= 2 && shared * 2 >= name.len()).then_some((shared, p))
        }).max_by_key(|(n, _)| *n).map(|(_, p)| p)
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
    let list: Vec<Value> = engine.voxi.processes.all().into_iter().map(|mut p| { p["labels"] = json!(steps(&p).iter().map(label).collect::<Vec<_>>()); p["needs_text"] = json!(needs_text(&p)); p["needs_profile"] = json!(needs_profile(&p)); p["needs_audio"] = json!(needs_audio(&p) || needs_files(&p)); p["asks_audio"] = json!(steps(&p).iter().any(asks_audio)); p }).collect();
    json!({ "list": list, "options": { "kinds": pairs(&KINDS), "effects": pairs(&EFFECTS), "formats": pairs(&FORMATS), "merges": pairs(&MERGES), "silences": pairs(&SILENCES), "bands": voxi_steps::BANDS, "voices": voices, "languages": pairs(&LANGUAGES), "profiles": profiles, "max": MAX_STEPS } })
}

/// Argumentos de voz completos y comprobados (motor instalado, perfil existente).
async fn voice_args(engine: &Engine, step: &Value) -> R<Value> {
    let value = step["value"].as_str().unwrap_or("");
    let (id, voice) = value.split_once('|').unwrap_or(("edge", value));
    let mut a = json!({ "engine": id, "voice": voice });
    if id == "clone" { a = json!({ "engine": "clone", "profile": voice }); }
    if id == "melo" { a["language"] = json!(MELO_LANGUAGES[["ES", "EN", "FR", "ZH", "JP", "KR"].iter().position(|v| *v == voice).unwrap_or(0)]); }
    let spoken = if id == "clone" { format!("perfil {voice} {}", step["clone_engine"].as_str().unwrap_or("")) } else { format!("{id} {}", voice.rsplit('-').next().unwrap_or(voice).trim_end_matches("Neural")) };
    voxi_args::voice(engine, &mut a, &plain(&spoken)).await?;
    if id != "clone" && a["engine"] != id { return err(inventory::why_not(id)); }
    for key in ["rate", "pitch", "volume"] { if step[key].as_f64().unwrap_or(0.0) != 0.0 { a[key] = step[key].clone(); } }
    if a["engine"] == "qwen" && step["instruct"].is_string() { a["instruct"] = step["instruct"].clone(); }
    Ok(a)
}

/// Las narraciones que ha pedido el modelo, ya revisadas, como un paso.
pub fn batch(args: &Value) -> Value {
    let lines: Vec<Value> = args["scenes"].as_array().into_iter().flatten().map(|s| {
        let id = s["engine"].as_str().unwrap_or("edge");
        let mut line = json!({ "value": format!("{id}|{}", s[if id == "clone" { "profile" } else { "voice" }].as_str().unwrap_or("")), "text": s["text"] });
        for key in ["rate", "pitch", "volume", "instruct", "clone_engine"] { if !s[key].is_null() { line[key] = s[key].clone(); } }
        line
    }).collect();
    json!({ "kind": "batch", "value": null, "lines": lines })
}

/// El proceso guardado con ese identificador o, si se han dicho los pasos en la propia petición, esos pasos revisados.
pub fn resolve(saved: &Processes, args: &Value) -> Option<Value> {
    if let Some(id) = args["process"].as_str() { return saved.get(id); }
    let given = args["process"].as_object()?;
    let mut process = checked(&json!({ "name": "petición suelta", "steps": given.get("steps")? })).ok()?;
    process["name"] = json!("");
    Some(process)
}

/// Ejecuta los pasos en orden. Antes de empezar comprueba que no falte nada, para no quedarse a medias.
pub async fn run(engine: &Arc<Engine>, args: &Value, emit: &Emit) -> R<Value> {
    let layout = &engine.layout;
    let process = resolve(&engine.voxi.processes, args).ok_or("Ese proceso ya no existe.")?;
    let steps = steps(&process);
    let given = args["input_path"].as_str().map(str::to_string).filter(|p| Path::new(p).is_file());
    // Al dividir quedan varios audios, y lo que siga se hace con todos.
    let mut audios: Vec<String> = given.clone().into_iter().collect();
    let attached: Vec<String> = args["input_paths"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_string)).collect();
    if needs_files(&process) && attached.len() < 2 { return err("Este proceso une varios audios. Adjúntalos con 📎 en el orden en que deben sonar."); }
    if needs_audio(&process) && audios.is_empty() { return err("Este proceso necesita un audio. Adjúntalo en el chat con 📎 o ábrelo en el Editor de audio."); }
    let mut voices = Vec::new();
    let mut batches: Vec<Vec<Value>> = Vec::new();
    for step in &steps {
        let mut batch = Vec::new();
        for line in lines(step) { let mut a = voice_args(engine, &line).await?; a["text"] = line["text"].clone(); batch.push(a); }
        batches.push(batch);
        voices.push(if is(step, "generate") { voice_args(engine, step).await? } else { Value::Null });
        if let Some(path) = step["value"].as_str().filter(|p| is(step, "audio") && !p.is_empty() && !Path::new(p).is_file()) { return err(format!("No encuentro el audio «{}» que usa este proceso. Elige otro en «Procesos» → «Editar».", voxi_files::file_name(path))); }
        if let Some(path) = merge_files(step).iter().find(|p| !p.is_empty() && !Path::new(p).is_file()) { return err(format!("No encuentro el audio «{}» que hay que unir.", voxi_files::file_name(path))); }
        if ["transcribe", "adapt", "profile"].iter().any(|k| is(step, k)) {
            let state = crate::stt::status(layout);
            if state["whispercpp"]["ready"] != true && state["faster_whisper"]["ready"] != true { return err("Este proceso necesita la transcripción, y no está instalada; se instala en Configuración → Componentes opcionales."); }
        }
    }
    let last_audio = steps.iter().rposition(|s| !["transcribe", "adapt", "profile", "audio", "tags"].iter().any(|k| is(s, k)));
    // De un MP3 saldría un perfil peor.
    let final_format = if last_audio.is_some_and(|at| steps[at..].iter().any(|s| is(s, "profile"))) { "wav" } else { "mp3" };
    // El que se enseña: el último que deja un audio nuevo.
    let shown_at = steps.iter().rposition(|s| !["transcribe", "adapt", "profile", "audio"].iter().any(|k| is(s, k)));
    let (mut notes, mut generation) = (Vec::new(), Value::Null);
    for (i, step) in steps.iter().enumerate() {
        let (id, title) = (format!("process_{i}"), format!("{}/{} · {}", i + 1, steps.len(), label(step)));
        emit(json!({ "type": "tool-start", "name": id, "title": title }));
        let first = audios.first().cloned().unwrap_or_default();
        let kind = step["kind"].as_str().unwrap_or("");
        let result: R<Vec<Value>> = async {
            Ok(match kind {
                "audio" => { let path = step["value"].as_str().filter(|p| !p.is_empty()).map(str::to_string).or(given.clone()).ok_or("falta el audio")?; vec![json!({ "path": path })] }
                "merge" => {
                    let files = merge_files(step);
                    let list: Vec<String> = if files.is_empty() { attached.clone() } else { files.into_iter().flat_map(|f| if f.is_empty() { audios.clone() } else { vec![f] }).collect() };
                    vec![audio::merge(layout, &json!({ "input_paths": list, "mode": step["value"], "cross": step["cross"], "lufs": step["lufs"], "name": "union" })).await?]
                }
                "profile" => {
                    let name = match step["value"].as_str().filter(|n| !n.is_empty()).or(args["name"].as_str()) {
                        Some(name) => voxi_files::free_name(name, &profile_names(engine)),
                        None => profile_name(engine, &process, given.as_deref(), "").unwrap_or_default(),
                    };
                    vec![crate::qwen_profile::from_audio(engine, &json!({ "input_path": first, "name": name, "language": step["language"] })).await?]
                }
                "generate" => {
                    let mut a = voices[i].clone();
                    a["text"] = json!(step["text"].as_str().filter(|t| !t.is_empty()).or(args["text"].as_str()).unwrap_or(""));
                    a["name"] = json!(crate::util::safe_name(process["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("locucion"), "proceso"));
                    vec![crate::tools::generate(engine, &a, "narration").await?]
                }
                "batch" => {
                    let (mut done, mut lost) = (Vec::new(), Vec::new());
                    let total = batches[i].len();
                    for (n, a) in batches[i].iter().enumerate() {
                        emit(json!({ "type": "tool-progress", "name": id, "title": format!("{}/{} · Generando la locución {} de {total}", i + 1, steps.len(), n + 1) }));
                        let mut a = a.clone();
                        // El principio del texto en el nombre, para distinguir los archivos.
                        let start = a["text"].as_str().unwrap_or("").split_whitespace().take(4).collect::<Vec<_>>().join(" ");
                        a["name"] = json!(crate::util::safe_name(&format!("{:02} {}", n + 1, start.chars().filter(|c| c.is_alphanumeric() || *c == ' ').take(30).collect::<String>()), "locucion"));
                        match crate::tools::generate(engine, &a, "narration").await { Ok(v) => done.push(v), Err(e) => lost.push(format!("la {} ({e})", n + 1)) }
                    }
                    // Si después hay que unirlas o cambiarlas, mejor parar que dejarlo a medias sin avisar.
                    if !lost.is_empty() && (done.is_empty() || steps.len() > 1) { return err(format!("No ha salido {}.", lost.join(", "))); }
                    if !lost.is_empty() { notes.push(format!("No ha salido {}. Las demás están hechas.", lost.join(", "))); }
                    done
                }
                "adapt" => vec![crate::qwen_profile::create(engine, &json!({ "profile": step["value"].as_str().filter(|v| !v.is_empty()).or(args["profile"].as_str()).unwrap_or("") })).await?],
                _ => { let mut all = Vec::new(); for input in &audios { all.push(on_audio(engine, step, input, (Some(i) == last_audio).then_some(final_format), given.as_deref() == Some(input)).await?); } all }
            })
        }.await;
        match result {
            Ok(values) => {
                let value = values.first().cloned().unwrap_or(Value::Null);
                // Lo que ha pasado de verdad: cuántos silencios había, a qué volumen estaba…
                notes.extend(values.iter().filter_map(|v| v["note"].as_str().map(str::to_string)));
                if is(step, "transcribe") { for v in &values { notes.push(format!("Transcripción: «{}»", v["text"].as_str().unwrap_or("").trim())); } }
                else if is(step, "adapt") || is(step, "profile") { notes.push(crate::qwen_profile::report(&value)); }
                else {
                    // Un paquete de formatos deja varios archivos, pero es un solo audio; las partes de una división son varios.
                    audios = values.iter().flat_map(|v| if kind == "split" { v["files"].as_array().into_iter().flatten().filter_map(|f| f["path"].as_str().map(str::to_string)).collect() } else { Voxi::audio_of(v).into_iter().collect::<Vec<_>>() }).collect();
                    if audios.is_empty() { return err(format!("El paso {} no ha dejado ningún audio.", i + 1)); }
                    if value["generation"].is_object() { generation = value["generation"].clone(); }
                }
                let shown: Vec<Value> = if Some(i) == shown_at { audios.iter().map(|p| json!({ "path": p })).collect() } else { Vec::new() };
                emit(json!({ "type": "tool-end", "name": id, "title": title, "ok": true, "profiles": is(step, "adapt") || is(step, "profile"), "audio": shown.first(), "audios": shown, "generation": if is(step, "generate") || is(step, "batch") { generation.clone() } else { Value::Null } }));
            }
            Err(e) => { emit(json!({ "type": "tool-end", "name": id, "title": title, "ok": false, "error": e })); let name = process["name"].as_str().unwrap_or(""); return err(if name.is_empty() && steps.len() == 1 { format!("No se ha podido hacer: {e}") } else { format!("{} se ha parado en el paso {} ({}): {e}", if name.is_empty() { "La petición".to_string() } else { format!("«{name}»") }, i + 1, label(step)) }); }
        }
    }
    if audios.len() > 1 { notes.push(format!("Han quedado {} audios: {}.", audios.len(), audios.iter().map(|a| voxi_files::file_name(a).to_string()).collect::<Vec<_>>().join(", "))); }
    Ok(json!({ "name": process["name"], "path": audios.first(), "paths": audios, "steps": steps.len(), "notes": notes }))
}
/// Un paso sobre un audio. `last` es el formato si es el último que lo cambia: los intermedios van en WAV para no perder
/// calidad. `original`: es el audio de la persona, que no se toca.
async fn on_audio(engine: &Engine, step: &Value, input: &str, last: Option<&str>, original: bool) -> R<Value> {
    let layout = &engine.layout;
    // El nombre del audio de partida, sin las marcas de los pasos intermedios.
    let stem = Path::new(input).file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let name = regex::Regex::new(r"_\d{13}").unwrap().replace_all(&stem, "").to_string();
    let render = |extra: Value| { let mut a = json!({ "input_path": input, "effect": "none", "name": name });
        // Con sus mismos canales: pasar una voz mono a estéreo le quita 3 dB.
        if last != Some("mp3") { a["output_format"] = json!("wav"); }
        for (k, v) in extra.as_object().unwrap() { a[k] = v.clone(); } a };
    match step["kind"].as_str().unwrap_or("") {
        "transcribe" => { let ready = crate::stt::status(layout)["whispercpp"]["ready"] == true; crate::stt::transcribe(layout, &json!({ "input_path": input, "engine": if ready { "whispercpp" } else { "fasterwhisper" }, "language": "auto", "translate": step["value"] == "en" })).await }
        "convert" => audio::convert(layout, &json!({ "input_path": input, "name": name, "profile": step["value"] })).await,
        "effect" | "eq" => audio::render(layout, &render(effect_args(step))).await,
        "volume" => audio::render(layout, &render(json!({ "volume": step["value"] }))).await,
        "fade" => audio::render(layout, &render(json!({ "fade_in": step["in"], "fade_out": step["out"] }))).await,
        "normalize" => {
            let mut done = audio::render(layout, &render(json!({ "lufs": step["value"], "level": step["level"], "like": step["like"] }))).await?;
            // Los archivos intermedios tienen nombres que la persona no ha visto.
            let said = if original { format!("«{}»", voxi_files::file_name(input)) } else { "El audio".into() };
            done["note"] = json!(match done["loudness"].as_f64() { Some(was) => format!("{} estaba a {} LUFS.", said, voxi_steps::short(was).replace('.', ",")), None => format!("{said} es todo silencio: no hay volumen que igualar.") });
            Ok(done)
        }
        "silence" => {
            let mut done = audio::render(layout, &render(json!({ "silence": { "where": step["value"], "min": step["min"], "keep": step["keep"] } }))).await?;
            let seconds = voxi_steps::short(done["removed"].as_f64().unwrap_or(0.0)).replace('.', ",");
            done["note"] = json!(match done["silences"].as_u64().unwrap_or(0) { 0 => "No he encontrado silencios que quitar.".to_string(), 1 => format!("He quitado un silencio: {seconds} segundos menos."), n => format!("He quitado {n} silencios: {seconds} segundos menos.") });
            Ok(done)
        }
        "tags" => audio::idtag(layout, &json!({ "input_path": input, "tags": step["tags"], "cover_path": step["cover"], "in_place": !original })).await,
        kind => {
            let duration = audio::duration(layout, Path::new(input)).await;
            let text = step["value"].as_str().unwrap_or("");
            if kind == "split" {
                let points = split_points(text, duration);
                if points.is_empty() { return err(format!("el audio dura {duration:.1} segundos y no se puede dividir así")); }
                return audio::split(layout, &json!({ "input_path": input, "split_points": points, "duration": duration, "name": name })).await;
            }
            let cuts: Vec<[f64; 2]> = match kind {
                "trim_start" => vec![[0.0, amount(step)]],
                "trim_end" => vec![[(duration - amount(step)).max(0.0), duration]],
                "keep" => { let [a, b] = keep_span(text, duration).ok_or(format!("el audio dura {duration:.1} segundos y ese tramo queda fuera"))?; [[0.0, a], [b, duration]].into_iter().filter(|[a, b]| b - a > 0.01).collect() }
                _ => vec![span(step).unwrap_or_default()],
            };
            if cuts.iter().any(|[from, to]| *from >= duration || to - from >= duration - 0.05) { return err(format!("el audio dura {duration:.1} segundos y no quedaría nada")); }
            audio::render(layout, &render(json!({ "cuts": cuts, "duration": duration }))).await
        }
    }
}
pub fn report(result: &Value) -> String {
    let name = result["name"].as_str().unwrap_or("");
    let notes: Vec<&str> = result["notes"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if name.is_empty() { return if notes.is_empty() { "Listo, ya tienes el audio nuevo.".into() } else { format!("Listo.\n{}", notes.join("\n")) }; }
    format!("«{name}» terminado: {} {}.{}{}", result["steps"], if result["steps"] == 1 { "paso hecho" } else { "pasos hechos" }, if notes.is_empty() { "" } else { "\n" }, notes.join("\n"))
}
pub fn summary(process: &Value, args: &Value) -> String {
    let name = process["name"].as_str().unwrap_or("");
    let list: Vec<String> = steps(process).iter().enumerate().map(|(i, s)| format!("{}. {}", i + 1, label(s))).collect();
    let text = args["text"].as_str().filter(|t| !t.is_empty()).map(|t| format!(" · Texto: «{}»", t.chars().take(120).collect::<String>())).unwrap_or_default();
    let audio = args["input_path"].as_str().filter(|_| needs_audio(process)).map(|p| format!(" · Audio: {}", voxi_files::file_name(p))).unwrap_or_default();
    if name.is_empty() { return if let [only] = steps(process).as_slice() { format!("{}{audio}", label(only)) } else { format!("{} pasos seguidos — {}{audio}", list.len(), list.join(" ")) }; }
    format!("Ejecutar «{name}» — {}{text}{audio}", list.join(" "))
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
    // Con el vocabulario y los ajustes («eco al 40 %, sube los graves…»). Si se entiende entero, no hace falta trocearlo.
    let own = crate::voxi_guide::own(&engine.layout.voxi_data);
    let read = voxi_steps::read(&crate::voxi_guide::interpret(&body, &own), &[], false);
    if read.left.is_empty() && !read.unclear && read.steps.len() > (!explicit) as usize && read.steps.len() <= MAX_STEPS { return Some((json!({ "name": name.chars().take(40).collect::<String>(), "steps": read.steps }), Vec::new())); }
    // Los números con coma y «entre 1 y 2» no separan pasos.
    let body = regex::Regex::new(r"(\d),(\d)").unwrap().replace_all(&body, "$1.$2").to_string();
    let body = regex::Regex::new(r"(\d)\s+y\s+(\d)").unwrap().replace_all(&body, "$1 al $2").to_string();
    let parts: Vec<String> = regex::Regex::new(r"(?i)\s*(?:[,;\n]|\.(?:\s|$)|\d+[.)]\s|\b(?:y|e|luego|después|despues|entonces|finalmente|por último|por ultimo)\b)\s*").unwrap().split(&body).map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    let (mut steps, mut unknown): (Vec<Value>, Vec<String>) = (Vec::new(), Vec::new());
    for part in parts {
        let text = plain(&part);
        let mut found = Vec::new();
        let read = voxi_steps::read(&crate::voxi_guide::interpret(&part, &own), &[], false);
        if !read.steps.is_empty() && read.left.is_empty() && !read.unclear { steps.extend(read.steps); continue; }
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
        store.save(&json!({ "id": "c", "name": "dame la cuña lista para emitir", "steps": [{ "kind": "trim_start", "value": 1 }] })).unwrap();
        assert_eq!(store.similar("prepárame la cuña para emitir").unwrap()["id"], "c");
        assert!(store.similar("arregla la cuña").is_none() && store.similar("hazme una cuña de radio").is_none(), "ese pide un texto");
        store.delete("c").unwrap();
        store.save(&json!({ "name": "perfil rápido", "steps": [{ "kind": "adapt", "value": "" }] })).unwrap();
        assert_eq!(asked("perfil rápido marta"), Some(("perfil rápido".into(), Some("Marta".into()))));
        let id = store.all()[0]["id"].as_str().unwrap().to_string();
        store.delete(&id).unwrap();
        assert_eq!(store.all().len(), 2);
    }

    #[tokio::test]
    async fn une_ecualiza_divide_y_etiqueta() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(Layout::from_root(dir.path(), true));
        let mut files = Vec::new();
        for (name, seconds) in [("a.wav", 4), ("b.wav", 2)] {
            let path = dir.path().join(name).to_string_lossy().to_string();
            audio::ffmpeg_run(&engine.layout, vec!["-f".into(), "lavfi".into(), "-i".into(), format!("sine=duration={seconds}"), path.clone()], 60, "crear").await.unwrap();
            files.push(path);
        }
        let emit: Emit = Arc::new(|_| {});
        let steps = json!([{ "kind": "merge", "value": "append", "files": files }, { "kind": "eq", "bands": { "eq_60": "6", "eq_1000": 0 }, "metal": 2 }, { "kind": "effect", "value": "echo", "intensity": 40, "echo_delay": 300 }, { "kind": "keep", "value": "0%-50%" }, { "kind": "split", "value": "cada 1" }, { "kind": "convert", "value": "wav_8k" }, { "kind": "tags", "tags": { "title": "Cuña" } }]);
        // Los mismos pasos, dichos en la propia petición.
        let result = run(&engine, &json!({ "process": { "steps": steps } }), &emit).await.unwrap();
        let paths: Vec<&str> = result["paths"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(paths.len() == 4 && paths.iter().all(|p| p.ends_with(".wav") && voxi_files::file_name(p).starts_with("union_parte_0") && Path::new(p).is_file()), "{paths:?}");
        assert!((audio::duration(&engine.layout, Path::new(paths[0])).await - 1.0).abs() < 0.1);
        assert_eq!(audio::read_tags(&engine.layout, &json!({ "input_path": paths[0] })).await.unwrap()["tags"]["title"], "Cuña");
        assert!(report(&result).starts_with("Listo.") && report(&result).contains("4 audios"));
        assert!(!needs_audio(&json!({ "steps": steps })) && needs_audio(&json!({ "steps": [{ "kind": "merge", "value": "append", "files": ["/x/a.wav", ""] }] })));
        let quiet = run(&engine, &json!({ "process": { "steps": [{ "kind": "trim_start", "value": 0.5 }, { "kind": "trim_end", "value": 0.5 }] }, "input_path": files[0] }), &emit).await.unwrap()["path"].as_str().unwrap().to_string();
        let mut loud = Vec::new();
        for path in [&files[0], &quiet] { let raw = audio::ffmpeg_run(&engine.layout, vec!["-i".into(), path.clone(), "-ac".into(), "1".into(), "-f".into(), "s16le".into(), "pipe:1".into()], 60, "medir").await.unwrap(); loud.push(raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap() as f64); }
        assert!((loud[1] / loud[0] - 1.0).abs() < 0.1, "el volumen no cambia: {loud:?}");
        // Al ponerle etiquetas a lo que ha traído la persona se hace una copia: el original no cambia.
        run(&engine, &json!({ "process": { "steps": [{ "kind": "tags", "tags": { "title": "Otra" } }] }, "input_path": files[0] }), &emit).await.unwrap();
        assert!(audio::read_tags(&engine.layout, &json!({ "input_path": files[0] })).await.unwrap()["tags"]["title"].is_null());
        let store = &engine.voxi.processes;
        for bad in [json!({ "kind": "eq", "bands": { "eq_60": 0 } }), json!({ "kind": "split", "value": "a ojo" }), json!({ "kind": "merge", "value": "append", "files": ["/x/uno.wav"] }), json!({ "kind": "keep", "value": "9" }), json!({ "kind": "tags", "tags": {} })] { assert!(store.save(&json!({ "name": "malo del todo", "steps": [bad] })).unwrap_err().starts_with("Paso 1"), "{bad}"); }
        store.save(&json!({ "id": "e", "name": "voz de tele", "steps": [{ "kind": "eq", "bands": { "eq_60": "4,5" }, "metal": "" }, { "kind": "effect", "value": "echo", "intensity": "" }] })).unwrap();
        assert_eq!(store.get("e").unwrap()["steps"], json!([{ "kind": "eq", "value": null, "bands": { "eq_60": 4.5 } }, { "kind": "effect", "value": "echo" }]));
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
