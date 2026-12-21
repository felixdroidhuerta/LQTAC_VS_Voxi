# VS Voxi · notas de desarrollo

## Estructura

| Ruta | Qué es |
| --- | --- |
| `main.cjs` | Proceso principal: ventanas, IPC, proyectos, diálogos. Modo instalador con `--install-components=a,b`. |
| `preload.cjs` | API para la interfaz: `window.voiceStudio`, `window.voxi`, `window.vsComponents`. |
| `core/paths.cjs` | Resuelve carpetas para la app, el MCP y Voxi (instalado, portable antiguo y desarrollo). `repairVenvHomes` corrige `pyvenv.cfg` cuando el motor cambia de carpeta. |
| `core/python-bridge.cjs` | Puente JSON-lines con `backend/voice_bridge.py`, compartido por todos. |
| `core/components.cjs` | Componentes opcionales: consulta de Releases, descarga por partes, SHA-256, extracción con `tar`, sustitución atómica con vuelta atrás, marcas en `components/<id>.json` y desinstalación. |
| `core/voxi-service.cjs` | Voxi: `llama-server` (`--jinja`, puerto libre en 127.0.0.1, PID para cerrar huérfanos), bucle de herramientas, permisos, servidores MCP externos y ajustes. |
| `mcp/tools.cjs` | Las 18 herramientas de Voice Studio con `annotations` (`readOnlyHint` y `destructiveHint`). Las usan `mcp/server.cjs` y Voxi. |
| `mcp/server.cjs` | Servidor MCP stdio. Los errores de herramienta se devuelven como `isError`. |
| `mcp/client.cjs` | Cliente MCP stdio mínimo para los servidores externos de Voxi. |
| `backend/voice_bridge.py` | Motor de voz. Atiende las operaciones en un `ThreadPoolExecutor`; la escritura de perfiles va en serie y el catálogo Edge se cachea. |
| `src/voxi.js`, `src/voxi.css` | Panel de Voxi. Usa funciones globales de `app.js` (`loadAudioInEditor`, `addAudioTake`, `currentAudioPath`, `currentScreen`, `showScreen`, `focusEditor`). |
| `src/components.js` | Configuración → Componentes. `src/setup.html` es la ventana del modo instalador. |
| `assets/voxi/*.webp` | Sprites a 256 px (idle, escuchando, pensando, procesando, hablando, exito, aviso, error, durmiendo). |
| `build/` | `build-app.cjs`, `build-components.ps1`, `prepare-voxi-module.ps1` y `build-installer.ps1`. |
| `installer/VS_Voxi.iss` | Inno Setup 6.3+, instalación por usuario. |

## Disposición instalada

```
VS Voxi.exe, resources/app/ (este repositorio)
engine/      motor Python base: app/, config/, tools/ (ffmpeg sin ffplay, sox, Python311), runtime/.venv
             + componentes: runtime/.venv_qwen, .venv_melo, openvoice, .nltk_data, hf_cache/hub/…, tools/python/Python312
voxi/        componente IA: voxi.json {version, engine, runtime, model, context}, runtime/, models/, licenses/
data/        projects/, outputs/, stt/ (componente STT), mcp/, voxi/ (settings.json, mcp-servers.json)
components/  <id>.json con las rutas exactas que instaló cada componente
```

Con el motor instalado, el puente fija `HF_HOME` en `engine/runtime/hf_cache`, para que los modelos de Hugging Face viajen con la app y se borren al desinstalarla. En desarrollo se respeta la caché del usuario.

## Componentes y Releases

- Etiqueta `components-vX.Y.Z` con el manifiesto `components.json` (`schema: vs-voxi.components.v1`) y las partes `<id>-<versión>.zip.NNN`.
- `validateManifest` rechaza ids desconocidos, tamaños que no cuadran, nombres de parte raros y rutas fuera de `ALLOWED_PREFIXES` (venvs opcionales, hf_cache, openvoice, nltk, Python312, `data/stt/…` y `voxi`). Los modelos STT van uno a uno, para que desinstalar no borre modelos añadidos a mano.
- Solo se descarga de `github.com` y `githubusercontent.com`, por HTTPS. Antes de sustituir se detiene lo que usa los archivos: `voxi` para el motor de IA y el puente Python para el resto.

## Voxi

- Recibe las herramientas en formato OpenAI. Oculta `voice_project_delete`, `voice_save_clone_profile` y `voice_project_save`, y quita los campos de Cinema Studio y los ajustes finos para ahorrar contexto con un modelo pequeño.
- Las herramientas con `readOnlyHint` se ejecutan solas. Las demás devuelven `pending` y esperan a `voxi:confirm`. «No preguntar más» vale solo para esa herramienta en esa conversación, y nunca para las destructivas.
- Entiende `tool_calls` y también `<tool_call>{…}</tool_call>` escrito en el texto. Como mucho hace 6 rondas por petición. Los resultados se recortan a unos 1800 caracteres (el catálogo se resume). La historia guarda unas 14 entradas.
- Si algo falla a mitad, `sealDangling` da un resultado a cada llamada anunciada, para que la conversación siga siendo válida.
- Servidores externos: `data/voxi/mcp-servers.json` (formato `mcpServers`). Sus herramientas se llaman `<servidor>__<herramienta>`, con un máximo de 25 por servidor. Piden permiso salvo `readOnlyHint: true`.

## Pruebas

- `pnpm test` (`node --test test/*.test.cjs`): rutas, componentes (instalación real con `tar` y GitHub simulado, SHA-256 alterado, rutas maliciosas, versión mínima), MCP real contra el motor Python (se salta si no hay motor) y bucle de Voxi con llama-server simulado (permisos, rechazo, `<tool_call>`, herramienta inventada, servidor MCP externo de verdad).
- `electron test/ui-smoke.cjs`: arranca la app completa con un llama-server simulado (`test/fixtures/fake-llama-server.cjs`), habla con Voxi, autoriza una conversión y guarda capturas en `VS_VOXI_SHOTS`.
- Motor de pruebas: `VS_VOXI_TEST_ENGINE` apunta a un LQTAC_VS con `runtime/.venv` y `tools/ffmpeg/bin/ffmpeg.exe`. En Linux sirven un venv y un enlace a ffmpeg.
