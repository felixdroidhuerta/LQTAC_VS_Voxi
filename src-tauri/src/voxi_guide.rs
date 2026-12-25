//! Las dos guías de Voxi, que se editan como texto en `src-tauri/guia/`:
//!  - `VOCABULARIO.md` traduce las expresiones de la gente a las palabras del programa antes de entender la petición.
//!  - `HERRAMIENTAS.md` describe las herramientas; con cada petición, el modelo recibe solo los apartados que le hacen falta.
//! La persona añade sus expresiones en `data/voxi/VOCABULARIO.md`, que se lee en cada petición, y ahí mismo tiene un
//! `HERRAMIENTAS.md` que el programa escribe al arrancar con todo lo que hay.
//! Si después de traducirla se entiende la petición entera, `direct` la resuelve sin usar el modelo.
use crate::engine::Engine;
use crate::tts::{self, MATXA, QWEN_SPEAKERS};
use crate::voxi_args::{self, has, mentions, plain};
use crate::voxi_files::{self, Files};
use crate::voxi_lines;
use crate::voxi_steps;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::OnceLock;

const VOCABULARY: &str = include_str!("../guia/VOCABULARIO.md");
const MANUAL: &str = include_str!("../guia/HERRAMIENTAS.md");
const MAX_SECTIONS: usize = 2;
const NUMBERS: [(&str, &str); 24] = [("dos", "2"), ("tres", "3"), ("cuatro", "4"), ("cinco", "5"), ("seis", "6"), ("siete", "7"), ("ocho", "8"), ("nueve", "9"), ("diez", "10"), ("once", "11"), ("doce", "12"), ("trece", "13"), ("catorce", "14"), ("quince", "15"), ("dieciseis", "16"), ("veinte", "20"), ("veinticinco", "25"), ("treinta", "30"), ("cuarenta", "40"), ("cincuenta", "50"), ("sesenta", "60"), ("setenta", "70"), ("ochenta", "80"), ("noventa", "90")];

pub struct Entry { said: String, from: Vec<String>, to: String, needs_text: bool }
/// Expresiones (en palabras normalizadas) y lo que significan, de la más larga a la más corta.
fn vocabulary() -> &'static Vec<Entry> {
    static LIST: OnceLock<Vec<Entry>> = OnceLock::new();
    LIST.get_or_init(|| entries(VOCABULARY))
}
fn entries(text: &str) -> Vec<Entry> {
    let mut list: Vec<Entry> = text.split("\n## ").flat_map(|section| {
        let needs_text = section.starts_with("Generar voz");
        section.lines().filter_map(|l| l.trim().strip_prefix("- ")?.split_once('→').or_else(|| l.trim().strip_prefix("- ")?.split_once("->"))).flat_map(move |(from, to)| from.split(',').map(move |f| Entry { said: f.trim().to_string(), from: plain(f).split(' ').map(str::to_string).collect(), to: to.trim().to_string(), needs_text }))
    }).filter(|e| !e.from[0].is_empty() && !e.to.is_empty()).collect();
    list.sort_by_key(|e| std::cmp::Reverse(e.from.len()));
    list
}

const OWN: &str = "# Mi vocabulario de Voxi\n\nEscribe aquí tu forma de pedir las cosas, una por línea, con un guion delante. A la izquierda, lo que dices tú (puedes poner varias formas separadas por comas); a la derecha, lo que significa. Guarda el archivo y Voxi lo usa desde la siguiente petición. Lo que Voxi ya entiende está en HERRAMIENTAS.md.\n\nEjemplo (quita las comillas para usarlo): «- déjalo niquelado, el toque de la casa → pon efecto cálida»\n";
/// Las expresiones que ha añadido la persona.
pub fn own(dir: &Path) -> Vec<Entry> { std::fs::read_to_string(dir.join("VOCABULARIO.md")).map(|t| entries(&t.replace("\r\n", "\n"))).unwrap_or_default() }
/// Deja en la carpeta de datos el vocabulario propio, si aún no está, y la lista de herramientas al día.
pub fn write_guides(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let mine = dir.join("VOCABULARIO.md");
    if !mine.exists() { let _ = std::fs::write(mine, OWN); }
    let text = reference();
    if std::fs::read_to_string(dir.join("HERRAMIENTAS.md")).ok().as_deref() != Some(&text) { let _ = std::fs::write(dir.join("HERRAMIENTAS.md"), text); }
}
/// Las herramientas con sus opciones y límites, sacadas de sus definiciones, y las expresiones que ya se entienden.
fn reference() -> String {
    let mut out = format!("{}\n\n# Opciones y límites\n\nLo escribe VS Voxi al arrancar; los cambios que hagas aquí se pierden.\n", MANUAL.trim_end());
    for t in crate::tools::definitions() {
        out += &format!("\n## {}\n\n{} (`{}`)\n\n", t["title"].as_str().unwrap_or(""), t["description"].as_str().unwrap_or(""), t["name"].as_str().unwrap_or(""));
        for (key, p) in t["inputSchema"]["properties"].as_object().into_iter().flatten() {
            let options = p["enum"].as_array().map(|l| format!(" Opciones: {}.", l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))).unwrap_or_default();
            let limits = if p["minimum"].is_number() { format!(" De {} a {}.", p["minimum"], p["maximum"]) } else { String::new() };
            let needed = if t["inputSchema"]["required"].as_array().is_some_and(|r| r.iter().any(|x| x == key)) { " (obligatorio)" } else { "" };
            out += &format!("- `{key}`{needed}: {}{options}{limits}\n", p["description"].as_str().unwrap_or(""));
        }
    }
    out + "\n" + VOCABULARY
}
struct Section { words: Vec<String>, text: String }
fn manual() -> &'static Vec<Section> {
    static LIST: OnceLock<Vec<Section>> = OnceLock::new();
    LIST.get_or_init(|| MANUAL.split("\n## ").skip(1).filter_map(|s| {
        let (title, rest) = s.split_once('\n')?;
        let (words, text) = rest.split_once('\n')?;
        Some(Section { words: words.strip_prefix("Palabras:")?.split(',').map(plain).collect(), text: format!("{title}. {}", text.trim()) })
    }).collect())
}

/// Dónde acaba la petición y empieza el texto que se va a leer.
fn text_start(said: &str) -> usize { said.char_indices().find(|(i, c)| "«\"“\n".contains(*c) || (*c == ':' && !said[i + 1..].starts_with(|n: char| n.is_ascii_digit()))).map_or(said.len(), |(i, _)| i) }

/// La petición por trozos: qué palabras de las suyas (desde, hasta) dan cada parte ya traducida.
fn pieces(request: &str, has_text: bool, own: &[Entry]) -> Vec<(usize, usize, String)> {
    // Palabras con sus signos: «suena,» se compara como «suena» y conserva la coma.
    let tokens: Vec<&str> = request.split_whitespace().collect();
    let words: Vec<String> = tokens.iter().map(|t| plain(t)).collect();
    let mut out: Vec<(usize, usize, String)> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let fits = |e: &&Entry| words[i..].starts_with(&e.from) && (!e.needs_text || has_text);
        let hit = own.iter().find(fits).or_else(|| vocabulary().iter().find(fits));
        if let Some(Entry { from, to, .. }) = hit {
            let last = tokens[i + from.len() - 1];
            let opening: String = tokens[i].chars().take_while(|c| "¿¡(".contains(*c)).collect();
            let closing: String = last.chars().rev().take_while(|c| ",.;!?)".contains(*c)).collect::<Vec<_>>().into_iter().rev().collect();
            // «casi no se oye, sube…» no debe quedar como «sube el volumen, sube el volumen».
            let repeated = to.contains(' ') && out.iter().any(|(_, _, o)| o.trim_end_matches([',', '.']) == to);
            // «efecto cálida» no debe quedar como «efecto efecto cálida».
            if out.last().is_some_and(|(_, _, o)| to.split_once(' ').is_some_and(|(first, _)| o == first)) { out.last_mut().unwrap().2.clear(); }
            out.push((i, i + from.len(), if repeated { String::new() } else { format!("{opening}{to}{closing}") }));
            i += from.len();
            continue;
        }
        let number = NUMBERS.iter().find(|(w, _)| *w == words[i]);
        out.push((i, i + 1, number.map_or_else(|| tokens[i].to_string(), |(w, n)| if tokens[i].len() == w.len() { n.to_string() } else { format!("{n}{}", tokens[i].trim_start_matches(char::is_alphanumeric)) })));
        i += 1;
    }
    out
}
/// La petición con las palabras del programa. El texto que se va a leer y los nombres de archivo quedan igual.
pub fn interpret(said: &str, own: &[Entry]) -> String {
    let (request, text) = said.split_at(text_start(said));
    let out: Vec<String> = pieces(request, !text.is_empty(), own).into_iter().map(|p| p.2).filter(|p| !p.is_empty()).collect();
    let lead = if request.ends_with(char::is_whitespace) && !text.is_empty() { " " } else { "" };
    format!("{}{lead}{text}", voxi_steps::not_volume(&out.join(" ")).trim_end_matches(','))
}

