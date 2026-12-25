//! Varias locuciones en una sola petición: una lista de frases, un diálogo («Álvaro: … Elvira: …»), varios textos entre
//! comillas o el mismo texto con varias voces. Aquí solo se separan los textos y quién dice cada uno; lo demás (efectos,
//! formato, velocidad) lo lee `voxi_steps` de lo que queda de la petición.
use crate::voxi_args::plain;
use regex::Regex;

/// Voces que se pueden nombrar: cómo se dicen y su identificador («edge|es-ES-ElviraNeural»).
pub type Names = [(String, String)];
pub const MAX_LINES: usize = 40;

#[derive(Debug, PartialEq)]
pub struct Line { pub voice: Option<String>, pub text: String }
#[derive(Debug, PartialEq)]
pub struct Lines {
    /// La petición sin los textos ni las palabras propias de un lote.
    pub request: String,
    pub lines: Vec<Line>,
    /// Lo quiere todo en un solo audio.
    pub join: bool,
}

fn re(pattern: &str) -> Regex { Regex::new(pattern).unwrap() }
const THINGS: &str = r"frases?|textos?|locuciones|mensajes|avisos|audios|l[ií]neas|escenas|archivos|narraciones|cuñas|anuncios|saludos|pruebas|voces";
const TALK: &str = r"di[áa]logo|conversaci[óo]n";
const JOIN: &str = r"(?i)(?:,\s*)?(?:\by\s+)?\b(?:(?:[úu]nel[ao]s|une(?:l[ao]s)?|j[úu]ntal[ao]s|p[ée]gal[ao]s)(?:\s+tod[ao]s)?(?:\s+en un(?: solo| [úu]nico)?\s+(?:audio|archivo))?|todo (?:junto|seguido)|tod[ao]s (?:junt|seguid)[ao]s|seguid[ao]s|en un(?: solo| [úu]nico)\s+(?:audio|archivo)|en el mismo (?:audio|archivo))";
const APART: &str = r"(?i)\b(?:cada un[oa] (?:en su|en un)(?: propio)? (?:audio|archivo)|por separado|separad[oa]s|en (?:audios|archivos) (?:distintos|separados|diferentes))";

/// Las voces que nombra un trozo, en orden.
pub fn voices_in(text: &str, names: &Names) -> Vec<String> {
    let said = plain(text);
    let words: Vec<&str> = said.split(' ').collect();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < words.len() {
        let hit = names.iter().filter(|(n, _)| { let n: Vec<&str> = n.split(' ').collect(); words[i..].starts_with(&n) }).max_by_key(|(n, _)| n.len());
        match hit { Some((n, id)) => { if !out.contains(id) { out.push(id.clone()); } i += n.split(' ').count(); } None => i += 1 }
    }
    out
}
fn clean(text: &str) -> String {
    let text = re(r"^\s*(?:[-–•*]\s+|\d{1,2}\s*[.):\-]\s+|[a-z]\)\s+)").replace(text, "");
    text.trim().trim_matches(|c: char| "«»“”\"".contains(c)).trim().to_string()
}

