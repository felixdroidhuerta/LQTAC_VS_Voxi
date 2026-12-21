//! Registro del servidor MCP de VS Voxi en Claude Code (~/.claude.json) y Codex (~/.codex/config.toml).
use crate::util::{err, R};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const NAME: &str = "vs-voxi";

fn home() -> PathBuf { std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")) }
pub fn claude_file() -> PathBuf { home().join(".claude.json") }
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
    json!({ "claude": claude, "codex": codex })
}

fn write_safely(file: &Path, text: &str) -> R<()> {
    if let Some(dir) = file.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
    if file.exists() { std::fs::copy(file, format!("{}.bak-vsvoxi", file.display())).map_err(|e| e.to_string())?; }
    let temp = PathBuf::from(format!("{}.tmp-vsvoxi", file.display()));
    std::fs::write(&temp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, file).map_err(|e| e.to_string())
}

pub fn install(target: &str, command: &Path) -> R<PathBuf> {
    let cfg = config(command);
    match target {
        "claude" => {
            let file = claude_file();
            let mut data = match std::fs::read_to_string(&file) { Ok(t) => serde_json::from_str::<Value>(&t).map_err(|_| format!("No se puede leer {}: no es JSON válido.", file.display()))?, Err(_) => json!({}) };
            if !data["mcpServers"].is_object() { data["mcpServers"] = json!({}); }
            data["mcpServers"][NAME] = cfg["entry"].clone();
            write_safely(&file, &serde_json::to_string_pretty(&data).unwrap())?;
            Ok(file)
        }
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
}