// ---- Lo que Voxi no entiende: pregunta, y propone apuntar la respuesta en el vocabulario propio ----

/// La petición y, aparte, el texto que se va a leer con sus dos puntos o comillas.
pub fn split_text(said: &str) -> (&str, &str) { said.split_at(text_start(said)) }
/// La persona no quiere seguir aclarándolo.
pub fn gives_up(said: &str) -> bool { ["no", "nada", "dejalo", "dejalo estar", "nada dejalo", "no dejalo", "olvidalo", "no importa", "da igual", "cancela", "cancelalo"].contains(&plain(said).as_str()) }
/// Suena a encargo («déjamelo niquelado»), no a charla ni a pregunta.
fn sounds_like_order(said: &str) -> bool {
    let text = plain(said);
    let first = text.split(' ').find(|w| !["voxi", "por", "favor", "porfa", "ahora", "oye", "vale", "y", "me", "lo"].contains(w)).unwrap_or("");
    let talk = ["hola", "habla", "cuent", "ayud", "dime", "explic", "ensen", "perdon", "recuer", "acuerd", "llam", "olvid", "grac", "salud"];
    if said.contains('?') || talk.iter().any(|t| first.starts_with(t)) { return false; }
    voxi_args::asks_for_action(said) || ["quiero", "necesito", "dale", "deja", "hazlo"].contains(&first) || (first.len() >= 6 && ["lo", "la", "los", "las", "le", "les", "me"].iter().any(|e| first.ends_with(e)))
}
/// Nada de lo que dice está en el vocabulario ni en el manual, ni es una forma de sus verbos («conviértelos»).
pub fn unknown(said: &str, translated: &str) -> bool {
    let verbs = ["conviert", "transcrib", "traduc", "divid", "quit", "cort", "recort", "elimin", "borr", "junt", "mezcl", "fusion", "unel", "gener", "narr", "clon", "sub", "baj", "analiz"];
    sounds_like_order(said) && !has(&plain(split_text(said).0), &verbs) && help(translated).is_empty()
}

/// El modelo ha contestado sin hacer nada a algo que parecía un encargo, y no es que no pueda: no lo ha entendido.
pub fn missed(said: &str, translated: &str, reply: &str, files: &Files) -> bool {
    let help = help(translated);
    let reply = plain(reply);
    !said.contains('?') && !["no puedo", "lo siento"].iter().any(|r| reply.starts_with(r)) && !help.contains("Lo que no hace") && (sounds_like_order(said) || files.attached.len() > 1)
}
/// El modelo dice cuánto dura el audio sin haberlo mirado.
pub fn guesses_length(reply: &str) -> bool { let r = plain(reply); regex::Regex::new(r"\b(?:dura|duracion)\b.*\b(?:\d+|x|n) (?:segundo|minuto)|\b\d+ (?:segundo|minuto)s? de duracion").unwrap().is_match(&r) }
/// «voz.wav» dura 2 segundos.
pub async fn real_length(engine: &Engine, said: &str, files: &Files) -> Option<String> {
    let path = files.active(&plain(said)).filter(|p| Path::new(p).is_file())?;
    let seconds = crate::audio::duration(&engine.layout, Path::new(path)).await;
    (seconds > 0.0).then(|| format!("«{}» dura {}.", voxi_files::file_name(path), length(seconds)))
}

const ABILITIES: &str = "generar una voz, quitar un trozo, poner un efecto, ecualizar, cambiar o igualar el volumen, poner fundidos, quitar silencios, escribir las etiquetas, dividir, unir, convertir a otro formato o transcribir";
/// La pregunta para aclarar `said`. Desde la segunda vez, con todo lo que se le puede pedir.
pub fn question(said: &str, again: bool) -> String {
    if again { return format!("Sigo sin entenderlo. ¿Qué quieres que haga? Puedo {ABILITIES}. También puedes enseñármelo haciéndolo tú, o decirme «déjalo»."); }
    let said: String = split_text(said).0.trim().trim_end_matches(['.', ',', '!']).chars().take(80).collect();
    format!("No sé qué quieres decir con «{said}». Dímelo de otra forma, por ejemplo «pon efecto cálida», o pulsa «Te lo enseño» y hazlo tú mientras tomo nota.")
}
/// Se sabe qué acción es, pero falta un dato: se pregunta solo por él.
pub fn missing(translated: &str) -> Option<&'static str> {
    let said = plain(split_text(translated).0);
    let only = |words: &[&str]| words.iter().any(|w| mentions(&said, w)) && understood(&said, words);
    if voxi_args::effect_in(&said).is_none() && only(&["pon", "efecto"]) && mentions(&said, "efecto") { return Some("¿Qué efecto: radio, eco, robot, bitcrusher o cálida?"); }
    if only(&["volumen", "cambia", "pon"]) && mentions(&said, "volumen") { return Some("¿Lo subo o lo bajo? Dime también cuánto, por ejemplo «sube un 20 por ciento»."); }
    if only(&["quita", "trozo", "tramo"]) { return Some("¿Qué trozo quito? Por ejemplo «los 3 primeros segundos» o «del segundo 5 al 8»."); }
    if only(&["fundido", "pon"]) { return Some("¿El fundido, de entrada o de salida? Por ejemplo «fundido de salida de 3 segundos»."); }
    if only(&["divide"]) { return Some("¿Por dónde lo divido? Por ejemplo «por la mitad» o «en el segundo 15»."); }
    if only(&["convierte", "formato"]) { return Some("¿A qué formato: mp3, wav, wav de 16 kHz, ulaw, alaw o sln?"); }
    None
}

/// La forma más corta de decir lo que se ha hecho, para que la próxima vez se entienda sin el modelo.
pub fn in_words(tool: &str, args: &Value) -> Option<String> {
    let volume = args["volume"].as_f64().unwrap_or(0.0);
    let effect = args["effect"].as_str().filter(|e| *e != "none");
    let cuts = args["cuts"].as_array().is_some_and(|c| !c.is_empty());
    match tool {
        "voice_render_audio" if !cuts && volume == 0.0 => effect.map(|e| format!("pon efecto {}", match e { "echo" => "eco", "warm" => "cálida", e => e })),
        "voice_render_audio" if !cuts && effect.is_none() => Some(format!("{} el volumen un {} por ciento", if volume > 0.0 { "sube" } else { "baja" }, volume.abs())),
        "voice_convert_audio" => { let id = args["profile"].as_str()?; let words = format!("convierte a {}", id.replace('_', " ").replace("k", "khz")); (voxi_args::format("", &words).as_deref() == Some(id)).then_some(words) }
        "voice_transcribe" => Some("transcribe".into()),
        _ => None,
    }
}

