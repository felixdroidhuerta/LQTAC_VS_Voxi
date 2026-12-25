# VS Voxi 2 · notas de desarrollo

## Estructura

| Ruta | Qué es |
| --- | --- |
| `src/` | Interfaz (HTML, CSS y JS) y sus recursos (`src/assets`). Tauri la incrusta en el ejecutable. |
| `src/tauri-bridge.js` | Expone `window.voiceStudio`, `window.voxi` y `window.vsComponents` (las mismas APIs de la versión Electron) sobre el comando único `api`. Añade `url` (protocolo de recursos) a cada resultado con `path` y `playable(url)`, que devuelve un blob reproducible. |
| `src/voxi.js`, `src/voxi.css` | Panel de Voxi, coreografía de sprites, botón de asistente y servidores MCP externos. API pública `window.VoxiAssistant.setState/open/close`. |
| `src-tauri/src/lib.rs` | Arranque: ventana principal, ventana de componentes (`--install-components=a,b`), modo `--mcp`, instancia única. |
| `src-tauri/src/api.rs` | Todas las operaciones de la interfaz (`voice:*`, `audio:*`, `stt:*`, `clone:*`, `project:*`, `mcp:*`, `voxi:*`, `components:*`), con diálogos y eventos. |
| `src-tauri/src/paths.rs` | Carpetas (instalado, desarrollo) y `repair_venv_homes`. |
| `src-tauri/src/audio.rs` | FFmpeg: análisis de onda, recortes y FX, fusión, división, perfiles de conversión y paquetes, IDTAG, exportación, velocidad y tono (sustituye a SoX). |
| `src-tauri/src/edge_token.rs` | Token `Sec-MS-GEC` v2 de Edge, copiado de msedge-tts (MIT). |
| `src-tauri/src/tts.rs` | Edge (WebSocket con Sec-MS-GEC), Azure (REST), Matxa (Gradio HTTP), Qwen/Melo/OpenVoice (scripts de sus componentes), perfiles de clonación (`data/voices`), catálogo y estado. |
| `src-tauri/src/stt.rs` | Whisper.cpp y faster-whisper (ejecutables), SRT y exportación TXT/DOCX. |
| `src-tauri/src/projects.rs` | Proyectos `.tacvs` con caché de resúmenes y rutas confinadas a `data/projects`. |
| `src-tauri/src/tools.rs` | Las 21 herramientas MCP con `annotations`, manifiestos para Cinema Studio y lotes por escenas. |
| `src-tauri/src/mcp_server.rs`, `mcp_client.rs`, `mcp_clients.rs` | Servidor stdio, cliente para servidores externos y registro en Claude Code/Codex. |
| `src-tauri/src/qwen_profile.rs` | Convierte un perfil con muestra larga en uno para Qwen3: mejor tramo, WAV a 24 kHz, transcripción y perfil «… Qwen». |
| `src-tauri/src/inventory.rs` | Qué hay instalado de verdad (motores, modelos, perfiles, transcripción, componentes). Va en las instrucciones de Voxi y en `voice_studio_status`. |
| `src-tauri/src/voxi_args.rs` | Corrige y completa los argumentos que propone el modelo (rutas, voces, perfiles, formatos, ajustes no pedidos) antes del permiso, o devuelve el motivo escrito para la persona. |
| `src-tauri/src/voxi_files.rs` | Audios adjuntos en el chat: a cuál se refiere la petición, y nombre del perfil que se crea con ellos. |
| `src-tauri/src/voxi_processes.rs` | Procesos de Voxi: pasos encadenados con nombre, cómo se entienden desde el chat y su ejecución. |
| `src-tauri/src/voxi_memory.rs` | Lo que Voxi aprende (`data/voxi/memory.json`): notas, peticiones aprobadas y voz habitual. |
| `src-tauri/src/voxi.rs` | llama-server, bucle de herramientas, permisos, ajustes y servidores externos. |
| `src-tauri/src/components.rs` | Componentes opcionales desde Releases (SHA-256 por parte y total, ZIP sin rutas peligrosas, sustitución con vuelta atrás). |
| `src-tauri/src/webview2.rs` | Comprueba WebView2 antes de abrir ventanas y, si falta, obliga a instalarlo (lo usa también el instalador). |
| `installer/` | Instalador propio (Tauri): `src-tauri/src/setup.rs` copia el programa, registra Windows, accesos y MCP, descarga componentes con `VS Voxi.exe --components-cli=…` y desinstala; `ui/` es la ventana con Voxi. Recorrido automático: `installer/test/smoke.sh`. |
| `build/` | `build-installer.ps1`, `build-components.ps1` y `prepare-voxi-module.ps1`. |

