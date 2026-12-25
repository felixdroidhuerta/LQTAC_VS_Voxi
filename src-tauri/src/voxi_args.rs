//! Revisión de lo que pide el modelo antes de enseñarlo o ejecutarlo. Un modelo pequeño acierta con la herramienta
//! pero se equivoca en los detalles (rutas, nombres de voz, formatos): aquí se corrige lo que tiene una única
//! lectura razonable y, si no se puede hacer, se devuelve el motivo para que Voxi se lo cuente a la persona.
use crate::engine::Engine;
use crate::inventory;
use crate::tts::{self, MATXA, MELO_LANGUAGES, QWEN_LANGUAGES, QWEN_SPEAKERS};
use crate::util::{err, R};
use crate::voxi_files::{self, Files};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Minúsculas, sin tildes y con los signos convertidos en espacios.
pub fn plain(text: &str) -> String {
    let folded: String = text.to_lowercase().chars().map(|c| match c {
        'á' | 'à' | 'ä' | 'â' => 'a', 'é' | 'è' | 'ë' | 'ê' => 'e', 'í' | 'ì' | 'ï' | 'î' => 'i', 'ó' | 'ò' | 'ö' | 'ô' => 'o', 'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n', 'ç' => 'c', c if c.is_alphanumeric() => c, _ => ' ',
    }).collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// `phrase` aparece en `text` como palabras enteras (los dos ya normalizados).
pub fn mentions(text: &str, phrase: &str) -> bool { !phrase.is_empty() && format!(" {text} ").contains(&format!(" {phrase} ")) }

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let t = s.trim().trim_start_matches('+').replace(',', ".");
            if let Some((m, sec)) = t.split_once(':') { return Some(m.trim().parse::<f64>().ok()? * 60.0 + sec.trim().parse::<f64>().ok()?); }
            t.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().ok()
        }
        _ => None,
    }
}

/// Ruta real de un audio: la que da el modelo si existe, un archivo de salida con ese nombre, el adjunto o el audio activo.
fn audio_path(engine: &Engine, value: &Value, files: &Files, said: &str) -> R<String> {
    let given = value.as_str().map(str::trim).unwrap_or("");
    let active = files.active(said).filter(|a| Path::new(a).is_file());
    // Con varios adjuntos, el que nombra la persona manda sobre el que ha puesto el modelo.
    if files.attached.len() > 1 { if let Some(a) = active.filter(|a| files.attached.iter().any(|f| f == a)) { return Ok(a.to_string()); } }
    if let Some(name) = Path::new(given).file_name().filter(|_| !given.is_empty()) {
        let name = name.to_string_lossy().to_string();
        let named = name.contains('.') && mentions(said, &plain(&name));
        // Acaba de adjuntar un audio: es ese, salvo que nombre otro.
        if let (true, false, [only]) = (files.fresh, named, &files.attached[..]) { if active == Some(only) { return Ok(only.clone()); } }
        if Path::new(given).is_file() { return Ok(given.to_string()); }
        if let Some(found) = files.attached.iter().find(|p| voxi_files::file_name(p) == name) { return Ok(found.clone()); }
        let outputs = &engine.layout.outputs;
        let mut places: Vec<PathBuf> = vec![outputs.join(&name), outputs.join("mcp").join(&name)];
        if let Some(dir) = active.and_then(|a| Path::new(a).parent()) { places.push(dir.join(&name)); }
        if let Some(found) = places.into_iter().find(|p| p.is_file()) { return Ok(found.to_string_lossy().to_string()); }
        // La persona nombró ese archivo: no se cambia por otro.
        if named { return err(format!("No encuentro el archivo {name}. Adjúntalo con 📎 o ábrelo en el Editor de audio y te ayudo con él.")); }
    }
    match active { Some(a) => Ok(a.to_string()), None => err(files.missing()) }
}

/// Voz de Edge a partir de un nombre suelto («Elvira», «alvaro»). Prefiere España, luego español y luego el resto.
fn edge_voice(voices: &[String], wanted: &str) -> Option<String> {
    let lower = wanted.trim().to_lowercase();
    if let Some(v) = voices.iter().find(|v| v.to_lowercase() == lower) { return Some(v.clone()); }
    let name = plain(wanted.rsplit('-').next().unwrap_or(wanted)).replace("multilingual", "").replace("neural", "");
    let name = name.trim();
    if name.is_empty() { return None; }
    let mut hits: Vec<&String> = voices.iter().filter(|v| spoken_name(v) == name).collect();
    hits.sort_by_key(|v| if v.starts_with("es-ES") { 0 } else if v.starts_with("es-") { 1 } else { 2 });
    hits.first().map(|v| v.to_string())
}
fn spoken_name(voice: &str) -> String { plain(voice.rsplit('-').next().unwrap_or("")).replace("multilingual", "").replace("neural", "") }

fn language_for(engine: &str, value: &str) -> Option<&'static str> {
    let code = match plain(value).as_str() {
        "es" | "es es" | "espanol" | "spanish" | "castellano" => 0, "en" | "en us" | "en gb" | "english" | "ingles" => 1, "fr" | "francais" | "french" | "frances" => 2,
        "zh" | "chinese" | "chino" | "中文" => 3, "ja" | "jp" | "japanese" | "japones" | "日本語" => 4, "ko" | "kr" | "korean" | "coreano" | "한국어" => 5,
        "pt" | "portuguese" | "portugues" => 6, "it" | "italian" | "italiano" => 7, "de" | "german" | "aleman" => 8, "ru" | "russian" | "ruso" => 9, _ => return None,
    };
    if engine == "melo" { MELO_LANGUAGES.get(code).copied() } else { [1, 2, 4, 7, 8, 9, 3, 5, 6, 10].get(code).and_then(|i| QWEN_LANGUAGES.get(*i)).copied() }
}

