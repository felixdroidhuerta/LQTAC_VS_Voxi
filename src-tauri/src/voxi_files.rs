//! Audios adjuntos en el chat de Voxi: qué archivo quiere la persona y cómo se llama el perfil que pide con él.
//! Se trabaja con el archivo original en su sitio, sin copiarlo; las herramientas siempre crean archivos nuevos.
use crate::api::AUDIO_EXT;
use crate::engine::Engine;
use crate::util::{err, R};
use crate::voxi_args::{has, mentions, plain};
use serde_json::{json, Value};
use std::path::Path;

pub const MAX_FILES: usize = 10;
/// Una imagen adjunta es la carátula.
pub const IMAGE_EXT: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
pub fn is_image(path: &str) -> bool { Path::new(path).extension().is_some_and(|e| IMAGE_EXT.iter().any(|x| e.eq_ignore_ascii_case(x))) }

/// Audios de la petición: los adjuntos y el que está abierto en el programa.
#[derive(Clone, Default)]
pub struct Files {
    pub attached: Vec<String>,
    pub open: Option<String>,
    /// La imagen adjunta, para usarla de carátula.
    pub image: Option<String>,
    /// Los adjuntos son nuevos en este mensaje: una ruta de antes es un despiste del modelo.
    pub fresh: bool,
}

pub fn file_name(path: &str) -> String { Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default() }
fn stem(path: &str) -> String { Path::new(path).file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default() }
fn names(list: &[String]) -> String { list.iter().map(|p| file_name(p)).collect::<Vec<_>>().join(", ") }

/// Habla del audio abierto en el programa, no de lo que ha adjuntado.
fn about_open(said: &str) -> bool { ["audio activo", "audio abierto", "del editor", "en el editor"].iter().any(|w| mentions(said, w)) }
/// «Conviértelos», «estos audios», «los dos»: la petición vale para todos los adjuntos.
pub fn about_all(said: &str) -> bool {
    ["estos", "estas", "ambos", "ambas", "todos", "todas", "los dos", "las dos", "los tres", "las tres", "los 3", "las 3", "los 4", "las 4", "los 5", "las 5", "cada uno", "cada una", "los audios", "los archivos", "los adjuntos"].iter().any(|w| mentions(said, w))
        || regex::Regex::new(r"\b(?:transcrib|conviert|pas|pon|quit|cort|recort|sub|baj|guard|us|prepar|aplic|haz|export)\w*l[oa]s\b").unwrap().is_match(said)
}

impl Files {
    pub fn from_context(context: &Value) -> Files {
        let (images, attached): (Vec<String>, Vec<String>) = context["files"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|p| Path::new(p).is_file()).take(MAX_FILES).map(str::to_string).partition(|p| is_image(p));
        Files { attached, open: context["audioPath"].as_str().map(str::to_string), image: images.into_iter().next_back(), fresh: false }
    }

    /// «Este audio» según la frase (ya normalizada): el adjunto que nombra, el único que hay o, sin adjuntos, el abierto.
    pub fn active(&self, said: &str) -> Option<&str> {
        if self.attached.is_empty() || (about_open(said) && self.open.is_some()) { return self.open.as_deref(); }
        if self.attached.len() == 1 { return Some(&self.attached[0]); }
        let named: Vec<&String> = self.attached.iter().filter(|p| mentions(said, &plain(&file_name(p))) || mentions(said, &plain(&stem(p)))).collect();
        match named[..] { [one] => Some(one), _ => None }
    }

    /// Por qué no se sabe con qué audio trabajar.
    pub fn missing(&self) -> String {
        if self.attached.len() > 1 { format!("¿Con cuál de los adjuntos? Tienes: {}. Repíteme la petición con el nombre del archivo, o con «todos».", names(&self.attached)) }
        else { "No hay ningún audio. Adjúntalo aquí con 📎, genera uno o ábrelo en el Editor de audio con «Abrir audio».".into() }
    }

