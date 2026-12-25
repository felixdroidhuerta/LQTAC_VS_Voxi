//! Lo que Voxi no entiende: pregunta, lo hace con la explicación y propone apuntarlo en el vocabulario.
mod common;
use serde_json::{json, Value};
use std::sync::Arc;
use vs_voxi_lib::engine::Engine;
use vs_voxi_lib::paths::Layout;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pregunta_hasta_entenderlo_y_lo_apunta() {
    let dir = tempfile::tempdir().unwrap();
    let tone = common::tone(dir.path(), "voz.wav", 2).to_string_lossy().to_string();
    // El modelo solo hace falta una vez, y se equivoca.
    let (handler, requests) = common::scripted(vec![
        json!({ "role": "assistant", "content": "", "tool_calls": [{ "id": "a1", "type": "function", "function": { "name": "voice_convert_audio", "arguments": json!({ "input_path": tone, "profile": "mp3" }).to_string() } }] }),
    ]);
    std::env::set_var("VOXI_LLAMA_URL", common::serve(handler).await);
    let engine = Engine::new(Layout::from_root(dir.path(), true));
    let emit: vs_voxi_lib::voxi::Emit = Arc::new(|_: Value| {});
    let say = |text: &'static str| { let (engine, emit, tone) = (engine.clone(), emit.clone(), tone.clone()); async move { engine.voxi.send(&engine, &json!({ "text": text, "context": { "audioPath": tone } }), emit).await.unwrap() } };
    let answer = |r: &Value, approve: bool| { let (engine, emit, id) = (engine.clone(), emit.clone(), r["pending"]["id"].clone()); async move { engine.voxi.confirm(&engine, &json!({ "id": id, "approve": approve }), emit).await.unwrap() } };

    // Pregunta, vuelve a preguntar, pide el dato que falta y lo hace.
    let r = say("déjamelo niquelado").await;
    assert!(r["reply"].as_str().unwrap().starts_with("No sé qué quieres decir con «déjamelo niquelado»"), "{r}");
    assert!(say("pues bien bonito").await["reply"].as_str().unwrap().starts_with("Sigo sin entenderlo."));
    assert_eq!(say("con un efecto").await["reply"], "¿Qué efecto: radio, eco, robot, bitcrusher o cálida?");
    let r = say("cálida").await;
    assert_eq!(r["pending"]["summary"], "Editar voz.wav con efecto cálida", "{r}");
    assert!(r["lesson"].is_null());
    let r = answer(&r, true).await;
    assert_eq!(r["lesson"]["from"], "déjamelo niquelado", "{r}");
    assert!(!std::fs::read_to_string(engine.layout.voxi_data.join("VOCABULARIO.md")).unwrap_or_default().contains("déjamelo niquelado →"), "no se apunta sin permiso");
    let seen = engine.voxi.teach(&r["lesson"]).unwrap();
    assert_eq!(seen["words"].as_array().unwrap().len(), 1);
    // La siguiente vez lo entiende a la primera.
    let r = say("déjamelo niquelado").await;
    assert_eq!(r["pending"]["summary"], "Editar voz.wav con efecto cálida");
    assert!(answer(&r, true).await["lesson"].is_null());
    assert!(requests.lock().unwrap().is_empty(), "nada de esto usa el modelo");

    // «Te lo enseño»: apunta lo que se hace en el programa.
    assert_eq!(say("arréglalo").await["doubt"], "arréglalo");
    assert_eq!(say("te lo enseño").await["watching"], true);
    engine.voxi.watched("audio:render", &json!({ "duration": 2.0, "cuts": [[0, 0.5]], "volume": 30, "effect": "none" }));
    let r = say("ya está").await;
    assert_eq!((&r["process"]["name"], r["process"]["steps"].as_array().unwrap().len()), (&json!("arréglalo"), 2));
    assert!(engine.voxi.watched("stt:transcribe", &json!({})).is_empty() && engine.voxi.watch_end().is_err());

    // Dejarlo, o cambiar de tema con una pregunta.
    say("arréglalo").await;
    assert_eq!(say("déjalo").await["reply"], "Vale, lo dejamos.");
    say("arréglalo").await;
    let r = say("¿cuánto dura?").await;
    assert!(r["reply"].as_str().unwrap().contains("dura 2 segundos") && r["lesson"].is_null());

    // El modelo propone otra cosa: con el No se pregunta, y lo que se explica se puede apuntar.
    let r = answer(&say("dale formato de los buenos").await, false).await;
    assert!(r["reply"].as_str().unwrap().contains("dímelo de otra forma"));
    let r = answer(&say("conviértelo a wav").await, true).await;
    assert!(r["lesson"]["from"].as_str().unwrap().contains("de los buenos"), "{r}");

    // Se borra desde «Lo que he aprendido», y con el aprendizaje apagado no se pregunta para aprender.
    assert_eq!(engine.voxi.forget(seen["words"][0]["id"].as_str().unwrap()).unwrap()["words"], json!([]));
    std::env::remove_var("VOXI_LLAMA_URL");
}
