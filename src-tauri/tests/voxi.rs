//! Voxi con un modelo simulado y un servidor MCP externo real (el propio VS Voxi en modo --mcp).
mod common;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use vs_voxi_lib::engine::Engine;
use vs_voxi_lib::paths::Layout;

fn call(name: &str, args: Value, id: &str) -> Value { json!({ "role": "assistant", "content": "", "tool_calls": [{ "id": id, "type": "function", "function": { "name": name, "arguments": args.to_string() } }] }) }
fn say(text: &str) -> Value { json!({ "role": "assistant", "content": text }) }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn voxi_con_permisos_y_mcp_externo() {
    let dir = tempfile::tempdir().unwrap();
    let tone = common::tone(dir.path(), "voz.wav", 2);
    let tone_s = tone.to_string_lossy().to_string();
    let (handler, requests) = common::scripted(vec![
        // 1. lectura automática
        call("voice_analyze_audio", json!({ "path": tone_s }), "a1"), say("Dura 2 segundos."),
        // 2. escritura: permiso y aprobación
        call("voice_convert_audio", json!({ "input_path": tone_s, "profile": "wav_16k", "name": "voxi16" }), "a2"),
        call("voice_convert_audio", json!({ "input_path": tone_s, "profile": "wav_16k", "name": "voxi16" }), "a2b"), say("Convertido."),
        // 3. rechazo
        call("voice_merge_audio", json!({ "input_paths": [tone_s, tone_s] }), "a3"),
        // 4. llamada escrita en el texto + herramienta inventada
        say("<tool_call>{\"name\":\"voice_list_clone_profiles\",\"arguments\":{}}</tool_call>"), call("borrar_todo", json!({}), "a5"), say("No puedo hacer eso."),
        // 5. servidor MCP externo (escritura: pide permiso)
        call("externo__voice_split_audio", json!({ "input_path": tone_s, "split_points": [1] }), "a6"), say("Dividido con el servidor externo."),
        // 6. varios adjuntos: el modelo solo propone el primero
        call("voice_convert_audio", json!({ "input_path": tone_s, "profile": "mp3" }), "a7"), call("voice_convert_audio", json!({ "input_path": tone_s, "profile": "wav" }), "a8"),
        // 7. el modelo se equivoca de adjunto
        call("voice_convert_audio", json!({ "input_path": tone_s, "profile": "mp3" }), "a9"),
    ]);
    let base = common::serve(handler).await;
    std::env::set_var("VOXI_LLAMA_URL", &base);
    let engine = Engine::new(Layout::from_root(dir.path(), true));
    let events: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let ev = events.clone();
    let emit: vs_voxi_lib::voxi::Emit = Arc::new(move |v: Value| ev.lock().unwrap().push(v));
    let voxi = &engine.voxi;
    assert_eq!(voxi.status()["installed"], true);

    let r = voxi.send(&engine, &json!({ "text": "¿cuánto dura?", "context": { "audioPath": tone_s } }), emit.clone()).await.unwrap();
    assert_eq!(r["reply"], "«voz.wav» dura 2 segundos.");
    assert!(requests.lock().unwrap().is_empty(), "las consultas claras no usan el modelo");
    let r = voxi.send(&engine, &json!({ "text": "analiza este audio", "context": { "audioPath": tone_s } }), emit.clone()).await.unwrap();
    assert_eq!(r["reply"], "Dura 2 segundos.");
    let first = requests.lock().unwrap()[0].clone();
    assert!(first["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().contains("CONTEXTO: audio activo ="));
    let offered: Vec<String> = first["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect();
    assert!(!offered.contains(&"voice_project_delete".to_string()) && !offered.contains(&"voice_save_clone_profile".to_string()));
    assert!(!first["tools"].to_string().contains("cinema_project"));
    assert_eq!(first["chat_template_kwargs"]["enable_thinking"], false);
    // Los perfiles de clonación reales van siempre en las instrucciones (aquí todavía no hay ninguno).
    assert!(first["messages"][0]["content"].as_str().unwrap().contains("PERFILES de voz clonada: ninguno guardado todavía."));
    std::fs::create_dir_all(&engine.layout.voices).unwrap();
    std::fs::write(engine.layout.voices.join("profiles.json"), json!({ "Marta": { "sample": "samples/m.wav" }, "Félix": { "sample": "samples/f.wav" } }).to_string()).unwrap();

    let r = voxi.send(&engine, &json!({ "text": "conviértelo" }), emit.clone()).await.unwrap();
    assert!(r["reply"].is_null());
    assert_eq!(r["pending"]["summary"], "Convertir voz.wav a wav_16k");
    assert!(requests.lock().unwrap().last().unwrap()["messages"][0]["content"].as_str().unwrap().contains("PERFILES de voz clonada: «Félix», «Marta»."));
    // Pedir otra cosa sin contestar a la tarjeta la retira: no bloquea la conversación.
    let other = voxi.send(&engine, &json!({ "text": "conviértelo a mp3", "context": { "audioPath": tone_s } }), emit.clone()).await.unwrap();
    assert_eq!(other["pending"]["summary"], "Convertir voz.wav a mp3");
    assert!(voxi.confirm(&engine, &json!({ "id": r["pending"]["id"], "approve": true }), emit.clone()).await.unwrap_err().contains("ya no está disponible"));
    voxi.confirm(&engine, &json!({ "id": other["pending"]["id"], "approve": false }), emit.clone()).await.unwrap();
    let r = voxi.send(&engine, &json!({ "text": "conviértelo" }), emit.clone()).await.unwrap();
    let r = voxi.confirm(&engine, &json!({ "id": r["pending"]["id"], "approve": true }), emit.clone()).await.unwrap();
    assert_eq!(r["reply"], "Convertido.");
    let audio_event = events.lock().unwrap().iter().find(|e| e["type"] == "tool-end" && e["name"] == "voice_convert_audio").cloned().unwrap();
    assert!(audio_event["audio"]["path"].as_str().unwrap().contains("voxi16"));

    let r = voxi.send(&engine, &json!({ "text": "únelos" }), emit.clone()).await.unwrap();
    let r = voxi.confirm(&engine, &json!({ "id": r["pending"]["id"], "approve": false }), emit.clone()).await.unwrap();
    assert_eq!(r["reply"], "Vale, no lo hago. Si te he entendido mal, dímelo de otra forma.");
    assert!(!events.lock().unwrap().iter().any(|e| e["name"] == "voice_merge_audio"));

    let r = voxi.send(&engine, &json!({ "text": "perfiles" }), emit.clone()).await.unwrap();
    assert_eq!(r["reply"], "No puedo hacer eso.");
    let last = requests.lock().unwrap().last().unwrap().clone();
    assert!(last["messages"].as_array().unwrap().iter().any(|m| m["role"] == "tool" && m["content"].as_str().unwrap().contains("no existe")));

    let servers = json!({ "mcpServers": { "externo": { "command": env!("CARGO_BIN_EXE_vs-voxi"), "args": ["--mcp"], "env": { "VSVOXI_ROOT": dir.path().to_string_lossy() } } } });
    assert!(voxi.save_servers("{").await.is_err());
    assert!(voxi.save_servers(r#"{"mcpServers":{"vs-voxi":{"command":"x"}}}"#).await.is_err());
    voxi.save_servers(&servers.to_string()).await.unwrap();
    let r = voxi.send(&engine, &json!({ "text": "divide con el externo" }), emit.clone()).await.unwrap();
    assert_eq!(r["pending"]["external"], "externo");
    let r = voxi.confirm(&engine, &json!({ "id": r["pending"]["id"], "approve": true }), emit.clone()).await.unwrap();
    assert_eq!(r["reply"], "Dividido con el servidor externo.");
    let last = requests.lock().unwrap().last().unwrap().clone();
    assert!(last["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "tool").unwrap()["content"].as_str().unwrap().contains("parte_02"));

    // Adjuntos: varios archivos con un solo permiso, sin otra vuelta del modelo.
    let second = common::tone(dir.path(), "dos.wav", 2).to_string_lossy().to_string();
    let context = json!({ "files": [tone_s, second], "audioPath": null });
    let r = voxi.send(&engine, &json!({ "text": "conviértelos a mp3, majo", "context": context }), emit.clone()).await.unwrap();
    assert_eq!(r["pending"]["summary"], "Convertir voz.wav a mp3, y lo mismo con dos.wav");
    assert!(requests.lock().unwrap().last().unwrap()["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().contains("audios adjuntos ="));
    let r = voxi.confirm(&engine, &json!({ "id": r["pending"]["id"], "approve": true }), emit.clone()).await.unwrap();
    assert_eq!(r["reply"], "voz.wav: hecho.\ndos.wav: hecho.");
    let r = voxi.send(&engine, &json!({ "text": "conviértelos a wav, majo", "context": context }), emit.clone()).await.unwrap();
    let before = events.lock().unwrap().len();
    let r = voxi.confirm(&engine, &json!({ "id": r["pending"]["id"], "approve": false }), emit.clone()).await.unwrap();
    assert_eq!(r["reply"], "Vale, no lo hago.");
    assert_eq!(events.lock().unwrap().len(), before, "un No vale para todos");
    let r = voxi.send(&engine, &json!({ "text": "convierte dos.wav a mp3", "context": context }), emit.clone()).await.unwrap();
    assert_eq!(r["pending"]["summary"], "Convertir dos.wav a mp3");
    voxi.confirm(&engine, &json!({ "id": r["pending"]["id"], "approve": false }), emit.clone()).await.unwrap();
    let r = voxi.send(&engine, &json!({ "text": "crea un perfil con este audio" }), emit.clone()).await.unwrap();
    assert!(r["reply"].as_str().unwrap().contains("📎"));
    voxi.shutdown().await;
    std::env::remove_var("VOXI_LLAMA_URL");
}
