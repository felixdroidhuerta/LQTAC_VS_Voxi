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
/// Lo más largo que se lee de un audio: dos horas.
const MAX_SECONDS: u32 = 7200;
pub async fn analyze(layout: &Layout, msg: &Value) -> R<Value> {
    let source = existing_file(s(msg, "input_path").or_else(|| s(msg, "path")).as_deref())?;
    let rate = 8000u32;
    let raw = ffmpeg_run(layout, vec!["-t".into(), MAX_SECONDS.to_string(), "-i".into(), path_str(&source), "-ar".into(), rate.to_string(), "-c:a".into(), "pcm_s16le".into(), "-bitexact".into(), "-f".into(), "wav".into(), "pipe:1".into()], 120, "leer el audio").await?;
    // La cabecera WAV dice cuántos canales tiene; los datos empiezan tras el bloque «data».
    let count = raw.get(22..24).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).unwrap_or(1).max(1);
    let start = raw.windows(4).take(512).position(|w| w == b"data").map(|i| i + 8).unwrap_or(raw.len()).min(raw.len());
    let frames: Vec<i16> = raw[start..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    let samples: Vec<i16> = frames.chunks_exact(count).map(|f| (f.iter().map(|v| *v as i32).sum::<i32>() / count as i32) as i16).collect();
    let duration = samples.len() as f64 / rate as f64;
    let (mut peaks, mut channels) = (Vec::new(), Vec::new());
    if !samples.is_empty() && msg.get("peaks").and_then(Value::as_bool) != Some(false) {
        let buckets = (samples.len() / 80).clamp(80, 1400);
        let size = samples.len().div_ceil(buckets).max(1);
        let peaks_of = |samples: &[i16]| -> Vec<f64> { samples.chunks(size).map(|chunk| (chunk.iter().map(|v| (*v as i32).abs()).max().unwrap_or(0) as f64 / 32768.0 * 10000.0).round() / 10000.0).collect() };
        peaks = peaks_of(&samples);
        if count == 2 {
            let side = |n: usize| peaks_of(&frames.chunks_exact(2).map(|f| f[n]).collect::<Vec<_>>());
            let (left, right) = (side(0), side(1));
            // Una voz mono guardada en dos canales iguales se sigue viendo como una sola onda.
            if left.iter().zip(&right).any(|(l, r)| (l - r).abs() > 0.01) { channels = vec![left, right]; }
        }
    }
    let mut result = json!({ "path": path_str(&source), "duration": (duration * 1000.0).round() / 1000.0, "sample_rate": rate, "peaks": peaks, "channels": channels });
    if msg["loudness"] == true { result["loudness"] = json!(loudness(layout, &source).await?); }
    if msg["silence"].is_object() { result["silences"] = json!(silent_cuts(&levels(&samples, rate), duration, &msg["silence"]).iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>()); }
    Ok(result)
}

pub async fn duration(layout: &Layout, path: &Path) -> f64 {
    analyze(layout, &json!({ "input_path": path_str(path), "peaks": false })).await.ok().and_then(|v| v["duration"].as_f64()).unwrap_or(0.0)
}

// ---------- volumen percibido y silencios ----------
/// Volumen al que se iguala si no se dice otro: el habitual de voces y podcasts.
pub const USUAL_LUFS: f64 = -16.0;
/// Un filtro para que ningún pico pase de -1,5 dB sin que cambie el resto.
const NO_CLIPPING: &str = "alimiter=limit=0.84:level=0:latency=1";

