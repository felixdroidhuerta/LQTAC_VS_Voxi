# VS Voxi · contexto para continuar el trabajo

Proyecto de Félix Huerta (felixdroidhuerta), LQTAC Solutions. **Responde siempre en español**, también en los mensajes intermedios.

## Reglas de trabajo con el usuario
- **Avisa antes de recompilar el instalador** (lo pidió expresamente).
- Los cambios van a la rama `tauri`. `main` sigue en la versión 1.0 (Electron) hasta que el usuario dé la 2.0 por buena.
- Copia local del usuario: `C:\Users\Félix Huerta\Documents\LQTAC_VS_Voxi`. Los instaladores van a `release-output\` (está ignorada en git).
- No uses PyTorch en el motor Qwen: todo con OpenVINO en CPU (decisión del usuario).

## Qué es
VS Voxi 2.0.0 es la versión en Tauri 2 y Rust de LQTAC Voice Studio Electron, con Voxi, un asistente con IA local y acceso a las herramientas MCP. Repositorio público: `felixdroidhuerta/LQTAC_VS_Voxi`, rama `tauri`.

| Carpeta | Contenido |
|---|---|
| `src-tauri/` | Núcleo Rust: `tts.rs`, `audio.rs` (FFmpeg), `stt.rs`, `projects.rs`, `components.rs`, `voxi.rs` con `inventory.rs` (lo instalado), `voxi_args.rs` (revisa lo que pide el modelo), `voxi_memory.rs` (lo que aprende), `voxi_guide.rs` (vocabulario y manual de `guia/`, y lo que se resuelve sin el modelo), `voxi_watch.rs` («Te lo enseño»), `voxi_files.rs` (audios adjuntos) `voxi_processes.rs` (procesos de varios pasos) y `voxi_steps.rs` (saca los pasos de una frase: ecualizador, ajustes de efectos, recortes, dividir, unir, formato y etiquetas), `voxi_lines.rs` (varias locuciones en una petición) y `voxi_projects.rs` (guardar y abrir proyectos desde el chat; lo hace la ventana), `mcp_server.rs` (`VS Voxi.exe --mcp`), `mcp_clients.rs` (Claude Code, Claude Desktop y Codex), `webview2.rs` y `lib.rs` (modos sin ventana `--mcp-register=`, `--mcp-unregister=` y `--components-cli=`). |
| `src/` | Interfaz (HTML/JS sin compilar). `tauri-bridge.js` ofrece las APIs antiguas de Electron. `voxi.js` contiene el asistente, los sprites con su coreografía y el botón. `splash.html` es la pantalla de carga. |
| `installer/` | Instalador propio al estilo de LQTAC_Writers, en Tauri, con Voxi como guía. `src-tauri/src/setup.rs` y `ui/`. Lleva el programa dentro (`payload/vsvoxi.zip`) y se copia como `desinstalar.exe`. Antes de abrir ninguna ventana obliga a tener WebView2. |
| `engine-src/qwen/` | Script de Qwen3-TTS solo con OpenVINO GenAI (voces predefinidas CustomVoice y clonación Base) y sus `requirements`. |
| `engine-src/melo/`, `engine-src/stt/` | Scripts, versiones fijas y lista de modelos de MeloTTS/OpenVoice V2 (PyTorch en CPU) y de `lqtac-faster-whisper.exe`. |
| `build/` | `build-installer.ps1` (instalador), `build-qwen-openvino.ps1` (componente Qwen desde cero), `prepare-voxi-module.ps1` (IA de Voxi), `build-stt.ps1`, `build-melo.ps1` y `build-components.ps1` (ZIP por partes y `components.json`). |
| `.github/workflows/` | `windows.yml`: pruebas e instalador en cada push a `tauri`. `components.yml`: construye y publica los componentes al publicar una Release `components-v*`; en un pull request los construye y prueba sin publicar. |
| `docs/` | `manual/` (manual para usuarios: `manual.html` y capturas; `node docs/manual/build.cjs` crea `assets/manual-local.pdf`, que va en el instalador), `MANUAL_TECNICO.md` y `PUBLICAR_COMPONENTES.md`. Hay más contexto en `FUNCIONAMIENTO.md` y `developer.md`. |

## Estado (22/12/2026)
- El instalador `VS_Voxi_Setup_2.0.0.exe` se compila en GitHub Actions. Lleva FFmpeg real 9.1, WebView2, el manual y la conexión MCP. El usuario aún no ha confirmado cómo funciona en Windows.
- Componentes publicados en la Release `components-v2.0.0`:
  - `qwen`: OpenVINO, int8, 2,7 GB.
  - `voxi`: llama.cpp y Qwen3-1.7B Q8, 1,8 GB.
- La descarga e instalación de componentes desde la app **no se ha probado de principio a fin**: el entorno donde se hizo no llegaba a GitHub desde Rust.
- Medido con Qwen CustomVoice en 2 núcleos: PyTorch 36,4 s; OpenVINO int8 16,7 s.
- El panel «Última locución» muestra motor, voz, ejecución y tiempo en la generación normal, en el Clonador y en las voces de Voxi.

- 22/12/2026: el usuario probó la 2.0 en Windows (49 de 58 pruebas) y sus fallos se corrigieron en el PR 3: reproducción, recortes, divisiones, efectos, IDTAG en el mismo archivo, carátula al exportar, fusión en dos canales, guardado de proyectos, zoom, frases enteras al transcribir y manual nuevo. Falta que lo repita con el instalador nuevo.
- «VS Voxi» se lee «Uve Ese Voxi» con voces en español (`tts::speakable`): solo cambia el texto que recibe el motor.
- Los efectos están dos veces, en `audio.rs` (al guardar) y en `rebuildLiveFx` de `src/app.js` (al escuchar): cámbialos a la vez. Los fundidos y el volumen igualado, igual: `fades` y `to_loudness` en `audio.rs`; `fadeLevel` y `followLevels` en `app.js`.

- 25/12/2026: en Windows el cuadro de Voxi se quedaba bloqueado cuando `llama-server` dejaba de contestar. Ahora se vuelve a arrancar, hay botón «Parar» y el motor escribe `motor.log`. Falta saber por qué se para en el PC del usuario: pídele ese archivo si se repite.

- En la interfaz no se puede usar `window.confirm`: en Tauri devuelve una promesa y siempre parece aceptado. Usa `openProjectModal`.

## Pendiente
1. Que el usuario pruebe en Windows el instalador, los componentes (Qwen y Voxi), una voz Qwen y una clonación ("OpenVINO · CPU"), y la conversación con Voxi usando el modelo real. Voxi solo se ha probado con un servidor simulado.
2. Publicar `components-v2.0.1` con los cuatro componentes, siguiendo `docs/PUBLICAR_COMPONENTES.md`. Qwen y Voxi se copian de `components-v2.0.0` (`REUTILIZAR` en `components.yml`). Más adelante, valorar pasar MeloTTS/OpenVoice a OpenVINO.
3. Probar Azure con una clave válida en el PC del usuario. Edge y Matxa ya se han probado contra los servicios reales desde Linux; falta repetirlos en Windows.
4. Cuando el usuario dé por buena la 2.0, llevar `tauri` a `main`.

## Comprobar
```bash
cd src-tauri && cargo test            # 58 + 1 + 3 + 1 + 1 + 1 + 1 + 1 pruebas (necesita ffmpeg)
test/ui-smoke.sh /tmp/shots           # interfaz real (Linux, xvfb)
cd installer/src-tauri && cargo test  # necesita payload/ (ver build/build-installer.ps1)
installer/test/smoke.sh /tmp/inst     # recorrido del instalador (Linux)
```
En Windows: `build\build-installer.ps1` genera `release-output\VS_Voxi_Setup_<versión>.exe`.
