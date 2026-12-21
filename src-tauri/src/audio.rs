//! Audio con FFmpeg: análisis de onda, recortes y efectos, fusión, división, conversión, IDTAG y exportación.
//! Equivale a lo que hacía backend/voice_bridge.py, sin Python.
use crate::paths::Layout;
use crate::util::{err, existing_file, file_size, output_file, run, tail, R};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub fn ffmpeg(layout: &Layout) -> R<PathBuf> {
    layout.ffmpeg().ok_or_else(|| "No se encuentra FFmpeg. Reinstala VS Voxi o indica su ruta en VSVOXI_FFMPEG.".to_string())
}

pub async fn ffmpeg_run(layout: &Layout, args: Vec<String>, timeout: u64, what: &str) -> R<Vec<u8>> {
    let exe = ffmpeg(layout)?;
    let mut full = vec!["-hide_banner".to_string(), "-loglevel".into(), "error".into()];
    full.extend(args);
    let out = run(&exe, &full, None, &[], timeout).await?;
    if out.status != 0 {
        let detail = tail(&out.stderr, 2000);
        return err(if detail.is_empty() { format!("No se pudo {what}.") } else { detail });
    }
    Ok(out.stdout)
}

fn s(v: &Value, key: &str) -> Option<String> {
    match v.get(key) {
        Some(Value::String(t)) => Some(t.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}
fn f(v: &Value, key: &str) -> Option<f64> {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(t)) => t.trim().trim_end_matches('%').trim_end_matches("Hz").replace('+', "").parse().ok(),
        _ => None,
    }
}
pub fn parse_percent(v: &Value, key: &str) -> f64 {
    f(v, key).unwrap_or(0.0).clamp(-90.0, 200.0)
}
pub fn path_str(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

// ---------- análisis ----------
pub async fn analyze(layout: &Layout, msg: &Value) -> R<Value> {
    let source = existing_file(s(msg, "input_path").or_else(|| s(msg, "path")).as_deref())?;
    let rate = 8000u32;
    let raw = ffmpeg_run(layout, vec!["-t".into(), "900".into(), "-i".into(), path_str(&source), "-ac".into(), "1".into(), "-ar".into(), rate.to_string(), "-f".into(), "s16le".into(), "pipe:1".into()], 120, "leer el audio").await?;
    let samples: Vec<i16> = raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    let duration = samples.len() as f64 / rate as f64;
    let mut peaks = Vec::new();
    if !samples.is_empty() && msg.get("peaks").and_then(Value::as_bool) != Some(false) {
        let buckets = (samples.len() / 80).clamp(80, 1400);
        let size = samples.len().div_ceil(buckets).max(1);
        for chunk in samples.chunks(size) {
            let peak = chunk.iter().map(|v| (*v as i32).abs()).max().unwrap_or(0) as f64 / 32768.0;
            peaks.push((peak * 10000.0).round() / 10000.0);
        }
    }
    Ok(json!({ "path": path_str(&source), "duration": (duration * 1000.0).round() / 1000.0, "sample_rate": rate, "peaks": peaks }))
}

pub async fn duration(layout: &Layout, path: &Path) -> f64 {
    analyze(layout, &json!({ "input_path": path_str(path), "peaks": false })).await.ok().and_then(|v| v["duration"].as_f64()).unwrap_or(0.0)
}

// ---------- efectos ----------
pub fn effect_filters(msg: &Value) -> Vec<String> {
    let mut filters = Vec::new();
    let volume = parse_percent(msg, "volume");
    if volume.abs() > 0.01 {
        filters.push(format!("volume={:.3}", (1.0 + volume / 100.0).max(0.0)));
    }
    let effect = s(msg, "effect").unwrap_or_else(|| "none".into()).to_lowercase();
    let empty = json!({});
    let config = msg.get("fx").filter(|v| v.is_object()).unwrap_or(&empty);
    let intensity = (f(config, "intensity").unwrap_or(100.0) / 100.0).clamp(0.0, 1.5);
    let on = |key: &str| config.get(key).and_then(Value::as_bool).unwrap_or(false);
    let radio = on("radio_enabled") || effect == "radio";
    let echo = on("echo_enabled") || effect == "echo";
    let robot = on("robot_enabled") || effect == "robot";
    let crusher = on("crusher_enabled") || effect == "bitcrusher";
    if radio {
        let low = f(config, "radio_low").unwrap_or(280.0).clamp(120.0, 700.0) as i64;
        let high = (f(config, "radio_high").unwrap_or(3600.0).min(8000.0) as i64).max(low + 500);
        let ratio = (1.0 + 2.0 * intensity.max(0.1)).clamp(1.0, 12.0);
        filters.push(format!("highpass=f={low}"));
        filters.push(format!("lowpass=f={high}"));
        filters.push(format!("acompressor=threshold=-18dB:ratio={ratio:.2}:attack=20:release=120"));
    }
    if echo {
        let delay = f(config, "echo_delay").unwrap_or(650.0).clamp(20.0, 1600.0) as i64;
        let decay = (0.28 * intensity.max(0.1)).clamp(0.05, 0.9);
        filters.push(format!("aecho=0.8:0.88:{delay}:{decay:.3}"));
    }
    if robot {
        let bits = f(config, "bits").unwrap_or(8.0).clamp(4.0, 16.0) as i64;
        filters.push(format!("acrusher=bits={bits}:mix={:.3}", (0.7 * intensity.max(0.1)).clamp(0.15, 1.0)));
        filters.push("aecho=0.8:0.7:45:0.35".into());
    }
    if crusher {
        let bits = f(config, "bits").unwrap_or(6.0).clamp(4.0, 16.0) as i64;
        filters.push(format!("acrusher=bits={bits}:mix={:.3}", intensity.clamp(0.15, 1.0)));
    }
    let metal = f(config, "metal").unwrap_or(if effect == "warm" { 3.0 } else { 0.0 });
    if metal.abs() >= 0.1 {
        filters.push(format!("equalizer=f=4200:t=q:w=1:g={:.1}", metal.clamp(-12.0, 12.0)));
    }
    if effect == "warm" {
        filters.push("equalizer=f=160:t=q:w=1:g=2".into());
        filters.push("equalizer=f=5000:t=q:w=1:g=-1".into());
    }
    if on("eq_enabled") {
        let bands = config.get("eq_bands").cloned().unwrap_or(json!({}));
        for (freq, legacy) in [(60, "eq_low"), (170, "eq_low"), (310, "eq_low"), (600, "eq_mid"), (1000, "eq_mid"), (3000, "eq_mid"), (6000, "eq_high"), (12000, "eq_high")] {
            let gain = f(&bands, &format!("eq_{freq}")).or_else(|| f(config, legacy)).unwrap_or(0.0).clamp(-12.0, 12.0);
            if gain.abs() >= 0.1 {
                filters.push(format!("equalizer=f={freq}:t=q:w=1:g={gain:.1}"));
            }
        }
    }
    filters
}

pub fn clean_cuts(value: Option<&Value>, duration: f64) -> Vec<(f64, f64)> {
    let mut cuts: Vec<(f64, f64)> = value.and_then(Value::as_array).map(|list| {
        list.iter().filter_map(|item| {
            let a = item.get(0)?.as_f64()?.max(0.0);
            let b = item.get(1)?.as_f64()?.min(duration);
            let (start, end) = if a <= b { (a, b) } else { (b, a) };
            (end - start >= 0.02).then_some((start, end))
        }).collect()
    }).unwrap_or_default();
    cuts.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (start, end) in cuts {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

fn codec_for(profile: Option<&str>, wav: bool) -> R<Vec<&'static str>> {
    Ok(match profile {
        None if wav => vec!["-codec:a", "pcm_s16le", "-f", "wav"],
        None => vec!["-codec:a", "libmp3lame", "-q:a", "2", "-f", "mp3"],
        Some("mp3") => vec!["-codec:a", "libmp3lame", "-ar", "44100", "-ac", "2", "-b:a", "128k", "-id3v2_version", "3", "-f", "mp3"],
        Some("wav") => vec!["-codec:a", "pcm_s16le", "-ar", "44100", "-ac", "2", "-f", "wav"],
        Some(_) => return err("Formato de exportación no válido."),
    })
}

pub async fn render(layout: &Layout, msg: &Value) -> R<Value> {
    let source = existing_file(s(msg, "input_path").as_deref())?;
    let dur = match f(msg, "duration") { Some(d) if d > 0.0 => d, _ => duration(layout, &source).await };
    let cuts = clean_cuts(msg.get("cuts"), dur);
    let filters = effect_filters(msg);
    let mut parts = Vec::new();
    let mut chain = "[0:a]".to_string();
    if !cuts.is_empty() {
        let mut keep = Vec::new();
        let mut cursor = 0.0;
        for (start, end) in &cuts {
            if start - cursor >= 0.02 { keep.push((cursor, *start)); }
            cursor = f64::max(cursor, *end);
        }
        if dur - cursor >= 0.02 { keep.push((cursor, dur)); }
        if !keep.is_empty() {
            let labels: Vec<String> = keep.iter().enumerate().map(|(i, (a, b))| {
                parts.push(format!("[0:a]atrim=start={a:.3}:end={b:.3},asetpts=PTS-STARTPTS[cut{i}]"));
                format!("[cut{i}]")
            }).collect();
            if labels.len() == 1 { chain = labels[0].clone(); } else { parts.push(format!("{}concat=n={}:v=0:a=1[joined]", labels.join(""), labels.len())); chain = "[joined]".into(); }
        }
    }
    parts.push(if filters.is_empty() { format!("{chain}anull[outa]") } else { format!("{chain}{}[outa]", filters.join(",")) });
    let output = match s(msg, "output_path") { Some(p) => PathBuf::from(p), None => output_file(&layout.outputs, &s(msg, "name").unwrap_or_else(|| "edited_audio".into()), ".mp3") };
    if output == source { return err("Elige un archivo de destino distinto del audio de origen."); }
    let profile = s(msg, "profile");
    let codec = codec_for(profile.as_deref(), s(msg, "output_format").as_deref() == Some("wav"))?;
    let mut args = vec!["-y".to_string(), "-i".into(), path_str(&source), "-filter_complex".into(), parts.join(";"), "-map".into(), "[outa]".into(), "-vn".into()];
    args.extend(codec.iter().map(|c| c.to_string()));
    args.push(path_str(&output));
    ffmpeg_run(layout, args, 300, "aplicar la edición").await?;
    Ok(json!({ "path": path_str(&output), "bytes": file_size(&output), "duration": dur, "cuts": cuts.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>(), "effect": s(msg, "effect").unwrap_or_else(|| "none".into()) }))
}

pub async fn merge(layout: &Layout, msg: &Value) -> R<Value> {
    let sources: Vec<PathBuf> = msg.get("input_paths").and_then(Value::as_array).map(|l| l.iter().filter_map(|v| existing_file(v.as_str()).ok()).collect()).unwrap_or_default();
    if sources.len() < 2 { return err("Selecciona al menos dos audios para fusionar."); }
    let mix = s(msg, "mode").as_deref() == Some("mix");
    let output = output_file(&layout.outputs, &s(msg, "name").unwrap_or_else(|| "audio_fusionado".into()), ".mp3");
    let mut args = vec!["-y".to_string()];
    for src in &sources { args.push("-i".into()); args.push(path_str(src)); }
    let labels: String = (0..sources.len()).map(|i| format!("[{i}:a]")).collect();
    let graph = if mix { format!("{labels}amix=inputs={}:duration=longest:normalize=0[outa]", sources.len()) } else { format!("{labels}concat=n={}:v=0:a=1[outa]", sources.len()) };
    args.extend(["-filter_complex".into(), graph, "-map".into(), "[outa]".into(), "-codec:a".into(), "libmp3lame".into(), "-q:a".into(), "2".into(), path_str(&output)]);
    ffmpeg_run(layout, args, 300, "fusionar el audio").await?;
    Ok(json!({ "path": path_str(&output), "bytes": file_size(&output) }))
}

pub async fn split(layout: &Layout, msg: &Value) -> R<Value> {
    let source = existing_file(s(msg, "input_path").as_deref())?;
    let dur = match f(msg, "duration") { Some(d) if d > 0.0 => d, _ => duration(layout, &source).await };
    let mut points: Vec<f64> = msg.get("split_points").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_f64).filter(|p| *p > 0.0 && *p < dur).map(|p| p.clamp(0.01, dur - 0.01)).collect()).unwrap_or_default();
    points.sort_by(|a, b| a.partial_cmp(b).unwrap());
    points.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    if points.is_empty() { return err("Coloca el cursor en la onda y pulsa S para crear una división."); }
    let stem = s(msg, "name").unwrap_or_else(|| source.file_stem().unwrap_or_default().to_string_lossy().to_string());
    let mut bounds = vec![0.0];
    bounds.extend(points.iter().copied());
    bounds.push(dur);
    let mut files = Vec::new();
    for (i, w) in bounds.windows(2).enumerate() {
        let output = output_file(&layout.outputs, &format!("{stem}_parte_{:02}", i + 1), ".mp3");
        ffmpeg_run(layout, vec!["-y".into(), "-ss".into(), format!("{:.3}", w[0]), "-to".into(), format!("{:.3}", w[1]), "-i".into(), path_str(&source), "-codec:a".into(), "libmp3lame".into(), "-q:a".into(), "2".into(), path_str(&output)], 180, "dividir el audio").await?;
        files.push(json!({ "path": path_str(&output), "bytes": file_size(&output), "start": w[0], "end": w[1] }));
    }
    Ok(json!({ "files": files, "points": points }))
}

