# VS Voxi · funcionamiento, validación y límites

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

**Límites:** el instalador y los scripts PowerShell no se han compilado ni ejecutado en Windows en esta versión. Requisitos: Windows 10 1809 o superior (usa `tar.exe` del sistema) e Inno Setup 6.3+ para compilar.

### Construcción y rendimiento
- `build/build-app.cjs` es incremental y no borra perfiles, muestras ni componentes de un portable ya usado. Prueba con el motor de LQTAC_VS: primera construcción 0,7 s y recompilación sin cambios 0,05 s (Linux; en Windows influye el antivirus).
- El motor base se copia con una lista de lo necesario: 238 MB frente al LQTAC_VS completo con venvs y modelos.
- Un único puente Python que atiende hasta 6 operaciones a la vez; 4 análisis simultáneos pasan en la prueba MCP real. El análisis de onda da los mismos picos que antes en la mitad de tiempo. La lista de proyectos recuerda la duración por fecha de modificación. La conversión por lotes hace 3 archivos a la vez.

### Herramientas que se conservan
Generación, clonador, STT, proyectos, editor (FX, EQ, recortes, división con S, fusión, conversión con todos sus perfiles, IDTAG con carátula), exportación, transcripción a Word/TXT, MCP para Claude y Codex. El servidor MCP se registra ahora como `vs-voxi`, para que conviva con VS Electron.