/// Volumen percibido (EBU R128, en LUFS) de lo que sale del grafo `graph`, cuya salida es `[outa]`. None si es todo silencio.
async fn measure(layout: &Layout, source: &Path, graph: &str) -> R<Option<f64>> {
    let exe = ffmpeg(layout)?;
    // Una voz en mono suena por los dos altavoces: se mide así para que quede igual que las que van en estéreo.
    let args: Vec<String> = ["-hide_banner", "-nostats", "-loglevel", "info", "-i", &path_str(source), "-filter_complex", &format!("{graph};[outa]ebur128=dualmono=1:framelog=quiet[medida]"), "-map", "[medida]", "-f", "null", "-"].iter().map(|a| a.to_string()).collect();
    let out = run(&exe, &args, None, &[], 300).await?;
    if out.status != 0 { return err(format!("No se pudo medir el volumen. {}", tail(&out.stderr, 600))); }
    let found = out.stderr.rfind("Integrated loudness").and_then(|at| out.stderr[at..].split("I:").nth(1)).and_then(|t| t.split_whitespace().next()).and_then(|t| t.parse::<f64>().ok());
    Ok(found.filter(|v| *v > -69.0))
}
pub async fn loudness(layout: &Layout, source: &Path) -> R<Option<f64>> { measure(layout, source, "[0:a:0]anull[outa]").await }
/// Filtros que llevan un audio de `now` a `target` LUFS.
fn to_loudness(now: Option<f64>, target: f64) -> Vec<String> {
    // Un silencio no se puede igualar, y subir más de 40 dB solo subiría el ruido.
    let Some(now) = now else { return Vec::new() };
    vec![format!("volume={:.2}dB", (target - now).clamp(-60.0, 40.0)), NO_CLIPPING.into()]
}
pub async fn is_mono(layout: &Layout, source: &Path) -> bool {
    ffmpeg_run(layout, ["-t", "0.1", "-i", &path_str(source), "-map", "0:a:0", "-c:a", "pcm_s16le", "-bitexact", "-f", "wav", "pipe:1"].iter().map(|a| a.to_string()).collect(), 30, "leer el audio").await.is_ok_and(|raw| raw.get(22..24) == Some(&[1, 0]))
}
/// De mono a estéreo con el mismo volumen: la conversión normal de FFmpeg baja 3 dB.
const BOTH_SIDES: &str = "pan=stereo|c0=c0|c1=c0";