/// «Álvaro: … Elvira: …», en líneas o seguido, y «uno con Álvaro: … y otro con Elvira: …».
fn labelled(raw: &str, names: &Names) -> Option<(String, Vec<Line>)> {
    let mut marks: Vec<(usize, usize, String)> = Vec::new();
    for (at, _) in raw.match_indices(':') {
        let before = &raw[..at];
        // El nombre, justo delante de los dos puntos.
        let starts = before.char_indices().filter(|(i, c)| c.is_alphanumeric() && (*i == 0 || before[..*i].chars().next_back().is_some_and(|p| !p.is_alphanumeric()))).map(|(i, _)| i);
        let Some((start, id)) = starts.collect::<Vec<_>>().into_iter().rev().take(5).filter_map(|i| names.iter().find(|(n, _)| *n == plain(&before[i..])).map(|(_, id)| (i, id.clone()))).last() else { continue };
        let lead = before[..start].trim_end_matches([' ', '-', '•', '*']);
        let joint = re(r"(?i)[,;.]?\s*(?:\by\s+)?(?:(?:el |la )?(?:otr[oa]|un[oa]|primer[oa]?|segund[oa]|tercer[oa]?)\s+)?\b(?:con|de)(?: la voz de)?\s*$");
        let start = if let Some(m) = joint.find(before[..start].trim_end()) { m.start() }
            else if lead.is_empty() || lead.ends_with(|c: char| "\n.!?…,;:»”\"|/".contains(c)) || re(r"(?:^|\n)\s*\d{1,2}[.)]$").is_match(lead) { start } else { continue };
        marks.push((start, at + 1, id));
    }
    if marks.len() < 2 { return None; }
    let lines: Vec<Line> = marks.iter().enumerate().map(|(i, (_, from, id))| Line { voice: Some(id.clone()), text: clean(raw[*from..marks.get(i + 1).map_or(raw.len(), |m| m.0.max(*from))].trim().trim_end_matches(['|', '/', ';', '-'])) }).collect();
    lines.iter().all(|l| !l.text.is_empty()).then(|| (raw[..marks[0].0].to_string(), lines))
}

/// Los textos de la petición y quién los dice. None si hay uno solo con una sola voz: eso ya se sabe hacer.
pub fn read(raw: &str, names: &Names) -> Option<Lines> {
    let (request, lines) = labelled(raw, names).or_else(|| quoted(raw, names)).or_else(|| listed(raw, names))?;
    let join = re(JOIN).is_match(&request) || (re(&format!(r"(?i)\b(?:{TALK})\b")).is_match(&request) && !re(APART).is_match(&request));
    let mut request = request;
    for pattern in [JOIN, APART] { request = re(pattern).replace_all(&request, " ").to_string(); }
    Some(Lines { request: without_things(&request), lines, join })
}
/// Lo que nombra el lote y no cambia lo que hay que hacer: «estas tres frases», «dos audios, uno con…».
pub fn without_things(request: &str) -> String {
    let number = r"\d+|dos|tres|cuatro|cinco|seis|siete|ocho|nueve|diez|varios|varias|un|una|unos|unas";
    let out = re(&format!(r"(?i)\b(?:(?:est[ao]s|es[ao]s|l[ao]s|siguientes|{number})\s+)*(?:siguientes\s+)?(?:{THINGS}|{TALK})(?:\s+(?:siguientes|de voz|cort[ao]s|distint[ao]s|diferentes))?\b")).replace_all(request, " ").to_string();
    re(r"(?i)\b(?:un[oa]|otr[oa]|cada un[oa]|est[ao]s|(?:el|la) (?:primer[oa]?|segund[oa]|tercer[oa]?|[úu]ltim[oa]))\b").replace_all(&out, " ").replace(':', " ").split_whitespace().collect::<Vec<_>>().join(" ")
}
fn several(request: &str) -> bool { re(&format!(r"(?i)\b(?:{THINGS}|{TALK})\b")).is_match(request) }
/// Se piden varias locuciones, pero no se dice qué hay que leer.
pub fn asks_without_text(raw: &str) -> bool {
    !raw.contains([':', '«', '"', '“', '\n', '?']) && re(r"(?i)^\W*(?:quiero|necesito|genera(?:me)?|haz(?:me)?|crea(?:me)?|locuta|graba(?:me)?)\s+(?:que (?:me )?(?:generes|hagas)\s+)?(?:\d+|dos|tres|cuatro|cinco|seis|siete|ocho|nueve|diez|varias|varios|unas|unos)\s+(?:frases|textos|locuciones|mensajes|avisos|narraciones|cuñas|anuncios|saludos)\b").is_match(raw)
}

