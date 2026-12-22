//! Transcripción local con Whisper.cpp (y faster-whisper si está instalado) y exportación a TXT/DOCX.
use crate::audio::{ffmpeg_run, path_str};
use crate::paths::Layout;
use crate::util::{err, existing_file, now_ms, run, tail, R};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

fn exe(name: &str) -> String { if cfg!(windows) { format!("{name}.exe") } else { name.to_string() } }

pub fn status(layout: &Layout) -> Value {
    let root = &layout.stt;
    let whisper = root.join("bin").join("Release").join(exe("whisper-cli"));
    let models: Vec<String> = std::fs::read_dir(root.join("models")).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".bin") || n.ends_with(".gguf")).collect()).unwrap_or_default();
    let faster = root.join("faster").join("bin").join(exe("lqtac-faster-whisper"));
    let faster_models: Vec<String> = std::fs::read_dir(root.join("faster").join("models")).map(|d| d.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
    json!({
        "root": path_str(root),
        "whispercpp": { "ready": whisper.exists() && !models.is_empty(), "executable": path_str(&whisper), "models": models },
        "faster_whisper": { "ready": faster.exists() && root.join("faster/models/small/model.bin").exists(), "runtime_available": faster.exists(), "executable": path_str(&faster), "models": faster_models }
    })
}

pub fn segments(srt: &str) -> Vec<Value> {
    let text = srt.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    text.split("\n\n").filter_map(|block| {
        let lines: Vec<&str> = block.trim().lines().collect();
        if lines.len() >= 3 && lines[1].contains(" --> ") {
            Some(json!({ "time": lines[1].split(" --> ").next().unwrap_or("").split(',').next().unwrap_or(""), "text": lines[2..].join(" ") }))
        } else { None }
    }).collect()
}

/// Los motores cortan por longitud, a veces a mitad de frase. Se juntan los trozos hasta el final de cada frase.
pub fn sentences(segs: Vec<Value>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut open = false;
    for seg in segs {
        let text = seg["text"].as_str().unwrap_or("").trim().to_string();
        if text.is_empty() { continue; }
        let ends = text.trim_end_matches(['"', '»', '”', ')']).ends_with(['.', '?', '!', '…']);
        match out.last_mut() {
            Some(last) if open && last["text"].as_str().unwrap_or("").chars().count() < 400 => { last["text"] = json!(format!("{} {text}", last["text"].as_str().unwrap_or(""))); }
            _ => out.push(json!({ "time": seg["time"], "text": text })),
        }
        open = !ends;
    }
    out
}

async fn to_wav16(layout: &Layout, source: &Path, work: &Path) -> R<PathBuf> {
    std::fs::create_dir_all(work).map_err(|e| e.to_string())?;
    let wav = work.join(format!("stt_input_{}.wav", now_ms()));
    ffmpeg_run(layout, vec!["-y".into(), "-i".into(), path_str(source), "-ar".into(), "16000".into(), "-ac".into(), "1".into(), "-c:a".into(), "pcm_s16le".into(), path_str(&wav)], 300, "preparar el audio").await?;
    Ok(wav)
}

fn rel(target: &Path, base: &Path) -> String {
    // Whisper.cpp en Windows falla con algunas rutas Unicode absolutas: se le pasan relativas a su carpeta.
    pathdiff(target, base).map(|p| path_str(&p)).unwrap_or_else(|| path_str(target))
}
fn pathdiff(path: &Path, base: &Path) -> Option<PathBuf> {
    let path: Vec<_> = path.components().collect();
    let base: Vec<_> = base.components().collect();
    let common = path.iter().zip(base.iter()).take_while(|(a, b)| a == b).count();
    if common == 0 { return None; }
    let mut out = PathBuf::new();
    for _ in common..base.len() { out.push(".."); }
    for c in &path[common..] { out.push(c.as_os_str()); }
    Some(out)
}

