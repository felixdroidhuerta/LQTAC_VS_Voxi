//! Qué hay de verdad en este equipo: motores, modelos, voces, perfiles y componentes. Lo usan el estado y el
//! catálogo del MCP, y Voxi lo lleva siempre en sus instrucciones para no responder de memoria.
use crate::engine::Engine;
use crate::paths::Layout;
use crate::tts::{self, MATXA, MELO_LANGUAGES, QWEN_LANGUAGES, QWEN_SPEAKERS};
use crate::voxi_args::{has, mentions, plain};
use serde_json::{json, Value};

const INSTALL: &str = "se instala en Configuración → Componentes opcionales";

pub fn azure_ready() -> bool {
    let set = |names: [&str; 2]| names.iter().any(|n| std::env::var(n).is_ok_and(|v| !v.trim().is_empty()));
    set(["SPEECH_KEY", "AZURE_SPEECH_KEY"]) && set(["SPEECH_REGION", "AZURE_SPEECH_REGION"])
}
fn local(layout: &Layout, venv: &str, script: &str) -> bool { layout.venv_python(venv).is_some() && layout.engine_script(script).exists() }
fn has_model(dir: std::path::PathBuf) -> bool { dir.join("openvino_talker_model.xml").is_file() }

pub fn qwen_ready(layout: &Layout) -> bool { local(layout, ".venv_qwen", "qwen_local_generate.py") && has_model(tts::qwen_customvoice_model(layout)) }
pub fn qwen_clone_ready(layout: &Layout) -> bool { local(layout, ".venv_qwen", "qwen_local_generate.py") && has_model(tts::qwen_openvino_model(layout)) }
pub fn melo_ready(layout: &Layout) -> bool { local(layout, ".venv_melo", "melo_local_generate.py") }
pub fn openvoice_ready(layout: &Layout) -> bool { local(layout, ".venv_melo", "openvoice_local_generate.py") }

/// Motor de voz listo para usarse. `clone` necesita al menos un motor de clonación.
pub fn engine_ready(layout: &Layout, id: &str) -> bool {
    match id {
        "edge" | "matxa" => true,
        "azure" => azure_ready(),
        "qwen" => qwen_ready(layout),
        "melo" => melo_ready(layout),
        "clone" => qwen_clone_ready(layout) || openvoice_ready(layout),
        _ => false,
    }
}
pub fn engine_name(id: &str) -> &'static str {
    match id { "edge" => "Edge TTS", "azure" => "Azure Speech", "qwen" => "Qwen TTS", "melo" => "MeloTTS", "matxa" => "Matxa", "openvoice" => "OpenVoice V2", "clone" => "el Clonador de voz", _ => "ese motor" }
}
/// Por qué no se puede usar un motor, dicho para la persona.
pub fn why_not(id: &str) -> String {
    if id == "azure" { "Azure Speech necesita tu clave y tu región; escríbelas en Generación de voz y genera desde allí".into() } else { format!("{} no está instalado en este equipo; {INSTALL}", engine_name(id)) }
}

/// Duración aproximada de un WAV por su cabecera (bytes por segundo y tamaño), sin abrir FFmpeg.
fn wav_seconds(path: &str) -> Option<f64> {
    use std::io::Read;
    let mut head = [0u8; 44];
    let mut file = std::fs::File::open(path).ok()?;
    file.read_exact(&mut head).ok()?;
    let rate = u32::from_le_bytes(head[28..32].try_into().ok()?) as f64;
    (&head[..4] == b"RIFF" && rate > 0.0).then_some((file.metadata().ok()?.len() as f64 - 44.0) / rate)
}

/// Perfiles de clonación con los motores que admite su muestra (si es larga, solo OpenVoice).
fn profiles(layout: &Layout) -> Vec<Value> {
    let raw = tts::read_profiles(layout);
    tts::list_profiles(layout).iter().map(|p| {
        let entry = &raw[p["name"].as_str().unwrap_or("")];
        // Sin copia para Qwen, este usa la muestra original y solo le sirve si dura de 3 a 12 segundos.
        let short = || wav_seconds(p["sample"].as_str().unwrap_or("")).is_none_or(|s| (3.0..=12.5).contains(&s));
        let engines: Vec<&str> = if entry["engines"]["qwen3_base"].is_object() || short() { vec!["qwen", "openvoice"] } else { vec!["openvoice"] };
        json!({ "name": p["name"], "language": p["language"], "engines": engines })
    }).collect()
}

