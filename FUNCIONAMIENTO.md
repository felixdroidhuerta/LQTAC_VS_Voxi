# VS Voxi · funcionamiento, validación y límites

## 2.0.0 · 21/12/2026 · Tauri y Rust (rama `tauri`)

### Base nativa
- Un ejecutable Rust con la interfaz incrustada (WebView2). Sin Electron, Node ni Python: Edge (WebSocket con token Sec-MS-GEC), Azure (REST), Matxa (Gradio HTTP), audio con FFmpeg, STT con los ejecutables de Whisper.cpp y faster-whisper, proyectos, MCP y Voxi en Rust.
- La interfaz no cambia: `src/tauri-bridge.js` ofrece las mismas APIs que el preload de Electron.
- Servidor MCP: `VS Voxi.exe --mcp` (registro como `vs-voxi`, sin `ELECTRON_RUN_AS_NODE`).
- Qwen, MeloTTS, OpenVoice y la clonación usan los scripts y el Python de sus componentes; la velocidad y el tono, que antes aplicaba SoX, los aplica ahora FFmpeg (misma escala: 1 Hz = 10 cents).
- Los perfiles de clonación pasan a `data/voices` (se siguen leyendo los antiguos).
- Instalador propio al estilo de Writers, con Voxi como guía (sustituye a Inno Setup): bienvenida, carpeta y accesos, componentes opcionales (comprueba en GitHub cuáles están publicados), conexión MCP con Claude Code, Claude Desktop y Codex, instalación y listo. Actualiza encima de la instalación anterior y la desinstalación quita el MCP y pregunta por los datos.
- WebView2 obligatorio: el instalador y VS Voxi lo comprueban antes de abrir ninguna ventana y, si falta, lo instalan con el instalador oficial de Microsoft; si no se instala, no continúan.
- Corregido: el instalador compilado en GitHub llevaba el acceso directo de Chocolatey en lugar de `ffmpeg.exe` (8 MB en total). Ahora lleva el programa real y el script falla si recibe un acceso directo.

### Clonación con OpenVINO y panel «Última locución»
- Qwen3 Base clona siempre con OpenVINO en CPU (`--backend openvino-cpu`, modelo en `engine/runtime/models/qwen3-base-openvino`), según `docs/QWEN_OPENVINO_Y_PANEL.md` de LQTAC_VS_Electron. El script y la exportación del modelo vienen de LQTAC_VS, rama `feature/qwen-openvino`; el componente Qwen incluye ya la carpeta del modelo.
- Al guardar un perfil se prepara `samples/<perfil>_Qwen_OpenVINO_12s.wav` (mono, 24 kHz, PCM 16) y se valida la duración (3–12,5 s). Se rechaza con un mensaje claro la clonación con muestras fuera de ese rango.
- Cada generación devuelve `engine_label`, `voice`, `backend` (de la línea `LQTAC_BACKEND=` de los scripts locales; en los servicios en línea, el servicio) y `elapsed_seconds`. El panel «Última locución» los muestra para la generación normal, el Clonador y las voces que genera Voxi.
- Ampliado después: las voces predefinidas (Qwen3 CustomVoice) también van con OpenVINO GenAI 2026.5.1 (`speaker`, `language`, `instruct`), así que el componente Qwen ya no lleva PyTorch. Script propio en `engine-src/qwen/qwen_local_generate.py` (openvino-genai, numpy y soundfile). Modelos exportados en int8 con optimum-intel 2.4.0 + PyTorch 2.11 CPU en un entorno aparte (`build/build-qwen-openvino.ps1`).
- Medido aquí (2 núcleos, frase de 6 s): CustomVoice con PyTorch 36,4 s; con OpenVINO 22,4 s (fp32) y 16,7 s (int8). Modelos int8: 1,4 GB cada uno; entorno de Python con OpenVINO: 282 MB. Transcripciones con Whisper correctas en todos los casos, también la voz clonada generada a través de VS Voxi.
- La acción **Componentes** (`.github/workflows/components.yml`, etiqueta `components-v*`) construye en Windows y publica los componentes `qwen` (OpenVINO) y `voxi` (llama.cpp + Qwen3-1.7B Q8 oficial). Desde `components-v2.0.1` añade `stt` (Whisper.cpp y faster-whisper) y `melo` (MeloTTS y OpenVoice V2 con PyTorch), y copia Qwen y Voxi de la Release indicada en `REUTILIZAR`.
- OpenVoice V2 sigue con PyTorch.

### Voxi
- Botón de asistente flotante (diseño de `Voxi-boton-animado.html`): abre y cierra el panel, «!» dorado cuando espera permiso y anillo que gira mientras trabaja.
- Sprites animados de 4 fotogramas con coreografía: cada gesto una vez y pose final; repetición solo en «trabajando» y «hablando»; gesto de salida al cambiar de estado (ver developer.md).

**Validación:** `cargo test` (22 pruebas, todas en verde en Linux) y `test/ui-smoke.sh` con la app real: audio activo reproducible, análisis por Voxi, permiso, conversión autorizada con su tarjeta de audio y botón de asistente con aviso. La coreografía se ha comprobado fotograma a fotograma.