fn quoted(raw: &str, names: &Names) -> Option<(String, Vec<Line>)> {
    let marks: Vec<(usize, usize, String)> = re(r#"(?s)«([^»]+)»|“([^”]+)”|"([^"]+)""#).captures_iter(raw).map(|c| { let all = c.get(0).unwrap(); (all.start(), all.end(), clean(c.iter().skip(1).flatten().next().unwrap().as_str())) }).collect();
    if marks.is_empty() || marks.iter().any(|(_, _, t)| t.is_empty()) { return None; }
    // Los trozos de fuera: el de antes de cada texto y el del final.
    let mut around = Vec::new();
    let mut from = 0;
    for (start, end, _) in &marks { around.push(&raw[from..*start]); from = *end; }
    around.push(&raw[from..]);
    let request = around.join(" ");
    if marks.len() == 1 {
        let voices = voices_in(&request, names);
        return (voices.len() > 1).then(|| (request, voices.into_iter().map(|v| Line { voice: Some(v), text: marks[0].2.clone() }).collect()));
    }
    let spoken: Vec<Vec<String>> = around.iter().map(|a| voices_in(a, names)).collect();
    let n = marks.len();
    let total: usize = spoken.iter().map(Vec::len).sum();
    // «A con Elvira y B con Álvaro»: la voz va detrás. En otro caso va delante, y vale hasta que se nombre otra.
    let behind = spoken[0].is_empty() && total == n && spoken[1..].iter().all(|v| v.len() == 1);
    if !behind && (spoken[n].len() > usize::from(total == 1) || spoken[..n].iter().any(|v| v.len() > 1)) { return None; }
    let mut current = if total == 1 { spoken.iter().flatten().next().cloned() } else { None };
    let lines = marks.iter().enumerate().map(|(i, (_, _, text))| {
        if behind { current = spoken[i + 1].first().cloned(); } else if let Some(v) = spoken[i].first() { current = Some(v.clone()); }
        Line { voice: current.clone(), text: text.clone() }
    }).collect();
    Some((request, lines))
}

/// Una lista: en líneas, numerada o separada con «|», «/» o «;».
fn listed(raw: &str, names: &Names) -> Option<(String, Vec<Line>)> {
    let at = raw.char_indices().find(|(i, c)| *c == '\n' || (*c == ':' && !raw[i + 1..].starts_with(|n: char| n.is_ascii_digit()))).map(|(i, _)| i)?;
    let (request, body) = (raw[..at].to_string(), raw[at + 1..].trim());
    if body.is_empty() { return None; }
    let bullet = re(r"^\s*(?:[-–•*]\s+|\d{1,2}\s*[.):\-]\s+|[a-z]\)\s+)");
    let rows: Vec<&str> = body.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let many = several(&request);
    let texts: Vec<String> = if rows.len() > 1 {
        if !many && !rows.iter().all(|l| bullet.is_match(l)) { return None; }
        rows.iter().map(|l| clean(l)).collect()
    } else {
        let numbered: Vec<usize> = { let mut l = Vec::new(); let mut from = 0; for n in 1..=MAX_LINES { let Some(m) = re(&format!(r"(?:^|\s){n}\s*[.)]\s+")).find(&body[from..]) else { break }; l.push(from + m.start()); from += m.end(); } l };
        // «a) … b) …»
        let lettered: Vec<usize> = { let mut l = Vec::new(); let mut from = 0; for n in 'a'..='z' { let Some(m) = re(&format!(r"(?:^|\s){n}\)\s+")).find(&body[from..]) else { break }; l.push(from + m.start()); from += m.end(); } l };
        let numbered = if lettered.len() > 1 { lettered } else { numbered };
        if numbered.len() > 1 && numbered[0] == 0 { numbered.iter().enumerate().map(|(i, s)| clean(&body[*s..numbered.get(i + 1).copied().unwrap_or(body.len())])).collect() }
        else if body.contains(" | ") { body.split('|').map(clean).collect() }
        else if many && body.contains(" / ") { body.split(" / ").map(clean).collect() }
        else if many && body.contains(';') { body.trim_end_matches(';').split(';').map(clean).collect() }
        else {
            let count = re(r"\b(\d+|dos|tres|cuatro|cinco)\s+(?:frases|textos|locuciones|mensajes|avisos|anuncios|saludos)\b").captures(&request.to_lowercase()).and_then(|c| match &c[1] { "dos" => Some(2), "tres" => Some(3), "cuatro" => Some(4), "cinco" => Some(5), n => n.parse::<usize>().ok() });
            let sentences: Vec<String> = re(r"[^.!?]+[.!?]*").find_iter(body).map(|m| m.as_str().trim().to_string()).filter(|s| s.chars().any(char::is_alphanumeric)).collect();
            if count.is_some_and(|n| n > 1 && n == sentences.len()) { sentences } else { vec![clean(body)] }
        }
    };
    if texts.iter().any(String::is_empty) { return None; }
    let voices = voices_in(&request, names);
    let lines = match (texts.len(), voices.len()) {
        (1, 0 | 1) => return None,
        (1, _) => voices.into_iter().map(|v| Line { voice: Some(v), text: texts[0].clone() }).collect(),
        (_, 0 | 1) => texts.into_iter().map(|t| Line { voice: voices.first().cloned(), text: t }).collect(),
        // «Una con Elvira y otra con Álvaro»: por orden, si hay tantas voces como textos.
        (a, b) if a == b => texts.into_iter().zip(voices).map(|(t, v)| Line { voice: Some(v), text: t }).collect(),
        _ => return None,
    };
    Some((request, lines))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn names() -> Vec<(String, String)> { ["Elvira", "Álvaro", "Ximena", "Marta radio"].iter().map(|n| (plain(n), n.chars().next().unwrap().to_string())).collect() }
    fn said(raw: &str) -> Option<(String, bool, String)> {
        read(raw, &names()).map(|l| (l.lines.iter().map(|x| format!("{}={}", x.voice.as_deref().unwrap_or("-"), x.text)).collect::<Vec<_>>().join("|"), l.join, l.request))
    }
    #[test]
    fn separa_los_textos_y_quien_los_dice() {
        for (raw, lines, join) in [
            ("genera estas dos frases con Elvira:\n1. Hola a todos\n2. Son las 10:30", "E=Hola a todos|E=Son las 10:30", false),
            ("genera un diálogo: Álvaro: ¿Vienes? Elvira: Ahora voy.", "Á=¿Vienes?|E=Ahora voy.", true),
            ("haz un audio con Álvaro: hola y otro con Marta radio: adiós", "Á=hola|M=adiós", false),
            ("genera «Uno» y «Dos» con Ximena", "X=Uno|X=Dos", false),
            ("genera «Uno» con Elvira y «Dos» con Álvaro", "E=Uno|Á=Dos", false),
            ("di «Hola» con Elvira y con Álvaro", "E=Hola|Á=Hola", false),
            ("graba dos avisos con Ximena: a) Uno b) Dos", "X=Uno|X=Dos", false),
            ("genera estas frases: Uno; Dos; Tres", "-=Uno|-=Dos|-=Tres", false),
            ("lee estos 2 textos con Elvira y júntalos: Buenos días. Pasen al fondo.", "E=Buenos días.|E=Pasen al fondo.", true),
        ] {
            let got = said(raw).unwrap_or_else(|| panic!("{raw}"));
            assert_eq!((got.0.as_str(), got.1), (lines, join), "{raw}");
        }
        // Un solo texto, aunque tenga varias líneas, puntos y coma o nombres dentro.
        for raw in ["genera con Elvira:\nPrimera línea\nsegunda línea", "genera con Elvira: compra ya; no esperes", "genera con Elvira: pregunta por Álvaro: él te ayuda", "di «hola» con Elvira", "convierte el audio a mp3"] { assert_eq!(said(raw), None, "{raw}"); }
    }
    #[test]
    fn deja_la_peticion_limpia() {
        assert_eq!(said("necesito 3 locuciones de Ximena con efecto radio: a | b | c").unwrap().2, "necesito de Ximena con efecto radio");
        assert_eq!(said("genera estas frases con Elvira y únelas en un solo audio: «a» «b»").unwrap().2, "genera con Elvira");
        assert!(asks_without_text("genera cuatro frases con Elvira") && !asks_without_text("une dos audios") && !asks_without_text("genera dos frases: a. b."));
    }
}