pub fn collect(engine: &Engine) -> Value {
    let layout = &engine.layout;
    let stt = crate::stt::status(layout);
    let components: Vec<Value> = engine.components.status()["components"].as_array().cloned().unwrap_or_default().iter()
        .map(|c| json!({ "id": c["id"], "title": c["title"], "installed": c["installed"], "version": c["version"] })).collect();
    let voice = |id: &str, internet: bool, voices: Value, languages: Value| json!({ "id": id, "name": engine_name(id), "available": engine_ready(layout, id), "requires_internet": internet, "voices": voices, "languages": languages });
    json!({
        "engines": [
            voice("edge", true, json!("catálogo en línea"), json!("muchos idiomas")),
            voice("qwen", false, json!(QWEN_SPEAKERS), json!(QWEN_LANGUAGES)),
            voice("melo", false, json!(["ES", "EN", "FR", "ZH", "JP", "KR"]), json!(MELO_LANGUAGES)),
            voice("matxa", true, json!(MATXA.iter().flat_map(|(_, v)| v.iter()).collect::<Vec<_>>()), json!(["Català"])),
            voice("azure", true, Value::Null, Value::Null),
        ],
        "clone_engines": [
            { "id": "qwen", "name": "Qwen3 Base", "available": qwen_clone_ready(layout) },
            { "id": "openvoice", "name": "OpenVoice V2", "available": openvoice_ready(layout) },
        ],
        "profiles": profiles(layout),
        "transcription": [
            { "id": "whispercpp", "name": "Whisper.cpp", "available": stt["whispercpp"]["ready"], "models": stt["whispercpp"]["models"] },
            { "id": "fasterwhisper", "name": "faster-whisper", "available": stt["faster_whisper"]["ready"], "models": stt["faster_whisper"]["models"] },
        ],
        "components": components,
    })
}