/// Qué línea del vocabulario haría que `said` se entendiera como `means`. Se quitan los principios y finales iguales:
/// de «móchale 5 segundos del final» y «quita 5 segundos del final» queda «móchale → quita».
pub fn lesson(said: &str, means: &str, own: &[Entry]) -> Option<(String, String)> {
    let (request, text) = split_text(said);
    let tokens: Vec<&str> = request.split_whitespace().collect();
    let all: Vec<(usize, usize, Vec<String>)> = pieces(request, !text.is_empty(), own).into_iter().map(|(a, b, t)| (a, b, t.split_whitespace().map(plain).filter(|w| !w.is_empty()).collect())).collect();
    let meaning: Vec<&str> = split_text(means).0.split_whitespace().collect();
    let words: Vec<String> = meaning.iter().map(|t| plain(t)).collect();
    let (mut a, mut b, mut from, mut to) = (0, all.len(), 0, words.len());
    while a < b && words[from..to].starts_with(&all[a].2) { from += all[a].2.len(); a += 1; }
    while a < b && words[from..to].ends_with(&all[b - 1].2) { to -= all[b - 1].2.len(); b -= 1; }
    // Ya se entendía, o lo explicado no añade nada.
    if a == b { return None; }
    if from == to { (a, b, from, to) = (0, all.len(), 0, words.len()); }
    let empty = |p: &(usize, usize, Vec<String>)| p.2.iter().all(|w| FILLER.contains(&w.as_str()) && w != "quiero");
    while b - a > 1 && empty(&all[a]) { a += 1; }
    while b - a > 1 && empty(&all[b - 1]) { b -= 1; }
    let sign = |c: char| !c.is_alphanumeric();
    let left = tokens[all[a].0..all[b - 1].1].iter().map(|t| t.trim_matches(sign)).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ").to_lowercase();
    let right = meaning[from..to].join(" ").trim_matches(|c: char| c.is_whitespace() || ".,;¿?¡!".contains(c)).to_string();
    valid_lesson(&left, &right).then_some((left, right))
}
/// Se apuntan expresiones cortas. Con una cifra, un archivo o una palabra que vale para todo, la línea estorbaría.
fn valid_lesson(left: &str, right: &str) -> bool {
    let key = plain(left);
    key.len() >= 3 && !key.is_empty() && !FILLER.contains(&key.as_str()) && key != plain(right) && key.split(' ').count() <= 10 && !right.is_empty() && right.chars().count() <= 200
        && !left.contains(|c: char| c.is_ascii_digit() || ",→\n\r".contains(c)) && !left.contains("->") && !right.contains(['→', '\n', '\r', '/', '\\'])
        && !regex::Regex::new(r"(?i)\.(?:wav|mp3|m4a|ogg|flac|aac|opus|ulaw|alaw|sln)\b").unwrap().is_match(right)
}

fn change(dir: &Path, left: &str, add: Option<&str>) -> crate::util::R<()> {
    let file = dir.join("VOCABULARIO.md");
    let text = match std::fs::read_to_string(&file) { Ok(t) => t, Err(e) if e.kind() == std::io::ErrorKind::NotFound => OWN.into(), Err(e) => return Err(format!("No se pudo leer VOCABULARIO.md: {e}")) };
    let key = plain(left);
    // Lo que ya estuviera apuntado para la misma expresión se sustituye; el resto del archivo no se toca.
    let mut lines: Vec<String> = text.lines().filter_map(|line| {
        let Some((from, to)) = line.trim().strip_prefix("- ").and_then(|l| l.split_once('→').or_else(|| l.split_once("->"))) else { return Some(line.to_string()) };
        let (all, kept): (Vec<&str>, Vec<&str>) = (from.split(',').map(str::trim).collect(), from.split(',').map(str::trim).filter(|f| plain(f) != key).collect());
        if kept.len() == all.len() { Some(line.to_string()) } else if kept.is_empty() { None } else { Some(format!("- {} → {}", kept.join(", "), to.trim())) }
    }).collect();
    if let Some(right) = add { lines.push(format!("- {left} → {right}")); }
    let temporary = dir.join("VOCABULARIO.tmp");
    std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&temporary, lines.join("\n") + "\n")).and_then(|_| std::fs::rename(&temporary, &file)).map_err(|e| format!("No se pudo guardar el vocabulario: {e}"))
}
/// Añade una expresión al vocabulario propio.
pub fn teach(dir: &Path, left: &str, right: &str) -> crate::util::R<()> {
    let (left, right) = (left.trim(), right.trim());
    if !valid_lesson(left, right) { return Err("Esa expresión no se puede apuntar.".into()); }
    change(dir, left, Some(right))
}
pub fn unteach(dir: &Path, left: &str) -> crate::util::R<()> { change(dir, left, None) }
/// Las expresiones propias, para verlas y borrarlas en «Lo que he aprendido».
pub fn own_list(dir: &Path) -> Vec<Value> { own(dir).iter().map(|e| { json!({ "id": format!("palabra:{}", e.said), "from": e.said, "to": e.to }) }).collect() }

/// Apartados del manual para esta petición ya traducida, para añadirlos a su mensaje.
pub fn help(request: &str) -> String {
    let said = plain(&request[..text_start(request)]);
    let mut hits: Vec<(usize, usize)> = manual().iter().enumerate().map(|(i, s)| (s.words.iter().filter(|w| mentions(&said, w)).count(), i)).filter(|(n, _)| *n > 0).collect();
    hits.sort_by_key(|(n, i)| (std::cmp::Reverse(*n), *i));
    // Con un texto que leer y nada más claro, lo que se pide es una voz.
    if hits.is_empty() && !request[text_start(request)..].trim_matches(|c: char| !c.is_alphanumeric()).is_empty() { hits.push((1, 0)); }
    if hits.is_empty() { return String::new(); }
    format!("\n\nMANUAL para esta petición:\n{}", hits.iter().take(MAX_SECTIONS).map(|(_, i)| manual()[*i].text.as_str()).collect::<Vec<_>>().join("\n"))
}