/// Motor que la persona ha nombrado en su frase, si solo hay uno.
fn named_engine(said: &str) -> Option<&'static str> {
    let found: Vec<&str> = [("qwen", &["qwen", "qwen3"][..]), ("melo", &["melo", "melotts", "melo tts"]), ("matxa", &["matxa"]), ("azure", &["azure"]), ("edge", &["edge"])]
        .iter().filter(|(_, words)| words.iter().any(|w| mentions(said, w))).map(|(id, _)| *id).collect();
    if found.len() == 1 { Some(found[0]) } else { None }
}

pub async fn voice(engine: &Engine, a: &mut Value, said: &str) -> R<()> {
    let layout = &engine.layout;
    let profiles: Vec<String> = tts::list_profiles(layout).iter().filter_map(|p| p["name"].as_str().map(str::to_string)).collect();
    let same = |x: &str| { let x = plain(x); profiles.iter().find(|p| plain(p) == x).cloned() };
    // Perfil: el que nombra la persona al hablar de clonar o de un perfil, o el que ha puesto el modelo en cualquier campo.
    let about_clone = ["clon", "perfil", "mi voz", "openvoice"].iter().any(|w| said.contains(w));
    let named = profiles.iter().filter(|p| mentions(said, &plain(p))).max_by_key(|p| p.len()).cloned();
// Su nombre basta («que Marta diga…»), salvo que sea una palabra corriente de estas peticiones.
    let by_voice = named.as_ref().is_some_and(|p| named_engine(said).is_none() && !["prueba", "voz", "audio", "texto", "narrador", "narracion", "locucion", "espanol"].contains(&plain(p).as_str()));
    // Ha nombrado otro motor o una voz de Edge y ningún perfil: el perfil es un despiste del modelo.
    let other = named_engine(said).is_some() || ["elvira", "alvaro", "ximena", "dalia", "jorge"].iter().any(|v| mentions(said, v));
    if other && named.is_none() && !about_clone && (a["engine"] == "clone" || !a["profile"].is_null()) {
        if a["engine"] == "clone" { a["engine"] = json!(named_engine(said).unwrap_or("edge")); }
        a.as_object_mut().unwrap().remove("profile");
    }
    let chosen = named.filter(|_| about_clone || by_voice || a["engine"] == "clone").or_else(|| a["profile"].as_str().and_then(same)).or_else(|| a["voice"].as_str().and_then(same));
    if chosen.is_some() { a["engine"] = json!("clone"); }
    if a["engine"] == "clone" || a["engine"] == "openvoice" {
        let name = match chosen {
            Some(n) => n,
            None if profiles.is_empty() => return err("No hay ningún perfil de voz clonada. Adjúntame un audio con 📎 y dime «crea un perfil», o hazlo en Clonador de voz."),
            None if profiles.len() == 1 && a["profile"].as_str().unwrap_or("").is_empty() => profiles[0].clone(),
            None => return err(format!("Ese perfil no lo encuentro. ¿Cuál quieres usar? Tienes: {}.", profiles.join(", "))),
        };
        let supports = inventory::collect(engine)["profiles"].as_array().and_then(|l| l.iter().find(|p| p["name"] == name.as_str())).map(|p| p["engines"].clone()).unwrap_or_default();
        let only_openvoice = supports.as_array().is_some_and(|l| l.len() == 1);
        let (qwen, openvoice) = (inventory::qwen_clone_ready(layout), inventory::openvoice_ready(layout));
        let wants_openvoice = said.contains("openvoice") || a["engine"] == "openvoice" || (a["clone_engine"] == "openvoice" && !said.contains("qwen"));
        if !qwen && !openvoice { return err("No hay ningún motor de clonación instalado. Se instalan en Configuración → Componentes opcionales."); }
        if said.contains("openvoice") && !openvoice { return err(inventory::why_not("openvoice")); }
        if only_openvoice && !openvoice { return err(format!("El perfil «{name}» tiene una muestra larga y solo sirve para OpenVoice V2. {}.", inventory::why_not("openvoice"))); }
        let which = if only_openvoice || !qwen || (wants_openvoice && openvoice) { "openvoice" } else { "qwen" };
        a["engine"] = json!("clone"); a["profile"] = json!(name); a["clone_engine"] = json!(which);
        if let Some(o) = a.as_object_mut() { o.remove("voice"); o.remove("language"); o.remove("instruct"); }
        return Ok(());
    }
    if let Some(o) = a.as_object_mut() { o.remove("profile"); o.remove("clone_engine"); }

    let mut wanted = a["voice"].as_str().unwrap_or("").to_string();
    // Voz habitual aprendida: solo si no ha nombrado motor ni voz y el modelo ha puesto la de siempre por defecto.
    let defaulted = wanted.is_empty() || (plain(&wanted).contains("elvira") && !said.contains("elvira") && !plain(&engine.voxi.memory.instructions()).replace("es es elviraneural", "").contains("elvira"));
    if let Some(usual) = engine.voxi.memory.usual().filter(|u| defaulted && named_engine(said).is_none() && !said.contains("catala") && inventory::engine_ready(layout, u["engine"].as_str().unwrap_or(""))) {
        if usual["engine"] == "clone" { a["engine"] = json!("clone"); a["profile"] = usual["profile"].clone(); return Box::pin(voice(engine, a, "")).await; }
        a["engine"] = usual["engine"].clone();
        wanted = usual["voice"].as_str().unwrap_or("").to_string();
    }
    let wanted_plain = plain(&wanted);
    let matxa = |name: &str| MATXA.iter().find(|(_, v)| v.contains(&name)).map(|(accent, _)| *accent);
    if let Some(id) = named_engine(said) { a["engine"] = json!(id); }
    // Sin motor nombrado, una voz propia de Qwen decide el motor.
    else if QWEN_SPEAKERS.contains(&wanted_plain.replace(' ', "_").as_str()) { a["engine"] = json!("qwen"); }
    else if said.contains("catala") && !wanted.starts_with("ca-") { a["engine"] = json!("matxa"); }
    let mut id = a["engine"].as_str().filter(|e| ["edge", "azure", "qwen", "melo", "matxa"].contains(e)).unwrap_or("edge").to_string();
    // Un motor que nadie ha pedido y no está listo se cambia por Edge en vez de fallar.
    if named_engine(said).is_none() && !inventory::engine_ready(layout, &id) { id = "edge".into(); }
    a["engine"] = json!(id);
    if !inventory::engine_ready(layout, &id) {
        let ready: Vec<&str> = ["edge", "qwen", "melo", "matxa", "azure"].into_iter().filter(|e| inventory::engine_ready(layout, e)).map(inventory::engine_name).collect();
        return err(format!("{}. Ahora mismo se puede usar: {}.", inventory::why_not(&id), ready.join(", ")));
    }
    match id.as_str() {
        "edge" | "azure" => {
            let voices = engine.voxi.edge_voices(&engine.http).await;
            // El nombre que ha dicho la persona manda sobre el que ha puesto el modelo.
            let spoken = voices.iter().filter(|v| v.starts_with("es-") && spoken_name(v).len() > 3 && ["voz de", "voz", "con", "con la voz de", "con la voz"].iter().any(|w| mentions(said, &format!("{w} {}", spoken_name(v))))).min_by_key(|v| !v.starts_with("es-ES")).cloned();
            a["voice"] = json!(match spoken.or_else(|| edge_voice(&voices, &wanted)) {
                Some(v) => v,
                None if wanted.is_empty() || QWEN_SPEAKERS.contains(&wanted_plain.as_str()) || plain(&wanted) == "edge" => "es-ES-ElviraNeural".into(),
                None => return err(format!("No encuentro la voz «{wanted}» en {}. Dime otra o pregúntame qué voces hay.", inventory::engine_name(&id))),
            });
            if let Some(o) = a.as_object_mut() { o.remove("language"); o.remove("instruct"); }
        }
        "qwen" => {
            let speaker = wanted_plain.replace(' ', "_");
            let spoken = QWEN_SPEAKERS.iter().find(|v| mentions(said, &v.replace('_', " ")));
            a["voice"] = json!(spoken.copied().unwrap_or(if QWEN_SPEAKERS.contains(&speaker.as_str()) { speaker.as_str() } else { "serena" }));
            a["language"] = json!(a["language"].as_str().and_then(|l| language_for("qwen", l)).unwrap_or("Spanish"));
            // El estilo solo si sale de la petición; el modelo a veces repite ahí la voz o el texto.
            let style = plain(a["instruct"].as_str().unwrap_or(""));
            if style.is_empty() || QWEN_SPEAKERS.contains(&style.as_str()) || !style.split(' ').any(|w| w.len() > 3 && mentions(said, w)) { a.as_object_mut().unwrap().remove("instruct"); }
        }
        "melo" => {
            let language = a["language"].as_str().and_then(|l| language_for("melo", l)).unwrap_or("Español");
            let index = MELO_LANGUAGES.iter().position(|l| *l == language).unwrap_or(0);
            a["language"] = json!(language);
            a["voice"] = json!(["ES", "EN", "FR", "ZH", "JP", "KR"][index]);
        }
        _ => {
            let name = MATXA.iter().flat_map(|(_, v)| v.iter()).find(|v| mentions(said, v)).copied().unwrap_or(wanted_plain.as_str());
            let accent = MATXA.iter().find(|(accent, _)| mentions(said, &plain(accent))).map(|(accent, _)| *accent).or_else(|| matxa(name)).unwrap_or("central");
            let speakers = MATXA.iter().find(|(x, _)| *x == accent).map(|(_, v)| *v).unwrap();
            a["voice"] = json!(if speakers.contains(&name) { name } else { speakers[0] });
            a["accent"] = json!(accent);
            if let Some(o) = a.as_object_mut() { o.remove("language"); o.remove("instruct"); }
        }
    }
    Ok(())
}

