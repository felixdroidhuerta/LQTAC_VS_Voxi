//! Adapta a Qwen3 un perfil de clonación con una muestra larga: busca el tramo más limpio de hasta 12 segundos, lo
//! guarda en WAV a 24 kHz, lo transcribe y crea con él un perfil nuevo («Marta» → «Marta Qwen»). El original no cambia.
use crate::audio::{self, ffmpeg_run, path_str};
use crate::engine::Engine;
use crate::paths::Layout;
use crate::util::{err, output_file, R};
use crate::{stt, tts};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const RATE: usize = 16000;
const FRAME: usize = 320; // 20 ms
const MAX_SECONDS: f64 = 12.0;
const MIN_SECONDS: f64 = 3.0;
/// Por debajo de esto Qwen3 clona peor: solo se usa si no hay un tramo más largo.
const GOOD_SECONDS: f64 = 6.0;

/// Mejor tramo (inicio y fin en segundos): empieza y acaba en una pausa, con la voz muy por encima del ruido, sin
/// saturación y con pocos silencios.
pub fn best_part(samples: &[i16]) -> (f64, f64) {
    let total = samples.len() as f64 / RATE as f64;
    let seconds = |frame: usize| (frame * FRAME) as f64 / RATE as f64;
    let level: Vec<f64> = samples.chunks(FRAME).map(|c| 10.0 * (c.iter().map(|v| (*v as f64 / 32768.0).powi(2)).sum::<f64>() / c.len() as f64 + 1e-9).log10()).collect();
    let clipped: Vec<f64> = samples.chunks(FRAME).map(|c| c.iter().filter(|v| v.unsigned_abs() >= 32700).count() as f64 / c.len() as f64).collect();
    if total <= MAX_SECONDS || level.is_empty() { return (0.0, total); }
    // Voz y fondo se miden alrededor de cada momento (±1,5 s): el ruido puede cambiar a lo largo de la grabación.
    let around: Vec<(f64, f64)> = (0..level.len()).step_by(10).map(|i| {
        let mut near = level[i.saturating_sub(75)..(i + 75).min(level.len())].to_vec();
        near.sort_by(f64::total_cmp);
        (near[near.len() / 10], near[near.len() * 9 / 10])
    }).collect();
    let speaks: Vec<bool> = level.iter().enumerate().map(|(i, l)| { let (quiet, loud) = around[i / 10]; *l >= quiet + 0.35 * (loud - quiet) }).collect();
    // Pausas de al menos 200 ms.
    let mut pauses: Vec<(usize, usize)> = Vec::new();
    let mut from = None;
    for (i, quiet) in speaks.iter().map(|s| !s).chain([false]).enumerate() {
        match (quiet, from) { (true, None) => from = Some(i), (false, Some(start)) => { if i - start >= 10 { pauses.push((start, i)); } from = None; } _ => {} }
    }
    let score = |start: usize, end: usize| -> f64 {
        let count = (end - start) as f64;
        let voiced = speaks[start..end].iter().filter(|s| **s).count() as f64 / count;
        let clean = (start..end).map(|i| { let (quiet, loud) = around[i / 10]; (loud - quiet).min(50.0) }).sum::<f64>() / count;
        let bad = clipped[start..end].iter().sum::<f64>() / count;
        clean / 20.0 + voiced + 0.5 * (seconds(end - start) / 10.0).min(1.0) - 40.0 * bad
    };
    // Se deja un poco de silencio a cada lado para no comerse el principio ni el final de las palabras.
    let starts: Vec<usize> = [0].into_iter().chain(pauses.iter().map(|(_, e)| e.saturating_sub(5))).collect();
    let ends: Vec<usize> = pauses.iter().map(|(s, _)| s + 7).chain([level.len()]).collect();
    for least in [GOOD_SECONDS, MIN_SECONDS] {
        let best = starts.iter().flat_map(|s| ends.iter().map(move |e| (*s, *e))).filter(|(s, e)| e > s && (least..=MAX_SECONDS).contains(&seconds(e - s))).max_by(|a, b| score(a.0, a.1).total_cmp(&score(b.0, b.1)));
        if let Some((s, e)) = best { return (seconds(s), seconds(e).min(total)); }
    }
    // Voz sin pausas o ruido constante: el mejor tramo de 12 segundos.
    let size = (MAX_SECONDS * RATE as f64) as usize / FRAME;
    let start = (0..=level.len().saturating_sub(size)).step_by(25).max_by(|a, b| score(*a, a + size).total_cmp(&score(*b, b + size))).unwrap_or(0);
    (seconds(start), (seconds(start) + MAX_SECONDS).min(total))
}