    /// Lo que se le cuenta al modelo.
    pub fn context(&self, said: &str) -> Option<String> {
        if !self.attached.is_empty() && !about_open(said) { return Some(format!("{} = {}", if self.attached.len() == 1 { "audio adjunto" } else { "audios adjuntos" }, self.attached.join(" · "))); }
        self.open.as_ref().map(|a| format!("audio activo = {a}"))
    }
}

/// Comprueba los archivos que se quieren adjuntar.
pub async fn check(engine: &Engine, payload: &Value) -> R<Value> {
    let (mut files, mut rejected) = (Vec::new(), Vec::new());
    for path in payload.as_array().ok_or("Faltan los archivos.")?.iter().filter_map(Value::as_str) {
        let name = file_name(path);
        if is_image(path) && Path::new(path).is_file() { files.push(json!({ "path": path, "name": name, "image": true })); continue; }
        let known = Path::new(path).extension().is_some_and(|e| AUDIO_EXT.iter().any(|x| e.eq_ignore_ascii_case(x)));
        if !known || !Path::new(path).is_file() { rejected.push(format!("«{name}» no es un audio ni una imagen que pueda abrir.")); continue; }
        if files.len() == MAX_FILES { rejected.push(format!("Puedo trabajar con {MAX_FILES} archivos a la vez como mucho.")); break; }
        let seconds = crate::audio::duration(&engine.layout, Path::new(path)).await;
        if seconds <= 0.0 { rejected.push(format!("«{name}» está dañado o no tiene sonido.")); continue; }
        files.push(json!({ "path": path, "name": name, "seconds": seconds }));
    }
    Ok(json!({ "files": files, "rejected": rejected }))
}

/// «Crea un perfil con este audio», «guárdalo como perfil de voz», «clona esta voz». No «genera con el perfil Marta».
pub fn asks_for_profile(said: &str) -> bool {
    let text = plain(said.split([':', '«', '"', '“']).next().unwrap_or(said));
    let question = said.contains('?') && !["puedes", "podrias", "me", "voxi"].iter().any(|w| text.starts_with(w));
    if question || ["como", "que", "cuando", "recuerda", "si"].contains(&text.split(' ').next().unwrap_or("")) { return false; }
    if has(&text, &["clona"]) && ["esta voz", "la voz de este", "este audio", "estos audios", "estas voces", "la voz del audio"].iter().any(|w| mentions(&text, w)) && !has(&text, &["perfil"]) { return true; }
    let new = regex::Regex::new(r"\b(?:un|una|unos|nuevo|nuevos|como|en|a) perfil(?:es)?\b|\bperfil(?:es)? nuevos?\b|\b(?:crea|creame|crear|haz|hazme) (?:el |los )?perfil(?:es)?\b").unwrap();
    let other = regex::Regex::new(r"\b(?:con|usando) (?:un|el|mi) perfil\b").unwrap();
    new.is_match(&text) && !other.is_match(&text) && has(&text, &["cre", "haz", "hac", "guard", "anad", "us", "pon", "convert", "conviert", "registr", "gener", "prepar", "sac", "pas", "nuevo", "quier", "neces"])
}