pub fn has(text: &str, roots: &[&str]) -> bool { text.split(' ').any(|w| roots.iter().any(|r| w.starts_with(r))) }
/// Porcentaje que dice la frase («un 20%», «20 por ciento»). `raw` conserva los signos.
pub fn percent(raw: &str) -> Option<f64> { regex::Regex::new(r"(\d+(?:[.,]\d+)?)\s*(?:%|por ciento)").unwrap().captures(raw).and_then(|c| c[1].replace(',', ".").parse().ok()) }
/// Lo mismo, y también «súbelo un 25»: un único número que no sea de segundos.
fn volume_said(raw: &str) -> Option<f64> {
    percent(raw).or_else(|| regex::Regex::new(r"(?i)\bun (\d+(?:[.,]\d+)?)\b(?:\s+(\p{L}+))?").unwrap().captures(raw).filter(|c| c.get(2).is_none_or(|w| !w.as_str().to_lowercase().starts_with("seg"))).and_then(|c| c[1].replace(',', ".").parse().ok()))
}
const UP: [&str; 6] = ["sub", "aument", "mas alt", "fuerte", "alto", "alta"];
const DOWN: [&str; 7] = ["baj", "reduc", "disminu", "flojo", "floja", "suave", "menos"];

/// Velocidad, tono y volumen de la voz: solo si se han pedido (el modelo tiende a rellenarlos) y con el signo correcto.
pub fn adjustments(a: &mut Value, request: &str, raw: &str) {
    let rules: [(&str, f64, f64, &[&str], &[&str]); 3] = [
        ("rate", 50.0, 15.0, &["rapid", "veloc", "depris", "aceler", "prisa"], &["lent", "despac", "pausad"]),
        ("pitch", 100.0, 20.0, &["agud", "tono"], &["grave"]),
        ("volume", 50.0, 20.0, &["volumen", "fuerte", "alto", "alta"], &["flojo", "floja", "bajito", "bajita"]),
    ];
    let asked = rules.iter().filter(|(_, _, _, up, down)| has(request, up) || has(request, down)).count();
    for (key, limit, usual, up, down) in rules {
        let (mut up, down) = (has(request, up), has(request, down));
        // «En tono alegre» es el estilo; el tono solo cambia si se sube, se baja o se da una cifra.
        if key == "pitch" && !has(request, &["agud"]) && !has(request, &UP) && !has(request, &DOWN) && !raw.contains(|c: char| c.is_ascii_digit()) { up = false; }
        if !up && !down { a.as_object_mut().unwrap().remove(key); continue; }
        let given = if asked == 1 { percent(raw) } else { None }.or_else(|| number(&a[key]).filter(|n| *n != 0.0)).unwrap_or(usual);
        let negative = if down && !up { true } else if key == "volume" && has(request, &DOWN) && !has(request, &["fuerte"]) { true } else { given < 0.0 };
        a[key] = json!((given.abs() * if negative { -1.0 } else { 1.0 }).clamp(-limit, limit));
    }
}