// ---------- conversión ----------
pub fn profile(name: &str) -> Option<(&'static str, Vec<&'static str>)> {
    Some(match name {
        "mp3" => (".mp3", vec!["-acodec", "libmp3lame", "-ar", "44100", "-ac", "2", "-b:a", "128k", "-id3v2_version", "3"]),
        "wav" => (".wav", vec!["-acodec", "pcm_s16le", "-ar", "44100", "-ac", "2"]),
        "mp3_original" => (".mp3", vec!["-acodec", "libmp3lame", "-q:a", "2"]),
        "mp3_mono_96" => (".mp3", vec!["-acodec", "libmp3lame", "-ar", "24000", "-ac", "1", "-b:a", "96k", "-id3v2_version", "3"]),
        "mp3_48k" => (".mp3", vec!["-acodec", "libmp3lame", "-ar", "48000", "-ac", "1", "-b:a", "192k", "-id3v2_version", "3"]),
        "mp3_8k" => (".mp3", vec!["-acodec", "libmp3lame", "-ar", "8000", "-ac", "1", "-b:a", "24k"]),
        "wav_8k" => (".wav", vec!["-acodec", "pcm_s16le", "-ar", "8000", "-ac", "1"]),
        "wav_16k" => (".wav", vec!["-acodec", "pcm_s16le", "-ar", "16000", "-ac", "1"]),
        "wav_24k" => (".wav", vec!["-acodec", "pcm_s16le", "-ar", "24000", "-ac", "1"]),
        "ulaw_8k" => (".ulaw", vec!["-f", "mulaw", "-acodec", "pcm_mulaw", "-ar", "8000", "-ac", "1"]),
        "alaw_8k" => (".alaw", vec!["-f", "alaw", "-acodec", "pcm_alaw", "-ar", "8000", "-ac", "1"]),
        "sln_8k" => (".sln", vec!["-f", "s16le", "-acodec", "pcm_s16le", "-ar", "8000", "-ac", "1"]),
        "sln16" => (".sln16", vec!["-f", "s16le", "-acodec", "pcm_s16le", "-ar", "16000", "-ac", "1"]),
        _ => return None,
    })
}
pub const PROFILES: [&str; 13] = ["mp3", "wav", "mp3_original", "mp3_mono_96", "mp3_48k", "mp3_8k", "wav_8k", "wav_16k", "wav_24k", "ulaw_8k", "alaw_8k", "sln_8k", "sln16"];
pub fn pack(name: &str) -> Option<Vec<&'static str>> {
    match name {
        "universal_pack" => Some(vec!["mp3", "wav"]),
        "asterisk_pack" => Some(vec!["wav_8k", "ulaw_8k", "alaw_8k", "sln_8k", "sln16"]),
        _ => None,
    }
}
pub fn extension_for(profile_name: &str) -> &'static str {
    if let Some(list) = pack(profile_name) { return profile(list[0]).unwrap().0; }
    profile(profile_name).map(|p| p.0).unwrap_or(".mp3")
}

