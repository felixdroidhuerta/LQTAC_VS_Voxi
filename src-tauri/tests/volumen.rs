//! Fundidos, volumen igualado y silencios, con FFmpeg real.
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;
use vs_voxi_lib::{audio, paths::Layout};

fn ffmpeg(args: &[&str]) -> Vec<u8> {
    let out = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-y"]).args(args).output().expect("ffmpeg");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}
fn samples(path: &str) -> Vec<f64> { ffmpeg(&["-i", path, "-map", "0:a", "-ac", "1", "-ar", "16000", "-f", "s16le", "pipe:1"]).chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f64 / 32768.0).collect() }
/// Volumen medio entre dos segundos, en dB.
fn level(s: &[f64], from: f64, to: f64) -> f64 { let part = &s[(from * 16000.0) as usize..((to * 16000.0) as usize).min(s.len())]; 10.0 * (part.iter().map(|v| v * v).sum::<f64>() / part.len() as f64).max(1e-10).log10() }
fn seconds(s: &[f64]) -> f64 { s.len() as f64 / 16000.0 }
fn p(path: &Path) -> String { path.to_string_lossy().to_string() }

#[tokio::test]
async fn fundidos_volumen_y_silencios() {
    let dir = tempfile::tempdir().unwrap();
    std::env::set_var("LQTAC_VOICE_DATA_ROOT", dir.path().join("data"));
    let layout = Layout::from_root(dir.path(), true);
    let file = |name: &str| p(&dir.path().join(name));
    let render = |mut a: Value| { let layout = &layout; async move { a["output_format"] = json!("wav"); a["name"] = json!("r"); let out = audio::render(layout, &a).await.unwrap(); (samples(out["path"].as_str().unwrap()), out) } };
    let loud = |path: String| { let layout = &layout; async move { audio::loudness(layout, Path::new(&path)).await.unwrap().unwrap() } };

    // Un tono de 10 s, flojo, en mono; y otro fuerte en estéreo.
    let (soft, strong) = (file("flojo.wav"), file("fuerte.wav"));
    ffmpeg(&["-f", "lavfi", "-i", "sine=f=500:d=10:r=44100,volume=-12dB", &soft]);
    ffmpeg(&["-f", "lavfi", "-i", "sine=f=500:d=10:r=44100,volume=10dB,pan=stereo|c0=c0|c1=c0", &strong]);

    // Fundidos: crece al principio, baja al final y el centro no cambia. Con recortes, cuenta lo que queda.
    let (s, _) = render(json!({ "input_path": soft, "fade_in": 2, "fade_out": 3, "cuts": [[4, 6]] })).await;
    assert!((seconds(&s) - 8.0).abs() < 0.05, "{}", seconds(&s));
    let middle = level(&s, 3.0, 4.5);
    assert!(level(&s, 0.0, 0.2) < middle - 20.0 && (level(&s, 0.9, 1.1) - middle + 6.0).abs() < 1.0);
    assert!(level(&s, 7.8, 8.0) < middle - 20.0 && (level(&s, 6.4, 6.6) - middle + 6.0).abs() < 1.0);
    assert!((middle - level(&samples(&soft), 3.0, 4.5)).abs() < 0.1);

    // Igualar: los dos acaban en lo pedido, sin pasarse de pico, y uno puede copiar el volumen del otro.
    for (input, target) in [(&soft, -16.0), (&strong, -16.0), (&strong, -23.0)] {
        let (s, out) = render(json!({ "input_path": input, "lufs": target })).await;
        let now = loud(out["path"].as_str().unwrap().into()).await;
        assert!((now - target).abs() < 0.6, "{input}: {now}");
        assert!(s.iter().all(|v| v.abs() < 0.9));
    }
    let (_, out) = render(json!({ "input_path": soft, "like": strong })).await;
    assert!((loud(out["path"].as_str().unwrap().into()).await - loud(strong.clone()).await).abs() < 0.8);
    // Nivelar acerca una parte floja y otra fuerte.
    let uneven = file("desigual.wav");
    ffmpeg(&["-f", "lavfi", "-i", "sine=f=500:d=12:r=44100,volume='if(lt(t,6),0.15,1)':eval=frame", &uneven]);
    let gap = |s: &[f64]| level(s, 8.0, 11.0) - level(s, 1.0, 4.0);
    let (s, _) = render(json!({ "input_path": uneven, "level": true })).await;
    assert!(gap(&samples(&uneven)) > 15.0 && gap(&s) < 6.0, "{}", gap(&s));

    // Silencios con un poco de ruido de fondo: 1 s, tono 2 s, 2 s, tono 1 s, 0,3 s, tono 1 s y 1,5 s.
    let pauses = file("pausas.wav");
    ffmpeg(&["-f", "lavfi", "-i", "aevalsrc='0.4*sin(2*PI*500*t)*(between(t,1,3)+between(t,5,6)+between(t,6.3,7.3))+0.002*(random(0)-0.5)':s=44100:d=8.8", &pauses]);
    let (s, out) = render(json!({ "input_path": pauses, "silence": {} })).await;
    assert_eq!(out["silences"], 3, "{out}");
    assert!((seconds(&s) - 4.8).abs() < 0.12, "{}", seconds(&s));
    for (options, left) in [(json!({ "where": "ends" }), 6.55), (json!({ "where": "start" }), 7.88), (json!({ "where": "end" }), 7.45), (json!({ "min": 3 }), 6.55), (json!({ "min": 0.2, "keep": 0.1 }), 4.5), (json!({ "keep": 1 }), 5.55)] {
        let (s, _) = render(json!({ "input_path": pauses, "silence": options })).await;
        assert!((seconds(&s) - left).abs() < 0.12, "{options}: {}", seconds(&s));
    }
    // Sin silencios no cambia nada, y se puede pedir a la vez que un fundido.
    assert_eq!(render(json!({ "input_path": strong, "silence": {} })).await.1["silences"], 0);
    let (s, _) = render(json!({ "input_path": pauses, "silence": {}, "fade_out": 1 })).await;
    assert!(level(&s, seconds(&s) - 0.3, seconds(&s) - 0.16) < level(&s, 0.5, 1.5) - 9.0);
    let seen = audio::analyze(&layout, &json!({ "input_path": pauses, "silence": {}, "loudness": true })).await.unwrap();
    assert!(seen["silences"].as_array().unwrap().len() == 3 && seen["loudness"].as_f64().unwrap() < -5.0, "{seen}");

    // Unir con un fundido entre los dos y con el volumen igualado, aunque uno sea mono y otro estéreo.
    let out = audio::merge(&layout, &json!({ "input_paths": [soft, strong], "mode": "append", "cross": 2, "lufs": -18 })).await.unwrap();
    let s = samples(out["path"].as_str().unwrap());
    assert!((seconds(&s) - 18.0).abs() < 0.15, "{}", seconds(&s));
    assert!((level(&s, 2.0, 6.0) - level(&s, 12.0, 16.0)).abs() < 0.6, "{} {}", level(&s, 2.0, 6.0), level(&s, 12.0, 16.0));
    // Convertir de mono a estéreo no baja el volumen.
    let out = audio::convert(&layout, &json!({ "input_path": soft, "profile": "wav" })).await.unwrap();
    assert!((level(&samples(out["path"].as_str().unwrap()), 2.0, 6.0) - level(&samples(&soft), 2.0, 6.0)).abs() < 0.2);
    let exported = file("exportado.mp3");
    audio::export(&layout, &json!({ "input_path": soft, "profile": "mp3", "output_path": exported, "lufs": -16, "fade_out": 2 })).await.unwrap();
    assert!((loud(exported.clone()).await + 16.0).abs() < 1.0 && level(&samples(&exported), 9.7, 9.9) < -35.0);
}