/// La frase pide hacer algo con una herramienta (no es una pregunta ni algo que Voxi no pueda hacer).
pub fn asks_for_action(said: &str) -> bool {
    if said.contains('?') { return false; }
    let text = plain(said);
    let first = text.split(' ').find(|w| !["voxi", "por", "favor", "porfa", "ahora", "oye", "vale", "y", "me"].contains(w)).unwrap_or("");
    let verbs = ["di", "lee", "leeme", "haz", "hazme", "hazlo", "crea", "creame", "pon", "ponme", "ponle", "ponlo", "une", "unelos", "unelas", "sube", "subele", "baja", "bajale", "usa", "pasa", "pasame", "pasalo", "pasale"];
    let roots = ["gener", "narr", "locut", "conviert", "transcrib", "divid", "cort", "recort", "quit", "elimin", "junt", "mezcl", "utiliz", "prepar", "export", "graba"];
    (verbs.contains(&first) || roots.iter().any(|r| first.starts_with(r))) && !["proyecto", "perfil nuevo", "nuevo perfil"].iter().any(|w| mentions(&text, w))
}
/// La respuesta anuncia que lo va a hacer, en vez de hacerlo.
pub fn only_announces(reply: &str) -> bool {
    let text = plain(reply);
    ["voy a", "vamos a", "procedo a", "estoy"].iter().any(|start| ["generar", "convertir", "transcribir", "dividir", "cortar", "quitar", "unir", "crear", "aplicar", "generando", "convirtiendo", "transcribiendo", "dividiendo", "creando"].iter().any(|v| mentions(&text, &format!("{start} {v}"))))
}

const REMOVE: [&str; 6] = ["quit", "cort", "recort", "elimin", "borr", "suprim"];
/// «Convierte el perfil Marta a Qwen3». Es un encargo completo: se hace sin pedir permiso porque solo añade un perfil.
pub fn asks_to_adapt(said: &str) -> bool {
    let text = plain(said);
    has(&text, &["convert", "conviert", "pasa", "pase", "adapt", "prepar"]) && (mentions(&text, "qwen") || mentions(&text, "qwen3") || mentions(&text, "qwen 3")) && has(&text, &["perfil"]) && !said.contains(':')
}

/// Quitar un tramo y dividir se confunden con facilidad: «quita del segundo 1 al 2» no es dividir en dos puntos.
pub fn right_tool(name: &str, said: &str) -> Option<&'static str> {
    let text = plain(said);
    let part = has(&text, &["divid", "divis", "separ", "parte", "mitad", "trozo"]);
    (name == "voice_split_audio" && !part && has(&text, &REMOVE) && spoken_cut(said, f64::MAX).is_some()).then_some("voice_render_audio")
}

pub fn effect_in(text: &str) -> Option<&'static str> { [("robot", "robot"), ("radio", "radio"), ("telef", "radio"), ("eco", "echo"), ("echo", "echo"), ("bitcrusher", "bitcrusher"), ("8 bits", "bitcrusher"), ("calid", "warm"), ("warm", "warm")].iter().find(|(w, _)| if w.contains(' ') { mentions(text, w) } else { has(text, &[w]) }).map(|(_, e)| *e) }