pub async fn convert(layout: &Layout, msg: &Value) -> R<Value> {
    let source = existing_file(s(msg, "input_path").as_deref())?;
    let requested = s(msg, "profile").unwrap_or_else(|| "mp3".into());
    let list: Vec<String> = match pack(&requested) { Some(p) => p.iter().map(|x| x.to_string()).collect(), None if profile(&requested).is_some() => vec![requested.clone()], None => return err("Perfil de salida desconocido.") };
    let base = match s(msg, "output_path") {
        Some(p) => PathBuf::from(p),
        None => output_file(&layout.outputs, &s(msg, "name").unwrap_or_else(|| format!("{}_convertido", source.file_stem().unwrap_or_default().to_string_lossy())), profile(&list[0]).unwrap().0),
    };
    let mut files = Vec::new();
    for item in &list {
        let (ext, options) = profile(item).unwrap();
        let target = base.with_extension(ext.trim_start_matches('.'));
        if target == source { return err("El destino debe ser distinto del archivo original."); }
        if item == "mp3_original" && source.extension().map(|e| e.eq_ignore_ascii_case("mp3")).unwrap_or(false) {
            std::fs::copy(&source, &target).map_err(|e| e.to_string())?;
        } else {
            let mut args = vec!["-y".to_string(), "-i".into(), path_str(&source), "-vn".into()];
            args.extend(options.iter().map(|o| o.to_string()));
            args.push(path_str(&target));
            ffmpeg_run(layout, args, 300, "convertir el audio").await?;
        }
        files.push(json!({ "path": path_str(&target), "bytes": file_size(&target) }));
    }
    let mut result = files[0].clone();
    result["files"] = json!(files);
    result["profile"] = json!(requested);
    Ok(result)
}