async fn read_samples(layout: &Layout, source: &Path) -> R<Vec<i16>> {
    let raw = ffmpeg_run(layout, vec!["-t".into(), "1800".into(), "-i".into(), path_str(source), "-ac".into(), "1".into(), "-ar".into(), RATE.to_string(), "-f".into(), "s16le".into(), "pipe:1".into()], 120, "leer la muestra").await?;
    Ok(raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect())
}

pub fn new_name(name: &str) -> String { format!("{} Qwen", name.trim()) }

pub async fn create(engine: &Engine, args: &Value) -> R<Value> {
    let layout = &engine.layout;
    let name = args["profile"].as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("Falta el nombre del perfil.")?;
    let profiles = tts::list_profiles(layout);
    let profile = profiles.iter().find(|p| p["name"] == name).ok_or_else(|| format!("No existe el perfil «{name}»."))?;
    let target = new_name(name);
    if profiles.iter().any(|p| p["name"] == target.as_str()) { return err(format!("Ya tienes el perfil «{target}». Úsalo directamente.")); }
    let source = PathBuf::from(profile["sample"].as_str().unwrap_or(""));
    if !source.is_file() { return err(format!("No se encuentra el WAV del perfil «{name}».")); }
    let total = seconds_of(&read_samples(layout, &source).await?);
    if (MIN_SECONDS..=MAX_SECONDS + 0.5).contains(&total) { return err(format!("El perfil «{name}» ya sirve para Qwen3: su muestra dura {total:.1} segundos.")); }
    let mut result = from_sample(layout, &source, &target, profile["language"].as_str().unwrap_or("es")).await?;
    result["original"] = json!(name);
    Ok(result)
}

/// Perfil nuevo a partir de cualquier audio.
pub async fn from_audio(engine: &Engine, args: &Value) -> R<Value> {
    let layout = &engine.layout;
    let source = crate::util::existing_file(args["input_path"].as_str())?;
    let name = args["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("Falta el nombre del perfil.")?;
    let key = |n: &str| crate::voxi_args::plain(n);
    if tts::list_profiles(layout).iter().any(|p| key(p["name"].as_str().unwrap_or("")) == key(name)) { return crate::voxi_files::taken_message(name); }
    let mut result = from_sample(layout, &source, name, args["language"].as_str().unwrap_or("es")).await?;
    result["original"] = json!(source.file_name().unwrap_or_default().to_string_lossy());
    Ok(result)
}

fn seconds_of(samples: &[i16]) -> f64 { samples.len() as f64 / RATE as f64 }

/// Motor de transcripción instalado, o por qué no se puede crear el perfil.
pub fn whisper(layout: &Layout) -> R<&'static str> {
    let state = stt::status(layout);
    if state["whispercpp"]["ready"] == true { Ok("whispercpp") } else if state["faster_whisper"]["ready"] == true { Ok("fasterwhisper") } else { err("Para preparar un perfil hace falta la transcripción, y no está instalada; se instala en Configuración → Componentes opcionales.") }
}