/// Tramo que quitar dicho con palabras: «los primeros 2 segundos», «los últimos 3», «del segundo 1 al 2».
pub fn spoken_cut(raw: &str, duration: f64) -> Option<[f64; 2]> {
    let text = raw.to_lowercase().replace(['ú', 'Ú'], "u");
    let [a, b] = named_cut(&text, duration)?;
    if !text.contains("todo salvo") { return Some([a, b]); }
    // «Quédate solo con…»: se quita el resto, si es un solo tramo.
    if a <= 0.0 && b < duration { Some([b, duration]) } else if b >= duration && a > 0.0 { Some([0.0, a]) } else { None }
}
fn named_cut(text: &str, duration: f64) -> Option<[f64; 2]> {
    let n = |t: &str| number(&json!(t));
    let find = |re: &str| regex::Regex::new(re).unwrap().captures(text);
    let time = r"(\d+(?:[.,:]\d+)?)";
    if let Some(c) = find(&format!(r"primer[oa]?s?\s+{time}")) { return n(&c[1]).map(|b| [0.0, b]); }
    if let Some(c) = find(&format!(r"ultim[oa]s?\s+{time}")) { return n(&c[1]).map(|b| [(duration - b).max(0.0), duration]); }
    if let Some(c) = find(&format!(r"{time}\s*(?:s|segundos?)?\s+(?:del\s+)?(principio|final|primer[oa]s|ultim[oa]s)\b")) { let n = n(&c[1])?; return Some(if c[2].starts_with("pri") { [0.0, n] } else { [(duration - n).max(0.0), duration] }); }
    let from = r"(?:del?|desde|a partir del?)\s+(?:el\s+)?(?:segundos?\s+)?";
    if let Some(c) = find(&format!(r"{from}{time}\s*(?:s|segundos?)?\s*(?:al?|hasta)\s+(?:el\s+)?final")) { return n(&c[1]).filter(|a| *a < duration).map(|a| [a, duration]); }
    let c = find(&format!(r"(?:del?|desde|entre)\s+(?:el\s+|los?\s+)?(?:segundos?\s+|minutos?\s+)?{time}\s*(?:s|segundos?)?\s*(?:al?|hasta|y)\s+(?:el\s+)?(?:segundos?\s+|minutos?\s+)?{time}"))?;
    let (a, b) = (n(&c[1])?, n(&c[2])?);
    (b > a).then_some([a, b])
}

/// Formato de salida: un identificador válido o lo que se deduzca de «wav 16 kHz», «mp3 a 48»…
pub fn format(value: &str, said: &str) -> Option<String> {
    let id = value.trim().to_lowercase();
    let known = |id: &str| crate::audio::PROFILES.contains(&id) || crate::audio::pack(id).is_some();
    if known(&id) { return Some(id); }
    let from = |text: &str| -> Option<&'static str> {
        let t = plain(&text.to_lowercase().replace("khz", " khz "));
        let rate = |r: &str| mentions(&t, r);
        let kind = ["ulaw", "alaw", "sln", "sln16", "asterisk", "mp3", "wav"].into_iter().find(|k| mentions(&t, k))?;
        Some(match kind {
            "asterisk" => "asterisk_pack", "ulaw" => "ulaw_8k", "alaw" => "alaw_8k", "sln" | "sln16" => if rate("16") || kind == "sln16" { "sln16" } else { "sln_8k" },
            "mp3" => if rate("48") { "mp3_48k" } else if rate("8") { "mp3_8k" } else { "mp3" },
            _ => if rate("16") || rate("16000") { "wav_16k" } else if rate("24") || rate("24000") { "wav_24k" } else if rate("8") || rate("8000") { "wav_8k" } else { "wav" },
        })
    };
    from(&id.replace('_', " ")).or_else(|| from(said)).map(str::to_string)
}

fn cuts(value: &Value) -> Option<Vec<[f64; 2]>> {
    let list = value.as_array()?;
    let pair = |v: &Value| -> Option<[f64; 2]> {
        let (a, b) = match v { Value::Array(p) if p.len() == 2 => (number(&p[0])?, number(&p[1])?), Value::Object(o) => (number(o.get("start")?)?, number(o.get("end")?)?), _ => return None };
        (b > a).then_some([a, b])
    };
    if list.len() == 2 && list.iter().all(|v| number(v).is_some()) { return pair(value).map(|p| vec![p]); }
    list.iter().map(pair).collect()
}

/// La petición sin el texto que se va a leer, normalizada y con sus signos.
fn without_text(raw: &str, text: &str) -> (String, String) {
    let (all, spoken) = (plain(raw), plain(text));
    let before = raw.split([':', '«', '"', '“']).next().unwrap_or(raw).to_string();
    if !spoken.is_empty() && mentions(&all, &spoken) { let request = plain(&all.replacen(&spoken, " ", 1)); return (request, if before.len() < raw.len() { before } else { raw.to_string() }); }
    (plain(&before), before)
}