pub async fn idtag(layout: &Layout, msg: &Value) -> R<Value> {
    let source = existing_file(s(msg, "input_path").as_deref())?;
    let ext = source.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_else(|| ".mp3".into());
    let output = output_file(&layout.outputs, &s(msg, "name").unwrap_or_else(|| format!("{}_idtag", source.file_stem().unwrap_or_default().to_string_lossy())), &ext);
    let cover = if ext == ".mp3" { s(msg, "cover_path").filter(|c| !c.is_empty()).map(|c| existing_file(Some(&c))).transpose()? } else { None };
    let mut args = vec!["-y".to_string(), "-i".into(), path_str(&source)];
    if let Some(c) = &cover {
        args.extend(["-i".into(), path_str(c), "-map".into(), "0:a".into(), "-map".into(), "1:v".into(), "-c:v".into(), "mjpeg".into(), "-disposition:v".into(), "attached_pic".into()]);
    }
    let tags = msg.get("tags").and_then(Value::as_object).cloned().unwrap_or_default();
    for (key, value) in &tags {
        let text = match value { Value::String(t) => t.trim().to_string(), Value::Null => String::new(), other => other.to_string() };
        if !text.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            args.extend(["-metadata".into(), format!("{key}={text}")]);
        }
    }
    args.extend(["-codec:a".into(), "copy".into()]);
    if ext == ".mp3" { args.extend(["-id3v2_version".into(), "3".into()]); }
    args.push(path_str(&output));
    ffmpeg_run(layout, args, 180, "guardar los IDTAG").await?;
    Ok(json!({ "path": path_str(&output), "bytes": file_size(&output), "tags": tags, "cover": cover.map(|c| path_str(&c)) }))
}

