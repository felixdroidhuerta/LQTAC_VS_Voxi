//! Entiende sin el modelo una petición ya traducida con el vocabulario: saca los pasos (recortes, efectos con sus ajustes,
//! ecualizador, volumen, dividir, unir, formato, transcripción y etiquetas) en el orden en que hay que darlos.
//! Cada cosa que reconoce la borra de la frase; lo que queda sin reconocer se devuelve, y con ello decide quien llama.
use crate::voxi_args::plain;
use crate::voxi_files::file_name;
use regex::Regex;
use serde_json::{json, Map, Value};

/// Bandas del ecualizador del programa, en Hz.
pub const BANDS: [i64; 8] = [60, 170, 310, 600, 1000, 3000, 6000, 12000];
const LOW: [i64; 3] = [60, 170, 310];
const MID: [i64; 3] = [600, 1000, 3000];
const HIGH: [i64; 2] = [6000, 12000];
/// Decibelios si no se dice cuántos.
const USUAL_DB: f64 = 4.0;
const T: &str = r"(\d+(?:\.\d+)?)";

/// Las formas de cada verbo; se reconocen también con pronombres («córtamelo», «pásalos»).
const VERBS: [(&str, &[&str]); 17] = [
    ("quita", &["quita", "quitar", "corta", "cortar", "cortes", "quites", "quitas", "recorta", "recortar", "elimina", "eliminar", "borra", "borrar", "suprime", "suprimir"]),
    ("divide", &["divide", "dividir", "separa", "separar", "trocea", "trocear", "partir"]),
    ("sube", &["sube", "subir", "subas", "subes", "aumenta", "aumentar", "realza", "realzar", "refuerza", "reforzar", "potencia"]),
    ("baja", &["baja", "bajar", "bajes", "bajas", "reduce", "reducir", "atenua", "atenuar", "suaviza", "suavizar"]),
    ("pon", &["pones", "pongas", "pon", "poner", "mete", "meter", "anade", "anadir", "aplica", "aplicar", "echa"]),
    ("convierte", &["convierte", "convertir", "conviertas", "pases", "pasa", "pasar", "exporta", "exportar", "guarda", "guardar", "deja"]),
    ("transcribe", &["transcribe", "transcribir"]),
    ("traduce", &["traduce", "traducir"]),
    ("une", &["une", "unir", "junta", "juntar", "pega", "pegar"]),
    ("mezcla", &["mezcla", "mezclar"]),
    ("genera", &["genera", "generar"]),
    ("ecualiza", &["ecualiza", "ecualizar"]),
    ("iguala", &["iguala", "igualar", "igualando"]),
    ("normaliza", &["normaliza", "normalizar", "normalices", "normalizado", "normalizada", "normalizados", "normalizadas"]),
    ("nivela", &["nivela", "nivelar", "niveles", "nivelado", "nivelada"]),
    ("menos", &["menos"]),
    ("mas", &["mas"]),
];
const PRONOUNS: [&str; 19] = ["lo", "la", "le", "los", "las", "les", "me", "melo", "mela", "melos", "melas", "selo", "sela", "selos", "selas", "telo", "tela", "te", "se"];
/// Solo son el verbo con pronombre: «parte» y «quedan» sueltos son otra cosa.
const WITH_PRONOUN: [(&str, &str); 2] = [("parte", "divide"), ("traza", "divide")];

fn canonical(word: &str) -> String {
    for (verb, forms) in VERBS { if forms.iter().any(|f| word == *f || word.strip_prefix(f).is_some_and(|rest| PRONOUNS.contains(&rest))) { return verb.into(); } }
    WITH_PRONOUN.iter().find(|(f, _)| word.strip_prefix(f).is_some_and(|rest| PRONOUNS.contains(&rest))).map_or(word, |(_, v)| v).to_string()
}

fn re(pattern: &str) -> Regex { Regex::new(pattern).unwrap() }
fn n(text: &str) -> f64 { text.parse().unwrap_or(0.0) }
/// 1.50 → «1.5»; 2 → «2».
pub fn short(value: f64) -> String { format!("{}", (value * 100.0).round() / 100.0) }

/// Minúsculas sin tildes, con comas sueltas, los tiempos en segundos y los adjuntos como «@0».
fn fold(request: &str, files: &[String]) -> String {
    let mut text: String = request.to_lowercase().chars().map(|c| match c {
        'á' | 'à' => 'a', 'é' | 'è' => 'e', 'í' | 'ì' | 'ï' => 'i', 'ó' | 'ò' => 'o', 'ú' | 'ù' | 'ü' => 'u', 'ñ' => 'n', 'ç' => 'c',
        '\n' | ';' | '!' | '¡' | '(' | ')' => ',', c if c.is_ascii() => c, c if c.is_alphanumeric() => c, _ => ' ',
    }).collect();
    // Un nombre de archivo no es una petición: «radio.wav» no pide el efecto radio.
    let mut names: Vec<(usize, String)> = files.iter().enumerate().map(|(i, p)| (i, file_name(p).to_lowercase().chars().map(|c| match c { 'á' => 'a', 'é' => 'e', 'í' => 'i', 'ó' => 'o', 'ú' | 'ü' => 'u', 'ñ' => 'n', c => c }).collect())).collect();
    names.sort_by_key(|(_, name)| std::cmp::Reverse(name.len()));
    for (i, name) in &names { text = text.replace(name.as_str(), &format!(" @{} ", char::from(b'a' + *i as u8 % 26))); }
    // Un archivo que no está adjunto se queda sin entender.
    text = re(r"\S+\.(?:wav|mp3|m4a|ogg|flac|aac|opus|ulaw|alaw|sln)\b").replace_all(&text, " archivodesconocido ").to_string();
    let sub = |text: &str, pattern: &str, f: &dyn Fn(&regex::Captures) -> String| re(pattern).replace_all(text, |c: &regex::Captures| f(c)).to_string();
    text = sub(&text, r"(\d+):(\d\d)\b", &|c| short(n(&c[1]) * 60.0 + n(&c[2])));
    text = sub(&text, r"(\d),(\d)", &|c| format!("{}.{}", &c[1], &c[2]));
    text = sub(&text, r"\b(\d+(?:\.\d+)?) ?[-–] ?(\d+(?:\.\d+)?)\b", &|c| format!("del {} al {}", &c[1], &c[2]));
    text = text.replace('%', " por ciento ").replace(',', " , ");
    // Los puntos que no son decimales separan frases.
    text = sub(&text, r"\.(\D|$)", &|c| format!(" , {}", &c[1]));
    text = sub(&text, r"[^a-z0-9.,@\s]", &|_| " ".into());
    text = text.split_whitespace().map(canonical).collect::<Vec<_>>().join(" ");
    for (pattern, base) in [(r"\bmedio segundo\b", 0.5), (r"\b(?:un )?segundo y medio\b", 1.5), (r"\bmedio minuto\b", 30.0), (r"\b(?:un )?minuto y medio\b", 90.0)] { text = sub(&text, pattern, &|_| format!("{} segundos", short(base))); }
    text = sub(&text, &format!(r"\b{T} ?(?:s|seg|sg)\b"), &|c| format!("{} segundos", &c[1]));
    text = sub(&text, r"\bun segundo\b", &|_| "1 segundos".into());
    text = sub(&text, r"\bun minuto\b", &|_| "1 minutos".into());
    text = sub(&text, &format!(r"\b{T} segundos? y medio\b"), &|c| format!("{} segundos", short(n(&c[1]) + 0.5)));
    text = sub(&text, &format!(r"\b{T} minutos? y medio\b"), &|c| format!("{} segundos", short(n(&c[1]) * 60.0 + 30.0)));
    text = sub(&text, &format!(r"\b{T} minutos?(?: y)? {T} segundos?\b"), &|c| format!("{} segundos", short(n(&c[1]) * 60.0 + n(&c[2]))));
    text = sub(&text, &format!(r"\b{T} minutos?\b"), &|c| format!("{} segundos", short(n(&c[1]) * 60.0)));
    text = sub(&text, &format!(r"\bminuto {T}\b"), &|c| format!("segundo {}", short(n(&c[1]) * 60.0)));
    text
}