async fn from_sample(layout: &Layout, source: &Path, target: &str, language: &str) -> R<Value> {
    let whisper = whisper(layout)?;
    let samples = read_samples(layout, source).await?;
    let total = seconds_of(&samples);
    if total < MIN_SECONDS { return err(format!("El audio dura {total:.1} segundos y para clonar una voz hacen falta al menos 3.")); }
    let (start, end) = best_part(&samples);
    // Queda en la carpeta de audios generados, como cualquier otra exportación.
    let cut = output_file(&layout.outputs, &crate::util::safe_name(target, "voz"), ".wav");
    ffmpeg_run(layout, vec!["-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(), "-ss".into(), format!("{start:.3}"), "-t".into(), format!("{:.3}", end - start), "-i".into(), path_str(source), "-ac".into(), "1".into(), "-ar".into(), "24000".into(), "-c:a".into(), "pcm_s16le".into(), path_str(&cut)], 120, "recortar la muestra").await?;
    let text = stt::transcribe(layout, &json!({ "input_path": path_str(&cut), "engine": whisper, "language": language })).await?["text"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() { return err("No se ha entendido ninguna palabra en la muestra; el perfil no se ha creado."); }
    let saved = tts::save_profile(layout, &json!({ "name": target, "sample_path": path_str(&cut), "reference_text": text, "language": language })).await?;
    if let Some(warning) = saved["warning"].as_str() { return err(format!("El perfil «{target}» se ha guardado, pero no sirve para Qwen3: {warning}")); }
    Ok(json!({ "name": target, "path": path_str(&cut), "start": (start * 100.0).round() / 100.0, "total": (total * 100.0).round() / 100.0, "seconds": (audio::duration(layout, &cut).await * 100.0).round() / 100.0, "reference_text": text }))
}

/// El resultado contado a la persona, con la transcripción para que la repase.
pub fn report(result: &Value) -> String {
    format!("Listo: he creado el perfil «{}» para Qwen3 con {:.1} segundos de «{}». Repasa que la transcripción sea exacta, porque influye en la voz: «{}» Si hay que corregirla, hazlo en Clonador de voz.",
        result["name"].as_str().unwrap_or(""), result["seconds"].as_f64().unwrap_or(0.0), result["original"].as_str().unwrap_or(""), result["reference_text"].as_str().unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;
    /// `level` es el volumen de la voz y `noise`, el del fondo; hay una pausa de 0,4 s cada 2 s.
    fn voice(seconds: usize, level: f64, noise: f64) -> Vec<i16> {
        (0..seconds * RATE).map(|i| { let t = i as f64 / RATE as f64; let speaks = t % 2.0 < 1.6; let hiss = ((i * 7919 % 2003) as f64 / 1001.5 - 1.0) * noise; ((if speaks { (t * 1400.0).sin() * level } else { 0.0 } + hiss).clamp(-1.0, 1.0) * 32767.0) as i16 }).collect()
    }
    #[test]
    fn elige_el_tramo_limpio_y_corta_en_las_pausas() {
        let samples = [voice(20, 0.4, 0.1), voice(14, 0.4, 0.001), voice(20, 1.6, 0.1)].concat();
        let (start, end) = best_part(&samples);
        assert!(start >= 19.5 && end <= 34.3, "{start} {end}");
        assert!((6.0..=12.0).contains(&(end - start)), "{start} {end}");
        // Empieza justo antes de hablar y acaba justo después.
        assert!(start % 2.0 > 1.8 || start % 2.0 < 0.05, "{start}");
        assert!((1.55..1.85).contains(&(end % 2.0)), "{end}");
        assert_eq!(best_part(&samples[..8 * RATE]), (0.0, 8.0));
        let steady: Vec<i16> = (0..30 * RATE).map(|i| ((i as f64 * 0.1).sin() * 9000.0) as i16).collect();
        let (start, end) = best_part(&steady);
        assert!((end - start - 12.0).abs() < 0.1);
    }
}