/// Nombre que la persona le da al perfil: «llamado Marta», «que se llame Marta», «el perfil Marta con…».
pub fn profile_name(said: &str) -> Option<String> {
    let end = r#"[»"”']?\s*(?:$|[.,;:?!\n]|\s(?:con|a partir|usando|para|desde|de|y|que)\s)"#;
    let explicit = regex::Regex::new(&format!(r#"(?i)\b(?:ll[aá]m[aá]\w*|llame|por nombre|de nombre|con (?:el )?nombre(?: de)?|nombre)\s+[«"“']?([\p{{L}}\p{{N}}][\p{{L}}\p{{N}} _-]{{1,39}}?){end}"#)).unwrap();
    let after = regex::Regex::new(&format!(r#"\b[Pp]erfil(?: nuevo)?(?: de voz)?\s+(?:de\s+|para\s+)?[«"“']?(\p{{Lu}}[\p{{L}}\p{{N}} _-]{{1,39}}?){end}"#)).unwrap();
    explicit.captures(said).or_else(|| after.captures(said)).map(|c| c[1].trim().to_string()).filter(|n| !["qwen", "qwen3", "openvoice"].contains(&plain(n).as_str()))
}

/// Nombre a partir del archivo: «marta_muestra-01.mp3» → «Marta muestra 01», sin repetir uno que ya exista.
pub fn name_from_file(path: &str, taken: &[String]) -> String {
    let base = stem(path).replace(['_', '-', '.'], " ").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(36).collect::<String>();
    let mut letters = base.trim().chars();
    let base = letters.next().map(|c| c.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_else(|| "Voz nueva".into());
    free_name(&base, taken)
}
/// El nombre tal cual o, si ya hay un perfil que se llame así, con un número detrás.
pub fn free_name(name: &str, taken: &[String]) -> String {
    let free = |n: &String| !taken.iter().any(|t| plain(t) == plain(n));
    std::iter::once(name.to_string()).chain((2..).map(|i| format!("{name} {i}"))).find(free).unwrap()
}

/// Idioma en que se habla en la muestra, si se dice.
pub fn language(said: &str) -> &'static str {
    [("en", "ingles"), ("fr", "frances"), ("it", "italiano"), ("de", "aleman")].iter().find(|(_, w)| mentions(said, w)).map_or("es", |(id, _)| id)
}

pub fn taken_message(name: &str) -> R<Value> { err(format!("Ya tienes un perfil «{name}». Dime otro nombre, por ejemplo «crea un perfil llamado {name} 2».")) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reconoce_cuando_se_pide_un_perfil() {
        for yes in ["Crea un perfil con este audio", "crea un perfil de voz llamado Marta", "guárdalo como perfil de voz", "Ponlos como perfiles de voz", "clona esta voz", "¿Puedes crear un perfil con este audio?", "convierte este audio en un perfil", "crea el perfil Marta con este audio", "usa este archivo como perfil", "pasa este audio a perfil Qwen3", "quiero un perfil nuevo con esto"] { assert!(asks_for_profile(yes), "{yes}"); }
        for no in ["genera con el perfil Marta: hola", "Genera una frase con un perfil", "convierte el perfil Marta a Qwen3", "¿cómo creo un perfil?", "¿qué perfiles tengo?", "di: crea un perfil nuevo", "transcribe este audio", "usa el perfil Marta"] { assert!(!asks_for_profile(no), "{no}"); }
    }
    #[test]
    fn saca_el_nombre() {
        for (said, name) in [("crea un perfil llamado Marta con este audio", Some("Marta")), ("Crea un perfil con este audio y llámalo «Félix radio»", Some("Félix radio")), ("crea un perfil que se llame ana maría", Some("ana maría")), ("Crea el perfil Marta con este audio", Some("Marta")), ("crea un perfil de voz de Marta", Some("Marta")), ("crea un perfil con el nombre de Leo.", Some("Leo")), ("crea un perfil con este audio", None), ("crea un perfil Qwen3 con este audio", None)] {
            assert_eq!(profile_name(said).as_deref(), name, "{said}");
        }
        assert_eq!(name_from_file("/a/marta_muestra-01.mp3", &[]), "Marta muestra 01");
        assert_eq!(name_from_file("/a/marta.wav", &["Marta".into(), "marta 2".into()]), "Marta 3");
    }
    #[test]
    fn elige_el_audio() {
        let files = |n: usize| Files { attached: ["/x/uno.wav", "/x/entrevista_dos.mp3"][..n].iter().map(|s| s.to_string()).collect(), open: Some("/x/abierto.wav".into()), fresh: true, ..Default::default() };
        assert_eq!(files(0).active("transcribe"), Some("/x/abierto.wav"));
        assert_eq!(files(1).active("transcribe este audio"), Some("/x/uno.wav"));
        assert_eq!(files(1).active("transcribe el audio activo"), Some("/x/abierto.wav"));
        assert_eq!(files(2).active("transcribe entrevista dos"), Some("/x/entrevista_dos.mp3"));
        assert_eq!(files(2).active("transcribe este"), None);
        assert!(about_all("transcribelos") && about_all("convierte estos audios a mp3") && !about_all("transcribe este audio") && !about_all("ponle regalos"));
    }
}
