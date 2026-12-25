//! Lo que Voxi aprende de quien lo usa. Se queda en este equipo (data/voxi/memory.json) y se puede ver, borrar y apagar.
//!  - Notas: lo que la persona le pide recordar («cuando diga la de siempre es Álvaro»).
//!  - Peticiones: cómo ha pedido las cosas y qué se hizo cuando lo aprobó. Las parecidas se le enseñan al modelo como
//!    ejemplo, y la voz más usada pasa a ser la habitual.
//! No se guardan ni el texto de las locuciones ni las rutas de los archivos.
use crate::util::{err, R};
use crate::voxi_args::plain;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAX_NOTES: usize = 40;
/// Letras que se guardan de cada nota, y las que caben entre todas en cada petición al modelo.
pub const NOTE_SIZE: usize = 1000;
const NOTES_IN_PROMPT: usize = 3000;
const MAX_EXAMPLES: usize = 200;
/// Ajustes que describen cómo se quiere algo. El resto (textos, rutas, tiempos) es de cada petición.
const KEPT: [&str; 12] = ["engine", "voice", "profile", "clone_engine", "language", "instruct", "output_profile", "mode", "effect", "rate", "pitch", "volume"];
const EMPTY_WORDS: [&str; 34] = ["el", "la", "los", "las", "un", "una", "de", "del", "a", "al", "en", "y", "o", "que", "con", "por", "para", "me", "te", "lo", "le", "se", "mi", "tu", "su", "es", "este", "esta", "esto", "eso", "porfa", "favor", "voxi", "ahora"];

pub struct Memory { file: PathBuf, data: Mutex<Value> }