/// La frase con lo ya entendido borrado, conservando las posiciones.
struct Reader { text: String, verbs: Vec<(usize, &'static str, bool)>, steps: Vec<(usize, Value)> }
impl Reader {
    /// Lo siguiente que encaja, ya borrado, con su posición y sus grupos.
    fn take(&mut self, pattern: &str) -> Option<(usize, Vec<String>)> { self.take_in(pattern, 0, usize::MAX) }
    fn take_in(&mut self, pattern: &str, from: usize, to: usize) -> Option<(usize, Vec<String>)> {
        let to = to.min(self.text.len());
        let (start, end, groups) = {
            let c = re(pattern).captures(&self.text[from..to])?;
            let all = c.get(0).unwrap();
            (from + all.start(), from + all.end(), (0..c.len()).map(|i| c.get(i).map_or(String::new(), |m| m.as_str().to_string())).collect())
        };
        self.text.replace_range(start..end, &"#".repeat(end - start));
        Some((start, groups))
    }
    /// El último verbo dicho antes de `at` que esté entre `kinds`, y queda marcado como atendido.
    fn verb(&mut self, at: usize, kinds: &[&str]) -> Option<&'static str> { let v = self.verbs.iter_mut().rev().find(|(p, v, _)| *p <= at && kinds.contains(v))?; v.2 = true; Some(v.1) }
    /// Los verbos de acción anterior y siguiente a `at`, sin contar «más» ni «menos».
    fn action(&self, at: usize) -> Option<&'static str> { self.verbs.iter().rev().find(|(p, v, _)| *p <= at && !["mas", "menos"].contains(v)).map(|(_, v, _)| *v) }
    fn next_action(&self, at: usize) -> usize { self.verbs.iter().find(|(p, v, _)| *p > at && !["mas", "menos"].contains(v)).map_or(self.text.len(), |(p, _, _)| *p) }
    fn add(&mut self, at: usize, step: Value) { self.steps.push((at, step)); }
}

/// Lo que se ha entendido de una petición.
#[derive(Default, Debug)]
pub struct Read {
    pub steps: Vec<Value>,
    /// Palabras que no se han reconocido.
    pub left: Vec<String>,
    /// Un verbo se ha quedado sin nada que hacer, o la frase niega algo.
    pub unclear: bool,
    /// Audio sobre el que se trabaja, si la frase nombra varios y solo se cambia uno.
    pub input: Option<String>,
    /// Velocidad, tono, volumen y estilo de la voz que se va a generar.
    pub voice: Map<String, Value>,
}

const EFFECTS: [(&str, &str); 5] = [("radio", "radio"), ("eco", "echo"), ("robot", "robot"), ("bitcrusher", "bitcrusher"), ("calida", "warm")];
/// Palabras que acompañan a estas acciones y no cambian nada.
const EXTRA: [&str; 55] = ["hazle", "orden", "todos", "todas", "arreglalo", "estos", "estas", "esos", "solo", "pero", "como", "resultado", "conjunto", "todo", "hay", "trozo", "trozos", "tramo", "tramos", "parte", "partes", "ambas", "cada", "efecto", "efectos", "ecualizador", "banda", "bandas", "zona", "frecuencia", "frecuencias", "despues", "luego", "tambien", "ademas", "entonces", "formato", "repita", "repeticion", "retardo", "retraso", "intensidad", "fuerza", "decibelios", "db", "si", "vez", "tres", "sonido", "quede", "audios", "archivos", "te", "tiene", "listo"];

/// El vocabulario cambia «sube» por «sube el volumen»: si a continuación viene una banda, la velocidad o el tono, no hablaba
/// del volumen.
pub fn not_volume(request: &str) -> String {
    re(&format!(r"(?i)\b(sube|baja) el volumen ((?:(?:un poco|bastante|mucho|un {T} ?%|un {T} por ciento|{T} ?(?:db|decibelios)|de|a|en|la|las|los|el|m[aá]s|un)\s+)*(?:graves|bajos|medios|agudos|banda|zona|frecuencias?|velocidad|tono|{T} ?k?hz)\b)")).replace_all(request, "$1 $2").to_string()
}

/// Lee la petición (sin el texto que se vaya a decir). `voice`: hay un texto, así que se genera una voz.
pub fn read(request: &str, files: &[String], voice: bool) -> Read {
    let mut text = fold(request, files);
    let swap = |text: &str, pattern: &str, to: &str| re(pattern).replace_all(text, to).to_string();
    text = swap(&text, r"\b(sube|baja) (?:sube|baja) el volumen ", "$1 ");
    text = swap(&text, r"\bsin (graves|bajos|medios|agudos)\b", "quita $1");
    // «Hay trozos que se oyen flojos y otros muy fuertes».
    text = swap(&text, r"\b(?:porque |que |ya que )?(?:hay |tiene )?(?:(?:unas|algunas|unos|algunos) )?(?:partes|trozos|momentos|frases|palabras|zonas|ratos)\b[^,]*\b(?:floj|fuert|baj[oa]s|alt[oa]s|mas\b)[^,]*\botr[oa]s\b[^,]*", " , nivela el volumen ");
    // «Mezcla los dos y que la música se desvanezca»: al final solo queda ella.
    text = swap(&text, r"\bque (?:la|el) (?:musica|cancion|melodia|sintonia|fondo) pon fundido\b", "pon fundido");
    // «Los 2 primeros segundos de silencio» son un tramo, no todos los silencios.
    text = swap(&text, &format!(r"((?:(?:primer|ultim)[oa]s? (?:{T} )?|(?:primer|ultim)[oa]s? )segundos?|{T} segundos? (?:primer|ultim|inicial|final)[a-z]*) de silencios?\b"), "$1");
    text = swap(&text, r"\bsin silencios?\b", ", quita los silencios");
    // Lo que se pide que no cambie no hay que hacerlo.
    text = swap(&text, r"\b(?:no (?:toques|cambies|muevas|modifiques|alteres)|sin (?:tocar|cambiar|mover|modificar)) (?:el |la |los |las )?(?:volumen|velocidad|tono|formato|resto)\b", ",");
    text = swap(&text, r"\b(?:(?:convierte|manten|manteniendo|dejando) )?(?:el |la )?(?:volumen|resto|tono|velocidad)(?: (?:como esta|igual|tal cual|se queda|que se quede))+\b", ",");
    // «Transcribe después de quitar…»: primero lo segundo.
    if let Some(c) = re(r"^(.+?)\s*,?\s*(?:despues de|tras) (quita|pon|sube|baja|convierte|une|mezcla|divide)\b(.*)$").captures(&text.clone()) { text = format!("{}{} , {}", &c[2], &c[3], &c[1]); }

    let mut verbs = Vec::new();
    for m in re(r"[a-z]+").find_iter(&text) { if let Some((verb, _)) = VERBS.iter().find(|(v, _)| *v == m.as_str()) { verbs.push((m.start(), *verb, false)); } }
    let mut r = Reader { text, verbs, steps: Vec::new() };
    let mut out = Read { unclear: re(r"\b(?:no|ni|nunca|sin)\b").is_match(&r.text), ..Default::default() };

    out.input = loudness(&mut r, files);
    fades(&mut r);
    silences(&mut r);
    merge(&mut r, files);
    out.unclear |= gather(&mut r);
    r.take_all(r"\b(?:las|los|ambas|cada una de las|todas las) (?:\d+ )?(?:partes|trozos)\b", |_, _, _| true);
    out.unclear |= formats(&mut r);
    if voice { delivery(&mut r, &mut out.voice); }
    effects(&mut r);
    equalizer(&mut r);
    volume(&mut r);
    splits(&mut r);
    cuts(&mut r, &mut out.unclear);
    // «Pásame a texto lo que dicen»: las dos expresiones piden lo mismo.
    while let Some((at, _)) = r.take(r"\btranscribe\b") { for v in r.verbs.iter_mut().filter(|v| v.1 == "transcribe") { v.2 = true; } if !r.steps.iter().any(|(_, s)| s["kind"] == "transcribe") { r.add(at, json!({ "kind": "transcribe", "value": null })); } }
    if let Some((at, _)) = r.take(r"\btraduce(?: al?)? ingles\b") {
        r.verb(at, &["traduce"]);
        match r.steps.iter_mut().find(|(_, s)| s["kind"] == "transcribe") { Some((_, s)) => s["value"] = json!("en"), None => r.add(at, json!({ "kind": "transcribe", "value": "en" })) }
    }

    out.unclear |= r.verbs.iter().any(|(_, v, used)| !used && ["quita", "divide", "sube", "baja", "convierte", "une", "mezcla", "traduce", "ecualiza", "iguala", "normaliza", "nivela"].contains(v));
    out.left = r.text.split(|c: char| c.is_whitespace() || "#,".contains(c)).filter(|w| !w.is_empty() && !VERBS.iter().any(|(v, _)| v == w) && !EXTRA.contains(w) && !crate::voxi_guide::FILLER.contains(w)).map(str::to_string).collect();
    out.steps = ordered(r.steps);
    out
}
impl Reader {
    /// Recorre todo lo que encaja; `f` recibe la posición y los grupos, y devuelve false para dejarlo como estaba.
    fn take_all(&mut self, pattern: &str, mut f: impl FnMut(&mut Reader, usize, &[String]) -> bool) {
        let found: Vec<(usize, usize, Vec<String>)> = re(pattern).captures_iter(&self.text).map(|c| { let all = c.get(0).unwrap(); (all.start(), all.end(), (0..c.len()).map(|i| c.get(i).map_or(String::new(), |m| m.as_str().to_string())).collect()) }).collect();
        for (start, end, groups) in found { if f(self, start, &groups) { self.text.replace_range(start..end, &"#".repeat(end - start)); } }
    }
}

/// Los recortes seguidos se hacen del final al principio, para que uno no mueva los segundos del siguiente. El formato va
/// después de lo que cambia el sonido.
fn ordered(mut found: Vec<(usize, Value)>) -> Vec<Value> {
    // Entre dos uniones o divisiones, el volumen se iguala cuando ya está todo puesto y los fundidos van al final.
    found.sort_by_key(|(at, _)| *at);
    let mut group = 0;
    let mut placed: Vec<((usize, u8), (usize, Value))> = found.into_iter().map(|(at, s)| {
        let kind = s["kind"].as_str().unwrap_or("");
        if ["merge", "split"].contains(&kind) { group += 1; }
        ((group, match kind { "normalize" => 1, "fade" => 2, "transcribe" => 3, _ => 0 }), (at, s))
    }).collect();
    placed.sort_by_key(|(place, _)| *place);
    let found = placed.into_iter().map(|(_, s)| s);
    let place = |s: &Value| match s["kind"].as_str().unwrap_or("") {
        "trim_end" => Some(f64::MIN), "keep" => Some(-1e9), "trim_start" => Some(f64::MAX),
        "cut" => s["value"].as_str().and_then(|v| v.split('-').next()).map(|a| -n(a)), _ => None,
    };
    let mut steps: Vec<Value> = found.map(|(_, s)| s).collect();
    let mut i = 0;
    while i < steps.len() {
        let end = i + steps[i..].iter().take_while(|s| place(s).is_some()).count();
        steps[i..end].sort_by(|a, b| place(a).unwrap().total_cmp(&place(b).unwrap()));
        i = end.max(i + 1);
    }
    let (last, mut first): (Vec<Value>, Vec<Value>) = steps.into_iter().partition(|s| s["kind"] == "convert");
    let at = first.iter().rposition(|s| s["kind"] != "transcribe").map_or(0, |i| i + 1);
    first.splice(at..at, last);
    first
}

/// «Iguala el volumen», «normalízalo a -14 LUFS», «al volumen de la radio», «al mismo volumen que @b» y «nivela». Devuelve
/// el audio que hay que cambiar cuando la frase nombra dos.
fn loudness(r: &mut Reader, files: &[String]) -> Option<String> {
    let file = |name: &str| files.get((name.as_bytes()[0] - b'a') as usize).cloned();
    let step = |value: f64| json!({ "kind": "normalize", "value": value });
    // Copiar el volumen de otro audio.
    let other = r"(?:(?:el|la|su) )?(?:(?:volumen|nivel) )?(?:del? )?(?:el |la )?";
    let like = r"(?:(?:el |su )?volumen (?:de(?:l)? )?(?:el |la )?)?";
    for pattern in [format!(r"\b(?:pon|convierte|iguala|sube|baja) {like}@([a-z]) (?:al?|en|con|para que (?:tenga|suene))(?: (?:el|al?|con))* mismo (?:volumen|nivel) (?:que|de) {other}@([a-z])\b"), format!(r"\biguala {like}@([a-z]) (?:con|al?) {other}@([a-z])\b")] {
        if let Some((at, g)) = r.take(&pattern) {
            r.verb(at, &["pon", "convierte", "iguala", "sube", "baja"]);
            let (Some(own), Some(other)) = (file(&g[1]), file(&g[2])) else { return None };
            let mut s = step(crate::audio::USUAL_LUFS);
            s["like"] = json!(other);
            r.add(at, s);
            return Some(own);
        }
    }
    let target = format!(r"(?: (?:(?:al?|en|de|con|unos|menos|volumen|nivel) )*{T} lufs\b| (?:a|en) (?:menos )?{T}\b)?");
    let place = r"(?: (?:al?|para|de|con)(?: el| la)?(?: (?:volumen|nivel) (?:de|para))?(?: el| la| un)? (radio|tele|television|tv|podcasts?|youtube|spotify|redes(?: sociales)?|instagram|tiktok)\b)?";
    let known = |g: &str, given: &str| -> f64 { if !given.is_empty() { -n(given).clamp(5.0, 40.0) } else { match g { "radio" | "tele" | "television" | "tv" => -23.0, "" | "podcast" | "podcasts" => crate::audio::USUAL_LUFS, _ => -14.0 } } };
    let plural = r"(?: (?:(?:los|las|estos|estas) \d+(?: (?:audios|archivos|grabaciones|pistas|partes|trozos))?|de|entre|el|la|los|las|a los|a las|a todos|a estos|estos|estas|todos|todas|esos|audios?|archivos?|grabacion(?:es)?|pistas?|ellos|partes?|trozos?|cada|uno|una)\b)*";
    let mut all: Vec<(usize, Value)> = Vec::new();
    r.take_all(&format!(r"\b(iguala|normaliza|nivela)(?: (?:el|los|su|mi|un|bien) ?)?(?: ?(?:volumen(?:es)?|niveles|nivel|sonido|audio))?{plural}{target}{place}(?: (?:al?|con el) mismo (?:volumen|nivel)\b)?"), |r, at, g| {
        r.verb(at, &["iguala", "normaliza", "nivela"]);
        let mut s = step(known(&g[4], if g[2].is_empty() { &g[3] } else { &g[2] }));
        if g[1] == "nivela" { s["level"] = json!(true); }
        if g[1] == "iguala" { s["each"] = json!(true); }
        all.push((at, s));
        true
    });
    // «Ponlo al volumen de la radio», «a -14 LUFS», «todos al mismo volumen».
    r.take_all(&format!(r"\b(?:(?:el |su )?(?:volumen|nivel) )?(?:al?|en|con)(?: el)?(?: menos)? {T} lufs\b|\b(?:(?:al?|con) )?(?:el )?(?:mismo )?(?:volumen|nivel) (?:de|para)(?: el| la| un)? (radio|tele|television|tv|podcasts?|youtube|spotify|redes(?: sociales)?|instagram|tiktok)\b|\b(?:al|con el|el) mismo volumen\b"), |r, at, g| {
        r.verb(at, &["pon", "convierte", "sube", "baja", "iguala", "normaliza"]);
        let v = if g[2].is_empty() && g[1].is_empty() { crate::audio::USUAL_LUFS } else { known(&g[2], &g[1]) };
        match all.last_mut() { Some((_, s)) => s["value"] = json!(v), None => { let mut s = step(v); if g[0].contains("mismo") { s["each"] = json!(true); } all.push((at, s)); } }
        true
    });
    if let Some((at, _)) = all.last() {
        r.verb(*at, &["pon", "convierte"]);
        // «Que los tres suenen igual».
        r.take_all(r"\b(?:los|las) (\d+)\b", |_, _, g| n(&g[1]) as usize == files.len());
    }
    // Dicho de dos maneras es una sola cosa.
    if let Some((at, mut first)) = all.first().cloned() { for (_, s) in &all[1..] { if s["level"] == true { first["level"] = json!(true); } if s["value"] != json!(crate::audio::USUAL_LUFS) { first["value"] = s["value"].clone(); } } r.add(at, first); }
    None
}

/// «Fundido de entrada de 2 segundos», «fundido de salida», «un fundido entre ellos».
fn fades(r: &mut Reader) {
    let t = format!(r"(?: ,)?(?: (?:de|en|con|durante|a|unos|cada uno|que dure))+ {T} segundos?");
    if let Some((at, g)) = r.take(&format!(r"\b(?:con |y )*(?:un |una )?fundidos?(?: (?:cruzado|encadenado))?(?: de {T} segundos?)?(?: (?:cruzado|entre (?:ellos|ellas|medias|uno y otro|cada uno|(?:los |cada |las )?(?:\d+ )?(?:audios?|archivos?|partes|trozos|pistas)(?: y audio)?)))(?:{t})?")) {
        r.verb(at, &["pon"]);
        let seconds = [&g[1], &g[2]].into_iter().find(|v| !v.is_empty()).map_or(1.0, |v| n(v));
        r.add(at, json!({ "kind": "cross", "value": seconds }));
    }
    let side = r"(entrada|salida|principio|final|inicio)";
    let mut found: Vec<(usize, f64, bool)> = Vec::new();
    let mut add = |at: usize, side: &str, seconds: &str| { let start = !["salida", "final"].contains(&side); let v = if seconds.is_empty() { 2.0 } else { n(seconds) }; if !found.iter().any(|(_, _, s)| *s == start) { found.push((at, v, start)); } };
    // Entrada y salida a la vez: «fundido de entrada y de salida de 1 segundo».
    r.take_all(&format!(r"\bfundidos?(?: de {T} segundos?)? (?:de |al? |del |en |la |el )*{side}(?:{t})? y(?: (?:un|otro|fundido|de|al?|del|en|la|el|pon))*(?: {T}(?: segundos?)?(?: (?:de|al?|del|en|la|el))*)? {side}(?:{t}| (?:de|en) {T}\b)?"), |r, at, g| {
        // «Fundido de entrada y quita el final» no es otro fundido.
        r.verb(at, &["pon", "convierte"]);
        let both = [&g[1], &g[3], &g[4], &g[6], &g[7]].into_iter().find(|v| !v.is_empty()).cloned().unwrap_or_default();
        add(at, &g[2], if !g[3].is_empty() { &g[3] } else if !g[1].is_empty() { &g[1] } else { &both });
        add(at, &g[5], if !g[4].is_empty() { &g[4] } else if !g[6].is_empty() { &g[6] } else if !g[7].is_empty() { &g[7] } else { &both });
        true
    });
    r.take_all(&format!(r"\b(?:{T} segundos? de )?fundidos?(?: de {T} segundos?)? (?:de |al? |del |en |la |el )*{side}(?: del? (?:el )?(?:audio|final|principio))?(?:{t})?"), |r, at, g| {
        r.verb(at, &["pon", "convierte"]);
        add(at, &g[3], [&g[1], &g[2], &g[4]].into_iter().find(|v| !v.is_empty()).map_or("", |v| v));
        true
    });
    // «Júntalos con un fundido de medio segundo»: es entre ellos.
    if r.verbs.iter().any(|(_, v, _)| *v == "une") { if let Some((at, g)) = r.take(&format!(r"\bfundido\b(?:{t})?")) { r.add(at, json!({ "kind": "cross", "value": if g[1].is_empty() { 1.0 } else { n(&g[1]) } })); } }
    // «Ponle fundidos»: los dos.
    r.take_all(&format!(r"\bfundidos(?:{t})?|\bfundido(?:{t})? (?:por los dos lados|en los dos extremos|en ambos (?:lados|extremos))"), |r, at, g| { r.verb(at, &["pon"]); for side in ["entrada", "salida"] { add(at, side, if g[1].is_empty() { &g[2] } else { &g[1] }); } true });
    let Some(at) = found.iter().map(|(at, _, _)| *at).min() else { return };
    let mut step = json!({ "kind": "fade", "value": null });
    for (_, v, start) in found { step[if start { "in" } else { "out" }] = json!(v.clamp(0.0, 60.0)); }
    r.add(at, step);
}

/// «Quita los silencios del principio y del final», «recorta las pausas de más de un segundo», «déjalas en medio segundo».
fn silences(r: &mut Reader) {
    let (start, end) = (r"(?:del?|al?|en) (?:el )?(?:principio|inicio|comienzo)|inicial(?:es)?", r"(?:del?|al?|en) (?:el )?final|finales");
    let place = format!(r"(?: ({start}|{end})(?: y (?:los |el )?({start}|{end}|final))?)?");
    r.take_all(&format!(r"\b(?:(?:todos|los|las|el|la|todas) )*(?:(?:trozos?|partes?|tramos?) (?:de|en|con) )?silencios?(?: (?:que haya|que hay|que tiene|que tenga|(larg[oa]s?)|entre (?:las )?(?:frases|palabras)|de en medio|de enmedio))*{place}(?: (?:de |que duren |superiores a |mayores de |mayores a )*(?:mas de |mas que )?{T} segundos?)?(?: (?:o mas))?(?: (?:en|a|de)(?: como (?:mucho|maximo))? {T} segundos?(?: como (?:mucho|maximo))?)?"), |r, at, g| {
        let verb = r.action(at);
        // «Deja las pausas en medio segundo» las acorta; sin cifra, no se sabe qué se pide.
        let (limit, keep) = if verb == Some("quita") { (&g[4], &g[5]) } else if ["convierte", "baja", "pon"].contains(&verb.unwrap_or("")) && (!g[4].is_empty() || !g[5].is_empty() || verb == Some("baja")) { if g[5].is_empty() { (&g[5], &g[4]) } else { (&g[4], &g[5]) } } else { return false };
        r.verb(at, &["quita", "convierte", "baja", "pon"]);
        let first = |t: &str| ["principio", "inici", "comienzo"].iter().any(|w| t.contains(w));
        let value = match (g[2].as_str(), g[3].as_str()) { ("", _) => "all", (a, "") => if first(a) { "start" } else { "end" }, (a, b) if first(a) != first(b) => "ends", (a, _) => if first(a) { "start" } else { "end" } };
        let mut step = json!({ "kind": "silence", "value": value });
        if limit.is_empty() && !g[1].is_empty() { step["min"] = json!(1.0); }
        if !limit.is_empty() { step["min"] = json!(n(limit).clamp(0.1, 60.0)); }
        if !keep.is_empty() { step["keep"] = json!(n(keep).clamp(0.0, 10.0)); }
        r.add(at, step);
        true
    });
}

/// Lo que va con la unión: el fundido entre los audios y el volumen igualado de cada uno. True si no hay nada que unir.
fn gather(r: &mut Reader) -> bool {
    let merge = r.steps.iter().find(|(_, s)| s["kind"] == "merge").map(|(at, s)| (*at, s["files"].as_array().is_none_or(|f| !f.iter().any(|x| x == ""))));
    let mut lost = false;
    let mut extra = Map::new();
    let mut late = Vec::new();
    r.steps.retain_mut(|(at, s)| {
        let kind = s["kind"].as_str().unwrap_or("").to_string();
        let each = s.as_object_mut().unwrap().remove("each").is_some();
        match (kind.as_str(), merge) {
            ("cross", None) => { lost = true; false }
            ("cross", _) => { extra.insert("cross".into(), s["value"].clone()); false }
            ("normalize", Some((place, _))) if s["level"].is_null() && s["like"].is_null() && (each || *at < place) => { extra.insert("lufs".into(), s["value"].clone()); false }
            // Antes de unir archivos todavía no hay un audio al que ponerle el fundido.
            ("fade", Some((place, true))) if *at < place => { late.push((place + 1, s.clone())); false }
            _ => true,
        }
    });
    r.steps.extend(late);
    if let Some((_, s)) = r.steps.iter_mut().find(|(_, s)| s["kind"] == "merge") { for (k, v) in extra { s[k] = v; } }
    lost
}

/// «une @a y @b», «@a delante y @b detrás de @c», «los tres audios», «uno en cada canal».
fn merge(r: &mut Reader, files: &[String]) {
    let named = re(r"@[a-z]").find_iter(&r.text).count();
    let stereo = re(r"\b(?:estereo|canal|canales)\b").is_match(&r.text);
    let asked = r.verbs.iter().any(|(_, v, _)| ["une", "mezcla"].contains(v)) || stereo || named > 1;
    if files.len() < 2 || !asked {
        // «Une los audios» sin ninguno adjunto: los que se adjunten al hacerlo.
        if files.len() < 2 { if let Some((at, g)) = r.take(r"\b(une|mezcla) (?:los |todos los |estos )?(?:\d+ )?(?:audios|archivos)(?: que (?:te )?adjunte)?\b") { r.verb(at, &["une", "mezcla"]); r.add(at, json!({ "kind": "merge", "value": if g[1] == "mezcla" { "mix" } else if stereo { "stereo" } else { "append" }, "files": [] })); } }
        // «radio y eco a la vez»: con un solo audio no hay nada que mezclar.
        if files.len() < 2 { r.take_all(r"\bmezcla\b", |r, at, _| { r.verb(at, &["mezcla"]); true }); }
        r.take_all(r"@[a-z]", |_, _, _| true);
        return;
    }
    let mode = if stereo { "stereo" } else if r.verbs.iter().any(|(_, v, _)| *v == "mezcla") { "mix" } else { "append" };
    let at = r.verbs.iter().find(|(_, v, _)| ["une", "mezcla"].contains(v)).map(|(p, _, _)| *p).into_iter().chain(re("@[a-z]").find(&r.text).map(|m| m.start())).min().unwrap_or(0);
    let mut order: Vec<(i32, usize, usize)> = Vec::new();
    for m in re(r"@([a-z])").captures_iter(&r.text) {
        let (start, end) = (m.get(0).unwrap().start(), m.get(0).unwrap().end());
        let (before, after) = (r.text[..start].trim_end(), r.text[end..].trim_start());
        let rank = if re(r"^(?:delante|antes|primero|al principio|del principio|al inicio)\b").is_match(after) || re(r"\b(?:delante|primero)$").is_match(before) { -1 }
            else if re(r"^(?:detras|al final|del final|a continuacion|(?:despues|luego)(?: de @|\s*(?:,|$)))").is_match(after) || re(r"\bal final$").is_match(before) { 1 } else { 0 };
        let file = (m[1].as_bytes()[0] - b'a') as usize;
        if file < files.len() && !order.iter().any(|(_, _, f)| *f == file) { order.push((rank, start, file)); }
    }
    order.sort();
    let mut list: Vec<&String> = order.iter().map(|(_, _, f)| &files[*f]).collect();
    if list.len() < 2 { list = files.iter().collect(); }
    for v in ["une", "mezcla"] { for w in r.verbs.iter_mut().filter(|w| w.1 == v) { w.2 = true; } }
    r.add(at, json!({ "kind": "merge", "value": mode, "files": list }));
    r.take_all(r"@[a-z]", |_, _, _| true);
    // «Pega los tres seguidos», sin decir audios.
    r.take_all(r"\b(?:los|las) (\d+)\b", |r, at, g| n(&g[1]) as usize == files.len() && !re(r"^ (?:primer|ultim|segundo)").is_match(&r.text[at + g[0].len()..]));
    r.take_all(r"\b(?:los|estos|todos los|las) (?:\d+ )?(?:audios|archivos|grabaciones|pistas)\b", |_, _, _| true);
    r.take_all(r"\b(?:en )?(?:estereo|(?:cada )?canal(?:es)?)\b|\buno\b|\botro\b|\bdelante\b|\bdetras\b|\bantes\b|\bprimero\b|\bcontinuacion\b|\btras\b|\bseguid[oa]s?\b|\bsuenen\b|\b(?:al|del) (?:principio|final)\b(?: de)?(?:\s*(?:,|$))", |_, _, _| true);
}

fn formats(r: &mut Reader) -> bool {
    let rate = format!(r"(?: (?:de|a|en|mono|estereo))*(?: {T} ?(khz|hz|k)\b| (8|16|24|48)\b)?(?: mono)?");
    r.take_all(&format!(r"\b(?:(?:a|en) )?(?:todos los |todas las |el |la |formatos? |versiones |paquete |los |de |para )*\b(mp3|wav|ulaw|alaw|sln16|sln|asterisk|centralita)\b{rate}"), |r, at, g| {
        let word = if g[1] == "centralita" { "asterisk" } else { &g[1] };
        let mut khz = if g[4].is_empty() { n(&g[2]) } else { n(&g[4]) };
        if khz >= 1000.0 { khz /= 1000.0; }
        let mono = g[0].contains("mono");
        let id = match word {
            "mp3" if mono && khz == 0.0 => "mp3_mono_96".to_string(),
            w => match crate::voxi_args::format("", &if khz > 0.0 { format!("{w} {khz}khz") } else { w.to_string() }) { Some(f) => f, None => return false },
        };
        if r.action(at) != Some("quita") { r.verb(at, &["convierte", "pon", "genera"]); }
        r.add(at, json!({ "kind": "convert", "value": id, "for": g[0].contains("para ") || g[1] == "centralita" }));
        true
    });
    // «Wav de 16 kHz para la centralita»: el formato ya está dicho y lo otro es para qué lo quiere.
    let many = |r: &Reader| r.steps.iter().filter(|(_, s)| s["kind"] == "convert").count() > 1;
    if many(r) { r.steps.retain(|(_, s)| !(s["value"] == "asterisk_pack" && s["for"] == true)); }
    for (_, s) in r.steps.iter_mut() { if let Some(o) = s.as_object_mut() { o.remove("for"); } }
    // Dos formatos a la vez no son pasos seguidos.
    many(r)
}

/// Cómo tiene que decirlo la voz.
fn delivery(r: &mut Reader, voice: &mut Map<String, Value>) {
    let mut heads: Vec<(usize, &str, f64)> = Vec::new();
    r.take_all(r"\b(?:(mas|menos|sube|baja)(?: (?:de|el|la|un poco))* )?(rapid[oa]|veloz|velocidad|despacio|lent[oa]|pausad[oa]|grave|agud[oa]|tono (?:mas )?(?:grave|agud[oa])|tono|bajito|bajita|flojito|flojita|voz baja|susurrando|fuerte)\b", |r, at, g| {
        let word = g[2].as_str();
        let (key, mut sign) = if ["rapid", "velo"].iter().any(|w| word.starts_with(w)) { ("rate", 1.0) } else if ["despacio", "lent", "pausad"].iter().any(|w| word.starts_with(w)) { ("rate", -1.0) }
            else if word.ends_with("grave") { ("pitch", -1.0) } else if word.contains("agud") { ("pitch", 1.0) } else if word == "tono" { ("pitch", 1.0) } else if word == "fuerte" { ("volume", 1.0) } else { ("volume", -1.0) };
        // «En tono alegre» es el estilo, no la altura.
        if word == "tono" && !["sube", "baja", "mas", "menos"].contains(&g[1].as_str()) { return false; }
        if word == "velocidad" && g[1].is_empty() && r.action(at) == Some("baja") { sign = -1.0; }
        if ["baja", "menos"].contains(&g[1].as_str()) { sign = -sign; }
        r.verb(at, &["sube", "baja"]);
        heads.push((at, key, sign));
        true
    });
    let percents: Vec<(usize, f64)> = { let mut l = Vec::new(); if !heads.is_empty() { r.take_all(&format!(r"\b(?:(?:un|al|del|en un) )*{T} por ciento\b"), |_, at, g| { l.push((at, n(&g[1]))); true }); } l };
    for (at, key, sign) in &heads {
        let given = percents.iter().filter(|(p, _)| heads.iter().min_by_key(|(h, _, _)| h.abs_diff(*p)).is_some_and(|(h, _, _)| h == at)).map(|(_, v)| *v).next();
        voice.insert(key.to_string(), json!(sign * given.unwrap_or(if *key == "rate" { 15.0 } else { 20.0 })));
    }
    if let Some((_, g)) = r.take(r"\b(?:en|con)(?: un| una)? (tono|estilo|aire|voz|entonacion) (?:muy )?((?:alegr|trist|seri|enfad|energic|anima|cercan|misterios|solemn|entusiast|tranquil|dulc|emocionad|dramatic|profesional|ironic|tiern)[a-z]*)\b") { voice.insert("instruct".into(), json!(format!("Habla con {} {}", g[1], g[2]))); }
}

fn effects(r: &mut Reader) {
    let mut found: Vec<(usize, Map<String, Value>)> = Vec::new();
    r.take_all(r"\b(?:efecto (?:de )?)?(radio|eco|robot|bitcrusher|calida)\b", |r, at, g| {
        let id = EFFECTS.iter().find(|(w, _)| *w == g[1]).unwrap().1;
        // Un efecto que ya está puesto no se puede quitar.
        if r.action(at) == Some("quita") && !re(r"\b(?:con|pon)\s*$").is_match(&r.text[..at]) { return false; }
        if !found.iter().any(|(_, f)| f["value"] == id) { found.push((at, json!({ "kind": "effect", "value": id }).as_object().unwrap().clone())); }
        true
    });
    let mut metal = None;
    if let Some((at, g)) = r.take(&format!(r"\b(?:(mas|menos) )?(?:brillo )?metali(?:co|ca|zado|zada)(?: (?:de|a|un))*(?: {T} ?(?:db|decibelios)?)?")) { let v = if g[2].is_empty() { USUAL_DB } else { n(&g[2]) }; metal = Some((at, if g[1] == "menos" { -v } else { v })); }
    if let Some((at, v)) = metal { r.verb(at, &["sube", "baja", "pon"]); r.add(at, json!({ "kind": "eq", "bands": {}, "metal": v.clamp(-12.0, 12.0) })); }
    if found.is_empty() { return; }
    let near = |at: usize, found: &[(usize, Map<String, Value>)]| found.iter().rposition(|(p, _)| *p <= at).unwrap_or(0);
    let mut settings: Vec<(usize, &str, Option<&str>, f64)> = Vec::new();
    r.take_all(&format!(r"\b(?:(?:retardo|retraso|repeticion)(?: (?:de|a|cada))* )?{T} ?(ms|milisegundos?)\b|\b(?:retardo|retraso)(?: de)? {T} segundos?\b"), |_, at, g| { settings.push((at, "echo_delay", Some("echo"), if g[1].is_empty() { n(&g[3]) * 1000.0 } else { n(&g[1]) })); true });
    r.take_all(&format!(r"\b{T} bits?\b"), |_, at, g| { settings.push((at, "bits", Some("bitcrusher"), n(&g[1]))); true });
    let half = r"(?:(?:a|por|de) )?(?:la )?(?:media|mitad)(?: de)?(?: la)? (?:intensidad|fuerza|potencia)|a medias";
    r.take_all(&format!(r"\b(?:intensidad|fuerza)(?: (?:al|del|a|de|un|el))* {T}(?: por ciento)?\b|\b{T} por ciento(?: de)?(?: la)? (?:intensidad|fuerza)\b|\b(?:{half})\b"), |_, at, g| { settings.push((at, "intensity", None, if !g[1].is_empty() { n(&g[1]) } else if !g[2].is_empty() { n(&g[2]) } else { 50.0 })); true });
    // «Eco al 40 por ciento», si lo último nombrado es el efecto y no el volumen.
    let volumes: Vec<usize> = re(r"\bvolumen\b").find_iter(&r.text).map(|m| m.start()).collect();
    let (first, spots) = (found[0].0, found.iter().map(|(p, _)| *p).collect::<Vec<_>>());
    r.take_all(&format!(r"\b(?:(?:un|al|del|en un) )*{T} por ciento\b"), |r, at, g| {
        // «Con eco y un 20 % más de volumen».
        if re(r"^ (?:mas |menos |de |el |sube |baja )*volumen\b").is_match(&r.text[at + g[0].len()..]) { return false; }
        let effect = spots.iter().rev().find(|p| **p < at);
        let louder = volumes.iter().rev().find(|p| **p < at);
        let mine = match (effect, louder) { (Some(e), Some(v)) => e > v, (Some(_), None) => true, (None, Some(_)) => false, (None, None) => volumes.is_empty() || volumes[0] > first };
        if mine { settings.push((at, "intensity", None, n(&g[1]))); }
        mine
    });
    r.take_all(r"\b(?:muy )?(suave|suavecit[oa]|floji?t?[oa]|sutil|ligero|discreto|leve|intens[oa]|exagerad[oa]|potente)\b", |_, at, g| { settings.push((at, "soft", None, if ["intens", "exager", "potent"].iter().any(|w| g[1].starts_with(w)) { 130.0 } else { 50.0 })); true });
    for (at, key, only, value) in settings {
        let i = only.and_then(|id| found.iter().position(|(_, f)| f["value"] == id)).unwrap_or_else(|| near(at, &found));
        let (key, limits) = match key { "echo_delay" => (key, (20.0, 1600.0)), "bits" => (key, (3.0, 16.0)), _ => ("intensity", (0.0, 150.0)) };
        // «Flojito, al 40»: la cifra manda sobre la palabra.
        if key == "intensity" && found[i].1.contains_key(key) && [50.0, 130.0].contains(&value) { continue; }
        found[i].1.insert(key.into(), json!(value.clamp(limits.0, limits.1)));
    }
    for (at, step) in found { r.verb(at, &["pon"]); r.add(at, Value::Object(step)); }
}

fn equalizer(r: &mut Reader) {
    // (posición, bandas, decibelios con signo)
    let mut found: Vec<(usize, Vec<i64>)> = Vec::new();
    r.take_all(&format!(r"\b(?:(?:banda|zona|frecuencias?) (?:de )?(?:los )?)?(?:(graves|bajos|medios|agudos)|{T} ?(khz|hz|k))\b"), |_, at, g| {
        found.push((at, match g[1].as_str() { "graves" | "bajos" => LOW.to_vec(), "medios" => MID.to_vec(), "agudos" => HIGH.to_vec(), _ => { let hz = n(&g[2]) * if g[3] == "hz" { 1.0 } else { 1000.0 }; vec![*BANDS.iter().min_by(|a, b| (**a as f64 / hz).ln().abs().total_cmp(&(**b as f64 / hz).ln().abs())).unwrap()] } }));
        true
    });
    if found.is_empty() { r.take_all(r"\becualiza\b", |_, _, _| false); return; }
    let mut amounts: Vec<(usize, f64)> = Vec::new();
    r.take_all(&format!(r"\b(?:(?:de|en|a|con|unos) )*{T} ?(?:db|decibelios?)\b"), |_, at, g| { amounts.push((at, n(&g[1]))); true });
    let signs: Vec<(usize, f64)> = re(r"\b(?:(sube|mas|pon|con|faltan?)|(baja|menos|quita|demasiad[oa]s|sobran?))\b").captures_iter(&r.text).map(|c| (c.get(0).unwrap().start(), if c.get(1).is_some() { 1.0 } else { -1.0 })).collect();
    let mut bands = Map::new();
    for (i, (at, list)) in found.iter().enumerate() {
        // «Pon menos graves»: manda la palabra más cercana. Si no hay ninguna antes, la de después («los agudos molestan, bájalos»).
        let sign = signs.iter().rev().find(|(p, _)| p < at).or_else(|| signs.iter().find(|(p, _)| p > at)).map_or(1.0, |(_, s)| *s);
        let from = if i == 0 { 0 } else { found[i - 1].0 };
        let vague = if re(r"\b(?:un )?poco\b").is_match(&r.text[from..*at]) { 3.0 } else if re(r"\b(?:mucho|bastante)\b").is_match(&r.text[from..*at]) { 8.0 } else { USUAL_DB };
        let db = if amounts.len() == found.len() { amounts[i].1 } else { amounts.iter().min_by_key(|(p, _)| p.abs_diff(*at)).map_or(vague, |(_, v)| *v) };
        for hz in list { bands.insert(format!("eq_{hz}"), json!((sign * db).clamp(-12.0, 12.0))); }
    }
    for v in r.verbs.iter_mut() { if v.1 == "ecualiza" || (["sube", "baja", "quita"].contains(&v.1) && found.iter().any(|(at, _)| signs.iter().rev().find(|(p, _)| p < at).or_else(|| signs.iter().find(|(p, _)| p > at)).is_some_and(|(p, _)| *p == v.0))) { v.2 = true; } }
    r.take_all(r"\b(?:un poco|poco|mucho|bastante|molestan?|faltan?|demasiad[oa]s)\b", |_, _, _| true);
    // El brillo metálico y las bandas van en el mismo paso.
    if let Some((_, s)) = r.steps.iter_mut().find(|(_, s)| s["kind"] == "eq") { s["bands"] = Value::Object(bands); return; }
    r.add(found[0].0, json!({ "kind": "eq", "bands": bands }));
}

fn volume(r: &mut Reader) {
    let mut heads = Vec::new();
    r.take_all(r"\b(?:el )?volumen\b", |r, at, _| { let v = r.verb(at, &["sube", "baja", "mas", "menos"]); heads.push((at, v)); true });
    let Some((at, verb)) = heads.first().copied() else { return };
    let percent = r.take(&format!(r"\b(?:(?:un|al|del|en un) )*{T} por ciento\b")).map(|(_, g)| n(&g[1]))
        .or_else(|| r.take_in(&format!(r"\b(?:un )?{T} ?(?:db|decibelios?)\b"), at, usize::MAX).map(|(_, g)| (10f64.powf(n(&g[1]) / 20.0) - 1.0) * 100.0))
        .or_else(|| r.take_in(&format!(r"^#+ (?:un )?{T}(?: ,| y|$)"), at, usize::MAX).map(|(_, g)| n(&g[1])));
    // «Pon el volumen al 50» no dice si sube o baja.
    let Some(verb) = verb else { r.text.push_str(" volumen"); return };
    let v = percent.unwrap_or(20.0);
    r.add(at, json!({ "kind": "volume", "value": (if ["baja", "menos"].contains(&verb) { -v } else { v }).clamp(-90.0, 100.0).round() }));
}

fn splits(r: &mut Reader) {
    let each = format!(r"\b(?:en )?(?:trozos |partes |una |uno )?(?:de |cada ){T} segundos?\b");
    let verb = r.verbs.iter().find(|(_, v, _)| *v == "divide").map(|(p, _, _)| *p);
    let Some(at) = verb else {
        // «Córtalo cada 10 segundos» y «haz 5 partes iguales» también son dividir.
        if let Some((at, g)) = r.take(&format!(r"\b(?:trozos |partes )?cada {T} segundos?\b")) { r.verb(at, &["quita"]); r.add(at, json!({ "kind": "split", "value": format!("cada {}", g[1]) })); }
        else if let Some((at, g)) = r.take(r"\b(\d+) (?:partes|trozos|pedazos) iguales\b") { r.verb(at, &["quita"]); r.add(at, json!({ "kind": "split", "value": format!("{} partes", g[1]) })); }
        return;
    };
    let end = r.next_action(at);
    let value = if let Some((_, g)) = r.take_in(&each, at, end) { format!("cada {}", g[1]) }
        else if r.take_in(r"\b(?:por |a )?(?:la )?mitad\b", at, end).is_some() { "2 partes".into() }
        else {
            let count = r.take_in(r"\ben (\d+)(?: (?:partes|trozos|pedazos|archivos))?(?: (iguales))?(?: en\b|\s*$|\s*#|\s*,| y\b)", at, end).filter(|(_, g)| g[0].contains("partes") || g[0].contains("trozos") || g[0].contains("pedazos") || g[0].contains("archivos") || g[0].ends_with(" en"));
            let mut points = Vec::new();
            while let Some((_, g)) = r.take_in(&format!(r"\b(?:en |por )?(?:el )?(?:segundo |segundos )?{T}(?: segundos?)?\b"), at, end) { points.push(n(&g[1])); }
            match (count, points.is_empty()) {
                (Some((_, g)), true) if g[2] == "iguales" => format!("{} partes", g[1]),
                (Some((_, g)), false) if n(&g[1]) as usize == points.len() + 1 => points.iter().map(|p| short(*p)).collect::<Vec<_>>().join("; "),
                (None, false) => points.iter().map(|p| short(*p)).collect::<Vec<_>>().join("; "),
                _ => return,
            }
        };
    r.verb(at, &["divide"]);
    r.add(at, json!({ "kind": "split", "value": value }));
}

fn cuts(r: &mut Reader, unclear: &mut bool) {
    let s = r"(?: ?(?:segundos?|seg|s)\b)?";
    let mut except = Vec::new();
    r.take_all(r"\btodo salvo\b", |_, at, _| { except.push(at); true });
    let mut found: Vec<(usize, Value)> = Vec::new();
    let keeps = |r: &Reader, at: usize| r.verbs.iter().rev().find(|(p, v, _)| *p <= at && *v == "quita").is_some_and(|(p, _, _)| except.contains(&(p + "quita ".len())));
    let mut lost = false;
    let mut add = |r: &mut Reader, at: usize, from: Option<String>, to: Option<String>, found: &mut Vec<(usize, Value)>| {
        // «Pon eco en los 5 primeros segundos» no pide quitarlos.
        if r.action(at) != Some("quita") { lost = true; return; }
        r.verb(at, &["quita"]);
        let step = match (from, to, keeps(r, at)) {
            (None, Some(b), true) => json!({ "kind": "keep", "value": format!("0-{b}") }),
            (None, Some(b), false) => json!({ "kind": "trim_start", "value": n(&b) }),
            (Some(a), None, true) => json!({ "kind": "keep", "value": format!("-{a}") }),
            (Some(a), None, false) => json!({ "kind": "trim_end", "value": n(&a) }),
            (Some(a), Some(b), keep) => json!({ "kind": if keep { "keep" } else { "cut" }, "value": format!("{a}-{b}") }),
            _ => return,
        };
        found.push((at, step));
    };
    // Que se quede en una duración: «que dure 15 segundos», «déjalo en 15 segundos».
    if let Some((at, g)) = r.take(&format!(r"\b(?:que )?(?:dure|convierte (?:a|en)|convierte solo|no pase de|maximo)(?: (?:solo|unos|en|de))* {T} segundos?(?: como (?:mucho|maximo))?\b")) { r.verb(at, &["convierte"]); found.push((at, json!({ "kind": "keep", "value": format!("0-{}", g[1]) }))); }
    // Fracciones.
    let half = |w: &str| if w.starts_with("cuart") { 25.0 } else if w.starts_with("terc") { 33.33 } else { 50.0 };
    while let Some((at, g)) = r.take(r"\b(?:el |la )?(primer[oa]?|segunda|ultim[oa]) (cuart[oa](?: parte)?|tercio|tercera parte|mitad)\b") {
        let (part, start) = (half(&g[2]), g[1].starts_with("prim"));
        let kept = keeps(r, at);
        if r.action(at) != Some("quita") { *unclear = true; continue; }
        r.verb(at, &["quita"]);
        found.push((at, json!({ "kind": "keep", "value": match (start, kept) { (true, true) => format!("0%-{part}%"), (true, false) => format!("{part}%-100%"), (false, true) => format!("{}%-100%", 100.0 - part), (false, false) => format!("0%-{}%", 100.0 - part) } })));
    }
    // Desde un punto hasta el final, o desde el principio hasta un punto.
    while let Some((at, g)) = r.take(&format!(r"\b(?:del?|desde|a partir de)(?: el| al?)?(?: segundos?)? {T}{s}(?: (?:al?|hasta))(?: el)? final\b|\ba partir del?(?: segundos?)? {T}{s}")) {
        let point = if g[1].is_empty() { &g[2] } else { &g[1] };
        let kept = keeps(r, at);
        if r.action(at) != Some("quita") { *unclear = true; continue; }
        r.verb(at, &["quita"]);
        found.push((at, if kept { json!({ "kind": "trim_start", "value": n(point) }) } else { json!({ "kind": "keep", "value": format!("0-{point}") }) }));
    }
    while let Some((at, g)) = r.take(&format!(r"\b(?:(?:desde|del) (?:el )?principio )?hasta(?: el)?(?: segundo)? {T}{s}")) { add(r, at, None, Some(g[1].clone()), &mut found); }
    // Un tramo: «del 5 al 8», «entre el segundo 10 y el 20».
    while let Some((at, g)) = r.take(&format!(r"\b(?:lo que hay |lo de )?(?:del?|desde|entre)(?: el| los?)?(?: segundos?)? {T}{s} (?:al?|hasta|y)(?: el)?(?: segundos?)? {T}{s}")) {
        if n(&g[2]) <= n(&g[1]) { *unclear = true; continue; }
        add(r, at, Some(g[1].clone()), Some(g[2].clone()), &mut found);
    }
    // El principio y el final, con la cifra delante o detrás.
    for (pattern, start) in [(r"primer[oa]?s?", true), (r"ultim[oa]s?", false)] {
        while let Some((at, g)) = r.take(&format!(r"\b(?:(?:los|las|el|la) )?(?:{T} )?{pattern}(?: {T})?{s}")) {
            let value = if !g[1].is_empty() { &g[1] } else if !g[2].is_empty() { &g[2] } else if g[0].ends_with("segundo") { "1" } else { *unclear = true; continue };
            if start { add(r, at, None, Some(value.to_string()), &mut found) } else { add(r, at, Some(value.to_string()), None, &mut found) }
        }
    }
    let (first, last) = (r"(?:del? |al? )(?:el )?(?:principio|comienzo|inicio)|iniciales", r"(?:del? |al? )(?:el )?final|finales");
    while let Some((at, g)) = r.take(&format!(r"\b(?:(?:los|las|unos) )?{T}{s} (?:de )?(?:({first})|({last}))\b")) { if g[2].is_empty() { add(r, at, Some(g[1].clone()), None, &mut found) } else { add(r, at, None, Some(g[1].clone()), &mut found) } }
    while let Some((at, g)) = r.take(&format!(r"\b(?:({first})|({last})) (?:unos |los )?{T} segundos?\b")) { if g[1].is_empty() { add(r, at, Some(g[3].clone()), None, &mut found) } else { add(r, at, None, Some(g[3].clone()), &mut found) } }
    // «Hay 2 trozos que sobran, del 5 al 8 y del 20 al 25».
    let count = found.len();
    r.take_all(r"\b(\d+) (?:trozos|tramos|partes)\b", |_, _, g| count > 1 && n(&g[1]) as usize == count);
    *unclear |= lost;
    r.steps.extend(found);
}

// ---- Etiquetas (IDTAG) ----

const TAGS: [(&str, &str, &str); 9] = [("(?:artista|int[ée]rprete|autor) del [áa]lbum", "album_artist", "artista del álbum"), ("t[ií]tulo", "title", "título"), ("artista", "artist", "artista"), ("autor", "artist", "artista"), ("[áa]lbum", "album", "álbum"), ("g[ée]nero", "genre", "género"), ("a[ñn]o", "date", "año"), ("comentario", "comment", "comentario"), ("(?:n[úu]mero de )?pista(?: n[úu]mero)?", "track", "número de pista")];
pub fn tag_name(key: &str) -> &str { TAGS.iter().find(|(_, k, _)| *k == key).map_or(key, |(_, _, name)| name) }
fn tag_key(word: &str) -> Option<&'static str> { TAGS.iter().find(|(p, _, _)| re(&format!("(?i)^{p}$")).is_match(word)).map(|(_, k, _)| *k) }
/// «Ponle de título Cuña de Navidad y de artista LQTAC»: las etiquetas y lo que se pide antes de ellas. Necesita la frase
/// tal como se escribió, porque el vocabulario cambiaría los nombres.
pub fn tags(raw: &str) -> Option<(String, Map<String, Value>)> {
    if raw.contains('?') { return None; }
    let keys = TAGS.iter().map(|(p, _, _)| *p).collect::<Vec<_>>().join("|");
    // «Pon Locuciones 2026 como álbum».
    if let Some(c) = re(&format!(r#"(?i)^\s*(?:pon(?:le)?|escribe(?:le)?)\s+[«"“]?(.{{2,200}}?)[»"”]?\s+(?:como|de|en el)\s+({keys})\s*\.?\s*$"#)).captures(raw) {
        if !re(&format!(r"(?i)\b(?:{keys})\b")).is_match(&c[1]) { return Some((String::new(), Map::from_iter([(tag_key(&c[2])?.to_string(), json!(c[1].trim()))]))); }
    }
    let mark = re(&format!(r#"(?i)(?:[,;.]\s*|\by\s+)?(?:\b(?:pon(?:le|lo)?|ponme|cambia(?:le)?|escribe(?:le)?|edita|a[ñn]ade(?:le)?|rellena|actualiza)\s+)?(?:\b(?:de|del|el|la|que|es|sea|como|con|al|en el)\s+)*\b({keys})\b\s*(?::|=|\b(?:es|sea|ser[áa]|a|por|de)\b)?\s*"#));
    let found: Vec<(usize, usize, &str)> = mark.captures_iter(raw).map(|c| (c.get(0).unwrap().start(), c.get(0).unwrap().end(), c.get(1).unwrap().as_str())).collect();
    let (start, _, _) = found.first()?;
    let before = raw[..*start].trim().to_string();
    let mut tags = Map::new();
    for (i, (_, from, word)) in found.iter().enumerate() {
        let to = found.get(i + 1).map_or(raw.len(), |f| f.0);
        let value = raw[*from..to.max(*from)].trim().trim_matches(|c: char| "«»\"“”',;.".contains(c) || c.is_whitespace()).to_string();
        // «Pon un título que…» no da el título.
        if value.is_empty() || value.chars().count() > 200 || ["que ", "del ", "este ", "ese "].iter().any(|w| value.to_lowercase().starts_with(w)) { return None; }
        let key = tag_key(word)?;
        // «Súbele el volumen a la pista»: la pista es el audio. «3 de 12» se escribe 3/12.
        let value = if key == "track" { let c = re(r"(?i)^(?:n[úu]mero |la )?(\d{1,3})(?:\s*(?:de|/)\s*(\d{1,3}))?$").captures(&value)?; c.get(2).map_or(c[1].to_string(), |total| format!("{}/{}", &c[1], total.as_str())) } else { value };
        tags.insert(key.into(), json!(value));
    }
    // Lo de antes tiene que ser una petición corriente, sin texto que leer.
    if before.contains([':', '«', '"', '“']) || ["genera", "di", "lee", "diga", "lea", "busca", "dime", "cual", "que", "crea", "perfil", "proyecto"].iter().any(|w| plain(&before).split(' ').any(|b| b == *w)) { return None; }
    let verb = !before.is_empty() || re(r"(?i)^\W*(?:pon|cambia|escribe|edita|a[ñn]ade|rellena|actualiza|de\s|con\s|el\s|es\s)").is_match(raw) || raw[..found[0].1].contains([':', '=']) || tags.contains_key("track");
    verb.then_some((before, tags))
}
/// Etiqueta por la que se pregunta: «¿qué título tiene este audio?». `Some(None)` es por todas.
pub fn asks_tag(raw: &str) -> Option<Option<&'static str>> {
    let text = plain(raw);
    let words: Vec<&str> = text.split(' ').collect();
    let key = if text.contains(" del album") && ["artista", "interprete", "autor"].iter().any(|w| words.contains(w)) { Some("album_artist") } else { raw.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).find_map(tag_key) };
    // «¿Qué título tiene esta pista?»: la pista es el audio.
    let key = if key == Some("track") { raw.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).filter_map(tag_key).find(|k| *k != "track").or(key) } else { key };
    let all = ["etiquetas", "metadatos", "idtag", "tags"].iter().any(|w| words.contains(w));
    let known = ["quien", "numero", "interprete", "que", "cual", "cuales", "es", "tiene", "lleva", "hay", "son", "dime", "titulo", "artista", "autor", "album", "genero", "ano", "comentario", "etiquetas", "metadatos", "idtag", "tags", "ensename", "mira", "puesto", "puestas"];
    ((raw.contains('?') || ["que", "cual", "dime", "ensename", "mira"].contains(&words[0])) && (key.is_some() || all) && words.iter().all(|w| known.contains(w) || crate::voxi_guide::FILLER.contains(w))).then_some(if all { None } else { key })
}

// ---- Lo mismo, contado con palabras ----

fn band_name(list: &[i64]) -> Option<&'static str> { if list == LOW { Some("graves") } else if list == MID { Some("medios") } else if list == HIGH { Some("agudos") } else { None } }
/// Bandas del ecualizador agrupadas: «sube los graves 6 dB y baja los agudos 3 dB». Se entiende al volver a leerlo.
pub fn bands_in_words(bands: &Value) -> Vec<String> {
    let get = |hz: i64| bands[format!("eq_{hz}")].as_f64().unwrap_or(0.0);
    let mut out = Vec::new();
    let mut say = |name: String, v: f64| if v.abs() >= 0.1 { out.push(format!("{} {name} {} dB", if v > 0.0 { "sube" } else { "baja" }, short(v.abs()))) };
    for group in [&LOW[..], &MID[..], &HIGH[..]] {
        if group.iter().all(|hz| get(*hz) == get(group[0])) { say(format!("los {}", band_name(group).unwrap()), get(group[0])); }
        else { for hz in group { say(format!("la banda de {hz} Hz"), get(*hz)); } }
    }
    out
}
/// Un paso, dicho de forma que Voxi lo entiende. None si no hay forma corta de decirlo.
pub fn in_words(step: &Value) -> Option<String> {
    let text = step["value"].as_str().unwrap_or("");
    let v = step["value"].as_f64().unwrap_or(0.0);
    Some(match step["kind"].as_str()? {
        "effect" => {
            let mut out = format!("pon efecto {}", match text { "echo" => "eco", "warm" => "cálida", e => e });
            if let Some(i) = step["intensity"].as_f64() { out += &format!(" con intensidad {}", short(i)); }
            if let Some(d) = step["echo_delay"].as_f64() { out += &format!(" con retardo de {} ms", short(d)); }
            if let Some(b) = step["bits"].as_f64() { out += &format!(" de {} bits", short(b)); }
            out
        }
        "eq" => { let mut list = bands_in_words(&step["bands"]); if let Some(m) = step["metal"].as_f64().filter(|m| *m != 0.0) { list.push(format!("pon {}brillo metálico {} dB", if m < 0.0 { "menos " } else { "" }, short(m.abs()))); } if list.is_empty() { return None; } list.join(" y ") }
        "fade" => { let side = |key: &str, name: &str| step[key].as_f64().filter(|v| *v > 0.0).map(|v| format!("fundido de {name} de {} segundos", short(v))); format!("pon {}", [side("in", "entrada"), side("out", "salida")].into_iter().flatten().collect::<Vec<_>>().join(" y ")) }
        "normalize" if step["like"].is_string() => return None,
        "normalize" => format!("{} el volumen a {} lufs", if step["level"] == true { "nivela" } else { "normaliza" }, short(v.abs())),
        "silence" => format!("quita los silencios{}{}{}", match text { "start" => " del principio", "end" => " del final", "ends" => " del principio y del final", _ => "" }, step["min"].as_f64().map(|m| format!(" de más de {} segundos", short(m))).unwrap_or_default(), step["keep"].as_f64().map(|m| format!(" en {} segundos", short(m))).unwrap_or_default()),
        "volume" => format!("{} el volumen un {} por ciento", if v > 0.0 { "sube" } else { "baja" }, short(v.abs())),
        "trim_start" => format!("quita los primeros {} segundos", short(v)),
        "trim_end" => format!("quita los últimos {} segundos", short(v)),
        "cut" => { let (a, b) = text.split_once('-')?; format!("quita del segundo {a} al {b}") }
        "keep" => match text.split_once('-')? { _ if text.contains('%') => return None, ("", b) => format!("quita todo salvo los últimos {b} segundos"), (a, b) => format!("quita todo salvo del segundo {a} al {b}") },
        "split" => match text { t if t.starts_with("cada ") => format!("divide {t} segundos"), t if t.ends_with(" partes") => format!("divide en {t} iguales"), t => format!("divide en el {}", t.replace("; ", ", en el ")) },
        "convert" => return crate::voxi_guide::in_words("voice_convert_audio", &json!({ "profile": text })),
        "transcribe" => if text == "en" { "transcribe y traduce al inglés".into() } else { "transcribe".into() },
        _ => return None,
    })
}
/// Efecto y ajustes de un paso, como los espera la edición de audio.
pub fn effect_args(step: &Value) -> Value {
    let mut fx = Map::new();
    for key in ["intensity", "echo_delay", "bits", "metal"] { if !step[key].is_null() { fx.insert(key.into(), step[key].clone()); } }
    if step["bands"].as_object().is_some_and(|b| !b.is_empty()) { fx.insert("eq_enabled".into(), json!(true)); fx.insert("eq_bands".into(), step["bands"].clone()); }
    json!({ "effect": if step["kind"] == "effect" { step["value"].clone() } else { json!("none") }, "fx": fx })
}

/// Los segundos por los que se corta, según lo que dure el audio.
pub fn split_points(value: &str, duration: f64) -> Vec<f64> {
    let first = value.split(|c: char| !c.is_ascii_digit() && c != '.').find(|x| !x.is_empty()).map_or(0.0, n);
    let round = |v: f64| (v * 100.0).round() / 100.0;
    if value.starts_with("cada") { if first < 0.5 { return Vec::new(); } return (1..500).map(|i| round(first * i as f64)).take_while(|p| *p < duration - 0.05).collect(); }
    if value.contains("partes") { let count = first.min(50.0) as usize; return (1..count).map(|i| round(duration * i as f64 / count as f64)).collect(); }
    let mut list: Vec<f64> = value.split(';').filter_map(|p| p.trim().replace(',', ".").parse().ok()).filter(|p| *p > 0.0 && *p < duration).collect();
    list.sort_by(f64::total_cmp);
    list
}
/// Tramo con el que hay que quedarse: «10-20», «0%-75%» o «-10» (los 10 últimos segundos).
pub fn keep_span(value: &str, duration: f64) -> Option<[f64; 2]> {
    let (a, b) = value.split_once('-')?;
    let point = |t: &str| -> Option<f64> { let t = t.trim().replace(',', "."); match t.strip_suffix('%') { Some(p) => Some(duration * p.trim().parse::<f64>().ok()? / 100.0), None => t.parse().ok() } };
    let (from, to) = if a.trim().is_empty() { (duration - point(b)?, duration) } else { (point(a)?, point(b)?) };
    let (from, to) = (from.max(0.0), to.min(duration));
    (to > from).then_some([from, to])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn steps(said: &str) -> Vec<Value> { let r = read(&crate::voxi_guide::interpret(said, &[]), &[], false); assert!(r.left.is_empty() && !r.unclear, "{said}: {:?}", r); r.steps }
    fn told(said: &str) -> Vec<String> { steps(said).iter().map(|s| in_words(s).unwrap_or_else(|| format!("{} {}", s["kind"].as_str().unwrap(), s["value"].as_str().unwrap_or("")))).collect() }
    #[test]
    fn ecualizador_y_efectos() {
        for (said, means) in [
            ("sube los graves 6 dB", vec!["sube los graves 6 dB"]),
            ("quítale agudos", vec!["baja los agudos 4 dB"]),
            ("ponle más graves y baja un poco los medios", vec!["sube los graves 4 dB y baja los medios 3 dB"]),
            ("súbele 4 dB a la banda de 3 kHz", vec!["sube la banda de 3000 Hz 4 dB"]),
            ("sube los graves 3 dB y quita 2 dB de agudos", vec!["sube los graves 3 dB y baja los agudos 2 dB"]),
            ("eco al 40%", vec!["pon efecto eco con intensidad 40"]),
            ("ponle eco con un retardo de 300 ms", vec!["pon efecto eco con retardo de 300 ms"]),
            ("ponle un bitcrusher de 8 bits", vec!["pon efecto bitcrusher de 8 bits"]),
            ("efecto radio y eco a la vez", vec!["pon efecto radio", "pon efecto eco"]),
            ("robot a media intensidad", vec!["pon efecto robot con intensidad 50"]),
            ("radio al 40 por ciento y sube el volumen un 10%", vec!["pon efecto radio con intensidad 40", "sube el volumen un 10 por ciento"]),
            ("dale un brillo metálico de 5 dB", vec!["pon brillo metálico 5 dB"]),
            ("eco y un 20% más de volumen", vec!["pon efecto eco", "sube el volumen un 20 por ciento"]),
            ("eco, pero deja el volumen igual", vec!["pon efecto eco"]),
            ("no toques el volumen, solo ponle eco", vec!["pon efecto eco"]),
        ] { assert_eq!(told(said), means, "{said}"); }
    }
    #[test]
    fn recortes_divisiones_y_pasos() {
        for (said, means) in [
            ("quita del segundo 5 al 8 y del 20 al 25", vec!["quita del segundo 20 al 25", "quita del segundo 5 al 8"]),
            ("quita los 2 primeros segundos y los 3 últimos", vec!["quita los últimos 3 segundos", "quita los primeros 2 segundos"]),
            ("quédate con lo que hay entre el segundo 10 y el 20", vec!["quita todo salvo del segundo 10 al 20"]),
            ("elimina desde el 0:30 hasta el final", vec!["quita todo salvo del segundo 0 al 30"]),
            ("recorta medio segundo del principio", vec!["quita los primeros 0.5 segundos"]),
            ("borra 5-8 y 20-25", vec!["quita del segundo 20 al 25", "quita del segundo 5 al 8"]),
            ("quita 2 segundos por delante y 3 por detrás", vec!["quita los últimos 3 segundos", "quita los primeros 2 segundos"]),
            ("me lo dejas en wav de 16 kHz para la centralita", vec!["convierte a wav 16khz"]),
            ("pásame a texto lo que dicen", vec!["transcribe"]),
            ("quita el último cuarto", vec!["keep 0%-75%"]),
            ("déjalo en 15 segundos", vec!["quita todo salvo del segundo 0 al 15"]),
            ("divídelo en trozos de 10 segundos", vec!["divide cada 10 segundos"]),
            ("pártelo en 5 partes iguales", vec!["divide en 5 partes iguales"]),
            ("divídelo en el 10, el 20 y el 35", vec!["divide en el 10, en el 20, en el 35"]),
            ("transcríbelo después de quitar los 5 primeros segundos", vec!["quita los primeros 5 segundos", "transcribe"]),
            ("divídelo por la mitad y pasa las dos partes a mp3", vec!["divide en 2 partes iguales", "convierte a mp3"]),
            ("quita los 5 primeros segundos, ponle radio, sube el volumen un 10 por ciento y guárdalo en wav de 8 kHz", vec!["quita los primeros 5 segundos", "pon efecto radio", "sube el volumen un 10 por ciento", "convierte a wav 8khz"]),
        ] { assert_eq!(told(said), means, "{said}"); }
        for other in ["quita el ruido", "quita el eco", "no le pongas eco", "sube el volumen de la música", "quita los graves de la canción de mi primo", "divide en 3 trozos", "pásalo a mp3 y a wav", "pon el volumen al 50 por ciento"] { let r = read(&crate::voxi_guide::interpret(other, &[]), &[], false); assert!(!r.left.is_empty() || r.unclear || r.steps.is_empty(), "{other}: {r:?}"); }
    }
    #[test]
    fn une_en_el_orden_que_se_dice() {
        let files: Vec<String> = ["/x/voz.wav", "/x/intro.wav", "/x/radio.wav"].iter().map(|s| s.to_string()).collect();
        let order = |said: &str| { let r = read(&crate::voxi_guide::interpret(said, &[]), &files, false); assert!(r.left.is_empty() && !r.unclear, "{said}: {r:?}"); (r.steps[0]["value"].as_str().unwrap().to_string(), r.steps[0]["files"].as_array().unwrap().iter().map(|f| file_name(f.as_str().unwrap()).to_string()).collect::<Vec<_>>().join(" "), r.steps.len()) };
        assert_eq!(order("pon intro.wav delante y radio.wav detrás de voz.wav"), ("append".into(), "intro.wav voz.wav radio.wav".into(), 1));
        assert_eq!(order("une radio.wav y voz.wav y ponle eco al resultado"), ("append".into(), "radio.wav voz.wav".into(), 2));
        assert_eq!(order("junta voz.wav y radio.wav en estéreo, uno en cada canal"), ("stereo".into(), "voz.wav radio.wav".into(), 1));
        assert_eq!(order("mezcla los tres audios"), ("mix".into(), "voz.wav intro.wav radio.wav".into(), 1));
    }
    #[test]
    fn etiquetas_con_sus_palabras() {
        let get = |said: &str| tags(said).map(|(before, t)| (before, serde_json::to_string(&t).unwrap()));
        assert_eq!(get("ponle de título Cuña de Navidad y de artista LQTAC"), Some(("".into(), r#"{"artist":"LQTAC","title":"Cuña de Navidad"}"#.into())));
        assert_eq!(get("cambia el álbum a Locuciones 2026"), Some(("".into(), r#"{"album":"Locuciones 2026"}"#.into())));
        assert_eq!(get("título: Uno, artista: Dos"), Some(("".into(), r#"{"artist":"Dos","title":"Uno"}"#.into())));
        assert_eq!(get("pon Locuciones 2026 como álbum"), Some(("".into(), r#"{"album":"Locuciones 2026"}"#.into())));
        assert_eq!(get("pásalo a mp3 y ponle de título Uno").unwrap().0, "pásalo a mp3");
        for other in ["genera con Álvaro: el título de la obra es largo", "¿qué título tiene?", "hola", "pon un título que llame la atención"] { assert_eq!(get(other), None, "{other}"); }
        assert_eq!((asks_tag("¿qué título tiene este audio?"), asks_tag("¿qué etiquetas lleva?"), asks_tag("¿qué título le pondrías a mi novela?")), (Some(Some("title")), Some(None), None));
    }
    #[test]
    fn cuentas_segun_la_duracion() {
        assert_eq!(split_points("cada 10", 40.0), [10.0, 20.0, 30.0]);
        assert_eq!(split_points("4 partes", 40.0), [10.0, 20.0, 30.0]);
        assert_eq!(split_points("20; 5; 90", 40.0), [5.0, 20.0]);
        assert_eq!((keep_span("0%-75%", 40.0), keep_span("-10", 40.0), keep_span("10-90", 40.0), keep_span("50-60", 40.0)), (Some([0.0, 30.0]), Some([30.0, 40.0]), Some([10.0, 40.0]), None));
    }

    #[test]
    fn fundidos_volumen_y_silencios() {
        let files: Vec<String> = ["/x/uno.wav", "/x/dos.wav"].iter().map(|f| f.to_string()).collect();
        let steps = |said: &str| { let r = read(&crate::voxi_guide::interpret(said, &[]), &files, false); assert!(r.left.is_empty() && !r.unclear, "{said}: {r:?}"); json!(r.steps) };
        for (said, wanted) in [
            ("ponle un fundido de entrada de 2 segundos y otro de salida de 3", json!([{ "kind": "fade", "value": null, "in": 2.0, "out": 3.0 }])),
            ("que se apague poco a poco al final, en 4 segundos", json!([{ "kind": "fade", "value": null, "out": 4.0 }])),
            ("ponle un fundido de salida y quita los 5 primeros segundos", json!([{ "kind": "trim_start", "value": 5.0 }, { "kind": "fade", "value": null, "out": 2.0 }])),
            ("normaliza a -14 y ponle eco", json!([{ "kind": "effect", "value": "echo" }, { "kind": "normalize", "value": -14.0 }])),
            ("déjalo al volumen de la radio", json!([{ "kind": "normalize", "value": -23.0 }])),
            ("une los dos audios con un fundido entre ellos de 2 segundos y con el mismo volumen", json!([{ "kind": "merge", "value": "append", "files": files, "cross": 2.0, "lufs": -16.0 }])),
            ("quita los silencios del principio y del final", json!([{ "kind": "silence", "value": "ends" }])),
            ("recorta las pausas de más de un segundo", json!([{ "kind": "silence", "value": "all", "min": 1.0 }])),
            ("deja las pausas en medio segundo", json!([{ "kind": "silence", "value": "all", "keep": 0.5 }])),
            ("quita los 2 primeros segundos de silencio", json!([{ "kind": "trim_start", "value": 2.0 }])),
        ] { assert_eq!(steps(said), wanted, "{said}"); }
        // Se cambia el primero, con el volumen del segundo.
        let r = read("pon uno.wav al mismo volumen que dos.wav", &files, false);
        assert_eq!((r.input.as_deref(), r.steps[0]["like"].as_str()), (Some("/x/uno.wav"), Some("/x/dos.wav")));
        // Lo que Voxi apunta al ver un paso se entiende después.
        for step in [json!({ "kind": "fade", "value": null, "in": 1.0, "out": 2.5 }), json!({ "kind": "normalize", "value": -14.0 }), json!({ "kind": "normalize", "value": -16.0, "level": true }), json!({ "kind": "silence", "value": "ends" }), json!({ "kind": "silence", "value": "all", "min": 1.0, "keep": 0.5 })] { assert_eq!(steps(&in_words(&step).unwrap()), json!([step])); }
    }
}