/// Lo que se resuelve sin el modelo.
#[derive(Debug, PartialEq)]
pub enum Direct { Say(String), Call(&'static str, Value) }

pub const FILLER: [&str; 62] = ["el", "la", "los", "las", "un", "una", "lo", "le", "me", "se", "de", "del", "a", "al", "en", "y", "o", "que", "con", "por", "para", "este", "esta", "esto", "ese", "eso", "audio", "archivo", "grabacion", "pista", "activo", "voxi", "porfa", "favor", "ahora", "oye", "hola", "quiero", "necesito", "puedes", "podrias", "hazme", "haz", "poco", "bien", "muy", "justo", "hasta", "desde", "entre", "segundo", "segundos", "s", "voz", "perfil", "mi", "su", "casi", "mas", "ciento", "hz", "khz"];
/// Todas las palabras de la petición se han entendido. Si sobra alguna, puede cambiar el sentido: que decida el modelo.
fn understood(said: &str, known: &[&str]) -> bool { said.split(' ').all(|w| FILLER.contains(&w) || w.chars().all(|c| c.is_ascii_digit()) || known.iter().any(|k| k.split(' ').any(|p| p == w))) }

fn numbers(raw: &str) -> Vec<f64> { regex::Regex::new(r"\d+(?:[.,]\d+)?").unwrap().find_iter(raw).filter_map(|m| m.as_str().replace(',', ".").parse().ok()).collect() }

/// Resuelve la petición (ya traducida) si se entiende entera y solo tiene una lectura. Los argumentos pasan después por la
/// misma revisión que los del modelo, y lo que crea archivos pide permiso igual.
pub async fn direct(engine: &Engine, request: &str, files: &Files) -> Option<Direct> {
    let found = in_steps(engine, request, files).await;
    // Lo sencillo sigue por el camino de siempre: una sola edición, con la revisión de sus argumentos.
    if let Some((x, false)) = found { return Some(x); }
    if let Some(x) = simple(engine, request, files).await { return Some(x); }
    found.map(|(x, _)| x)
}
/// La petición como pasos seguidos, si se entiende entera. El segundo valor dice si es una acción corriente, sin ajustes.
async fn in_steps(engine: &Engine, request: &str, files: &Files) -> Option<(Direct, bool)> {
    let at = text_start(request);
    let mut raw = request[..at].to_string();
    let mut spoken = request[at..].trim_start_matches(|c: char| ":«\"“\n ".contains(c)).trim_end_matches(['»', '"', '”']).trim();
    if raw.contains(['?', '¿']) { return None; }
    // «Hay dos trozos que sobran: del 5 al 8…»: detrás de los dos puntos sigue la petición, no un texto que leer.
    if !spoken.is_empty() && request[at..].starts_with(':') && !has(&plain(&raw), &["gener", "voz"]) {
        let whole = request.replacen(':', ",", 1);
        let r = voxi_steps::read(&whole, &files.attached, false);
        if !r.steps.is_empty() && r.left.is_empty() && !r.unclear { raw = whole; spoken = ""; }
    }
    let mut read = voxi_steps::read(&raw, &files.attached, !spoken.is_empty());
    if read.unclear || read.steps.len() > crate::voxi_processes::MAX_STEPS { return None; }
    let said = plain(&raw);
    let mut input = Value::Null;
    if !spoken.is_empty() {
        let (name, voice) = match spoken_voice(engine, &said).await { Some(v) => v, None if !read.steps.is_empty() && read.left.iter().all(|w| VOICE_WORDS.contains(&w.as_str())) => {
            let usual = engine.voxi.memory.usual().filter(|u| u["engine"] == "clone" || u["voice"].is_string()).unwrap_or(json!({ "engine": "edge", "voice": "es-ES-ElviraNeural" }));
            (String::new(), usual)
        } None => return None };
        if !read.left.iter().all(|w| VOICE_WORDS.contains(&w.as_str()) || (w == "catalan" && voice["engine"] == "matxa") || name.split(' ').any(|n| n == w)) { return None; }
        // El estilo con palabras solo lo entiende Qwen.
        if read.voice.contains_key("instruct") && voice["engine"] != "qwen" { return None; }
        let engine_id = voice["engine"].as_str().unwrap_or("edge");
        let openvoice = said.contains("openvoice");
        if read.steps.is_empty() {
            let mut a = voice.clone();
            a["text"] = json!(spoken);
            for (k, v) in read.voice { a[k] = v; }
            if openvoice { a["clone_engine"] = json!("openvoice"); }
            return Some((Direct::Call("voice_generate_audition", a), true));
        }
        let mut step = json!({ "kind": "generate", "value": format!("{engine_id}|{}", voice[if engine_id == "clone" { "profile" } else { "voice" }].as_str().unwrap_or("")), "text": spoken });
        for (k, v) in read.voice { step[k] = v; }
        if openvoice { step["clone_engine"] = json!("openvoice"); }
        read.steps.insert(0, step);
    } else {
        if read.steps.is_empty() || !read.left.is_empty() { return None; }
        if crate::voxi_processes::needs_files(&json!({ "steps": read.steps })) {
            // Con uno adjunto y otro abierto en el editor, son esos dos.
            if files.attached.len() == 1 && files.open.is_some() { return None; }
            return Some((Direct::Say("Para unir necesito al menos dos audios. Adjúntalos con 📎 en el orden en que deben sonar y vuelve a pedírmelo.".into()), true));
        }
        if crate::voxi_processes::needs_audio(&json!({ "steps": read.steps })) {
            let active = read.input.as_deref().or(files.active(&said)).filter(|p| Path::new(p).is_file());
            if active.is_none() && !(files.attached.len() > 1 && voxi_files::about_all(&said)) { return Some((Direct::Say(files.missing()), true)); }
            input = json!(active);
        }
    }
    let kind = |s: &Value| s["kind"].as_str().unwrap_or("").to_string();
    let bare = |s: &Value| s.as_object().is_some_and(|o| o.len() == 2) && !(kind(s) == "split" && s["value"].as_str().unwrap_or("").starts_with("cada"));
    let edits = read.steps.iter().filter(|s| ["effect", "volume"].contains(&kind(s).as_str())).count();
    let cuts = read.steps.iter().filter(|s| ["trim_start", "trim_end", "cut", "keep"].contains(&kind(s).as_str())).count();
    let ordinary = read.steps.iter().all(bare) && (read.steps.len() == 1 || (edits + cuts == read.steps.len() && cuts < 2 && read.steps.iter().filter(|s| kind(s) == "effect").count() < 2)) || (read.steps.len() == 1 && kind(&read.steps[0]) == "merge");
    // Convertir o transcribir, sin nada más, van a su herramienta.
    if let ([only], true) = (read.steps.as_slice(), spoken.is_empty()) {
        if kind(only) == "convert" { return Some((Direct::Call("voice_convert_audio", json!({ "input_path": input, "profile": only["value"] })), true)); }
        if kind(only) == "transcribe" { return Some((Direct::Call("voice_transcribe", json!({ "input_path": input, "translate": only["value"] == "en" })), true)); }
    }
    Some((Direct::Call("voxi_process", json!({ "process": { "steps": read.steps }, "input_path": input })), ordinary))
}
const VOICE_WORDS: [&str; 18] = ["genera", "lea", "lee", "leer", "diga", "di", "hable", "cuente", "narre", "pronuncie", "qwen", "edge", "matxa", "clonada", "openvoice", "tts", "suene", "locute"];
/// La voz que nombra la petición y cómo la ha nombrado. None si no nombra ninguna o nombra más de una.
async fn spoken_voice(engine: &Engine, said: &str) -> Option<(String, Value)> {
    let profiles: Vec<String> = tts::list_profiles(&engine.layout).iter().filter_map(|p| p["name"].as_str().map(str::to_string)).collect();
    let voices = engine.voxi.edge_voices(&engine.http).await;
    let short = |v: &str| plain(v.rsplit('-').next().unwrap_or("")).replace("multilingual", "").replace("neural", "");
    let profile = profiles.iter().filter(|n| mentions(said, &plain(n))).max_by_key(|n| n.len());
    // Un perfil propio manda sobre una voz de Edge que se llame igual.
    let edge = voices.iter().filter(|v| v.starts_with("es-") && mentions(said, &short(v)) && (mentions(said, "edge") || profile.is_none_or(|p| plain(p) != short(v)))).min_by_key(|v| (std::cmp::Reverse(short(v).len()), !v.starts_with("es-ES")));
    let qwen = QWEN_SPEAKERS.iter().find(|v| mentions(said, &v.replace('_', " ")));
    let matxa = MATXA.iter().flat_map(|(_, v)| v.iter()).find(|v| mentions(said, v));
    if [profile.is_some(), edge.is_some(), qwen.is_some(), matxa.is_some()].iter().filter(|x| **x).count() != 1 { return None; }
    Some(if let Some(p) = profile { (plain(p), json!({ "engine": "clone", "profile": p })) }
        else if let Some(v) = edge { (short(v), json!({ "engine": "edge", "voice": v })) }
        else if let Some(v) = qwen { (v.replace('_', " "), json!({ "engine": "qwen", "voice": v })) }
        else { (matxa?.to_string(), json!({ "engine": "matxa", "voice": matxa? })) })
}
/// Escribir o consultar las etiquetas. Usa la frase tal como se escribió: el vocabulario cambiaría los nombres.
pub async fn tags(engine: &Engine, raw: &str, files: &Files, own: &[Entry]) -> Option<Direct> {
    let said = plain(raw);
    if let Some(key) = voxi_steps::asks_tag(raw) {
        let Some(path) = files.active(&said).filter(|p| Path::new(p).is_file()) else { return Some(Direct::Say(files.missing())) };
        let found = crate::audio::read_tags(&engine.layout, &json!({ "input_path": path })).await.ok()?;
        let name = voxi_files::file_name(path);
        return Some(Direct::Say(match key {
            Some(k) => match found["tags"][k].as_str().filter(|t| !t.trim().is_empty()) { Some(t) => format!("El {} de «{name}» es «{t}».", voxi_steps::tag_name(k)), None => format!("«{name}» no tiene {}. Si quieres, dime cuál le pongo.", voxi_steps::tag_name(k)) },
            None => { let list = crate::voxi_processes::tags_in_words(&json!(found["tags"].as_object().into_iter().flatten().filter(|(k, _)| voxi_steps::tag_name(k) != k.as_str()).map(|(k, v)| (k.clone(), v.clone())).collect::<serde_json::Map<_, _>>())); if list.is_empty() { format!("«{name}» no tiene etiquetas.") } else { format!("«{name}» tiene {list}.") } }
        }));
    }
    if let Some(found) = cover(raw, files, own) { return Some(found); }
    let (before, tags) = voxi_steps::tags(raw)?;
    if before.is_empty() { return Some(Direct::Call("voice_write_tags", json!({ "tags": tags }))); }
    let read = voxi_steps::read(&interpret(&before, own), &files.attached, false);
    if read.unclear || !read.left.is_empty() || read.steps.is_empty() { return None; }
    let mut steps = read.steps;
    steps.push(json!({ "kind": "tags", "value": null, "tags": tags }));
    Some(Direct::Call("voxi_process", json!({ "process": { "steps": steps }, "input_path": files.active(&said).filter(|p| Path::new(p).is_file()) })))
}
/// Varias locuciones de una vez. Usa la frase tal como se escribió: el vocabulario no debe tocar los textos.
pub async fn lines(engine: &Engine, raw: &str, files: &Files, own: &[Entry]) -> Option<Direct> {
    if voxi_lines::asks_without_text(raw) {
        // «Genera cuatro frases con Elvira»: solo faltan los textos.
        return Some(Direct::Say("¿Qué textos leo? Escríbemelos uno por línea, por ejemplo:\nGenera estas frases con Elvira:\n1. Bienvenidos\n2. Gracias por llamar".into()));
    }
    if !raw.contains([':', '«', '"', '“', '\n']) { return None; }
    let names = voice_names(engine).await;
    let found = voxi_lines::read(raw, &names)?;
    // Los pasos que siguen a las locuciones salen de la petición sin los textos.
    let request = interpret(&format!("{}: x", found.request), own);
    let request = &request[..text_start(&request)];
    let mut read = voxi_steps::read(request, &files.attached, true);
    let mut known = String::new();
    for (name, id) in &names { if found.lines.iter().any(|l| l.voice.as_ref() == Some(id)) { known += &format!(" {name}"); } }
    if found.lines.iter().all(|l| l.voice.as_ref().is_some_and(|v| v.starts_with("matxa|"))) { known += " catalan"; }
    if read.unclear || !read.left.iter().all(|w| VOICE_WORDS.contains(&w.as_str()) || known.split(' ').any(|n| n == w)) { return None; }
    if found.lines.len() > voxi_lines::MAX_LINES { return Some(Direct::Say(format!("Puedo hacer {} locuciones de una vez como mucho. Pídemelas en varias tandas.", voxi_lines::MAX_LINES))); }
    let usual = engine.voxi.memory.usual().and_then(|u| Some(format!("{}|{}", u["engine"].as_str()?, u[if u["engine"] == "clone" { "profile" } else { "voice" }].as_str()?))).unwrap_or("edge|es-ES-ElviraNeural".into());
    let list: Vec<Value> = found.lines.iter().map(|l| {
        let mut line = json!({ "value": l.voice.as_ref().unwrap_or(&usual), "text": l.text });
        for (k, v) in &read.voice { line[k] = v.clone(); }
        if plain(request).contains("openvoice") { line["clone_engine"] = json!("openvoice"); }
        line
    }).collect();
    // El estilo con palabras solo lo entiende Qwen.
    if read.voice.contains_key("instruct") && !list.iter().all(|l| l["value"].as_str().unwrap_or("").starts_with("qwen|")) { return None; }
    let mut steps = vec![json!({ "kind": "batch", "value": null, "lines": list })];
    steps.append(&mut read.steps);
    // El formato, lo último: unir vuelve a crear el audio.
    if found.join { let at = steps.iter().position(|s| s["kind"] == "convert" || s["kind"] == "transcribe").unwrap_or(steps.len()); steps.insert(at, json!({ "kind": "merge", "value": "append", "files": [""] })); }
    (steps.len() <= crate::voxi_processes::MAX_STEPS).then(|| Direct::Call("voxi_process", json!({ "process": { "steps": steps } })))
}
/// Cómo se nombra cada voz. Un perfil propio manda sobre una voz de Edge que se llame igual, y España sobre América.
async fn voice_names(engine: &Engine) -> Vec<(String, String)> {
    let common = ["prueba", "voz", "audio", "texto", "narrador", "narracion", "locucion", "espanol"];
    let mut out: Vec<(String, String)> = tts::list_profiles(&engine.layout).iter().filter_map(|p| p["name"].as_str()).filter(|n| !common.contains(&plain(n).as_str())).map(|n| (plain(n), format!("clone|{n}"))).collect();
    let mut voices = engine.voxi.edge_voices(&engine.http).await;
    voices.sort_by_key(|v| !v.starts_with("es-ES"));
    out.extend(voices.iter().filter(|v| v.starts_with("es-")).map(|v| (plain(v.rsplit('-').next().unwrap_or("")).replace("multilingual", "").replace("neural", ""), format!("edge|{v}"))));
    out.extend(QWEN_SPEAKERS.iter().map(|v| (v.replace('_', " "), format!("qwen|{v}"))));
    out.extend(MATXA.iter().flat_map(|(_, v)| v.iter()).map(|v| (v.to_string(), format!("matxa|{v}"))));
    let mut seen = std::collections::HashSet::new();
    out.retain(|(n, _)| !n.is_empty() && seen.insert(n.clone()));
    out
}
/// Poner la carátula, sola o con lo demás que se pida. La imagen es la que se ha adjuntado.
fn cover(raw: &str, files: &Files, own: &[Entry]) -> Option<Direct> {
    let re = |p: &str| regex::Regex::new(p).unwrap();
    let mut raw = raw.to_string();
    if let Some(image) = &files.image { raw = re(&format!("(?i){}", regex::escape(&voxi_files::file_name(image)))).replace_all(&raw, "imagen").to_string(); }
    let named = re(r"(?i)\b(?:car[áa]tula|portada|cover)\b").is_match(&raw);
    if raw.contains(['?', ':', '«', '"']) && !named || !(named || files.image.is_some() && re(r"(?i)\b(?:imagen|foto|fotograf[íi]a|logo)\b").is_match(&raw)) { return None; }
    if raw.contains('?') || re(r"(?i)^\W*(?:genera|di|lee|dime)\b").is_match(&raw) { return None; }
    if re(r"(?i)\b(?:qu[íi]ta|borra|elimina)\w*\s+(?:la|esa|esta)\s+(?:car[áa]tula|portada|imagen|foto)").is_match(&raw) { return Some(Direct::Say("Todavía no sé quitar una carátula. Si adjuntas otra imagen, la cambio por esa.".into())); }
    let Some(image) = &files.image else { return Some(Direct::Say("Adjúntame la imagen con 📎 (JPG, PNG o WebP) y vuelve a pedírmelo.".into())) };
    let noun = r"(?:car[áa]tula|portada|cover|imagen|foto(?:graf[íi]a)?|logo)";
    let phrase = format!(r"(?i)[,;.]?\s*(?:\by\s+)?(?:\b(?:quiero\s+)?(?:que\s+)?(?:lleve|tenga|pon(?:le|lo|me|la|sela)?|p[óo]n(?:sela|la)|usa|utiliza|mete(?:le)?|a[ñn]ade(?:le)?|c[áa]mbia(?:le)?|guarda(?:le)?|escribe(?:le)?)\s+)?(?:\b(?:esta|este|la|el|una|esa|mi|de|como|con|en|que|te|he|adjunto|adjuntado|por)\s+)*{noun}\b(?:\s+(?:adjunt[ao]|que (?:te )?(?:adjunto|he adjuntado|he pasado|paso)|(?:de|como|para)(?: la| el)? {noun}))*(?:\s+(?:del?|al?|a este|a ese|en el|en este) (?:audio|mp3|archivo|canci[óo]n|disco|[áa]lbum))?(?:\s+por (?:esta|la|una|otra)(?: (?:adjunta|nueva|imagen|foto|otra|que (?:te )?(?:adjunto|he adjuntado)))*)?");
    let rest = re(&phrase).replace_all(&raw, " , ").to_string();
    let rest = re(r"(?i)^[\s,;.]*(?:y\s+)?|[\s,;.]*(?:\by)?[\s,;.]*$").replace_all(&rest, "").to_string();
    let rest = re(r"\s*,[\s,]*").replace_all(&rest, ", ").to_string();
    let (mut steps, mut tags) = (Vec::new(), json!({}));
    if !rest.is_empty() {
        let before = match voxi_steps::tags(&rest) { Some((before, found)) => { tags = json!(found); before } None => rest };
        if !before.is_empty() { let read = voxi_steps::read(&interpret(&before, own), &files.attached, false); if read.unclear || !read.left.is_empty() { return None; } steps = read.steps; }
    }
    let said = plain(&raw);
    let Some(path) = files.active(&said).filter(|p| Path::new(p).is_file()) else { return Some(Direct::Say(files.missing())) };
    // Solo un MP3 lleva carátula: si no lo es, se convierte antes.
    let formats: Vec<&Value> = steps.iter().filter(|s| s["kind"] == "convert").collect();
    if formats.iter().any(|s| !s["value"].as_str().unwrap_or("").starts_with("mp3")) { return Some(Direct::Say("La carátula solo cabe en un MP3. Pídemelo en MP3 y te la pongo.".into())); }
    let mp3 = path.to_lowercase().ends_with(".mp3");
    if steps.is_empty() && mp3 { return Some(Direct::Call("voice_write_tags", json!({ "tags": tags, "cover_path": image }))); }
    // Al editar ya sale un MP3.
    if formats.is_empty() && steps.is_empty() { steps.push(json!({ "kind": "convert", "value": "mp3" })); }
    let mut last = json!({ "kind": "tags", "value": null, "tags": tags });
    last["cover"] = json!(image);
    steps.push(last);
    Some(Direct::Call("voxi_process", json!({ "process": { "steps": steps }, "input_path": path })))
}
async fn simple(engine: &Engine, request: &str, files: &Files) -> Option<Direct> {
    let at = text_start(request);
    let raw = &request[..at];
    let said = plain(raw);
    let spoken = request[at..].trim_start_matches(|c: char| ":«\"“\n ".contains(c)).trim_end_matches(['»', '"', '”']).trim();
    if said.is_empty() || mentions(&said, "no") || (["luego", "despues"].iter().any(|w| mentions(&said, w)) && !mentions(&said, "une")) { return None; }

    if !spoken.is_empty() { return None; }

    let asks = request.contains('?');
    if mentions(&said, "cuanto dura") && understood(&said, &["cuanto", "dura", "adjunto"]) {
        if files.active(&said).is_none_or(|p| !Path::new(p).is_file()) { return Some(Direct::Say(files.missing())); }
        return real_length(engine, &said, files).await.map(Direct::Say);
    }
    if asks && mentions(&said, "que volumen tiene") && understood(&said, &["que", "volumen", "tiene", "esta", "adjunto"]) || asks && mentions(&said, "cuantos silencios hay") && understood(&said, &["cuantos", "silencios", "hay", "tiene", "adjunto", "largos"]) {
        let Some(path) = files.active(&said).filter(|p| Path::new(p).is_file()) else { return Some(Direct::Say(files.missing())) };
        let seen = crate::audio::analyze(&engine.layout, &json!({ "input_path": path, "peaks": false, "loudness": mentions(&said, "volumen"), "silence": { "min": if mentions(&said, "largos") { 1.0 } else { 0.5 } } })).await.ok()?;
        let name = voxi_files::file_name(path);
        if mentions(&said, "volumen") {
            return Some(Direct::Say(match seen["loudness"].as_f64() {
                Some(v) => format!("«{name}» está a {} LUFS. Lo habitual es −16 para voces y podcasts, −14 en redes y −23 en radio y televisión. Si quieres, dime «iguala el volumen».", voxi_steps::short(v).replace('.', ",").replace('-', "−")),
                None => format!("«{name}» es todo silencio."),
            }));
        }
        let cuts: Vec<f64> = seen["silences"].as_array().into_iter().flatten().filter_map(|c| Some(c[1].as_f64()? - c[0].as_f64()?)).collect();
        return Some(Direct::Say(match cuts.len() { 0 => format!("«{name}» no tiene silencios largos entre frases, ni al principio o al final."), n => format!("«{name}» tiene {}. Si los quito, durará {} menos.", if n == 1 { "un silencio de sobra".into() } else { format!("{n} silencios de sobra") }, length(cuts.iter().sum())) }));
    }
    if mentions(&said, "proyectos guardados") && understood(&said, &["proyectos", "guardados", "tengo", "hay", "dime", "ensename"]) {
        let mut names: Vec<String> = std::fs::read_dir(&engine.layout.projects).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("tacvs"))).filter_map(|p| p.file_stem().map(|n| format!("«{}»", n.to_string_lossy()))).collect();
        names.sort();
        return Some(Direct::Say(match names.len() { 0 => "No tienes ningún proyecto guardado.".into(), 1 => format!("Tienes un proyecto guardado: {}.", names[0]), n => format!("Tienes {n} proyectos guardados: {}.", names.join(", ")) }));
    }
    if mentions(&said, "proyecto") && said.starts_with("quita ") { return Some(Direct::Say("No puedo borrar proyectos: hazlo tú en la pantalla Proyectos.".into())); }
    if asks { return None; }

