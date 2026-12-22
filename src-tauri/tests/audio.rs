//! Edición con FFmpeg real: efectos, carátula, IDTAG en el mismo archivo y fusión en dos canales.
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;
use vs_voxi_lib::{audio, paths::Layout};

fn ffmpeg(args: &[&str]) -> Vec<u8> {
    let out = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-y"]).args(args).output().expect("ffmpeg");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}
/// Muestras mono de 16 kHz; `filter` permite quedarse con un canal.
fn samples(path: &str, filter: &str) -> Vec<f64> {
    let filter = format!("{filter},aresample=16000,aformat=sample_fmts=s16:channel_layouts=mono");
    ffmpeg(&["-i", path, "-map", "0:a", "-af", &filter, "-f", "s16le", "pipe:1"]).chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f64 / 32768.0).collect()
}
fn rms(s: &[f64]) -> f64 { (s.iter().map(|v| v * v).sum::<f64>() / s.len().max(1) as f64).sqrt() }
/// Diferencia entre dos audios respecto al volumen del primero, con el segundo igualado en volumen.
fn change(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    let gain = a[..n].iter().zip(b).map(|(x, y)| x * y).sum::<f64>() / b[..n].iter().map(|v| v * v).sum::<f64>().max(1e-12);
    rms(&a[..n].iter().zip(b).map(|(x, y)| x - y * gain).collect::<Vec<_>>()) / rms(&a[..n])
}
fn has_cover(path: &str) -> bool {
    Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-i", path, "-map", "0:v:0", "-f", "null", "-"]).output().unwrap().status.success()
}
async fn title(layout: &Layout, path: &str) -> Value { audio::read_tags(layout, &json!({ "input_path": path })).await.unwrap()["tags"]["title"].clone() }
fn p(path: &Path) -> String { path.to_string_lossy().to_string() }

#[tokio::test]
async fn edicion_con_ffmpeg() {
    let dir = tempfile::tempdir().unwrap();
    std::env::set_var("LQTAC_VOICE_DATA_ROOT", dir.path().join("data"));
    let layout = Layout::from_root(dir.path(), true);

    // Parecido a una voz: muchos armónicos con el volumen cambiante.
    let voice = p(&dir.path().join("voz.wav"));
    ffmpeg(&["-f", "lavfi", "-i", "aevalsrc='0.5*(0.6+0.4*sin(2*PI*3*t))*(0.4*sin(2*PI*140*t)+0.3*sin(2*PI*560*t)+0.2*sin(2*PI*1400*t)+0.12*sin(2*PI*3100*t)+0.1*sin(2*PI*5200*t))':s=44100:d=3", &voice]);
    let original = samples(&voice, "anull");
    for effect in ["radio", "echo", "robot", "bitcrusher", "warm"] {
        let out = audio::render(&layout, &json!({ "input_path": voice, "effect": effect, "fx": { "intensity": 100 }, "output_format": "wav", "name": effect })).await.unwrap();
        let level = change(&original, &samples(out["path"].as_str().unwrap(), "anull"));
        println!("{effect}: cambia {:.0} %", level * 100.0);
        assert!(level > 0.12, "el efecto {effect} apenas se nota: {level:.3}");
    }

    // La carátula y el título siguen al editar, exportar y convertir.
    let (cover, plain, tagged) = (p(&dir.path().join("c.png")), p(&dir.path().join("sin.mp3")), dir.path().join("Canción.mp3"));
    ffmpeg(&["-f", "lavfi", "-i", "color=red:s=64x64", "-frames:v", "1", &cover]);
    ffmpeg(&["-i", &voice, &plain]);
    std::fs::copy(&plain, &tagged).unwrap();
    let tagged = p(&tagged);
    let saved = audio::idtag(&layout, &json!({ "input_path": tagged, "in_place": true, "cover_path": cover, "tags": { "title": "Uno", "artist": "Voxi" } })).await.unwrap();
    assert_eq!(Path::new(saved["path"].as_str().unwrap()).file_name(), Path::new(&tagged).file_name());
    assert!(has_cover(&tagged) && !has_cover(&plain));
    // Cambiar solo el título conserva la carátula; un campo vaciado se borra.
    audio::idtag(&layout, &json!({ "input_path": tagged, "in_place": true, "clear_empty": true, "tags": { "title": "Dos", "artist": "" } })).await.unwrap();
    let tags = audio::read_tags(&layout, &json!({ "input_path": tagged })).await.unwrap()["tags"].clone();
    assert!(has_cover(&tagged) && tags["title"] == "Dos" && tags.get("artist").is_none(), "{tags}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().starts_with(".vsvoxi")).count(), 0);
    let edited = audio::render(&layout, &json!({ "input_path": tagged, "cuts": [[0.5, 1.5]], "duration": 3.0 })).await.unwrap()["path"].as_str().unwrap().to_string();
    assert!(has_cover(&edited) && title(&layout, &edited).await == "Dos");
    assert!((samples(&edited, "anull").len() as f64 / 16000.0 - 2.0).abs() < 0.15);
    for (profile, cover) in [("mp3", true), ("wav", false)] {
        let target = p(&dir.path().join(format!("exportado.{profile}")));
        let out = audio::export(&layout, &json!({ "input_path": tagged, "profile": profile, "output_path": target, "effect": "echo" })).await.unwrap();
        let path = out["path"].as_str().unwrap();
        assert_eq!(has_cover(path), cover, "{path}");
        assert_eq!(title(&layout, path).await, "Dos");
    }

    // Dos canales: cada audio en su lado y sin cortar el más largo.
    let short = p(&dir.path().join("corto.wav"));
    ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=900:duration=1", &short]);
    let joined = audio::merge(&layout, &json!({ "input_paths": [voice, short], "mode": "stereo" })).await.unwrap()["path"].as_str().unwrap().to_string();
    let (left, right) = (samples(&joined, "pan=mono|c0=c0"), samples(&joined, "pan=mono|c0=c1"));
    assert!((left.len() as f64 / 16000.0 - 3.0).abs() < 0.15);
    assert!(rms(&left[32000..44000]) > 0.02 && rms(&right[32000..44000]) < 0.001);
    assert!(rms(&right[4000..12000]) > 0.02);
    assert!(audio::merge(&layout, &json!({ "input_paths": [voice, short, voice], "mode": "stereo" })).await.is_err());
}