fn list(v: &Value) -> String { v.as_array().map(|l| l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default() }

/// El inventario en pocas líneas, para las instrucciones de Voxi.
pub fn describe(inventory: &Value) -> String {
    let find = |group: &str, id: &str| inventory[group].as_array().and_then(|l| l.iter().find(|e| e["id"] == id)).cloned().unwrap_or_default();
    let state = |e: &Value| if e["available"] == true { "INSTALADO" } else { "NO INSTALADO" };
    let (qwen, melo) = (find("engines", "qwen"), find("engines", "melo"));
    let missing = format!(" Si lo piden o preguntan, di que no está y que {INSTALL}.");
    let mut out = String::from("ESTE EQUIPO (datos reales de ahora mismo):\n");
    out += "- Edge (engine edge): LISTO, en línea. Voces de España: es-ES-ElviraNeural, es-ES-AlvaroNeural, es-ES-XimenaNeural; hay más en voice_catalog.\n";
    out += &format!("- Qwen (engine qwen): {}, sin internet.{}\n", state(&qwen), if qwen["available"] == true { format!(" Voces: {}.", list(&qwen["voices"])) } else { missing.clone() });
    out += &format!("- MeloTTS (engine melo): {}, sin internet.{}\n", state(&melo), if melo["available"] == true { " Voces: ES, EN, FR, ZH, JP, KR.".to_string() } else { missing.clone() });
    out += "- Matxa (engine matxa): LISTO, en línea, solo catalán.\n";
    out += &format!("- Azure (engine azure): {}.\n", if azure_ready() { "LISTO, en línea" } else { "FALTA LA CLAVE del usuario" });
    for (label, group, ids) in [("Clonar voces", "clone_engines", ["qwen", "openvoice"]), ("Transcribir", "transcription", ["whispercpp", "fasterwhisper"])] {
        let parts: Vec<String> = ids.iter().map(|id| { let e = find(group, id); format!("{} ({id}) {}", e["name"].as_str().unwrap_or(id), state(&e)) }).collect();
        out += &format!("- {label}: {}.\n", parts.join("; "));
    }
    let profiles = inventory["profiles"].as_array().cloned().unwrap_or_default();
    if profiles.is_empty() { out += "- PERFILES de voz clonada: ninguno guardado todavía."; } else {
        let names: Vec<String> = profiles.iter().take(30).map(|p| format!("«{}»{}", p["name"].as_str().unwrap_or("").chars().take(60).collect::<String>(), if p["engines"].as_array().is_some_and(|e| e.len() == 1) { " (solo openvoice)" } else { "" })).collect();
        let more = if profiles.len() > 30 { format!(" y {} más (voice_list_clone_profiles)", profiles.len() - 30) } else { String::new() };
        out += &format!("- PERFILES de voz clonada: {}{more}.", names.join(", "));
    }
    if out.contains("NO INSTALADO") { out += &format!("\nLo que pone NO INSTALADO no se puede usar: dilo y explica que {INSTALL}."); }
    out
}

/// Contesta «¿qué motores tengo?», «¿está instalado OpenVoice?» o «dime mis perfiles» con los datos. None si pregunta otra cosa.
pub fn answer(inventory: &Value, said: &str) -> Option<String> {
    let text = plain(said);
    let asks = said.contains('?') || ["que", "cuales", "cuantos", "dime", "tengo", "lista", "listame", "ensename", "muestrame", "hay"].iter().any(|w| text.starts_with(&format!("{w} ")));
    // «Cómo», «cuál es mejor» o «qué voces» son otras preguntas, y con dos puntos suele ser una petición.
    if !asks || said.contains(':') || has(&text, &["voces", "como", "mejor", "recom", "diferen", "sirve", "genera", "borr", "proyect", "idioma", "crear", "creo", "por"]) { return None; }
    let present = has(&text, &["instalad", "dispon", "tengo", "tienes", "hay", "usar", "guardad", "funciona"]);
    let names = |l: Vec<String>| match l.split_last() { Some((last, rest)) if !rest.is_empty() => format!("{} y {last}", rest.join(", ")), Some((last, _)) => last.clone(), None => String::new() };
    let of = |group: &str, ready: bool| -> Vec<String> { inventory[group].as_array().into_iter().flatten().filter(|e| (e["available"] == true) == ready).filter_map(|e| e["name"].as_str().map(str::to_string)).collect() };

    let known: [(&str, &str, &str, &[&str]); 8] = [("engines", "qwen", "Qwen TTS", &["qwen", "qwen3"]), ("engines", "melo", "MeloTTS", &["melo", "melotts"]), ("clone_engines", "openvoice", "OpenVoice V2", &["openvoice", "open voice"]), ("transcription", "whispercpp", "Whisper.cpp", &["whisper cpp", "whispercpp"]), ("transcription", "fasterwhisper", "faster-whisper", &["faster", "faster whisper", "fasterwhisper"]), ("engines", "edge", "Edge TTS", &["edge"]), ("engines", "matxa", "Matxa", &["matxa"]), ("engines", "azure", "Azure Speech", &["azure"])];
    let asked: Vec<_> = known.iter().filter(|(_, _, _, words)| words.iter().any(|w| mentions(&text, w))).collect();
    if !asked.is_empty() {
        if !present || has(&text, &["modelo"]) { return None; }
        return Some(asked.iter().map(|(group, id, name, _)| {
            let ready = inventory[*group].as_array().into_iter().flatten().any(|e| e["id"] == *id && e["available"] == true);
            match (ready, *id) { (true, "edge" | "matxa" | "azure") => format!("Sí, puedes usar {name}; necesita internet."), (true, _) => format!("Sí, {name} está instalado y listo para usar."), (false, "azure") => why_not("azure") + ".", (false, _) => format!("No, {name} no está instalado; {INSTALL}.") }
        }).collect::<Vec<_>>().join(" "));
    }
    let everything = present && (has(&text, &["component"]) || mentions(&text, "que tengo instalado") || mentions(&text, "que hay instalado") || mentions(&text, "que tienes instalado"));
    let (engines, profiles) = (has(&text, &["motores"]) || (present && has(&text, &["motor"])), has(&text, &["perfil"]) && (present || has(&text, &["perfiles"])));
    if !everything && !engines && !profiles { return None; }
    let mut out = Vec::new();
    if everything || engines {
        out.push(format!("Para generar voz puedes usar {}.", names(of("engines", true))));
        let (clone, stt) = (of("clone_engines", true), of("transcription", true));
        if !clone.is_empty() { out.push(format!("Para clonar, {}.", names(clone))); }
        if !stt.is_empty() { out.push(format!("Para transcribir, {}.", names(stt))); }
        let mut missing: Vec<String> = of("engines", false).into_iter().filter(|n| n != "Azure Speech").collect();
        missing.extend(of("clone_engines", false)); missing.extend(of("transcription", false));
        if !missing.is_empty() { out.push(format!("No tienes {}: se instalan en Configuración → Componentes opcionales.", names(missing).replace(" y ", " ni "))); }
        if of("engines", false).iter().any(|n| n == "Azure Speech") { out.push("Azure Speech necesita tu clave.".into()); }
    }
    if everything || profiles {
        let list: Vec<String> = inventory["profiles"].as_array().into_iter().flatten().map(|p| format!("«{}»{}", p["name"].as_str().unwrap_or(""), if p["engines"].as_array().is_some_and(|e| e.len() == 1) { " (solo con OpenVoice)" } else { "" })).collect();
        out.push(if list.is_empty() { "No tienes ningún perfil de voz clonada. Adjúntame un audio con 📎 y dime «crea un perfil», o hazlo en Clonador de voz.".into() } else { format!("{} de voz clonada: {}.", if list.len() == 1 { "Tienes un perfil".to_string() } else { format!("Tienes {} perfiles", list.len()) }, names(list)) });
    }
    Some(out.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dice_lo_que_hay_de_verdad() {
        let dir = tempfile::tempdir().unwrap();
        let put = |p: &str, bytes: &[u8]| { let f = dir.path().join(p); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, bytes).unwrap(); };
        let engine = Engine::new(Layout::from_root(dir.path(), true));
        let empty = describe(&collect(&engine));
        assert!(empty.contains("MeloTTS (engine melo): NO INSTALADO") && empty.contains("ninguno guardado") && empty.contains("Componentes opcionales"), "{empty}");
        put("engine/runtime/.venv_melo/bin/python3", b""); put("engine/runtime/.venv_melo/Scripts/python.exe", b"");
        put("engine/app/melo_local_generate.py", b""); put("engine/app/openvoice_local_generate.py", b"");
        // Muestra de 20 s (100 bytes por segundo): solo sirve para OpenVoice.
        let mut wav = b"RIFF".to_vec(); wav.resize(28, 0); wav.extend(100u32.to_le_bytes()); wav.resize(44 + 2000, 0);
        put("data/voices/samples/larga.wav", &wav);
        put("data/voices/profiles.json", json!({ "Marta": { "sample": "samples/larga.wav" } }).to_string().as_bytes());
        let now = collect(&engine);
        assert_eq!(now["profiles"][0]["engines"], json!(["openvoice"]));
        let text = describe(&now);
        let say = |q: &str| answer(&now, q);
        assert_eq!(say("¿tengo instalado openvoice?").unwrap(), "Sí, OpenVoice V2 está instalado y listo para usar.");
        assert!(say("¿puedo usar Qwen?").unwrap().starts_with("No, Qwen TTS no está instalado"));
        assert_eq!(say("dime los perfiles de voz que tengo").unwrap(), "Tienes un perfil de voz clonada: «Marta» (solo con OpenVoice).");
        let engines = say("¿Qué motores y perfiles tengo?").unwrap();
        assert!(engines.contains("Edge TTS, MeloTTS y Matxa") && engines.contains("No tienes Qwen TTS") && engines.contains("«Marta»"), "{engines}");
        for other in ["¿qué voces tiene qwen?", "¿cómo instalo Qwen?", "genera con qwen: hola", "¿qué motor es mejor?", "¿cuánto dura el audio?", "¿qué proyectos tengo?", "convierte el audio activo a mp3"] { assert_eq!(say(other), None, "{other}"); }
        assert!(text.contains("MeloTTS (engine melo): INSTALADO") && text.contains("OpenVoice V2 (openvoice) INSTALADO") && text.contains("«Marta» (solo openvoice)") && text.contains("Qwen (engine qwen): NO INSTALADO"), "{text}");
    }
}
