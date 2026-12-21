//! El ejecutable real en modo `--mcp`, con FFmpeg de verdad.
mod common;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
fn servidor_mcp_real() {
    let dir = tempfile::tempdir().unwrap();
    let tone = common::tone(dir.path(), "tono.wav", 3);
    let mut child = Command::new(env!("CARGO_BIN_EXE_vs-voxi")).arg("--mcp")
        .env("VSVOXI_ROOT", dir.path()).env("LQTAC_VOICE_SOURCE_ROOT", dir.path().join("sin-motor"))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let requests = vec![
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "voice_analyze_audio", "arguments": { "path": tone } } }),
        json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "voice_analyze_audio", "arguments": { "path": tone } } }),
        json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "voice_convert_audio", "arguments": { "input_path": tone, "profile": "asterisk_pack", "name": "pack" } } }),
        json!({ "jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": { "name": "voice_split_audio", "arguments": { "input_path": tone, "split_points": [1, 2] } } }),
        json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": "voice_render_audio", "arguments": { "input_path": tone, "cuts": [[0, 1]], "effect": "radio", "fx": { "eq_enabled": true, "eq_bands": { "eq_1000": 4 } } } } }),
        json!({ "jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": { "name": "voice_project_read", "arguments": { "project": "../../etc/passwd" } } }),
        json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": { "name": "no_existe", "arguments": {} } }),
        json!({ "jsonrpc": "2.0", "id": 10, "method": "resources/read", "params": { "uri": "voice-studio://manual/index" } }),
        json!({ "jsonrpc": "2.0", "id": 11, "method": "metodo/raro" }),
    ];
    for r in &requests { writeln!(stdin, "{r}").unwrap(); }
    let mut replies = std::collections::HashMap::new();
    while replies.len() < 11 {
        let mut line = String::new();
        if out.read_line(&mut line).unwrap() == 0 { break; }
        let v: Value = serde_json::from_str(&line).unwrap();
        replies.insert(v["id"].as_u64().unwrap(), v);
    }
    drop(stdin);
    let _ = child.wait();
    assert_eq!(replies[&1]["result"]["serverInfo"]["name"], "voice-studio-mcp");
    assert_eq!(replies[&2]["result"]["tools"].as_array().unwrap().len(), 18);
    for id in [3, 4] {
        let a = &replies[&id]["result"]["structuredContent"];
        assert!((a["duration"].as_f64().unwrap() - 3.0).abs() < 0.05, "{a}");
        assert!(a["peaks"].as_array().unwrap().len() >= 80);
    }
    let pack = &replies[&5]["result"]["structuredContent"];
    assert_eq!(pack["files"].as_array().unwrap().len(), 5);
    for f in pack["files"].as_array().unwrap() { assert!(std::path::Path::new(f["path"].as_str().unwrap()).exists()); }
    assert_eq!(replies[&6]["result"]["structuredContent"]["files"].as_array().unwrap().len(), 3);
    let edited = &replies[&7]["result"]["structuredContent"];
    assert!((edited["duration"].as_f64().unwrap() - 3.0).abs() < 0.1 && std::path::Path::new(edited["path"].as_str().unwrap()).exists());
    assert_eq!(replies[&8]["result"]["isError"], true);
    assert_eq!(replies[&9]["result"]["isError"], true);
    assert!(replies[&10]["result"]["contents"][0]["text"].as_str().unwrap().len() > 20);
    assert_eq!(replies[&11]["error"]["code"], -32601);
}
