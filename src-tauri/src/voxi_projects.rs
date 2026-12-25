//! Guardar, abrir y empezar proyectos desde el chat. Aquí se entiende lo que se pide y qué proyecto es; lo hace la ventana
//! del programa, que es quien tiene las tomas abiertas y pregunta antes de sobrescribir o perder algo.
use crate::voxi_args::plain;
use serde_json::{json, Value};

#[derive(Debug, PartialEq)]
pub enum Ask { Save(String), Open(String), New(String), Rename }

fn re(pattern: &str) -> regex::Regex { regex::Regex::new(pattern).unwrap() }
const STOP: [&str; 45] = ["el", "la", "los", "las", "un", "una", "de", "del", "con", "en", "a", "al", "que", "se", "llama", "llamado", "llamaba", "mi", "me", "proyecto", "proyectos", "ultimo", "ultima", "mas", "reciente", "guardado", "guarde", "trabajando", "trabajo", "editando", "aquel", "ese", "este", "anterior", "otra", "vez", "ya", "tenia", "tengo", "nombre", "estaba", "estuve", "estabamos", "donde", "lo"];

/// Lo que se pide hacer con un proyecto. None si habla de otra cosa o pide algo más en la misma frase.
pub fn asks(raw: &str) -> Option<Ask> {
    let polite = re(r"(?i)^[\s¡¿,]*(?:(?:me|hola|oye|voxi|por favor|porfa|vale|ahora|puedes|podr[ií]as|quiero|necesito|vamos a|me gustar[ií]a)\b[\s,]*)+");
    if raw.contains('?') && !re(r"(?i)^\W*(?:voxi\W+)?(?:me\s+)?(?:puedes|podr[ií]as|guardas|abres|cargas)\b").is_match(raw) { return None; }
    let text = polite.replace(raw.trim(), "").trim().trim_end_matches(['?', '!', '.', ' ']).to_string();
    let text = re(r"(?i)[\s,]+(?:por favor|porfa|gracias)$").replace(&text, "").to_string();
    let said = plain(&text);
    let first = said.split(' ').next()?.to_string();
    let project = said.split(' ').any(|w| w == "proyecto");
    // El nombre, tal como se ha escrito.
    let name = |pattern: &str| re(pattern).captures(&text).map(|c| c[1].trim().trim_matches(|c: char| "«»“”\"'".contains(c)).trim().to_string()).unwrap_or_default();
    // El nombre va detrás de «que se llame»; si no se dice así, detrás de «como».
    let calls = r"(?:\bllamad[oa]|\b(?:que|y que) se llame|\bde nombre|\bcon (?:el )?nombre(?: de)?|\bll[aá]mal[oa]|\bponle(?: de nombre)?)";
    let called = |text: &str| { let c = regex::Regex::new(&format!(r"(?i){calls}\s+(.+)$")).unwrap().captures(text).map(|c| c[1].to_string()); c.or_else(|| re(r"(?i)(?:\bcomo|:)\s+(?:proyecto\s+)?(.+)$").captures(text).map(|c| c[1].to_string())).map(|n| n.trim().trim_matches(|c: char| "«»“”\"'".contains(c)).trim().to_string()).unwrap_or_default() };
    if !project {
        return ["abre", "carga"].contains(&first.as_str()).then(|| Ask::Open(said.split(' ').skip(1).filter(|w| !STOP.contains(w)).collect::<Vec<_>>().join(" "))).filter(|a| *a != Ask::Open(String::new()));
    }
    let sensible = |n: &String| n.chars().count() <= 80 && !re(r"(?i)^(?:y|en|a|al|con|para|por|que|antes|cuando)\b").is_match(n) && !re(r"(?i),|\by (?:ponle|convi[eé]rte|p[aá]sa|genera|abre|exporta|crea|qu[ií]ta)").is_match(n);
    if re(r"^(?:crea|crear|creame|empieza|empezar|empecemos|empezamos|inicia|iniciar|haz|hazme|abre|abrir|nuevo|un|otro)\b").is_match(&said) && (re(r"\bproyecto nuevo\b|\bnuevo proyecto\b|\botro proyecto\b").is_match(&said) || said.starts_with("crea")) {
        let n = called(&text);
        return sensible(&n).then_some(Ask::New(n));
    }
    if re(r"^(?:guardas|guarda|guardar|guardame|guardalo|guardamelo|guardala|salva|salvar|salvalo|mete|metelo)\b").is_match(&said) {
        if re(r"\b(?:otro nombre|nombre distinto|nombre nuevo)\b").is_match(&said) { return Some(Ask::Rename); }
        let mut n = called(&text);
        if plain(&n) == "proyecto" { n.clear(); }
        if n.is_empty() { n = name(r#"(?i)\bproyecto\s+(?:de\s+)?(.+)$"#); }
        if ["actual", "abierto", "ahora", "ya", "otra vez"].contains(&plain(&n).as_str()) { n.clear(); }
        return sensible(&n).then_some(Ask::Save(n));
    }
    if re(r"^(?:abre|abres|abrir|abreme|abras|cargas|carga|cargar|cargame|recupera|recuperar|recuperame|retoma|retomar|sigue|seguir|continua|continuar|vuelve|volver|llevame|enseñame|ensename)\b").is_match(&said) {
        if said.contains(" y ") && re(r"\by (?:pon|convierte|pasa|genera|exporta|quita|sube|baja|guarda)").is_match(&said) { return None; }
        return Some(Ask::Open(said.split(' ').skip(1).filter(|w| !STOP.contains(w)).collect::<Vec<_>>().join(" ")));
    }
    None
}

/// Qué se responde y qué tiene que hacer la ventana. `list` viene del más reciente al más antiguo.
pub fn answer(ask: Ask, raw: &str, list: &[Value]) -> Option<(String, Option<Value>)> {
    let title = |p: &Value| p["projectName"].as_str().unwrap_or("").to_string();
    let all = || list.iter().take(12).map(|p| format!("«{}»", title(p))).collect::<Vec<_>>().join(", ");
    Some(match ask {
        Ask::Rename => ("¿Con qué nombre? Dímelo así: «guarda el proyecto como» y el nombre.".into(), None),
        Ask::Save(name) => (if name.is_empty() { "Guardo el proyecto.".into() } else { format!("Guardo el proyecto como «{name}».") }, Some(json!({ "action": "save", "name": name }))),
        Ask::New(name) => ("Empiezo un proyecto nuevo.".into(), Some(json!({ "action": "new", "name": name }))),
        Ask::Open(wanted) => {
            let named = plain(raw).split(' ').any(|w| w == "proyecto");
            if list.is_empty() { return named.then(|| ("No tienes ningún proyecto guardado.".into(), None)); }
            let words: Vec<&str> = wanted.split(' ').filter(|w| !w.is_empty()).collect();
            let key = |p: &Value| plain(&title(p)).split(' ').filter(|w| !STOP.contains(w)).map(str::to_string).collect::<Vec<_>>();
            let found: Vec<&Value> = if words.is_empty() {
                if re(r"\b(?:ultimo|ultima|reciente|anterior)\b").is_match(&plain(raw)) { vec![&list[0]] } else { return Some((format!("¿Cuál abro? Tienes: {}.", all()), None)); }
            } else {
                let exact: Vec<&Value> = list.iter().filter(|p| key(p) == words).collect();
                if exact.is_empty() && named { list.iter().filter(|p| words.iter().all(|w| key(p).iter().any(|k| k == w))).collect() } else { exact }
            };
            match found[..] {
                [one] => (format!("Abro el proyecto «{}».", title(one)), Some(json!({ "action": "open", "name": title(one), "path": one["filePath"] }))),
                [] if named => (format!("No encuentro ese proyecto. Tienes: {}.", all()), None),
                [] => return None,
                _ => (format!("Hay varios que encajan: {}. Dime el nombre entero.", found.iter().map(|p| format!("«{}»", title(p))).collect::<Vec<_>>().join(", ")), None),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn entiende_lo_que_se_pide() {
        let s = |t: &str| t.to_string();
        for (raw, ask) in [
            ("guarda el proyecto como Cuña de Navidad", Ask::Save(s("Cuña de Navidad"))), ("Guárdalo como proyecto «Mi: cuña»", Ask::Save(s("Mi: cuña"))),
            ("guárdame esto en un proyecto que se llame Centralita 2027", Ask::Save(s("Centralita 2027"))), ("¿puedes guardar el proyecto, por favor?", Ask::Save(s(""))),
            ("¿me guardas el proyecto como Demo?", Ask::Save(s("Demo"))), ("guarda todo esto como proyecto, llámalo Radio Sur", Ask::Save(s("Radio Sur"))), ("abre el proyecto en el que estaba trabajando la última vez", Ask::Open(s(""))),
            ("guarda esto como proyecto", Ask::Save(s(""))), ("guarda el proyecto con otro nombre", Ask::Rename), ("guarda el proyecto Navidad", Ask::Save(s("Navidad"))),
            ("abre el proyecto de Navidad", Ask::Open(s("navidad"))), ("ábreme el último proyecto", Ask::Open(s(""))), ("quiero seguir con el proyecto de la centralita", Ask::Open(s("centralita"))),
            ("empieza un proyecto nuevo", Ask::New(s(""))), ("crea un proyecto llamado Feria", Ask::New(s("Feria"))),
        ] { assert_eq!(asks(raw), Some(ask), "{raw}"); }
        for raw in ["¿cómo guardo un proyecto?", "borra el proyecto Navidad", "guarda el audio en mp3", "guarda el proyecto y conviértelo a mp3", "¿qué proyectos tengo?", "genera con Elvira: abre el proyecto"] { assert_eq!(asks(raw), None, "{raw}"); }
    }
    #[test]
    fn encuentra_el_proyecto() {
        let list = [json!({ "projectName": "Centralita verano", "filePath": "b" }), json!({ "projectName": "Campaña Navidad", "filePath": "a" }), json!({ "projectName": "Campaña verano", "filePath": "c" })];
        let open = |raw: &str| answer(asks(raw).unwrap(), raw, &list).map(|(say, p)| p.map_or(say, |p| p["path"].as_str().unwrap().into()));
        assert_eq!(open("abre el proyecto Navidad").as_deref(), Some("a"));
        assert_eq!(open("abre el último proyecto").as_deref(), Some("b"));
        assert_eq!(open("abre campaña navidad").as_deref(), Some("a"));
        assert!(open("abre el proyecto de verano").unwrap().starts_with("Hay varios"));
        assert!(open("abre el proyecto Pascua").unwrap().starts_with("No encuentro"));
        assert!(open("abre el proyecto").unwrap().starts_with("¿Cuál"));
        assert_eq!(open("abre el micrófono"), None);
    }
}
