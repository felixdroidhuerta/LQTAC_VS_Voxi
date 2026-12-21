# Conectar el MCP de VS Voxi

VS Voxi incluye un servidor MCP local por `stdio`: el propio ejecutable con el argumento `--mcp`. No necesita Node, Python ni que la app esté abierta, y no abre ninguna ventana.

En todas las opciones hace falta la **ruta absoluta** de la carpeta de instalación, que llamaremos `<VSVOXI>` (por defecto `%LOCALAPPDATA%\Programs\VS Voxi`, la carpeta que contiene `VS Voxi.exe`).

## Opción 1 · Desde la propia aplicación (recomendada)

1. Abre VS Voxi → **Configuración** → **Configurar conexión MCP**.
2. El diálogo muestra si `vs-voxi` ya está registrado en Claude Code y en Codex (*Registrado*, *Registrado con otras rutas*, *No registrado*).
3. Elige el cliente en **Configuración para** y pulsa **Registrar en Claude Code** / **Registrar en Codex**. La app escribe la ruta real del EXE y guarda antes una copia `*.bak-vsvoxi`.
4. Abre una **sesión nueva** del cliente: los servidores MCP se cargan al iniciar sesión.

El instalador también ofrece registrarlo en Claude Code (casilla desmarcada por defecto).

## Opción 2 · Claude Code (comando)

```powershell
claude mcp add vs-voxi --scope user -- "<VSVOXI>\VS Voxi.exe" --mcp
```

Comprueba la conexión en una sesión nueva con `/mcp`.

## Opción 3 · JSON (Claude Code, Claude Desktop u otros clientes)

```json
{
  "mcpServers": {
    "vs-voxi": { "type": "stdio", "command": "<VSVOXI>\\VS Voxi.exe", "args": ["--mcp"] }
  }
}
```

Añade solo la clave `vs-voxi` y conserva los demás servidores.

## Opción 4 · Codex

```toml
[mcp_servers.vs-voxi]
command = '<VSVOXI>\VS Voxi.exe'
args = ['--mcp']
startup_timeout_sec = 30
tool_timeout_sec = 180
```

## Usuarios con caracteres especiales en la ruta

Algunos perfiles de Windows tienen en el nombre un **espacio de no separación** (U+00A0). A simple vista es igual que un espacio, pero una ruta escrita o pegada a mano deja de existir y el servidor no arranca. Usa el botón **Registrar** de la app o construye la ruta en PowerShell:

```powershell
$p = Join-Path $env:LOCALAPPDATA 'Programs\VS Voxi'
claude mcp add vs-voxi --scope user -- "$p\VS Voxi.exe" --mcp
```

## Comprobación

En una sesión nueva deben aparecer `voice_studio_status`, `voice_catalog`, `voice_generate_audition`, `voice_generate_narration`… y los recursos `voice-studio://manual/...`.

Prueba manual (se queda esperando en silencio; ciérralo con Ctrl+C):

```powershell
& "<VSVOXI>\VS Voxi.exe" --mcp
```

## Voxi y otros servidores MCP

Voxi ya usa estas herramientas dentro de la app. En **Configuración → Servidores MCP de Voxi** puedes darle además las de otros programas (por ejemplo Cinema Studio) con el mismo formato `mcpServers`; **Copiar los de Claude Code** las importa de `~/.claude.json`.
