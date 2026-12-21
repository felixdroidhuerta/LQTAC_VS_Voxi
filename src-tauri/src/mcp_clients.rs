//! Registro del servidor MCP de VS Voxi en Claude Code (~/.claude.json), Claude Desktop
//! (%APPDATA%\Claude\claude_desktop_config.json) y Codex (~/.codex/config.toml).
use crate::util::{err, R};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const NAME: &str = "vs-voxi";

fn home() -> PathBuf { std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")) }
pub fn claude_file() -> PathBuf { home().join(".claude.json") }
/// Claude Desktop guarda su configuración en %APPDATA%\Claude (en Windows).
pub fn claude_desktop_file() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("Claude").join("claude_desktop_config.json")
}
/// Clientes que se pueden conectar, con el nombre que se muestra.
pub const TARGETS: [(&str, &str); 3] = [("claude", "Claude Code"), ("claude-desktop", "Claude Desktop"), ("codex", "Codex")];
pub fn codex_file() -> PathBuf { std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".codex")).join("config.toml") }

fn toml(value: &str) -> String { if value.contains('\'') || value.contains('\n') { serde_json::to_string(value).unwrap() } else { format!("'{value}'") } }
fn quote(value: &str) -> String { if value.chars().any(|c| c.is_whitespace() || "\"&|<>^".contains(c)) { format!("\"{}\"", value.replace('"', "\\\"")) } else { value.to_string() } }

pub fn config(command: &Path) -> Value {
    let command = command.to_string_lossy().to_string();
    let entry = json!({ "type": "stdio", "command": command, "args": ["--mcp"] });
    let codex_block = vec![format!("[mcp_servers.{NAME}]"), format!("command = {}", toml(&command)), "args = ['--mcp']".to_string(), "startup_timeout_sec = 30".into(), "tool_timeout_sec = 180".into()];
    json!({
        "name": NAME, "entry": entry,
        "configuration": { "mcpServers": { NAME: { "command": command, "args": ["--mcp"] } } },
        "claudeJson": { "mcpServers": { NAME: entry } },
        "codexBlock": codex_block,
        "codex": format!("# Codex: añade este bloque a %USERPROFILE%\\.codex\\config.toml\n{}\n", codex_block.join("\n")),
        "claudeCommand": format!("claude mcp add {NAME} --scope user -- {} --mcp", quote(&command)),
    })
}

fn codex_section(lines: &[&str]) -> Option<(usize, usize)> {
    let head = format!("[mcp_servers.{NAME}]");
    let sub = format!("[mcp_servers.{NAME}.");
    let start = lines.iter().position(|l| l.trim() == head)?;
    let mut end = start + 1;
    while end < lines.len() && !(lines[end].trim().starts_with('[') && !lines[end].trim().starts_with(&sub)) { end += 1; }
    while end > start + 1 && lines[end - 1].trim().is_empty() { end -= 1; }
    Some((start, end))
}

