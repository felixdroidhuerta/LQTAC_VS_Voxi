# Diagnóstico

## Falta FFmpeg o un motor local

Comprueba `voice_studio_status`: `ready` indica si hay FFmpeg (en `tools/ffmpeg` junto al EXE). Qwen, MeloTTS, OpenVoice y la clonación necesitan su componente opcional (Configuración → Componentes); `voice_catalog` marca cada motor con `available`.

## Un motor aparece no disponible

No intentes generarlo. Consulta `voice_catalog` y elige otro motor o informa al usuario del runtime/modelo que falta. Azure requiere clave y región. Edge y Matxa requieren Internet.

## La generación tarda

Qwen y los clonadores pueden cargar modelos grandes. En lotes usa `voice_generate_batch` y consulta `voice_job_status`; no reinicies el servidor mientras el trabajo esté activo.

## El audio no encaja en la escena

Consulta su duración real. Ajusta velocidad dentro de valores moderados o reformula el texto con autorización. Mantén el mismo motor, modelo y voz para conservar continuidad.

## Cinema Studio no encuentra el audio

Usa siempre la ruta absoluta `audio_path` devuelta por Voice Studio. Importa el archivo antes de insertarlo en una pista.


## El cliente no conecta con el servidor MCP

Si `/mcp` muestra `vs-voxi` como fallido o *connection closed*, casi siempre es la ruta del EXE o falta el argumento `--mcp`. Comprueba que el EXE existe con `Test-Path -LiteralPath`. Si el nombre de usuario de Windows contiene un espacio de no separación (U+00A0), una ruta escrita o pegada a mano no coincide con la real: regístralo desde **Configuración → Configurar conexión MCP** o sigue `mcp/CONFIGURACION.md`. Tras cualquier cambio, abre una sesión nueva del cliente.