/// Argumentos corregidos y completos, o el motivo por el que no se puede hacer. `said` es la frase de la persona.
pub async fn prepare(engine: &Engine, name: &str, mut a: Value, said: &str, files: &Files) -> R<Value> {
    let raw = said;
    let said = plain(raw);
    match name {
        "voice_generate_audition" | "voice_generate_narration" => {
            if a["text"].as_str().map(|t| t.trim().is_empty()).unwrap_or(true) { return err("¿Qué quieres que diga la voz? Escríbeme el texto."); }
            // El texto que se va a leer no cuenta como instrucción: «di: hola, soy Marta» no elige la voz Marta.
            let (request, raw_request) = without_text(raw, a["text"].as_str().unwrap_or(""));
            voice(engine, &mut a, &request).await?;
            adjustments(&mut a, &request, &raw_request);
            if let Some(p) = a["output_profile"].as_str().map(str::to_string) { match format(&p, "") { Some(f) => a["output_profile"] = json!(f), None => { a.as_object_mut().unwrap().remove("output_profile"); } } }
        }
        "voice_generate_batch" => {
            let Some(mut scenes) = a["scenes"].as_array().filter(|s| !s.is_empty()).cloned() else { return err("Dime el texto de cada escena.") };
            for scene in &mut scenes {
                if let Some(t) = scene.as_str() { *scene = json!({ "text": t }); }
                let mut full = a["defaults"].as_object().cloned().unwrap_or_default();
                for key in ["engine", "voice", "profile", "clone_engine"] { if let Some(v) = a.get(key) { full.insert(key.into(), v.clone()); } }
                full.extend(scene.as_object().cloned().unwrap_or_default());
                *scene = Value::Object(full);
                if scene["text"].as_str().map(|t| t.trim().is_empty()).unwrap_or(true) { return err("Hay una escena sin texto. Dime qué se dice en cada una."); }
                let before = raw.split([':', '«', '"', '“']).next().unwrap_or(raw);
                voice(engine, scene, &plain(before)).await?;
                adjustments(scene, &plain(before), before);
            }
            a = json!({ "scenes": scenes });
        }
        "voice_adapt_profile_to_qwen" => {
            let inventory = inventory::collect(engine);
            let list: Vec<(String, bool)> = inventory["profiles"].as_array().into_iter().flatten().filter_map(|p| Some((p["name"].as_str()?.to_string(), p["engines"].as_array().is_some_and(|e| e.len() == 1)))).collect();
            let long: Vec<&String> = list.iter().filter(|(_, only)| *only).map(|(n, _)| n).collect();
            let wanted = plain(a["profile"].as_str().unwrap_or(""));
            let named = list.iter().map(|(n, _)| n).filter(|n| mentions(&said, &plain(n))).max_by_key(|n| n.len()).or_else(|| list.iter().map(|(n, _)| n).find(|n| plain(n) == wanted));
            a = json!({ "profile": match named {
                Some(n) => n,
                None if long.len() == 1 => long[0],
                None if long.is_empty() => return err("No tienes ningún perfil que haya que convertir: todos sirven ya para Qwen3."),
                None => return err(format!("¿Qué perfil convierto? Con muestra larga tienes: {}.", long.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", "))),
            } });
        }
        "voice_profile_from_audio" => {
            crate::qwen_profile::whisper(&engine.layout)?;
            let path = audio_path(engine, &a["input_path"], files, &said)?;
            let taken: Vec<String> = tts::list_profiles(&engine.layout).iter().filter_map(|p| p["name"].as_str().map(str::to_string)).collect();
            let spoken = voxi_files::profile_name(raw).or_else(|| a["name"].as_str().filter(|n| mentions(&said, &plain(n)) && !["perfil", "voz", "audio"].contains(&plain(n).as_str())).map(str::to_string)).filter(|_| !voxi_files::about_all(&said));
            let name = match spoken { Some(n) if taken.iter().any(|t| plain(t) == plain(&n)) => return voxi_files::taken_message(&n), Some(n) => n, None => voxi_files::name_from_file(&path, &taken) };
            a = json!({ "input_path": path, "name": name, "language": voxi_files::language(&said) });
        }
        "voice_analyze_audio" => a["path"] = json!(audio_path(engine, &a["path"], files, &said)?),
        "voice_transcribe" => {
            a["input_path"] = json!(audio_path(engine, &a["input_path"], files, &said)?);
            let state = crate::stt::status(&engine.layout);
            let (cpp, faster) = (state["whispercpp"]["ready"] == true, state["faster_whisper"]["ready"] == true);
            if !cpp && !faster { return err("La transcripción no está instalada en este equipo; se instala en Configuración → Componentes opcionales."); }
            let asked = if mentions(&said, "faster") || said.contains("fasterwhisper") { Some("fasterwhisper") } else if mentions(&said, "cpp") || said.contains("whispercpp") { Some("whispercpp") } else { None };
            if asked == Some("fasterwhisper") && !faster { return err("faster-whisper no está instalado, pero Whisper.cpp sí. ¿Lo transcribo con ese?"); }
            if asked == Some("whispercpp") && !cpp { return err("Whisper.cpp no está instalado, pero faster-whisper sí. ¿Lo transcribo con ese?"); }
            let wanted = asked.or(a["engine"].as_str()).unwrap_or("whispercpp");
            a["engine"] = json!(if (wanted == "fasterwhisper" && faster) || !cpp { "fasterwhisper" } else { "whispercpp" });
            if a["language"].as_str().is_some_and(|l| l != "auto" && l.len() != 2) { a["language"] = json!(match plain(a["language"].as_str().unwrap()).as_str() { "espanol" | "spanish" | "es es" | "castellano" => "es", "ingles" | "english" => "en", _ => "auto" }); }
            if a["translate"] == true && !["traduc", "traduz", "ingles"].iter().any(|w| said.contains(w)) { a["translate"] = json!(false); }
        }
        "voice_convert_audio" => {
            a["input_path"] = json!(audio_path(engine, &a["input_path"], files, &said)?);
            // Lo que ha dicho la persona manda sobre lo que ha puesto el modelo.
            match format("", raw).or_else(|| format(a["profile"].as_str().unwrap_or(""), "")) { Some(f) => a["profile"] = json!(f), None => return err(format!("¿A qué formato lo quieres? Puedo usar: {}.", crate::audio::PROFILES.join(", "))) }
        }
        "voice_write_tags" => {
            a["input_path"] = json!(audio_path(engine, &a["input_path"], files, &said)?);
            let tags: serde_json::Map<String, Value> = a["tags"].as_object().into_iter().flatten().filter(|(k, v)| crate::voxi_steps::tag_name(k) != k.as_str() && v.as_str().is_some_and(|t| !t.trim().is_empty())).map(|(k, v)| (k.clone(), v.clone())).collect();
            let cover = a["cover_path"].as_str().filter(|c| voxi_files::is_image(c) && Path::new(c).is_file()).map(str::to_string);
            if tags.is_empty() && cover.is_none() { return err("¿Qué escribo? Por ejemplo «título: Cuña de Navidad, artista: LQTAC»."); }
            // Como en la pestaña IDTAG: en el mismo archivo.
            a = json!({ "input_path": a["input_path"], "tags": tags, "in_place": true });
            if let Some(c) = cover { a["cover_path"] = json!(c); }
        }
        "voice_split_audio" => {
            a["input_path"] = json!(audio_path(engine, &a["input_path"], files, &said)?);
            let points: Vec<f64> = match &a["split_points"] { Value::Array(l) => l.iter().filter_map(number).collect(), v => number(v).into_iter().collect() };
            let duration = crate::audio::duration(&engine.layout, Path::new(a["input_path"].as_str().unwrap())).await;
            let points = if ["mitad", "dos partes iguales"].iter().any(|w| mentions(&said, w)) { vec![(duration * 50.0).round() / 100.0] } else { points };
            let mut inside: Vec<f64> = points.iter().copied().filter(|p| *p > 0.0 && *p < duration).collect();
            inside.sort_by(f64::total_cmp);
            inside.dedup();
            if inside.is_empty() { return err(format!("El audio dura {duration:.1} segundos. ¿En qué segundo lo divido?")); }
            a["split_points"] = json!(inside);
            a.as_object_mut().unwrap().remove("duration");
        }
        "voice_render_audio" => {
            a["input_path"] = json!(audio_path(engine, &a["input_path"], files, &said)?);
            let duration = crate::audio::duration(&engine.layout, Path::new(a["input_path"].as_str().unwrap())).await;
            // Lo que ha dicho la persona, con sus ajustes: el modelo no conoce el ecualizador ni las bandas.
            let read = crate::voxi_steps::read(raw, &files.attached, false);
            let (mut fx, mut spoken, mut equalized) = (serde_json::Map::new(), Vec::new(), false);
            for step in &read.steps {
                let value = step["value"].as_str().unwrap_or("");
                let n = step["value"].as_f64().unwrap_or(0.0);
                match step["kind"].as_str().unwrap_or("") {
                    "effect" | "eq" => { equalized |= step["kind"] == "eq"; if let Some(o) = crate::voxi_steps::effect_args(step)["fx"].as_object() { fx.extend(o.clone()); } }
                    "trim_start" => spoken.push([0.0, n]),
                    "trim_end" => spoken.push([(duration - n).max(0.0), duration]),
                    "cut" => if let Some([x, y]) = value.split_once('-').and_then(|(x, y)| Some([x.parse().ok()?, y.parse().ok()?])) { spoken.push([x, y]); },
                    "keep" => if let Some([x, y]) = crate::voxi_steps::keep_span(value, duration) { spoken.extend([[0.0, x], [y, duration]].into_iter().filter(|[x, y]| y - x > 0.01)); },
                    _ => {}
                }
            }
            if fx.is_empty() { a.as_object_mut().unwrap().remove("fx"); } else { a["fx"] = Value::Object(fx); }
            let hints = format!("{said} {}", plain(&engine.voxi.memory.instructions()));
            let given = if said.chars().any(|c| c.is_ascii_digit()) && has(&said, &REMOVE) { cuts(&a["cuts"]) } else { None };
            match (!spoken.is_empty()).then_some(spoken).or_else(|| spoken_cut(raw, duration).filter(|_| has(&said, &REMOVE)).map(|c| vec![c])).or(given) {
                Some(c) if c.iter().any(|[s, _]| *s >= duration) => return err(format!("El audio dura {duration:.1} segundos y ese tramo queda fuera.")),
                Some(c) if !c.is_empty() => a["cuts"] = json!(c),
                _ => { a.as_object_mut().unwrap().remove("cuts"); }
            }
            let (up, down) = (has(&said, &UP) || mentions(&said, "mas alto"), has(&said, &DOWN));
            if read.steps.iter().any(|s| s["kind"] == "volume") || (!equalized && (mentions(&said, "volumen") || up || down)) {
                let v = volume_said(raw).or_else(|| number(&a["volume"]).filter(|n| *n != 0.0)).unwrap_or(20.0).abs();
                a["volume"] = json!((if down && !up { -v } else { v }).clamp(-90.0, 100.0));
            } else { a.as_object_mut().unwrap().remove("volume"); }
            let effect = effect_in(&said).or_else(|| effect_in(&hints).filter(|e| a["effect"] == *e)).unwrap_or("none");
            a["effect"] = json!(effect);
            a["duration"] = json!(duration);
            if a["cuts"].is_null() && effect == "none" && a["volume"].as_f64().unwrap_or(0.0).abs() < 0.01 && a["fx"].is_null() { return err("¿Qué quieres cambiar? Puedo quitar un tramo, ajustar el volumen, subir o bajar graves, medios y agudos, o poner un efecto: radio, eco, robot, bitcrusher o cálida."); }
        }
        "voice_merge_audio" => {
            let given = a["input_paths"].as_array().cloned().unwrap_or_default();
            // Aquí no se sustituye nada por el audio activo: se mezclaría un archivo consigo mismo.
            let none = Files::default();
            let mut paths: Vec<String> = Vec::new();
            for v in &given { let p = audio_path(engine, v, &Files { attached: files.attached.clone(), ..Default::default() }, "").or_else(|_| audio_path(engine, v, &none, &said)).or_else(|_| if ["activo", "este", "actual"].iter().any(|w| plain(v.as_str().unwrap_or("")).contains(w)) { audio_path(engine, &Value::Null, files, &said) } else { err("") }); if let Ok(p) = p { paths.push(p); } }
            let repeated = paths.len() == 2 && paths[0] == paths[1];
            if files.attached.len() > 1 && (voxi_files::about_all(&said) || paths.len() < 2 || paths.len() != given.len() || repeated) { paths = files.attached.clone(); }
            else if let ([one], Some(open)) = (&files.attached[..], &files.open) { if paths.len() < 2 || repeated { paths = vec![one.clone(), open.clone()]; } }
            else if paths.len() < 2 || paths.len() != given.len() { return err("Para unir necesito al menos dos audios y no sé cuáles son. Adjúntalos con 📎 o elígelos en Editor de audio → Fusión."); }
            if paths.len() < 2 { return err("Para unir necesito al menos dos audios. Adjunta el otro con 📎."); }
            a["input_paths"] = json!(paths);
        }
        "voice_project_read" => {
            let wanted = plain(a["project"].as_str().unwrap_or("").trim_end_matches(".tacvs"));
            let names: Vec<String> = std::fs::read_dir(&engine.layout.projects).map(|d| d.flatten().filter(|f| f.path().extension().is_some_and(|e| e.eq_ignore_ascii_case("tacvs"))).filter_map(|f| f.path().file_stem().map(|n| n.to_string_lossy().to_string())).collect()).unwrap_or_default();
            match names.iter().find(|n| plain(n) == wanted) { Some(n) => a["project"] = json!(n), None => return err(if names.is_empty() { "No hay proyectos guardados.".to_string() } else { format!("Ese proyecto no lo encuentro. Tienes: {}.", names.join(", ")) }) }
        }
        _ => {}
    }
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formatos_y_numeros() {
        assert_eq!(format("wav 16kHz", "").unwrap(), "wav_16k");
        assert_eq!(format("WAV_16K", "").unwrap(), "wav_16k");
        assert_eq!(format("", "pasalo a mp3").unwrap(), "mp3");
        assert_eq!(format("paquete asterisk", "").unwrap(), "asterisk_pack");
        assert!(format("bonito", "ponlo bonito").is_none());
        assert_eq!(number(&json!("1:30")), Some(90.0));
        assert_eq!(number(&json!("+20%")), Some(20.0));
        assert_eq!(cuts(&json!([1, 2])).unwrap(), vec![[1.0, 2.0]]);
        assert_eq!(cuts(&json!([["1", "2s"], [3, 4]])).unwrap(), vec![[1.0, 2.0], [3.0, 4.0]]);
    }
    #[test]
    fn entiende_lo_que_se_pide() {
        assert_eq!(spoken_cut("quita del segundo 1 al 2", 4.0), Some([1.0, 2.0]));
        assert_eq!(spoken_cut("corta los últimos 1,5 segundos", 4.0), Some([2.5, 4.0]));
        assert_eq!(spoken_cut("quita los primeros 2 segundos", 4.0), Some([0.0, 2.0]));
        assert_eq!(spoken_cut("quita los 2 primeros segundos", 4.0), Some([0.0, 2.0]));
        assert_eq!(spoken_cut("quita los 1,5 últimos segundos", 4.0), Some([2.5, 4.0]));
        assert_eq!(spoken_cut("quita todo desde el segundo 3 hasta el final", 4.0), Some([3.0, 4.0]));
        assert_eq!(spoken_cut("quita todo salvo los 3 primeros segundos", 4.0), Some([3.0, 4.0]));
        assert_eq!(spoken_cut("quita todo salvo del segundo 1 al 2", 4.0), None);
        assert_eq!((volume_said("sube el volumen un 25"), volume_said("sube el volumen, un 30%"), volume_said("sube el volumen un 3 segundos"), volume_said("sube el volumen")), (Some(25.0), Some(30.0), None, None));
        assert_eq!(spoken_cut("quita del segundo 9 hasta el final", 4.0), None);
        let mut a = json!({ "rate": 100, "pitch": 100, "volume": 100 });
        adjustments(&mut a, "genera con elvira un poco mas lento un 20", "genera con Elvira un poco más lento, un 20%");
        assert_eq!(a, json!({ "rate": -20.0 }));
        assert_eq!(without_text("di con Elvira: voz grave, Marta", "Voz grave, Marta").0, "di con elvira");
        assert!(asks_for_action("Voxi, di buenas noches con melotts") && !asks_for_action("¿puedes generar?") && !asks_for_action("crea un proyecto"));
        assert!(asks_for_action("prepárame este audio en ulaw") && only_announces("Vamos a convertir el audio.") && !only_announces("Convertido."));
        assert_eq!(effect_in("ponle voz de telefono"), Some("radio"));
        assert_eq!(right_tool("voice_split_audio", "quita del segundo 1 al 2"), Some("voice_render_audio"));
        assert!(asks_to_adapt("Convierte el perfil Marta a Qwen3") && asks_to_adapt("pásame el perfil Félix para Qwen") && !asks_to_adapt("convierte el audio a mp3"));
        assert_eq!(right_tool("voice_split_audio", "divide en el segundo 2"), None);
        assert_eq!(named_engine("qwen y melo"), None);
    }
    #[test]
    fn voces_por_su_nombre() {
        let voices: Vec<String> = ["es-MX-DaliaNeural", "es-ES-AlvaroNeural", "es-ES-ElviraNeural", "en-US-AvaMultilingualNeural"].map(String::from).to_vec();
        assert_eq!(edge_voice(&voices, "Álvaro").unwrap(), "es-ES-AlvaroNeural");
        assert_eq!(edge_voice(&voices, "es-ES-DaliaNeural").unwrap(), "es-MX-DaliaNeural");
        assert_eq!(edge_voice(&voices, "ava").unwrap(), "en-US-AvaMultilingualNeural");
        assert!(edge_voice(&voices, "Pepito").is_none());
        assert_eq!(language_for("qwen", "es"), Some("Spanish"));
        assert_eq!(language_for("qwen", "ruso"), Some("Russian"));
        assert_eq!(language_for("melo", "inglés"), Some("English"));
        assert_eq!(language_for("melo", "ruso"), None);
    }
}