const STEP: f64 = 0.02;
/// Volumen de cada 20 ms, en dB.
fn levels(samples: &[i16], rate: u32) -> Vec<f64> {
    samples.chunks((rate as f64 * STEP) as usize).map(|c| { let power = c.iter().map(|v| (*v as f64 / 32768.0).powi(2)).sum::<f64>() / c.len() as f64; (10.0 * power.max(1e-10).log10()).max(-100.0) }).collect()
}
/// Tramos que hay que quitar para que no haya silencios. `where`: all, ends, start o end; `min`: segundos a partir de los
/// que una pausa sobra; `keep`: lo que se deja de ella. El umbral depende de la grabación: con ruido de fondo, está más alto.
fn silent_cuts(levels: &[f64], duration: f64, options: &Value) -> Vec<(f64, f64)> {
    let mut sorted = levels.to_vec();
    sorted.sort_by(f64::total_cmp);
    let at = |part: f64| sorted.get(((sorted.len().max(1) - 1) as f64 * part) as usize).copied().unwrap_or(-100.0);
    let (floor, loud) = (at(0.05), at(0.95));
    if loud <= -60.0 { return Vec::new(); }
    let limit = (floor + 6.0).max(loud - 35.0).min(loud - 15.0);
    let place = s(options, "where").unwrap_or_else(|| "all".into());
    let keep = f(options, "keep").unwrap_or(0.25).clamp(0.0, 10.0);
    let min = f(options, "min").unwrap_or(0.5).max(keep).max(0.1);
    let mut cuts = Vec::new();
    let mut i = 0;
    while i < levels.len() {
        if levels[i] > limit { i += 1; continue; }
        let from = i;
        while i < levels.len() && levels[i] <= limit { i += 1; }
        let (a, b) = (from as f64 * STEP, (i as f64 * STEP).min(duration));
        // Se deja un poco antes y después de la voz, para no comerse la primera ni la última letra.
        let cut = if from == 0 { (["all", "ends", "start"].contains(&place.as_str())).then_some((0.0, b - 0.06)) }
            else if i == levels.len() { (["all", "ends", "end"].contains(&place.as_str())).then_some((a + 0.15, duration)) }
            else { (place == "all" && b - a >= min).then_some((a + keep * 0.6, b - keep * 0.4)) };
        if let Some((a, b)) = cut.filter(|(a, b)| b - a >= 0.05) { cuts.push(((a * 1000.0).round() / 1000.0, (b * 1000.0).round() / 1000.0)); }
    }
    cuts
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
        // Banda telefónica: dos filtros seguidos por lado para que el corte se note. Igual que en src/app.js.
        let low = f(config, "radio_low").unwrap_or(200.0 + 250.0 * intensity).clamp(120.0, 700.0) as i64;
        let high = (f(config, "radio_high").unwrap_or(3700.0 - 900.0 * intensity).min(8000.0) as i64).max(low + 500);
        let ratio = (1.0 + 2.0 * intensity.max(0.1)).clamp(1.0, 12.0);
        for _ in 0..2 { filters.push(format!("highpass=f={low}")); }
        for _ in 0..2 { filters.push(format!("lowpass=f={high}")); }
        filters.push(format!("equalizer=f=1700:t=q:w=1:g={:.1}", 7.0 * intensity));
        filters.push(format!("acompressor=threshold=-18dB:ratio={ratio:.2}:attack=20:release=120"));
    }
    if echo {
        let delay = f(config, "echo_delay").unwrap_or(650.0).clamp(20.0, 1600.0) as i64;
        // Dos repeticiones, con la misma fuerza que al escuchar en tiempo real.
        let decay = (intensity / 2.4).clamp(0.05, 0.65);
        filters.push(format!("aecho=0.9:0.95:{delay}|{}:{decay:.3}|{:.3}", delay * 2, decay * 0.28));
    }
    if robot {
        // Voz metálica: modulación rápida del volumen y un eco de 12 ms.
        filters.push(format!("tremolo=f=55:d={:.3}", intensity.clamp(0.1, 1.0)));
        filters.push(format!("aecho=1:0.8:12:{:.3}", (0.6 * intensity).clamp(0.05, 0.9)));
    }
    if crusher {
        // En acrusher, mix=1 es el sonido original y mix=0 solo el efecto.
        // Usa 2^bits escalones por lado; restando 1, `bits` incluye el signo, como en un audio de 8 o 16 bits.
        let bits = f(config, "bits").unwrap_or(4.0).clamp(3.0, 16.0) as i64 - 1;
        filters.push(format!("acrusher=bits={bits}:mode=lin:aa=0:mix={:.3}", 1.0 - intensity.clamp(0.0, 1.0)));
    }
    let metal = f(config, "metal").unwrap_or(0.0);
    if metal.abs() >= 0.1 {
        filters.push(format!("equalizer=f=4200:t=q:w=1:g={:.1}", metal.clamp(-12.0, 12.0)));
    }
    if effect == "warm" {
        filters.push(format!("equalizer=f=200:t=q:w=0.8:g={:.1}", 6.0 * intensity));
        filters.push(format!("equalizer=f=5000:t=q:w=0.7:g={:.1}", -7.0 * intensity));
        filters.push("volume=0.8".into());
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

/// Aparición y desaparición progresivas, en un audio que dura `length` segundos. Igual que `fadeLevel` en src/app.js.
fn fades(msg: &Value, length: f64) -> Vec<String> {
    let seconds = |key: &str| f(msg, key).unwrap_or(0.0).clamp(0.0, length);
    let (fade_in, fade_out) = (seconds("fade_in"), seconds("fade_out"));
    let mut filters = Vec::new();
    if fade_in >= 0.01 { filters.push(format!("afade=t=in:st=0:d={fade_in:.3}")); }
    if fade_out >= 0.01 { filters.push(format!("afade=t=out:st={:.3}:d={fade_out:.3}", (length - fade_out).max(0.0))); }
    filters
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

/// Formatos en los que un flujo de vídeo es una carátula y no una película.
fn may_have_cover(path: &Path) -> bool {
    path.extension().map(|e| ["mp3", "flac", "m4a"].iter().any(|x| e.eq_ignore_ascii_case(x))).unwrap_or(false)
}
/// Copia los IDTAG de la entrada `input` y, si la salida es MP3, también su carátula.
fn keep_tags(source: &Path, input: usize, mp3: bool) -> Vec<String> {
    let mut args = vec!["-map_metadata".to_string(), input.to_string()];
    if mp3 && may_have_cover(source) {
        args.extend(["-map".into(), format!("{input}:v?"), "-c:v".into(), "copy".into(), "-disposition:v".into(), "attached_pic".into(), "-id3v2_version".into(), "3".into()]);
    } else { args.push("-vn".into()); }
    args
}

pub async fn render(layout: &Layout, msg: &Value) -> R<Value> {
    let source = existing_file(s(msg, "input_path").as_deref())?;
    let dur = match f(msg, "duration") { Some(d) if d > 0.0 => d, _ => duration(layout, &source).await };
    let mut cuts = clean_cuts(msg.get("cuts"), dur);
    let mut silences = 0;
    if msg["silence"].is_object() {
        let found = analyze(layout, &json!({ "input_path": path_str(&source), "peaks": false, "silence": msg["silence"] })).await?["silences"].clone();
        silences = found.as_array().map_or(0, Vec::len);
        let all: Vec<Value> = found.as_array().into_iter().flatten().cloned().chain(cuts.iter().map(|(a, b)| json!([a, b]))).collect();
        cuts = clean_cuts(Some(&json!(all)), dur);
    }
    let length = dur - cuts.iter().map(|(a, b)| b - a).sum::<f64>();
    let mut filters = effect_filters(msg);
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
    // Primero los efectos, que cambian el volumen; después se iguala y, al final, los fundidos.
    let graph = |filters: &[String]| { let mut parts = parts.clone(); parts.push(if filters.is_empty() { format!("{chain}anull[outa]") } else { format!("{chain}{}[outa]", filters.join(",")) }); parts.join(";") };
    let mut before = None;
    if msg["level"] == true {
        // Las partes flojas suben hasta 14 veces; para que lleguen, el audio parte de un volumen normal.
        let now = measure(layout, &source, &graph(&filters)).await?;
        before = now;
        filters.extend(to_loudness(now, USUAL_LUFS));
        filters.push("dynaudnorm=f=250:g=11:m=14:p=0.6:t=0.01".into());
    }
    let like = match s(msg, "like").filter(|p| !p.is_empty()) { Some(p) => loudness(layout, &existing_file(Some(&p))?).await?, None => None };
    if let Some(target) = like.or(f(msg, "lufs").or((msg["level"] == true).then_some(USUAL_LUFS))) {
        let now = measure(layout, &source, &graph(&filters)).await?;
        before = before.or(now);
        filters.extend(to_loudness(now, target.clamp(-40.0, -5.0)));
    }
    filters.extend(fades(msg, length));
    let output = match s(msg, "output_path") { Some(p) => PathBuf::from(p), None => output_file(&layout.outputs, &s(msg, "name").unwrap_or_else(|| "edited_audio".into()), ".mp3") };
    if output == source { return err("Elige un archivo de destino distinto del audio de origen."); }
    let profile = s(msg, "profile");
    let codec = codec_for(profile.as_deref(), s(msg, "output_format").as_deref() == Some("wav"))?;
    if codec.contains(&"-ac") && is_mono(layout, &source).await { filters.push(BOTH_SIDES.into()); }
    let mut args = vec!["-y".to_string(), "-i".into(), path_str(&source), "-filter_complex".into(), graph(&filters), "-map".into(), "[outa]".into()];
    args.extend(keep_tags(&source, 0, codec.contains(&"libmp3lame")));
    args.extend(codec.iter().map(|c| c.to_string()));
    args.push(path_str(&output));
    ffmpeg_run(layout, args, 300, "aplicar la edición").await?;
    Ok(json!({ "path": path_str(&output), "bytes": file_size(&output), "duration": dur, "cuts": cuts.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>(), "silences": silences, "loudness": before, "removed": ((dur - length) * 100.0).round() / 100.0, "effect": s(msg, "effect").unwrap_or_else(|| "none".into()) }))
}

pub async fn merge(layout: &Layout, msg: &Value) -> R<Value> {
    let sources: Vec<PathBuf> = msg.get("input_paths").and_then(Value::as_array).map(|l| l.iter().filter_map(|v| existing_file(v.as_str()).ok()).collect()).unwrap_or_default();
    if sources.len() < 2 { return err("Selecciona al menos dos audios para fusionar."); }
    let mode = s(msg, "mode").unwrap_or_default();
    let mix = mode == "mix";
    let stereo = mode == "stereo";
    if stereo && sources.len() != 2 { return err("Para usar dos canales elige exactamente dos audios: el primero irá a la izquierda y el segundo a la derecha."); }
    let output = output_file(&layout.outputs, &s(msg, "name").unwrap_or_else(|| "audio_fusionado".into()), ".mp3");
    let mut args = vec!["-y".to_string()];
    for src in &sources { args.push("-i".into()); args.push(path_str(src)); }
    // Cada audio llega con su volumen igualado, si se pide, y los que van en mono suben a estéreo sin perder volumen.
    let mut mono = Vec::new();
    for src in &sources { mono.push(is_mono(layout, src).await); }
    let widen = !stereo && mono.contains(&false);
    let cross = if mode == "append" || mode == "concat" || mode.is_empty() { f(msg, "cross").unwrap_or(0.0).clamp(0.0, 30.0) } else { 0.0 };
    let (mut before, mut labels) = (Vec::new(), Vec::new());
    for (i, src) in sources.iter().enumerate() {
        let mut filters = Vec::new();
        if let Some(target) = f(msg, "lufs") { filters.extend(to_loudness(loudness(layout, src).await?, target.clamp(-40.0, -5.0))); }
        if widen && mono[i] { filters.push(BOTH_SIDES.into()); }
        if cross > 0.0 { filters.push(format!("aresample=44100,aformat=sample_fmts=fltp:channel_layouts={}", if widen { "stereo" } else { "mono" })); }
        if filters.is_empty() { labels.push(format!("[{i}:a]")); } else { before.push(format!("[{i}:a]{}[v{i}]", filters.join(","))); labels.push(format!("[v{i}]")); }
    }
    let graph = if stereo {
        // Cada audio en mono y con la misma duración, para que ninguno se corte.
        let longest = f64::max(duration(layout, &sources[0]).await, duration(layout, &sources[1]).await);
        let side = |i: usize| format!("{}aresample=44100,aformat=sample_fmts=fltp:channel_layouts=mono,apad=whole_dur={longest:.3}[c{i}]", labels[i]);
        format!("{};{};[c0][c1]join=inputs=2:channel_layout=stereo[outa]", side(0), side(1))
    } else if cross > 0.0 {
        // El final de cada audio se funde con el principio del siguiente. Nunca más de medio audio.
        let mut shortest = f64::MAX;
        for src in &sources { shortest = shortest.min(duration(layout, src).await); }
        let cross = cross.min(shortest / 2.0).max(0.02);
        let last = labels.len() - 1;
        (1..labels.len()).map(|i| format!("{}{}acrossfade=d={cross:.3}:c1=tri:c2=tri{}", if i == 1 { labels[0].clone() } else { format!("[x{}]", i - 1) }, labels[i], if i == last { "[outa]".to_string() } else { format!("[x{i}]") })).collect::<Vec<_>>().join(";")
    } else if mix { format!("{labels}amix=inputs={}:duration=longest:normalize=0[outa]", sources.len(), labels = labels.concat()) } else { format!("{labels}concat=n={}:v=0:a=1[outa]", sources.len(), labels = labels.concat()) };
    let graph = before.into_iter().chain([graph]).collect::<Vec<_>>().join(";");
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
            // `tags_from`: al exportar se convierte un WAV intermedio y los IDTAG se toman del audio original.
            let tags_from = s(msg, "tags_from").map(PathBuf::from).filter(|p| p.is_file());
            let mut args = vec!["-y".to_string(), "-i".into(), path_str(&source)];
            if let Some(t) = &tags_from { args.extend(["-i".into(), path_str(t)]); }
            args.extend(["-map".into(), "0:a:0".into()]);
            if options.windows(2).any(|o| o == ["-ac", "2"]) && is_mono(layout, &source).await { args.extend(["-af".into(), BOTH_SIDES.into()]); }
            args.extend(keep_tags(tags_from.as_deref().unwrap_or(&source), tags_from.is_some() as usize, ext == ".mp3"));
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
    // `in_place`: se escribe en un temporal de la misma carpeta y solo al terminar bien sustituye al archivo.
    let in_place = msg["in_place"] == true;
    let output = if in_place { source.with_file_name(format!(".vsvoxi-{}{ext}", uuid::Uuid::new_v4())) } else { output_file(&layout.outputs, &s(msg, "name").unwrap_or_else(|| format!("{}_idtag", source.file_stem().unwrap_or_default().to_string_lossy())), &ext) };
    let cover = s(msg, "cover_path").filter(|c| !c.is_empty()).map(|c| existing_file(Some(&c))).transpose()?;
    if cover.is_some() && ext != ".mp3" { return err("La carátula solo se puede guardar en un MP3. Convierte antes el audio a MP3."); }
    let mut args = vec!["-y".to_string(), "-i".into(), path_str(&source)];
    if let Some(c) = &cover {
        args.extend(["-i".into(), path_str(c), "-map".into(), "0:a".into(), "-map".into(), "1:v".into(), "-c:v".into(), "mjpeg".into(), "-disposition:v".into(), "attached_pic".into()]);
    } else if may_have_cover(&source) {
        args.extend(["-map".into(), "0:a".into(), "-map".into(), "0:v?".into(), "-c:v".into(), "copy".into(), "-disposition:v".into(), "attached_pic".into()]);
    } else { args.extend(["-map".into(), "0:a".into()]); }
    // Un campo vacío solo borra el dato si la pantalla había leído antes los IDTAG del archivo.
    let clear = msg["clear_empty"] == true;
    let tags = msg.get("tags").and_then(Value::as_object).cloned().unwrap_or_default();
    for (key, value) in &tags {
        let text = match value { Value::String(t) => t.trim().to_string(), Value::Null => String::new(), other => other.to_string() };
        if (clear || !text.is_empty()) && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            args.extend(["-metadata".into(), format!("{key}={text}")]);
        }
    }
    args.extend(["-codec:a".into(), "copy".into()]);
    if ext == ".mp3" { args.extend(["-id3v2_version".into(), "3".into()]); }
    args.push(path_str(&output));
    if let Err(e) = ffmpeg_run(layout, args, 180, "guardar los IDTAG").await { let _ = std::fs::remove_file(&output); return Err(e); }
    let output = if in_place {
        if let Err(e) = std::fs::rename(&output, &source) {
            let _ = std::fs::remove_file(&output);
            return err(format!("No se pudo guardar en {}. Ciérralo si está abierto en otro programa y vuelve a intentarlo ({e}).", source.display()));
        }
        source
    } else { output };
    Ok(json!({ "path": path_str(&output), "bytes": file_size(&output), "tags": tags, "cover": cover.map(|c| path_str(&c)) }))
}

/// IDTAG actuales de un archivo, para enseñarlos antes de editarlos.
pub async fn read_tags(layout: &Layout, msg: &Value) -> R<Value> {
    let source = existing_file(s(msg, "input_path").as_deref())?;
    let raw = ffmpeg_run(layout, vec!["-i".into(), path_str(&source), "-f".into(), "ffmetadata".into(), "pipe:1".into()], 60, "leer los IDTAG").await?;
    Ok(json!({ "path": path_str(&source), "tags": parse_ffmetadata(&String::from_utf8_lossy(&raw)) }))
}
fn parse_ffmetadata(text: &str) -> Value {
    // Una barra invertida protege el carácter siguiente (=, ;, #, \ o un salto de línea).
    let mut tags = serde_json::Map::new();
    let (mut key, mut value, mut in_value, mut escaped) = (String::new(), String::new(), false, false);
    for c in text.chars().filter(|c| *c != '\r').chain(['\n']) {
        if !escaped && c == '\\' { escaped = true; continue; }
        if !escaped && c == '\n' {
            if key.starts_with('[') { break; }
            if in_value { tags.insert(key.trim().to_lowercase(), json!(value)); }
            key.clear(); value.clear(); in_value = false;
        } else if !escaped && c == '=' && !in_value { in_value = true; }
        else if in_value { value.push(c); } else { key.push(c); }
        escaped = false;
    }
    Value::Object(tags)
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
        convert_msg["tags_from"] = msg["input_path"].clone();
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
    #[tokio::test]
    async fn dos_canales_distintos_dan_dos_ondas() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::from_root(dir.path(), true);
        for (file, right, lanes) in [("distintos.wav", "0.1*sin(880*t)", 2), ("iguales.wav", "0.8*sin(440*t)", 0)] {
            let out = path_str(&dir.path().join(file));
            ffmpeg_run(&layout, vec!["-f".into(), "lavfi".into(), "-i".into(), format!("aevalsrc=0.8*sin(440*t)|{right}:s=44100:d=2"), out.clone()], 60, "crear").await.unwrap();
            let r = analyze(&layout, &json!({ "input_path": out })).await.unwrap();
            assert_eq!(r["channels"].as_array().unwrap().len(), lanes, "{file}");
            assert!((r["duration"].as_f64().unwrap() - 2.0).abs() < 0.01);
            if lanes == 2 { assert!(r["channels"][0][40].as_f64().unwrap() > 0.7 && r["channels"][1][40].as_f64().unwrap() < 0.2); }
        }
    }
    #[test]
    fn recortes_se_ordenan_y_unen() {
        let cuts = clean_cuts(Some(&json!([[3, 2], [1, 1.5], [1.4, 2.1], [9, 20]])), 10.0);
        assert_eq!(cuts, vec![(1.0, 3.0), (9.0, 10.0)]);
    }
    #[test]
    fn efectos_equivalentes() {
        let f = effect_filters(&json!({ "volume": 20, "effect": "radio", "fx": { "intensity": 100, "eq_enabled": true, "eq_bands": { "eq_1000": 3 } } }));
        assert_eq!(f[0], "volume=1.200");
        assert!(f.contains(&"highpass=f=450".to_string()));
        assert!(effect_filters(&json!({ "effect": "bitcrusher", "fx": { "intensity": 100, "bits": 4 } })).contains(&"acrusher=bits=3:mode=lin:aa=0:mix=0.000".to_string()));
        assert!(f.iter().any(|x| x == "equalizer=f=1000:t=q:w=1:g=3.0"));
    }
    #[test]
    fn lee_ffmetadata() {
        let tags = parse_ffmetadata(";FFMETADATA1\ntitle=Uno \\= dos\nArtist=Félix\ncomment=a\\\nb\n[CHAPTER]\ntitle=no\n");
        assert_eq!(tags, json!({ "title": "Uno = dos", "artist": "Félix", "comment": "a\nb" }));
    }
    #[test]
    fn perfiles() {
        assert_eq!(extension_for("asterisk_pack"), ".wav");
        assert_eq!(extension_for("ulaw_8k"), ".ulaw");
        assert!(profile("nada").is_none());
    }
}
