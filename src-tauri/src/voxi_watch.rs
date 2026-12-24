//! «Te lo enseño»: la persona hace en el programa lo que Voxi no ha entendido y Voxi apunta los pasos. Un solo paso se
//! guarda como expresión del vocabulario; varios, como proceso, que se repasa antes de guardar.
use crate::voxi_args::{mentions, plain};
use crate::voxi_guide::{self, Entry};
use crate::voxi_processes::{label, MAX_STEPS};
use serde_json::{json, Value};

pub struct Watch { said: String, steps: Vec<Value>, lost: Vec<&'static str> }

/// «Te lo enseño», «toma nota», «lo hago yo»…
pub fn asks(said: &str) -> bool {
    let text = plain(said);
    text.split(' ').count() <= 9 && !said.contains('?') && ["te lo enseno", "te enseno", "mira como lo hago", "mira como se hace", "fijate en lo que hago", "fijate como lo hago", "toma nota", "lo hago yo"].iter().any(|w| mentions(&text, w))
}
/// Ya ha terminado de enseñarlo.
pub fn finishes(said: &str) -> bool { ["ya esta", "listo", "ya", "terminado", "he terminado", "ya he terminado", "eso es todo", "hecho", "fin"].contains(&plain(said).as_str()) }

fn round(n: f64) -> f64 { (n * 100.0).round() / 100.0 }
/// Los pasos de proceso que equivalen a una operación hecha en la ventana, y lo que no se puede repetir así.
fn steps_of(op: &str, p: &Value) -> (Vec<Value>, Vec<&'static str>) {
    let step = |kind: &str, value: Value| json!({ "kind": kind, "value": value });
    let (mut steps, mut lost) = (Vec::new(), Vec::new());
    match op {
        "audio:render" => {
            let duration = p["duration"].as_f64().unwrap_or(f64::MAX);
            let mut cuts: Vec<[f64; 2]> = p["cuts"].as_array().into_iter().flatten().filter_map(|c| Some([c[0].as_f64()?, c[1].as_f64()?])).filter(|[a, b]| b > a).collect();
            // Del final hacia el principio: así un recorte no mueve los segundos del siguiente.
            cuts.sort_by(|a, b| b[0].total_cmp(&a[0]));
            for [a, b] in cuts { steps.push(if a < 0.05 { step("trim_start", json!(round(b))) } else if b > duration - 0.05 { step("trim_end", json!(round(duration - a))) } else { step("cut", json!(format!("{}-{}", round(a), round(b)))) }); }
            let volume = p["volume"].as_f64().unwrap_or(0.0);
            if volume.abs() >= 0.01 { steps.push(step("volume", json!(volume))); }
            for (id, flag) in [("radio", "radio_enabled"), ("echo", "echo_enabled"), ("robot", "robot_enabled"), ("bitcrusher", "crusher_enabled"), ("warm", "")] { if p["effect"] == id || p["fx"][flag] == true { steps.push(step("effect", json!(id))); } }
            if p["fx"]["eq_enabled"] == true { lost.push("el ecualizador"); }
        }
        "audio:convert" => steps.push(step("convert", p["profile"].clone())),
        "stt:transcribe" => steps.push(step("transcribe", Value::Null)),
        "voice:generate" | "voice:generateEdge" | "clone:generate" => {
            let engine = if op == "clone:generate" { "clone" } else { p["engine"].as_str().unwrap_or("edge") };
            let voice = p[if engine == "clone" { "profile" } else { "voice" }].as_str().unwrap_or("");
            let rate = p["rate"].as_f64().or_else(|| p["rate"].as_str().and_then(|r| r.trim_end_matches('%').parse().ok())).unwrap_or(0.0);
            let mut s = step("generate", json!(format!("{engine}|{voice}")));
            s["text"] = json!("");
            s["rate"] = json!(rate);
            steps.push(s);
        }
        "audio:split" => lost.push("dividir"),
        "audio:merge" => lost.push("unir audios"),
        _ => {}
    }
    (steps, lost)
}
/// El paso dicho con palabras que Voxi entiende sin el modelo.
fn in_words(step: &Value) -> Option<String> {
    let n = step["value"].as_f64().unwrap_or(0.0);
    let text = step["value"].as_str().unwrap_or("");
    match step["kind"].as_str()? {
        "effect" => voxi_guide::in_words("voice_render_audio", &json!({ "effect": text })),
        "volume" => voxi_guide::in_words("voice_render_audio", &json!({ "volume": n })),
        "convert" => voxi_guide::in_words("voice_convert_audio", &json!({ "profile": text })),
        "transcribe" => Some("transcribe".into()),
        "trim_start" => Some(format!("quita los primeros {n} segundos")),
        "trim_end" => Some(format!("quita los últimos {n} segundos")),
        "cut" => text.split_once('-').map(|(a, b)| format!("quita del segundo {a} al {b}")),
        _ => None,
    }
}

impl Watch {
    pub fn new(said: &str) -> Watch { Watch { said: said.trim().to_string(), steps: Vec::new(), lost: Vec::new() } }
    /// Apunta lo que se acaba de hacer y devuelve cómo contarlo.
    pub fn note(&mut self, op: &str, payload: &Value) -> Vec<String> {
        let (steps, lost) = steps_of(op, payload);
        let mut told: Vec<String> = steps.iter().take(MAX_STEPS - self.steps.len()).map(label).collect();
        self.steps.extend(steps);
        self.steps.truncate(MAX_STEPS);
        for l in lost { told.push(format!("Esto no lo puedo repetir: {l}")); if !self.lost.contains(&l) { self.lost.push(l); } }
        told
    }
    /// Respuesta con lo aprendido: una línea para el vocabulario o el borrador de un proceso. Nada se guarda todavía.
    pub fn finish(self, own: &[Entry]) -> Value {
        let lost = if self.lost.is_empty() { String::new() } else { format!(" No puedo apuntar {}: tendrás que hacerlo tú.", self.lost.join(" ni ")) };
        if self.steps.is_empty() { return json!({ "reply": format!("No he visto ningún paso que pueda repetir.{lost}"), "pending": null }); }
        if let ([step], true) = (self.steps.as_slice(), self.lost.is_empty()) {
            if let Some((from, to)) = in_words(step).and_then(|w| voxi_guide::lesson(&self.said, &w, own)) {
                return json!({ "reply": format!("He visto esto: {}.", label(step)), "pending": null, "lesson": { "from": from, "to": to } });
            }
        }
        let name: String = voxi_guide::split_text(&self.said).0.trim().trim_end_matches(['.', ',', '!']).chars().take(40).collect();
        let many = if self.steps.len() == 1 { "este paso".into() } else { format!("estos {} pasos", self.steps.len()) };
        json!({ "reply": format!("He apuntado {many}. Repásalos y pulsa «Guardar»; después bastará con que me digas el nombre.{lost}"), "pending": null, "process": { "name": name, "steps": self.steps } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fx() -> Value { json!({ "intensity": 50, "radio_enabled": false, "eq_enabled": false }) }
    #[test]
    fn un_paso_es_una_expresion_y_varios_un_proceso() {
        let mut one = Watch::new("déjamelo niquelado");
        assert_eq!(one.note("audio:render", &json!({ "duration": 4.0, "cuts": [], "volume": 0, "effect": "warm", "fx": fx() })), ["Poner efecto Voz cálida"]);
        assert_eq!(one.finish(&[])["lesson"], json!({ "from": "déjamelo niquelado", "to": "pon efecto cálida" }));

        let mut many = Watch::new("Déjamelo niquelado.");
        many.note("audio:render", &json!({ "duration": 10.0, "cuts": [[0, 1.5], [4, 5], [9, 10]], "volume": 20, "effect": "radio", "fx": { "radio_enabled": true } }));
        many.note("audio:analyze", &json!({}));
        many.note("audio:convert", &json!({ "profile": "wav_8k" }));
        let r = many.finish(&[]);
        let kinds: Vec<&str> = r["process"]["steps"].as_array().unwrap().iter().map(|s| s["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["trim_end", "cut", "trim_start", "volume", "effect", "convert"]);
        assert_eq!((&r["process"]["name"], &r["process"]["steps"][0]["value"], &r["process"]["steps"][1]["value"]), (&json!("Déjamelo niquelado"), &json!(1.0), &json!("4-5")));
        assert!(r["lesson"].is_null());
    }
    #[test]
    fn dice_lo_que_no_puede_repetir() {
        let mut w = Watch::new("trocea");
        assert_eq!(w.note("audio:split", &json!({})), ["Esto no lo puedo repetir: dividir"]);
        assert!(w.finish(&[])["reply"].as_str().unwrap().contains("No puedo apuntar dividir"));
        let mut w = Watch::new("la cuña");
        w.note("voice:generate", &json!({ "engine": "edge", "voice": "es-ES-AlvaroNeural", "rate": "+10%", "text": "secreto" }));
        let r = w.finish(&[]);
        assert_eq!(r["process"]["steps"][0], json!({ "kind": "generate", "value": "edge|es-ES-AlvaroNeural", "text": "", "rate": 10.0 }));
        assert!(asks("te lo enseño") && asks("mira cómo lo hago yo") && !asks("¿te enseño?") && finishes("Ya está.") && !finishes("ya está bajito"));
    }
}
