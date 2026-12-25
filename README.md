# VS Voxi 2 · Voice Studio by LQTAC

<img src="src/assets/voxi-icon.png" alt="Voxi" width="120" align="right" />

VS Voxi es Voice Studio con **Voxi**, un asistente con IA local que habla contigo por escrito y usa las herramientas del programa por ti. La versión 2 está hecha con **Tauri y Rust**: un solo ejecutable nativo con la interfaz dentro, **sin Electron, sin Node y sin Python** en la base.

Conserva todas las herramientas: generación con Edge, Azure, Qwen, MeloTTS y Matxa; clonador; STT; editor con FX, EQ, recortes, división, fundidos, volumen igualado y silencios; fusión; conversión con todos los perfiles, incluidos los de Asterisk; IDTAG con carátula; proyectos `.tacvs` y servidor MCP para Claude y Codex.

## Qué cambia frente a la 1.0 (Electron)

| | 1.0 · Electron | 2.0 · Tauri/Rust |
|---|---|---|
| Interfaz | Chromium + Node incluidos (~240 MB) | WebView2 de Windows (ya está en el sistema) |
| Lógica | `main.cjs` + puente Python (`voice_bridge.py`) | Un ejecutable Rust (`src-tauri/`) |
| Edge TTS | Paquete Python `edge-tts` | Protocolo propio en Rust (WebSocket) |
| Azure | SDK de Python | API REST |
| Matxa | `gradio_client` (Python) | API HTTP de Gradio |
| Audio (onda, FX, conversión, IDTAG) | Python + FFmpeg | Rust + FFmpeg |
| Velocidad/tono de Qwen y Melo | SoX | FFmpeg |
| Servidor MCP | `ELECTRON_RUN_AS_NODE` + `server.cjs` | `VS Voxi.exe --mcp` |
| Python | Siempre (3.11 y 3.12, tres entornos) | Solo dentro de los componentes Qwen y MeloTTS |

Qwen3-TTS, MeloTTS, OpenVoice y faster-whisper siguen siendo componentes opcionales que traen su propio Python. Son la siguiente fase de la migración (Qwen3-TTS en GGUF con GGML; Kokoro o Piper con sherpa-onnx).

## Voxi

- **Botón de asistente** flotante, abajo a la derecha. Muestra «!» cuando Voxi espera tu permiso y un anillo que gira mientras trabaja.
- **Animaciones con sentido**: cada gesto se hace una vez y Voxi se queda en la pose final (escuchar, pensar, avisar, celebrar, dormirse). Solo «trabajando» y «hablando» se repiten, y solo mientras dura la acción. Al cambiar de estado hace el gesto de salida (por ejemplo, despertarse al revés de dormirse).
- Modelo local con llama.cpp + Qwen3, como Qbit. También puede usar cualquier servidor compatible con OpenAI con `VOXI_LLAMA_URL`.
- Usa las 21 herramientas MCP de Voice Studio y las de otros servidores MCP. Lo que solo lee se ejecuta solo; antes de crear archivos te pide permiso. Genera varias locuciones de una vez, guarda y abre proyectos y pone carátulas; no puede borrar proyectos.

## Desarrollo

Requisitos: Rust estable. En Linux, además, WebKitGTK 4.1 (`libwebkit2gtk-4.1-dev`).

```powershell
cd src-tauri
cargo run                 # la app (en desarrollo, el motor antiguo se busca en ..\LQTAC_VS)
cargo run -- --mcp        # el servidor MCP por stdio
cargo test                # 22 pruebas: unitarias, MCP real, Voxi con servidor MCP externo y componentes
```

`test/ui-smoke.sh` abre la app real (Linux, Xvfb), habla con Voxi usando un modelo simulado y guarda capturas.

## Publicar

```powershell
build\build-installer.ps1                     # → release-output\VS_Voxi_Setup_<versión>.exe (y la carpeta portable)
build\prepare-voxi-module.ps1 -FromQbit <carpeta qbit de Cinema Studio>
build\build-components.ps1 -Version 2.0.0 -Stt <carpeta data\stt> -Voxi voxi-module
gh release create components-v2.0.0 --repo felixdroidhuerta/LQTAC_VS_Voxi output\components-2.0.0\*
```

La acción **Windows** de GitHub (`.github/workflows/windows.yml`) pasa las pruebas y genera el instalador en `windows-latest`.

`developer.md` explica la arquitectura y `FUNCIONAMIENTO.md` recoge lo que hace cada función, cómo se ha validado y sus límites.