## Disposición instalada

```
VS Voxi.exe · build-info.json · docs/manual.pdf · tools/ffmpeg/ffmpeg.exe
engine/      solo componentes: app/<script>.py, runtime/.venv_qwen|.venv_melo|openvoice|.nltk_data|hf_cache, tools/python/Python311|Python312, tools/sox
voxi/        componente IA: voxi.json {version, engine, runtime, model, context}, runtime/, models/, licenses/
components/  <id>.json con las rutas exactas de cada componente
data/        projects/, outputs/, voices/ (profiles.json y samples/), stt/, mcp/, voxi/
```

Variables útiles: `VSVOXI_ROOT` (raíz), `LQTAC_VOICE_SOURCE_ROOT` (motor), `LQTAC_VOICE_DATA_ROOT` (datos), `VSVOXI_FFMPEG`, `VOXI_ROOT` y `VOXI_LLAMA_URL` (servidor compatible con OpenAI en lugar del llama-server del componente).

Los perfiles de clonación antiguos (`engine/config/voice_profiles.json`) se siguen leyendo. Al guardar uno nuevo pasan a `data/voices/profiles.json`.

## Sprites de Voxi

`src/assets/voxi/<estado>.webp`: tira de 4 fotogramas de 224 px (de la expresión neutra a la completa). La coreografía está en `CHOREO` (`src/voxi.js`):

| Estado | Entrada | Se queda en | Salida / repetición |
|---|---|---|---|
| idle | 0 | 0 | parpadeo (2→0) cada 6–11 s |
| escuchando | 0→1→2 | 2 (ala en la oreja) | 3 al salir |
| pensando | 0→3 | 3 | ala 2↔3 cada 3,5–5,5 s |
| procesando | 0→1 | — | 1-2-3-2 mientras trabaja |
| hablando | — | — | 0-1-2-3-2-1 mientras habla; 0 al salir |
| exito, aviso, error | 0→3 | 3 | — |
| durmiendo | 0→3 | 3 | 2→1→0 al despertar |

Pedir el mismo estado otra vez no repite el gesto. Con «reducir movimiento» se muestra directamente la pose final.

## Audio en la interfaz

El reproductor de WebKitGTK (Linux) no abre el protocolo `asset://`, y en todas las plataformas el audio de otro origen deja mudo el Web Audio de los FX en tiempo real. Por eso los audios se cargan con `fetch` y se reproducen como `blob:` (`voiceStudio.playable`).

## Pruebas

- `cargo test` (en `src-tauri/`): 17 unitarias, más `tests/mcp.rs` (el EXE real en `--mcp` con FFmpeg: 21 herramientas, análisis en paralelo, pack Asterisk, división, FX, rutas fuera de proyectos, herramienta inexistente, recurso y método desconocido), `tests/voxi.rs` (modelo simulado: lectura automática, permiso, rechazo, `<tool_call>` en texto, herramienta inventada y un servidor MCP externo real: el propio EXE) y `tests/components.rs` (GitHub local: instalación y desinstalación, parte alterada, versión mínima).
- `test/ui-smoke.sh`: la app real con Xvfb, `VSVOXI_SMOKE=test/ui-smoke.js` (solo en compilación de desarrollo) y `test/fake_llama_server.py`.