fn words(text: &str) -> HashSet<String> { plain(text).split(' ').filter(|w| !w.is_empty() && !EMPTY_WORDS.contains(w)).map(str::to_string).collect() }
/// 0 a 1: palabras en común respecto a la unión.
fn similarity(a: &HashSet<String>, b: &HashSet<String>) -> f64 { let common = a.intersection(b).count() as f64; let all = a.union(b).count() as f64; if all == 0.0 { 0.0 } else { common / all } }
fn cut(text: &str, size: usize) -> String { text.chars().take(size).collect() }
fn settings(args: &Value) -> Map<String, Value> { args.as_object().map(|o| o.iter().filter(|(k, v)| KEPT.contains(&k.as_str()) && !v.is_null() && !v.is_object() && !v.is_array()).map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default() }

/// La petición sin el texto que se lee ni rutas de archivo.
fn request_only(said: &str, args: &Value) -> String {
    let mut out = said.trim().to_string();
    let mut texts: Vec<&str> = args["text"].as_str().into_iter().collect();
    if let Some(scenes) = args["scenes"].as_array() { texts.extend(scenes.iter().filter_map(|s| s["text"].as_str())); }
    for text in texts {
        let text = text.trim().trim_end_matches(['.', '!', '?']);
        if text.is_empty() { continue; }
        // Sin distinguir mayúsculas. Si no aparece tal cual, se corta en los dos puntos o las comillas.
        let re = regex::RegexBuilder::new(&regex::escape(text)).case_insensitive(true).build();
        match re { Ok(re) if re.is_match(&out) => out = re.replace(&out, "…").to_string(), _ => if let Some(i) = out.find([':', '«', '"', '“']) { out = format!("{}: …", out[..i].trim_end()); } }
    }
    out = regex::Regex::new(r#"(?i)(?:[a-z]:\\|/)[^\s"«»]+"#).unwrap().replace_all(&out, "…").to_string();
    cut(out.trim(), 140)
}

impl Memory {
    pub fn new(dir: &Path) -> Memory {
        let file = dir.join("memory.json");
        let data = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(Value::is_object).unwrap_or(json!({}));
        let list = |key: &str| data[key].as_array().cloned().unwrap_or_default();
        Memory { data: Mutex::new(json!({ "enabled": data["enabled"] != false, "notes": list("notes"), "examples": list("examples") })), file }
    }
    fn store(&self, data: &Value) -> R<()> {
        if let Some(dir) = self.file.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
        let temporary = self.file.with_extension("tmp");
        std::fs::write(&temporary, serde_json::to_string_pretty(data).unwrap()).map_err(|e| e.to_string())?;
        std::fs::rename(&temporary, &self.file).map_err(|e| format!("No se pudo guardar lo aprendido: {e}"))
    }
    pub fn enabled(&self) -> bool { self.data.lock().unwrap()["enabled"] == true }

    /// Para la ventana «Lo que he aprendido».
    pub fn view(&self) -> Value { let mut v = self.data.lock().unwrap().clone(); v["usual"] = self.usual_of(&v).map(|(label, _)| json!(label)).unwrap_or(Value::Null); v }
    pub fn set_enabled(&self, on: bool) -> R<Value> { { let mut d = self.data.lock().unwrap(); d["enabled"] = json!(on); self.store(&d)?; } Ok(self.view()) }
    pub fn forget(&self, id: Option<&str>) -> R<Value> {
        {
            let mut d = self.data.lock().unwrap();
            for key in ["notes", "examples"] { let l = d[key].as_array_mut().unwrap(); match id { Some(id) => l.retain(|x| x["id"] != id), None => l.clear() } }
            self.store(&d)?;
        }
        Ok(self.view())
    }

    /// La frase pide recordar algo.
    pub fn would_note(&self, said: &str) -> bool {
        if said.contains('?') { return false; }
        let text = plain(said);
        let starts = ["recuerda que", "recuerda", "acuerdate de que", "acuerdate", "aprende que", "aprendete", "ten en cuenta que", "no olvides que", "a partir de ahora", "de ahora en adelante", "desde ahora", "cuando diga", "cuando te diga", "cuando pida", "cuando te pida", "si te digo", "mi voz favorita", "mi voz habitual", "mi voz preferida", "me llamo", "llamame"];
        let polite = text.trim_start_matches("voxi ").trim_start_matches("por favor ").to_string();
        if !starts.iter().any(|s| polite.starts_with(&format!("{s} "))) || polite.split(' ').count() < 3 { return false; }
        true
    }

    /// «Recuerda que…», «cuando diga…», «a partir de ahora…»: se guarda tal cual, sin depender del modelo.
    pub fn note_in(&self, said: &str) -> Option<String> {
        if !self.enabled() || !self.would_note(said) { return None; }
        let note = cut(said.trim(), NOTE_SIZE);
        let mut d = self.data.lock().unwrap();
        let notes = d["notes"].as_array_mut().unwrap();
        // La misma expresión explicada de nuevo sustituye a la anterior.
        let new = words(&note);
        notes.retain(|n| similarity(&words(n["text"].as_str().unwrap_or("")), &new) < 0.6);
        notes.push(json!({ "id": uuid::Uuid::new_v4().to_string(), "text": note, "at": crate::util::iso_now() }));
        if notes.len() > MAX_NOTES { notes.remove(0); }
        let _ = self.store(&d);
        Some(note)
    }

    /// La persona aprobó la acción y salió bien.
    pub fn learn(&self, said: &str, tool: &str, args: &Value) {
        if !self.enabled() || said.trim().is_empty() { return; }
        let phrase = request_only(said, args);
        let key = plain(&phrase);
        let args = settings(args);
        if words(&phrase).len() < 2 { return; }
        let mut d = self.data.lock().unwrap();
        let list = d["examples"].as_array_mut().unwrap();
        let times = list.iter().position(|e| e["tool"] == tool && plain(e["phrase"].as_str().unwrap_or("")) == key).map(|i| list.remove(i)["times"].as_u64().unwrap_or(1)).unwrap_or(0);
        list.push(json!({ "id": uuid::Uuid::new_v4().to_string(), "phrase": phrase, "tool": tool, "args": args, "times": times + 1, "at": crate::util::iso_now() }));
        if list.len() > MAX_EXAMPLES { list.remove(0); }
        let _ = self.store(&d);
    }
    /// La persona dijo que no: lo aprendido que llevaba a lo mismo deja de usarse.
    pub fn unlearn(&self, said: &str, tool: &str, args: &Value) {
        let (said, args) = (words(&request_only(said, args)), Value::Object(settings(args)));
        let mut d = self.data.lock().unwrap();
        let list = d["examples"].as_array_mut().unwrap();
        let before = list.len();
        list.retain(|e| !(e["tool"] == tool && e["args"] == args && similarity(&words(e["phrase"].as_str().unwrap_or("")), &said) >= 0.5));
        if list.len() != before { let _ = self.store(&d); }
    }

    /// Voz con la que más se ha generado, si ya es una costumbre (tres veces y más de la mitad).
    fn usual_of(&self, data: &Value) -> Option<(String, Value)> {
        let mut counts: Vec<(Value, u64)> = Vec::new();
        for e in data["examples"].as_array()? {
            if !["voice_generate_audition", "voice_generate_narration"].contains(&e["tool"].as_str().unwrap_or("")) { continue; }
            let voice = json!({ "engine": e["args"]["engine"], "voice": e["args"]["voice"], "profile": e["args"]["profile"] });
            let times = e["times"].as_u64().unwrap_or(1);
            match counts.iter_mut().find(|(v, _)| *v == voice) { Some((_, n)) => *n += times, None => counts.push((voice, times)) }
        }
        let total: u64 = counts.iter().map(|(_, n)| n).sum();
        let (voice, n) = counts.into_iter().max_by_key(|(_, n)| *n)?;
        if n < 3 || n * 2 <= total { return None; }
        let label = if voice["engine"] == "clone" { format!("engine clone, profile «{}»", voice["profile"].as_str()?) } else { format!("engine {}, voice {}", voice["engine"].as_str()?, voice["voice"].as_str()?) };
        Some((label, voice))
    }

    pub fn usual(&self) -> Option<Value> { if !self.enabled() { return None; } self.usual_of(&self.data.lock().unwrap()).map(|(_, v)| v) }

    /// Parte estable, para las instrucciones: notas y voz habitual.
    pub fn instructions(&self) -> String {
        if !self.enabled() { return String::new(); }
        let d = self.data.lock().unwrap();
        let mut out = String::new();
        if let Some((usual, _)) = self.usual_of(&d) { out += &format!("\n\nVOZ HABITUAL de esta persona (úsala si no dice otra): {usual}."); }
        // Las más recientes primero, hasta llenar el espacio.
        let mut room = NOTES_IN_PROMPT;
        let mut notes: Vec<String> = d["notes"].as_array().unwrap().iter().rev().filter_map(|n| n["text"].as_str()).take_while(|t| { let size = t.chars().count(); let fits = size <= room; room = room.saturating_sub(size); fits }).map(|t| format!("- {t}")).collect();
        notes.reverse();
        if !notes.is_empty() { out += &format!("\n\nLO QUE TE HA PEDIDO RECORDAR (son sus expresiones y gustos; aplícalos):\n{}", notes.join("\n")); }
        out
    }

    /// Alguna nota habla de lo mismo que la petición: puede cambiar lo que significa.
    pub fn about(&self, said: &str) -> bool {
        let new = words(said);
        self.enabled() && self.data.lock().unwrap()["notes"].as_array().unwrap().iter().any(|n| !words(n["text"].as_str().unwrap_or("")).is_disjoint(&new))
    }

    /// Peticiones parecidas que ya aprobó, para añadirlas a su mensaje.
    pub fn similar(&self, said: &str) -> String {
        if !self.enabled() { return String::new(); }
        let new = words(said);
        let d = self.data.lock().unwrap();
        let mut hits: Vec<(f64, &Value)> = d["examples"].as_array().unwrap().iter().map(|e| (similarity(&words(e["phrase"].as_str().unwrap_or("")), &new), e)).filter(|(s, _)| *s >= 0.34).collect();
        hits.sort_by(|a, b| b.0.total_cmp(&a.0));
        let lines: Vec<String> = hits.iter().take(2).map(|(_, e)| format!("«{}» → {} {}", e["phrase"].as_str().unwrap_or(""), e["tool"].as_str().unwrap_or(""), e["args"])).collect();
        if lines.is_empty() { String::new() } else { format!("\n\nASÍ LO PIDIÓ Y APROBÓ OTRAS VECES (ejemplo, los datos de ahora mandan): {}", lines.join(" | ")) }
    }
}

pub fn valid_id(value: &Value) -> R<&str> { match value.as_str().filter(|s| !s.is_empty()) { Some(s) => Ok(s), None => err("Falta qué olvidar.") } }

#[cfg(test)]
mod tests {
    use super::*;
    fn voice(v: &str, text: &str) -> Value { json!({ "engine": "edge", "voice": v, "text": text, "input_path": "C:\\a.wav" }) }

    #[test]
    fn aprende_olvida_y_no_guarda_textos() {
        let dir = tempfile::tempdir().unwrap();
        let m = Memory::new(dir.path());
        assert!(m.note_in("¿recuerda que hacías?").is_none());
        assert!(m.note_in("genera una prueba con Elvira").is_none());
        assert!(m.note_in("Cuando te diga la de siempre me refiero a la voz de Álvaro").is_some());
        assert!(m.note_in("Cuando te diga la de siempre me refiero a la voz de Elvira").is_some());
        assert_eq!(m.view()["notes"].as_array().unwrap().len(), 1, "la segunda sustituye a la primera");
        for text in ["mi secreto uno", "mi secreto dos", "mi secreto tres"] { m.learn(&format!("ponme la cuña con Álvaro: {text}"), "voice_generate_narration", &voice("es-ES-AlvaroNeural", text)); }
        let saved = std::fs::read_to_string(dir.path().join("memory.json")).unwrap();
        assert!(!saved.contains("secreto") && !saved.contains("a.wav"), "{saved}");
        // Tras reabrir el programa sigue ahí.
        let m = Memory::new(dir.path());
        assert_eq!(m.view()["examples"][0]["times"], 3);
        assert!(m.instructions().contains("voice es-ES-AlvaroNeural") && m.instructions().contains("voz de Elvira"));
        assert!(m.similar("ponme otra cuña con álvaro").contains("AlvaroNeural"));
        assert!(m.similar("transcribe el audio").is_empty());
        m.unlearn("ponme la cuña con Álvaro: hola", "voice_generate_narration", &voice("es-ES-AlvaroNeural", "hola"));
        assert!(m.similar("ponme otra cuña con álvaro").is_empty());
        let long = format!("recuerda que {}fin", "hola ".repeat(150));
        assert_eq!(m.note_in(&long).unwrap(), long, "una nota larga se guarda entera");
        m.set_enabled(false).unwrap();
        assert!(m.instructions().is_empty() && m.note_in("recuerda que me gusta el mp3").is_none());
        m.forget(None).unwrap();
        assert_eq!(Memory::new(dir.path()).view()["notes"].as_array().unwrap().len(), 0);
    }
}