    if has(&said, &["quita"]) && mentions(&said, "ruido") { return Some(Direct::Say("Todavía no puedo quitar el ruido de fondo. Lo que sí puedo es bajar los agudos o los graves, donde suele notarse más, y quitar los silencios.".into())); }
    if has(&said, &["quita"]) && ["disco", "ordenador", "carpeta", "papelera", "equipo"].iter().any(|w| mentions(&said, w)) { return Some(Direct::Say("No puedo borrar archivos de tu equipo: hazlo tú desde su carpeta. Lo que sí puedo es quitar un trozo del audio en una copia.".into())); }

    // Una sola acción: si se piden dos («quita… y convierte…»), las ordena el modelo.
    let actions = [has(&said, &["quita"]), voxi_args::effect_in(&said).is_some(), mentions(&said, "volumen"), has(&said, &["divide"]), mentions(&said, "une") || mentions(&said, "mezcla"), has(&said, &["convierte"]), has(&said, &["transcribe"])];
    let (cut, effect, volume) = (actions[0], actions[1], actions[2]);
    // Quitar un trozo, poner un efecto y cambiar el volumen se hacen de una vez, en la misma edición.
    if !actions[3..].iter().any(|x| *x) && [cut, effect, volume].iter().filter(|x| **x).count() > 1 {
        let clear = understood(&said, &["quita", "primeros", "ultimos", "principio", "final", "todo", "salvo", "pon", "efecto", "radio", "eco", "robot", "bitcrusher", "calida", "sube", "baja", "volumen"])
            && (!cut || voxi_args::spoken_cut(raw, f64::MAX).is_some()) && (!effect || mentions(&said, "pon")) && (!volume || (mentions(&said, "sube") != mentions(&said, "baja") && (!cut || voxi_args::percent(raw).is_some())));
        return clear.then(|| Direct::Call("voice_render_audio", json!({})));
    }
    if actions.iter().filter(|x| **x).count() != 1 { return None; }
    let names: Vec<String> = files.attached.iter().map(|p| plain(&voxi_files::file_name(p))).collect();
    let known = |extra: &[&str]| { let mut all: Vec<&str> = names.iter().map(String::as_str).collect(); all.extend(extra); understood(&said, &all) };
    match actions.iter().position(|x| *x)? {
        0 if known(&["quita", "primeros", "primer", "ultimos", "ultimo", "principio", "final", "trozo", "tramo", "todo", "salvo"]) && voxi_args::spoken_cut(raw, f64::MAX).is_some() => Some(Direct::Call("voice_render_audio", json!({}))),
        1 if known(&["pon", "efecto", "radio", "eco", "robot", "bitcrusher", "calida"]) => Some(Direct::Call("voice_render_audio", json!({}))),
        2 if (mentions(&said, "sube") != mentions(&said, "baja")) && known(&["sube", "baja", "volumen", "pon"]) && numbers(raw).len() <= 1 => Some(Direct::Call("voice_render_audio", json!({}))),
        3 => {
            let half = mentions(&said, "mitad");
            // «en 3 trozos» dice cuántos salen, no por dónde se corta.
            let parts = regex::Regex::new(r"(\d+)\s+(?:partes|trozos|pedazos|archivos|cortes)").unwrap();
            let count = parts.captures(raw).and_then(|c| c[1].parse::<usize>().ok()).or_else(|| regex::Regex::new(r"divide en (\d+)\b.* (?:segundo|en el)").unwrap().captures(&said).and_then(|c| c[1].parse().ok()));
            let mut points = numbers(raw);
            if let (Some(n), true) = (count.filter(|n| (2..=50).contains(n) && points.len() == 1), mentions(&said, "iguales") && known(&["divide", "partes", "trozos", "pedazos", "archivos", "iguales"])) {
                let seconds = crate::audio::duration(&engine.layout, Path::new(files.active(&said)?)).await;
                return (seconds > 0.0).then(|| Direct::Call("voice_split_audio", json!({ "split_points": (1..n).map(|i| (seconds * i as f64 / n as f64 * 100.0).round() / 100.0).collect::<Vec<_>>() })));
            }
            if let Some(n) = count { if let Some(i) = points.iter().position(|p| *p == n as f64) { points.remove(i); } if !half && points.len() + 1 != n { return None; } }
            let clear = known(&["divide", "mitad", "partes", "trozos", "pedazos", "archivos", "cortando"]) && (half != !points.is_empty()) && !raw.contains("minuto");
            clear.then(|| Direct::Call("voice_split_audio", json!({ "split_points": points })))
        }
        4 => {
            let mut order: Vec<(usize, &String)> = files.attached.iter().zip(&names).filter_map(|(p, n)| Some((said.find(n.as_str())?, p))).collect();
            order.sort();
            let mix = mentions(&said, "mezcla");
            if order.len() < 2 || order.len() != files.attached.len() || !known(&["une", "mezcla", "suenen", "seguidos", "detras", "otro", "uno", "tras", "continuacion", "primero", "luego", "despues", "seguido", "todo", "final"]) { return None; }
            // «pega B a continuación de A»: suena antes el que se nombra al final.
            if !mix && order.len() == 2 && ["continuacion de", "detras de"].iter().any(|w| said.find(w).is_some_and(|i| i > order[0].0 && said[i + w.len()..].trim_start().starts_with(&names[files.attached.iter().position(|p| p == order[1].1).unwrap()]))) { order.reverse(); }
            Some(Direct::Call("voice_merge_audio", json!({ "input_paths": order.iter().map(|(_, p)| p).collect::<Vec<_>>(), "mode": if mix { "mix" } else { "append" } })))
        }
        5 if voxi_args::format("", raw).is_some() && known(&["convierte", "formato", "mp3", "wav", "ulaw", "alaw", "sln", "sln16", "asterisk", "centralita", "16khz", "8khz", "24khz", "48khz", "mono"]) => Some(Direct::Call("voice_convert_audio", json!({}))),
        6 if known(&["transcribe", "faster", "whisper", "cpp", "fasterwhisper", "whispercpp", "dicen", "dice"]) => Some(Direct::Call("voice_transcribe", json!({}))),
        _ => None,
    }
}