pub fn status(command: &Path) -> Value {
    let cfg = config(command);
    let claude = match std::fs::read_to_string(claude_file()) {
        Err(_) => "no-client",
        Ok(text) => match serde_json::from_str::<Value>(&text).ok().map(|v| v["mcpServers"][NAME].clone()) {
            Some(e) if e.is_object() => if e["command"] == cfg["entry"]["command"] && e["args"] == cfg["entry"]["args"] { "ok" } else { "different" },
            _ => "missing",
        },
    };
    let codex = match std::fs::read_to_string(codex_file()) {
        Err(_) => if codex_file().parent().map(Path::exists).unwrap_or(false) { "missing" } else { "no-client" },
        Ok(text) => {
            let lines: Vec<&str> = text.lines().collect();
            match codex_section(&lines) {
                None => "missing",
                Some((a, b)) => {
                    let current: Vec<&str> = lines[a..b].iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
                    let wanted: Vec<String> = cfg["codexBlock"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect();
                    if current == wanted.iter().map(String::as_str).collect::<Vec<_>>() { "ok" } else { "different" }
                }
            }
        }
    };
    let desktop_entry = json!({ "command": cfg["entry"]["command"], "args": ["--mcp"] });
    let desktop = match std::fs::read_to_string(claude_desktop_file()) {
        Err(_) => if claude_desktop_file().parent().map(Path::exists).unwrap_or(false) { "missing" } else { "no-client" },
        Ok(text) => match serde_json::from_str::<Value>(&text).ok().map(|v| v["mcpServers"][NAME].clone()) {
            Some(e) if e.is_object() => if e["command"] == desktop_entry["command"] && e["args"] == desktop_entry["args"] { "ok" } else { "different" },
            _ => "missing",
        },
    };
    json!({ "claude": claude, "claudeDesktop": desktop, "codex": codex })
}

fn write_safely(file: &Path, text: &str) -> R<()> {
    if let Some(dir) = file.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
    if file.exists() { std::fs::copy(file, format!("{}.bak-vsvoxi", file.display())).map_err(|e| e.to_string())?; }
    let temp = PathBuf::from(format!("{}.tmp-vsvoxi", file.display()));
    std::fs::write(&temp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, file).map_err(|e| e.to_string())
}

/// Pone (o quita, con `None`) la entrada de VS Voxi en un archivo JSON con `mcpServers`,
/// conservando todo lo demás.
fn json_entry(file: &Path, entry: Option<Value>) -> R<PathBuf> {
    let mut data = match std::fs::read_to_string(file) {
        Ok(t) if !t.trim().is_empty() => serde_json::from_str::<Value>(&t).map_err(|_| format!("No se puede leer {}: no es JSON válido.", file.display()))?,
        _ if entry.is_none() => return Ok(file.to_path_buf()),
        _ => json!({}),
    };
    match entry {
        Some(entry) => {
            if !data["mcpServers"].is_object() { data["mcpServers"] = json!({}); }
            data["mcpServers"][NAME] = entry;
        }
        None => {
            let Some(servers) = data.get_mut("mcpServers").and_then(Value::as_object_mut) else { return Ok(file.to_path_buf()) };
            if servers.remove(NAME).is_none() { return Ok(file.to_path_buf()); }
        }
    }
    write_safely(file, &serde_json::to_string_pretty(&data).unwrap())?;
    Ok(file.to_path_buf())
}

/// Quita VS Voxi de la configuración de un cliente (al desinstalar). Si no estaba, no toca nada.
pub fn remove(target: &str) -> R<PathBuf> {
    match target {
        "claude" => json_entry(&claude_file(), None),
        "claude-desktop" => json_entry(&claude_desktop_file(), None),
        "codex" => {
            let file = codex_file();
            let Ok(text) = std::fs::read_to_string(&file) else { return Ok(file) };
            let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
            let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
            let Some((a, mut b)) = codex_section(&refs) else { return Ok(file) };
            while b < lines.len() && lines[b].trim().is_empty() { b += 1; }
            lines.drain(a..b);
            while lines.last().map(|l| l.trim().is_empty()).unwrap_or(false) { lines.pop(); }
            write_safely(&file, &(lines.join(eol) + eol))?;
            Ok(file)
        }
        _ => err("Cliente MCP no válido."),
    }
}

pub fn install(target: &str, command: &Path) -> R<PathBuf> {
    let cfg = config(command);
    match target {
        "claude" => json_entry(&claude_file(), Some(cfg["entry"].clone())),
        "claude-desktop" => json_entry(&claude_desktop_file(), Some(json!({ "command": cfg["entry"]["command"], "args": ["--mcp"] }))),
        "codex" => {
            let file = codex_file();
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
            let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
            let block: Vec<String> = cfg["codexBlock"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect();
            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
            match codex_section(&refs) {
                Some((a, b)) => { lines.splice(a..b, block); }
                None => { while lines.last().map(|l| l.trim().is_empty()).unwrap_or(false) { lines.pop(); } if !lines.is_empty() { lines.push(String::new()); } lines.extend(block); }
            }
            write_safely(&file, &(lines.join(eol) + eol))?;
            Ok(file)
        }
        _ => err("Cliente MCP no válido."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bloque_codex_se_sustituye() {
        let text = "[otro]\na = 1\n\n[mcp_servers.vs-voxi]\ncommand = 'viejo'\n\n[mcp_servers.vs-voxi.env]\nX = '1'\n\n[final]\nb = 2\n";
        let lines: Vec<&str> = text.lines().collect();
        let (a, b) = codex_section(&lines).unwrap();
        assert_eq!(lines[a], "[mcp_servers.vs-voxi]");
        assert_eq!(lines[b - 1], "X = '1'");
        assert_eq!(config(Path::new("C:/VS Voxi/VS Voxi.exe"))["claudeCommand"], "claude mcp add vs-voxi --scope user -- \"C:/VS Voxi/VS Voxi.exe\" --mcp");
    }

    #[test]
    fn entrada_json_se_pone_y_se_quita_sin_tocar_lo_demas() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("claude_desktop_config.json");
        std::fs::write(&file, r#"{"mcpServers":{"otro":{"command":"x"}},"theme":"dark"}"#).unwrap();
        json_entry(&file, Some(json!({ "command": "C:/VS Voxi/VS Voxi.exe", "args": ["--mcp"] }))).unwrap();
        let data: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(data["mcpServers"][NAME]["args"][0], "--mcp");
        assert_eq!(data["mcpServers"]["otro"]["command"], "x");
        json_entry(&file, None).unwrap();
        let data: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(data["mcpServers"].get(NAME).is_none());
        assert_eq!(data["theme"], "dark");
        // Quitar de un archivo que no existe no lo crea.
        json_entry(&dir.path().join("no.json"), None).unwrap();
        assert!(!dir.path().join("no.json").exists());
    }
}