pub async fn transcribe(layout: &Layout, msg: &Value) -> R<Value> {
    let source = existing_file(msg.get("input_path").and_then(Value::as_str))?;
    let engine = msg.get("engine").and_then(Value::as_str).unwrap_or("whispercpp");
    let language = msg.get("language").and_then(Value::as_str).filter(|l| !l.is_empty()).unwrap_or("auto").to_string();
    let work = layout.outputs.join("stt");
    let pick = |key: &str| msg.get(key).and_then(Value::as_str).filter(|v| !v.trim().is_empty()).map(PathBuf::from);
    let (executable, srt) = match engine {
        "whispercpp" => {
            let executable = pick("executable").unwrap_or_else(|| layout.stt.join("bin").join("Release").join(exe("whisper-cli")));
            let model = pick("model").map(|m| if m.is_absolute() || m.exists() { m } else { layout.stt.join("models").join(m) }).unwrap_or_else(|| layout.stt.join("models").join("ggml-small.bin"));
            if !executable.exists() { return err("Whisper.cpp no está instalado. Instala el componente «Transcripción local» en Configuración → Componentes."); }
            if !model.exists() { return err("No se encontró el modelo de Whisper.cpp. Selecciona un archivo GGML/GGUF local."); }
            let wav = to_wav16(layout, &source, &work).await?;
            let prefix = work.join(format!("whispercpp_{}", now_ms()));
            let base = executable.parent().unwrap().to_path_buf();
            let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
            let mut args = vec!["-m".into(), rel(&model, &base), "-f".into(), rel(&wav, &base), "-l".into(), language.clone(), "-t".into(), threads.to_string(), "-ng".into(), "-osrt".into(), "-of".into(), rel(&prefix, &base), "-pp".into(), "-ml".into(), "80".into(), "-sow".into()];
            // Una frase inicial bien puntuada anima al modelo a poner comas, puntos e interrogaciones.
            if language == "es" { args.extend(["--prompt".into(), "Hola, ¿qué tal? Bien, gracias.".into()]); }
            if msg.get("translate").and_then(Value::as_bool) == Some(true) { args.push("-tr".into()); }
            let out = run(&executable, &args, Some(&base), &[], 1800).await;
            let _ = std::fs::remove_file(&wav);
            let out = out?;
            if out.status != 0 { return err(tail(&out.stderr, 4000)); }
            (executable, prefix.with_extension("srt"))
        }
        "fasterwhisper" => {
            let root = layout.stt.join("faster");
            let executable = root.join("bin").join(exe("lqtac-faster-whisper"));
            let model_name = msg.get("model").and_then(Value::as_str).filter(|m| !m.is_empty()).unwrap_or("small");
            let model = if Path::new(model_name).exists() { PathBuf::from(model_name) } else { root.join("models").join(model_name) };
            if !executable.exists() || !model.exists() { return err("faster-whisper no está preparado. Instala el componente «Transcripción local»."); }
            let wav = to_wav16(layout, &source, &work).await?;
            let srt = work.join(format!("faster_{}.srt", now_ms()));
            let base = executable.parent().unwrap().to_path_buf();
            let args = vec!["--model".into(), rel(&model, &base), "--input".into(), rel(&wav, &base), "--output".into(), rel(&srt, &base), "--language".into(), language, "--threads".into(), "8".into()];
            let out = run(&executable, &args, Some(&base), &[], 1800).await;
            let _ = std::fs::remove_file(&wav);
            let out = out?;
            if out.status != 0 { return err(tail(&out.stderr, 4000)); }
            (executable, srt)
        }
        _ => return err("Motor STT no válido."),
    };
    let _ = executable;
    let raw = std::fs::read_to_string(&srt).map_err(|_| "El motor terminó sin generar la transcripción.".to_string())?;
    let segs = sentences(segments(&raw));
    let text = segs.iter().filter_map(|s| s["text"].as_str()).collect::<Vec<_>>().join("\n");
    Ok(json!({ "engine": engine, "text": text, "segments": segs, "text_path": path_str(&srt) }))
}

fn xml(text: &str) -> String { text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }

/// Guarda la transcripción como TXT o como un DOCX mínimo con fuentes, tamaños y estilos de cada tramo.
pub fn export(msg: &Value) -> R<Value> {
    let target = PathBuf::from(msg.get("output_path").and_then(Value::as_str).ok_or("Falta el destino.")?);
    if msg.get("format").and_then(Value::as_str) != Some("docx") {
        std::fs::write(&target, msg.get("text").and_then(Value::as_str).unwrap_or("")).map_err(|e| e.to_string())?;
        return Ok(json!({ "path": path_str(&target) }));
    }
    let mut body = String::new();
    for paragraph in msg.get("paragraphs").and_then(Value::as_array).cloned().unwrap_or_default() {
        body.push_str("<w:p>");
        for run in paragraph.as_array().cloned().unwrap_or_default() {
            let font = xml(run.get("font").and_then(Value::as_str).unwrap_or("Segoe UI"));
            let size = (run.get("size").and_then(Value::as_f64).unwrap_or(14.0) * 2.0).clamp(12.0, 192.0) as i64;
            let mut props = format!("<w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\"/><w:sz w:val=\"{size}\"/>");
            for (key, tag) in [("bold", "b"), ("italic", "i"), ("strike", "strike")] {
                if run.get(key).and_then(Value::as_bool) == Some(true) { props.push_str(&format!("<w:{tag}/>")); }
            }
            if run.get("underline").and_then(Value::as_bool) == Some(true) { props.push_str("<w:u w:val=\"single\"/>"); }
            body.push_str(&format!("<w:r><w:rPr>{props}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>", xml(run.get("text").and_then(Value::as_str).unwrap_or(""))));
        }
        body.push_str("</w:p>");
    }
    let file = std::fs::File::create(&target).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let parts = [
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>".to_string()),
        ("_rels/.rels", "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>".to_string()),
        ("word/document.xml", format!("<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}<w:sectPr/></w:body></w:document>")),
    ];
    for (name, content) in parts {
        zip.start_file(name, options).map_err(|e| e.to_string())?;
        zip.write_all(content.as_bytes()).map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(json!({ "path": path_str(&target) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lee_srt() {
        let s = segments("1\n00:00:00,000 --> 00:00:02,000\nHola\n\n2\r\n00:00:02,000 --> 00:00:04,000\r\nqué tal\r\nestás\r\n");
        assert_eq!(s.len(), 2);
        assert_eq!(s[0]["time"], "00:00:00");
        assert_eq!(s[1]["text"], "qué tal estás");
    }
    #[test]
    fn une_frases() {
        let segs = segments("1\n00:00:00,000 --> 00:00:02,000\nHola, esto es una\n\n2\n00:00:02,000 --> 00:00:04,000\nprueba.\n\n3\n00:00:04,000 --> 00:00:05,000\n¿Bien?\n");
        let out = sentences(segs);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], json!({ "time": "00:00:00", "text": "Hola, esto es una prueba." }));
        assert_eq!(out[1]["time"], "00:00:04");
    }
    #[test]
    fn docx_valido() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("t.docx");
        export(&json!({ "format": "docx", "output_path": target.to_string_lossy(), "paragraphs": [[{ "text": "Hola <b>", "bold": true }]] })).unwrap();
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&target).unwrap()).unwrap();
        let mut doc = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut doc).unwrap();
        assert!(doc.contains("Hola &lt;b&gt;") && doc.contains("<w:b/>"));
    }
}