/// Exportar = renderizar ediciones a WAV temporal y convertir al perfil pedido.
pub async fn export(layout: &Layout, msg: &Value) -> R<Value> {
    let work = std::env::temp_dir().join(format!("vsvoxi-render-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let intermediate = work.join("render.wav");
    let mut render_msg = msg.clone();
    render_msg["profile"] = Value::Null;
    render_msg["output_format"] = json!("wav");
    render_msg["output_path"] = json!(path_str(&intermediate));
    let result = async {
        render(layout, &render_msg).await?;
        let mut convert_msg = msg.clone();
        convert_msg["input_path"] = json!(path_str(&intermediate));
        convert(layout, &convert_msg).await
    }.await;
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// Velocidad, tono y volumen para motores que no los aplican (sustituye a SoX).
pub async fn adjust(layout: &Layout, path: PathBuf, msg: &Value, name: &str) -> R<PathBuf> {
    let rate = parse_percent(msg, "rate");
    let pitch_hz = f(msg, "pitch").unwrap_or(0.0);
    let volume = parse_percent(msg, "volume");
    if rate.abs() < 0.01 && pitch_hz.abs() < 0.01 && volume.abs() < 0.01 {
        return Ok(path);
    }
    // Misma escala que la versión con SoX: 1 Hz de la interfaz = 10 cents.
    let factor = 2f64.powf(pitch_hz * 10.0 / 1200.0);
    let mut tempo = ((100.0 + rate) / 100.0).max(0.5) / factor;
    let mut chain = vec!["aresample=24000".to_string()];
    if pitch_hz.abs() >= 0.01 {
        chain.push(format!("asetrate={:.0}", 24000.0 * factor));
        chain.push("aresample=24000".into());
    }
    while tempo > 2.0 { chain.push("atempo=2.0".into()); tempo /= 2.0; }
    while tempo < 0.5 { chain.push("atempo=0.5".into()); tempo /= 0.5; }
    if (tempo - 1.0).abs() > 0.001 { chain.push(format!("atempo={tempo:.4}")); }
    if volume.abs() >= 0.01 { chain.push(format!("volume={:.3}", ((100.0 + volume) / 100.0).max(0.0))); }
    let output = output_file(&layout.outputs, name, ".wav");
    ffmpeg_run(layout, vec!["-y".into(), "-i".into(), path_str(&path), "-af".into(), chain.join(","), "-c:a".into(), "pcm_s16le".into(), path_str(&output)], 300, "aplicar velocidad, tono y volumen").await?;
    let _ = std::fs::remove_file(&path);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recortes_se_ordenan_y_unen() {
        let cuts = clean_cuts(Some(&json!([[3, 2], [1, 1.5], [1.4, 2.1], [9, 20]])), 10.0);
        assert_eq!(cuts, vec![(1.0, 3.0), (9.0, 10.0)]);
    }
    #[test]
    fn efectos_equivalentes() {
        let f = effect_filters(&json!({ "volume": 20, "effect": "radio", "fx": { "intensity": 100, "eq_enabled": true, "eq_bands": { "eq_1000": 3 } } }));
        assert_eq!(f[0], "volume=1.200");
        assert!(f.contains(&"highpass=f=280".to_string()));
        assert!(f.iter().any(|x| x == "equalizer=f=1000:t=q:w=1:g=3.0"));
    }
    #[test]
    fn perfiles() {
        assert_eq!(extension_for("asterisk_pack"), ".wav");
        assert_eq!(extension_for("ulaw_8k"), ".ulaw");
        assert!(profile("nada").is_none());
    }
}