**Límites:** no se ha compilado ni ejecutado en Windows desde aquí (la acción **Windows** de GitHub lo hace). Edge y Matxa se han probado contra los servicios reales desde Linux; Azure, solo hasta el rechazo de una clave falsa (401): falta generar con una clave válida. Edge exige desde octubre de 2026 el token `Sec-MS-GEC` v2 (`edge_token.rs`) con el prefijo `2-` en la versión. Si vuelve a responder 403, compara `edge_token.rs` y `CHROMIUM_FULL` (`tts.rs`) con la última versión de `edge-tts`. Voxi sigue sin probarse con el modelo real.

## 1.0.0 · 21/12/2026

### Voxi, asistente con IA local
- Panel flotante (botón Voxi de la barra superior o «Voxi · asistente» en el menú). Se arrastra, no bloquea la app y se cierra con Esc.
- Modelo local con llama.cpp + Qwen3, sin pensamiento (`enable_thinking: false`), con 8192 de contexto por defecto (`context` en `voxi.json`). Solo escucha en 127.0.0.1.
- Usa las herramientas MCP de Voice Studio dentro de la app. Lo que solo lee (estado, catálogo, análisis, perfiles, proyectos, progreso de lotes) se ejecuta solo. Lo que crea archivos (pruebas, narraciones, lotes, transcripción, conversión, fusión, división, edición) muestra una tarjeta con «Hacer» y «No». Borrar proyectos, guardar proyectos y crear perfiles de clonación no están disponibles para Voxi.
- Conoce el audio activo, la pantalla y el nombre del proyecto. Los audios nuevos aparecen con «Abrir en el editor» (los carga como toma) y «Mostrar archivo».
- Expresiones: dormido (sin IA), listo, escuchando (mientras escribes), pensando, trabajando, permiso, hecho, error y hablando.
- Opcional: lee las respuestas en voz alta con Edge TTS (es-ES-ElviraNeural, +6 %, +18 Hz). Solo guarda la última frase.
- Servidores MCP externos en Configuración → Servidores MCP de Voxi, con importación desde Claude Code. Se validan el nombre, `command` y `args`; `vs-voxi` y `voice-studio` no se pueden añadir porque ya están dentro.

**Validación:** `test/voxi.test.cjs` comprueba con un modelo simulado la lectura automática, el permiso antes de generar, el rechazo, «no preguntar más», `<tool_call>` en texto, una herramienta inventada, el caso sin componente y un servidor MCP externo real. `test/ui-smoke.cjs` comprueba con Electron real el análisis del audio activo y una conversión autorizada que termina en una tarjeta de audio.

**Límites:** no se ha probado con el modelo real en esta versión: no estaba disponible en el entorno de desarrollo. Un modelo de 1,7B se equivoca más que el Qwen3-4B de Qbit al elegir herramientas. Si pasa, prepara el módulo con `-FromQbit`.

### Componentes opcionales e instalador
- El instalador (Inno Setup, por usuario, sin administrador) trae la app y el motor base: Edge, Azure, Matxa, editor y FFmpeg. Tipos de instalación: Base, Recomendada (+ IA de Voxi), Completa y Personalizada. Al terminar, `VS Voxi.exe --install-components=…` descarga lo elegido en una ventana con progreso. Si falla o no hay conexión, se instala luego desde Configuración.
- Componentes: Qwen3 TTS y clonación (`.venv_qwen`, Python 3.12, modelos Qwen3-TTS), MeloTTS y OpenVoice V2 (`.venv_melo`, checkpoints, NLTK, BERT), STT (Whisper.cpp, faster-whisper y modelos uno a uno) e IA de Voxi.
- Cada parte y el total se comprueban con SHA-256 antes de tocar nada. Si algo falla, vuelve lo anterior. Desinstalar un componente borra solo las rutas que anotó al instalarse.
- El desinstalador cierra los procesos que se ejecutan desde la carpeta de instalación, borra los componentes y las cachés, y pregunta si conservar proyectos, audios y perfiles de voz.
- Opción para registrar el MCP en Claude Code durante la instalación (desmarcada por defecto).

**Validación:** `test/components.test.cjs` (instalación y desinstalación reales, parte alterada, paquete incompleto, versión mínima, rutas maliciosas y origen no permitido).

**Límites:** el instalador y los scripts PowerShell no se han compilado ni ejecutado en Windows en esta versión. Requisitos: Windows 10 1809 o superior (usa `tar.exe` del sistema).

### Construcción y rendimiento
- `build/build-app.cjs` es incremental y no borra perfiles, muestras ni componentes de un portable ya usado. Prueba con el motor de LQTAC_VS: primera construcción 0,7 s y recompilación sin cambios 0,05 s (Linux; en Windows influye el antivirus).
- El motor base se copia con una lista de lo necesario: 238 MB frente al LQTAC_VS completo con venvs y modelos.
- Un único puente Python que atiende hasta 6 operaciones a la vez; 4 análisis simultáneos pasan en la prueba MCP real. El análisis de onda da los mismos picos que antes en la mitad de tiempo. La lista de proyectos recuerda la duración por fecha de modificación. La conversión por lotes hace 3 archivos a la vez.

### Herramientas que se conservan
Generación, clonador, STT, proyectos, editor (FX, EQ, recortes, división con S, fusión, conversión con todos sus perfiles, IDTAG con carátula), exportación, transcripción a Word/TXT, MCP para Claude y Codex. El servidor MCP se registra ahora como `vs-voxi`, para que conviva con VS Electron.