fn length(seconds: f64) -> String {
    let total = seconds.round() as u64;
    if seconds < 10.0 { return format!("{seconds:.1} segundos").replace(".0 ", " ").replace('.', ","); }
    match (total / 60, total % 60) { (0, s) => format!("{s} segundos"), (1, 0) => "1 minuto".into(), (m, 0) => format!("{m} minutos"), (1, s) => format!("1 minuto y {s} segundos"), (m, s) => format!("{m} minutos y {s} segundos") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::Layout;
    #[test]
    fn la_caratula_es_la_imagen_adjunta() {
        let dir = tempfile::tempdir().unwrap();
        let file = |n: &str| { let p = dir.path().join(n); std::fs::write(&p, "x").unwrap(); p.to_string_lossy().to_string() };
        let (mp3, wav, image) = (file("a.mp3"), file("b.wav"), file("logo.jpg"));
        let files = |audio: &str| Files { attached: vec![audio.to_string()], image: Some(image.clone()), ..Default::default() };
        for said in ["ponle esta carátula", "pon logo.jpg de portada", "cámbiale la carátula al mp3 por esta", "añádele la imagen que te he adjuntado"] {
            assert_eq!(cover(said, &files(&mp3), &[]), Some(Direct::Call("voice_write_tags", json!({ "tags": {}, "cover_path": image }))), "{said}");
        }
        // Solo cabe en un MP3: antes se convierte.
        let Some(Direct::Call("voxi_process", args)) = cover("ponle esta carátula y de título Navidad", &files(&wav), &[]) else { panic!() };
        assert_eq!(args["process"]["steps"], json!([{ "kind": "convert", "value": "mp3" }, { "kind": "tags", "value": null, "tags": { "title": "Navidad" }, "cover": image }]));
        assert!(matches!(cover("ponle una carátula", &Files { attached: vec![mp3.clone()], ..Default::default() }, &[]), Some(Direct::Say(_))));
        assert_eq!(cover("genera con Elvira: mira la portada", &files(&mp3), &[]), None);
    }
    #[test]
    fn subir_no_siempre_es_el_volumen() {
        for (said, means) in [("súbele un 20 por ciento la velocidad", "sube un 20 por ciento la velocidad"), ("sube los graves 6 dB", "sube los graves 6 dB"), ("súbelo un 20%", "sube el volumen un 20%"), ("sube el volumen y los graves", "sube el volumen y los graves")] { assert_eq!(interpret(said, &[]), means, "{said}"); }
    }
    #[test]
    fn traduce_sin_tocar_el_texto() {
        for (said, means) in [
            ("elimina los dos segundos del final", "quita los 2 segundos del final"),
            ("Bájale el volumen un 15%, por favor", "baja el volumen un 15%, por favor"),
            ("suena muy fuerte, bájalo", "baja el volumen"),
            ("aumenta un 5%, que no se oye", "sube el volumen un 5%, que"),
            ("quita el eco y quita el final", "quita el efecto eco y quita el final"),
            ("quiero escuchar el audio", "quiero escuchar el audio"),
            ("léeme despacito con Jorge: Sube la música, fuera", "genera más despacio con Jorge: Sube la música, fuera"),
            ("quita la parte del 1:30 al 1:40", "quita la parte del 1:30 al 1:40"),
            ("convierte eco.wav a mp3", "convierte eco.wav a mp3"),
            ("baja el tono", "baja el tono"),
        ] { assert_eq!(interpret(said, &[]), means, "{said}"); }
    }
    #[test]
    fn el_vocabulario_propio_manda() {
        let dir = tempfile::tempdir().unwrap();
        write_guides(dir.path());
        assert!(own(dir.path()).is_empty());
        std::fs::write(dir.path().join("VOCABULARIO.md"), "# Mío\r\n\r\n- niquelado, dale → pon efecto cálida\r\n- como siempre -> convierte a mp3\r\n").unwrap();
        write_guides(dir.path());
        let own = own(dir.path());
        assert_eq!(interpret("déjamelo niquelado", &own), "déjamelo pon efecto cálida");
        assert_eq!(interpret("Como siempre.", &own), "convierte a mp3.");
        let tools = std::fs::read_to_string(dir.path().join("HERRAMIENTAS.md")).unwrap();
        assert!(tools.contains("- `rate`: Velocidad en porcentaje. De -50 a 50.") && tools.contains("cárgate"));
    }
    #[test]
    fn saca_la_expresion_de_la_explicacion() {
        let learned = |said: &str, means: &str| lesson(said, &interpret(means, &[]), &[]);
        for (said, means, from, to) in [
            ("déjamelo niquelado", "ponle efecto cálida", "déjamelo niquelado", "pon efecto cálida"),
            ("dale un toque de la casa al audio, porfa", "ponle efecto cálida", "toque de la casa", "efecto cálida"),
            ("Móchale 5 segundos del final", "quita 5 segundos del final", "móchale", "quita"),
            ("pon esto en plan fiesta: Hola", "genera con Álvaro más rápido", "pon esto en plan fiesta", "genera con Álvaro más rápido"),
        ] { assert_eq!(learned(said, means), Some((from.to_string(), to.to_string())), "{said}"); }
        // Ya se entendía, lleva cifras, nombra un archivo o la palabra vale para todo.
        for (said, means) in [("ponle eco", "pon eco"), ("plan 9", "pon efecto radio"), ("arréglalo", "une uno.wav con dos.wav"), ("eso", "pon efecto radio")] { assert_eq!(learned(said, means), None, "{said}"); }
        for order in ["déjamelo niquelado", "arréglalo", "quiero algo especial", "dale caña"] { assert!(unknown(order, &interpret(order, &[])), "{order}"); }
        for other in ["hola", "gracias", "cuéntame un chiste", "¿qué sabes hacer?", "ayúdame", "súbelo", "mándaselo por correo a mi jefe", "analiza este audio", "conviértelo", "transcríbelos", "únelas"] { assert!(!unknown(other, &interpret(other, &[])), "{other}"); }
        let two = Files { attached: vec!["/x/uno.wav".into(), "/x/dos.wav".into()], ..Default::default() };
        assert!(missed("déjalo más mono", "déjalo más mono", "El audio activo es voz.wav.", &Files::default()) && missed("primero uno.wav y detrás dos.wav", "", "Listo.", &two));
        assert!(!missed("hola", "hola", "¡Hola!", &Files::default()) && !missed("tradúcelo al francés", "", "No puedo traducir al francés.", &Files::default()));
        assert!(guesses_length("La grabación tiene una duración de aproximadamente 1 minuto y 30 segundos.") && !guesses_length("Puedo quitar 3 segundos del principio."));
        assert_eq!(in_words("voice_convert_audio", &json!({ "profile": "wav_16k" })).as_deref(), Some("convierte a wav 16khz"));
        assert_eq!(in_words("voice_render_audio", &json!({ "effect": "none", "volume": -20.0 })).as_deref(), Some("baja el volumen un 20 por ciento"));
        assert_eq!(in_words("voice_render_audio", &json!({ "effect": "echo", "cuts": [[0, 1]] })), None);
    }
    #[test]
    fn apunta_y_borra_sin_tocar_lo_demas() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("VOCABULARIO.md"), "# Mío\n\n- niquelado, dale brillo → pon efecto radio\nuna nota\n").unwrap();
        teach(dir.path(), "Niquelado", "pon efecto cálida").unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("VOCABULARIO.md")).unwrap(), "# Mío\n\n- dale brillo → pon efecto radio\nuna nota\n- Niquelado → pon efecto cálida\n");
        assert_eq!(interpret("niquelado", &own(dir.path())), "pon efecto cálida");
        unteach(dir.path(), "niquelado").unwrap();
        assert_eq!(own_list(dir.path()).len(), 1);
        assert!(teach(dir.path(), "a → b", "c").is_err() && teach(dir.path(), "eso", "pon efecto radio").is_err());
    }
    #[test]
    fn el_manual_nombra_todo_lo_que_hay() {
        for name in QWEN_SPEAKERS.iter().chain(&["radio", "echo", "robot", "bitcrusher", "warm", "append", "mix", "stereo", "asterisk_pack"]).chain(crate::audio::PROFILES.iter().filter(|p| **p != "mp3_original")) { assert!(MANUAL.contains(name), "{name}"); }
        // Fuera quedan las que Voxi no usa y las que consulta el programa por su cuenta.
        for t in crate::tools::definitions() { let name = t["name"].as_str().unwrap(); assert!(MANUAL.contains(name) || ["voice_studio_status", "voice_generate_batch", "voice_job_status", "voice_project_read", "voice_project_save", "voice_project_delete", "voice_save_clone_profile"].contains(&name), "{name}"); }
    }
    #[test]
    fn cada_apartado_del_manual_se_encuentra() {
        assert_eq!(manual().len(), MANUAL.matches("\n## ").count());
        assert!(help("quita los 2 segundos del final").contains("cuts") && !help("quita los 2 segundos del final").contains("split_points van"));
        assert_eq!(help("gracias"), "");
        assert!(help("pon efecto radio: transcribe").contains("Efectos") && !help("pon efecto radio: transcribe").contains("whispercpp"));
    }
    #[tokio::test]
    async fn resuelve_solo_lo_que_entiende_entero() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(Layout::from_root(dir.path(), true));
        std::fs::write(engine.layout.voices.join("profiles.json"), json!({ "Lucía": { "sample": "samples/l.wav" } }).to_string()).unwrap();
        std::fs::write(engine.layout.projects.join("Radio.tacvs"), "{}").unwrap();
        let files = Files { attached: vec!["/x/uno.wav".into(), "/x/dos.wav".into()], ..Default::default() };
        let ask = |said: &'static str| { let (engine, files) = (engine.clone(), files.clone()); async move { direct(&engine, &interpret(said, &[]), &files).await } };
        let call = |name: &'static str, args: Value| Some(Direct::Call(name, args));
        assert_eq!(ask("elimina los 2 primeros segundos").await, call("voice_render_audio", json!({})));
        assert_eq!(ask("quédate solo con los 10 primeros segundos").await, call("voice_render_audio", json!({})));
        assert_eq!(ask("pon primero dos.wav, luego uno.wav, todo seguido").await, call("voice_merge_audio", json!({ "input_paths": ["/x/dos.wav", "/x/uno.wav"], "mode": "append" })));
        assert_eq!(ask("elimina los primeros 2 segundos").await, call("voice_render_audio", json!({})));
        assert_eq!(ask("ponle efecto de robot").await, call("voice_render_audio", json!({})));
        assert_eq!(ask("quita los 3 primeros segundos y ponle eco").await, call("voice_render_audio", json!({})));
        assert_eq!(ask("quita los 3 primeros segundos y el eco").await, None);
        assert!(matches!(ask("borra este audio de mi disco").await, Some(Direct::Say(_))));
        assert_eq!(ask("divide en 3 trozos en el 4 y en el 9").await, call("voice_split_audio", json!({ "split_points": [4.0, 9.0] })));
        assert_eq!(ask("pega dos.wav a continuación de uno.wav").await, call("voice_merge_audio", json!({ "input_paths": ["/x/uno.wav", "/x/dos.wav"], "mode": "append" })));
        assert_eq!(ask("que diga Lucía: hola").await, call("voice_generate_audition", json!({ "text": "hola", "engine": "clone", "profile": "Lucía" })));
        assert_eq!(ask("que Lucía cuente esto: hola").await, ask("que diga Lucía: hola").await);
        assert_eq!(ask("mis proyectos").await, Some(Direct::Say("Tienes un proyecto guardado: «Radio».".into())));
        for other in ["di: hola", "quita el eco del final", "que diga Lucía con tono triste: hola", "no le pongas eco", "divide en 3 trozos", "sube el volumen de la música de fondo", "¿puedes ponerle eco?", "une uno.wav con otro.wav", "cuéntame un chiste"] { assert_eq!(ask(other).await, None, "{other}"); }
        // Varios pasos en una frase, o ajustes que no caben en una sola edición, salen como pasos seguidos.
        let kinds = |d: Option<Direct>| match d { Some(Direct::Call("voxi_process", a)) => a["process"]["steps"].as_array().unwrap().iter().map(|s| s["kind"].as_str().unwrap().to_string()).collect::<Vec<_>>().join(" "), other => format!("{other:?}") };
        let one = Files { open: Some(dir.path().join("uno.wav").to_string_lossy().to_string()), ..Default::default() };
        std::fs::write(dir.path().join("uno.wav"), "").unwrap();
        for (said, want) in [("quita los primeros 2 segundos y conviértelo a mp3", "trim_start convert"), ("sube los graves 6 dB", "eq"), ("ponle eco al 40 por ciento", "effect"), ("que Lucía diga con eco y en mp3: hola", "generate effect convert"), ("hay dos trozos que sobran: del 5 al 8 y del 20 al 25", "cut cut")] {
            assert_eq!(kinds(direct(&engine, &interpret(said, &[]), &one).await), want, "{said}");
        }
        assert!(matches!(direct(&engine, "sube los graves", &Files::default()).await, Some(Direct::Say(_))), "sin audio, lo pide");
        assert_eq!(tags(&engine, "ponle de título Eco en la cueva", &one, &[]).await, call("voice_write_tags", json!({ "tags": { "title": "Eco en la cueva" } })));
        assert_eq!(length(95.0), "1 minuto y 35 segundos");
    }
}
