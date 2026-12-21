# Publicar los componentes de VS Voxi 2.0.0

Instrucciones para un asistente con acceso a GitHub con la cuenta `felixdroidhuerta` (ChatGPT, Codex u otro). El objetivo es publicar en GitHub los componentes opcionales de VS Voxi, para que el instalador y la aplicación puedan descargarlos.

Todo el código ya está en la rama `tauri` del repositorio. **No hace falta cambiar código** para publicar. Solo hay que hacer los pasos 1 y 2, vigilar el paso 3 y comprobar el paso 4.

## Contexto

| Dato | Valor |
|---|---|
| Repositorio | `felixdroidhuerta/LQTAC_VS_Voxi` |
| Rama | `tauri` (commit `ccb2677` o posterior) |
| Etiqueta y Release | `components-v2.0.0` |
| Acción de GitHub | `.github/workflows/components.yml` (nombre «Componentes») |
| Componentes | `qwen` (Qwen3-TTS con OpenVINO en CPU, sin PyTorch) y `voxi` (llama.cpp + Qwen3-1.7B) |
| Tamaño aproximado | Unos 4–5 GB en total, en partes de 1 GB |
| Duración | En torno a una hora (límite: 180 minutos) |

### Cómo funciona

1. Al **publicar** una Release cuya etiqueta empieza por `components-v`, se lanza la acción «Componentes» en `windows-latest`. Un borrador (draft) no la lanza.
2. La acción prepara los componentes y los sube como archivos de esa misma Release:
   - `build/build-qwen-openvino.ps1`: Python 3.12, entorno sin PyTorch, exportación de los modelos Qwen3-TTS CustomVoice y Base a OpenVINO en int8, y prueba de generación.
   - `build/prepare-voxi-module.ps1`: llama.cpp CPU x64 y el modelo `Qwen/Qwen3-1.7B-GGUF` (`Qwen3-1.7B-Q8_0.gguf`).
   - `build/build-components.ps1`: empaqueta en ZIP por partes y escribe `components.json`.
3. VS Voxi (Configuración › Componentes) y su instalador leen las Releases **sin iniciar sesión**, en `https://api.github.com/repos/felixdroidhuerta/LQTAC_VS_Voxi/releases`. Buscan la Release más reciente que:
   - tenga etiqueta `components-v*`;
   - no sea borrador ni prerelease;
   - contenga `components.json`.

   Por eso **el repositorio tiene que ser público**: si es privado, no ven nada.

## Paso 1 · Hacer público el repositorio

> Esto deja todo el código del repositorio a la vista de cualquiera. El propietario ya lo ha decidido así.

Con GitHub CLI:

```bash
gh repo edit felixdroidhuerta/LQTAC_VS_Voxi --visibility public --accept-visibility-change-consequences
```

O en la web: **Settings › General › Danger Zone › Change visibility › Change to public**.

Para comprobarlo, esta consulta **sin token** debe responder `200`:

```bash
curl -s -o /dev/null -w '%{http_code}\n' https://api.github.com/repos/felixdroidhuerta/LQTAC_VS_Voxi
```

## Paso 2 · Crear y publicar la Release `components-v2.0.0`

Créala **sin archivos**: los sube la acción. Debe apuntar a la rama `tauri`, y **no** puede ser borrador ni prerelease.

```bash
gh release create components-v2.0.0 \
  --repo felixdroidhuerta/LQTAC_VS_Voxi \
  --target tauri \
  --title "Componentes 2.0.0" \
  --notes "Componentes opcionales de VS Voxi: Qwen3-TTS con OpenVINO en CPU (voces y clonación, sin PyTorch) e IA de Voxi (llama.cpp + Qwen3-1.7B). Los archivos los sube la acción «Componentes» al terminar."
```

En la web: **Releases › Draft a new release**. Etiqueta: `components-v2.0.0`, con «Create new tag on publish». Target: `tauri`. Título: «Componentes 2.0.0». Por último, **Publish release**.

## Paso 3 · Vigilar la acción «Componentes»

```bash
gh run list --repo felixdroidhuerta/LQTAC_VS_Voxi --workflow components.yml --limit 3
gh run watch <id> --repo felixdroidhuerta/LQTAC_VS_Voxi
```

Pasos del trabajo, en orden:

1. Versión
2. Qwen3-TTS con OpenVINO
3. IA de Voxi
4. Empaquetar
5. Publicar

El paso «Qwen3-TTS con OpenVINO» es el más largo, porque descarga PyTorch y los modelos y los exporta.

Si falla, consulta el registro con:

```bash
gh run view <id> --repo felixdroidhuerta/LQTAC_VS_Voxi --log-failed
```

Después, sigue la tabla «Si algo falla».

## Paso 4 · Comprobar el resultado

1. La Release debe tener estos archivos:
   - `components.json`
   - `qwen-2.0.0.zip.001`, `.002`… (unos 3 GB en total)
   - `voxi-2.0.0.zip.001`, `.002` (unos 1,9 GB)

   ```bash
   gh release view components-v2.0.0 --repo felixdroidhuerta/LQTAC_VS_Voxi --json assets --jq '.assets[] | "\(.name) \(.size)"'
   ```

2. `components.json` debe tener:
   - `"schema": "vs-voxi.components.v1"`;
   - `"version": "2.0.0"` y `"minAppVersion": "2.0.0"`;
   - dos componentes, con `id` `qwen` y `voxi`.

   Cada parte de `parts` debe tener el mismo `size` que el archivo publicado: si no coincide, VS Voxi lo rechaza.

   ```bash
   gh release download components-v2.0.0 --repo felixdroidhuerta/LQTAC_VS_Voxi --pattern components.json --output - | python -m json.tool
   ```

3. Las rutas de `qwen` deben ser exactamente estas:
   - `engine/app/qwen_local_generate.py`
   - `engine/runtime/.venv_qwen`
   - `engine/tools/python/Python312`
   - `engine/runtime/models/qwen3-customvoice-openvino`
   - `engine/runtime/models/qwen3-base-openvino`

   Las de `voxi` deben ser solo `voxi`.

4. Acceso **sin token**: la lista de Releases debe incluir `components-v2.0.0`.

   ```bash
   curl -s https://api.github.com/repos/felixdroidhuerta/LQTAC_VS_Voxi/releases | python -c "import sys,json; print([r['tag_name'] for r in json.load(sys.stdin)])"
   ```

Si todo está bien, el usuario lo comprueba así:
- en el instalador `VS_Voxi_Setup_2.0.0.exe`, las tarjetas de componentes ya no dicen «Aún no publicado»;
- en VS Voxi, Configuración › Componentes permite instalar Qwen y la IA de Voxi.

## Si algo falla

| Paso | Síntoma | Causa probable y solución |
|---|---|---|
| Versión / la acción no arranca | No aparece ninguna ejecución de «Componentes» | La Release es un borrador o prerelease, o la etiqueta no empieza por `components-v`. Publícala como Release normal. |
| Qwen3-TTS con OpenVINO | Fallo al descargar `python/<versión>` de nuget.org | Versión de Python no disponible en NuGet. Pasa `-PythonVersion` con otra 3.12.x existente (por ejemplo `3.12.9`) en `components.yml`. |
| Qwen3-TTS con OpenVINO | `pip` no encuentra `openvino==2026.5.1` u `openvino-genai==2026.5.1.0` | Cambia ambas a la misma versión publicada más reciente en `engine-src/qwen/requirements.txt`. Deben tener la misma versión base. |
| Qwen3-TTS con OpenVINO | `module 'torch.jit' has no attribute 'trace'` | Se instaló un PyTorch posterior. La exportación necesita `torch==2.11.0` y Python 3.11 (`engine-src/qwen/requirements-export.txt`). |
| Qwen3-TTS con OpenVINO | Error 429 o de red de Hugging Face al exportar | Reintenta la ejecución («Re-run failed jobs»). |
| Qwen3-TTS con OpenVINO | «La exportación … no está completa» | Revisa el registro de `optimum-cli`. Prueba sin compresión, quitando `--weight-format int8` (`-WeightFormat fp16` en el script). |
| Qwen3-TTS con OpenVINO | Falla la «Prueba de generación» | El script `engine-src/qwen/qwen_local_generate.py` no pudo generar. El mensaje final de Python indica la causa. |
| IA de Voxi | No se encuentra `bin-win-cpu-x64.zip` | llama.cpp cambió el nombre de sus ZIP. Ajusta el patrón en `build/prepare-voxi-module.ps1`. |
| IA de Voxi | «llama-server no arranca» | Faltan DLL. Revisa qué trae el ZIP de llama.cpp. |
| Empaquetar | robocopy o tar con error | Normalmente falta espacio en `D:`. Revisa el tamaño de `D:\qwen-engine`. |
| Publicar | `gh release upload` falla por permisos | El workflow necesita `permissions: contents: write`, que ya tiene. Comprueba en Settings › Actions › General que «Workflow permissions» permite escritura. |

### Repetir tras un fallo

- **Si no hubo que cambiar código:** basta con «Re-run failed jobs» en la ejecución.
- **Si hubo que cambiar código en `tauri`:** la acción descarga el código de la rama de la Release (`tauri`), así que también basta con «Re-run failed jobs» después de subir la corrección. Solo si se cambia el propio archivo `components.yml` hay que volver a crear la Release, porque GitHub usa el workflow del commit de la etiqueta:

```bash
gh release delete components-v2.0.0 --repo felixdroidhuerta/LQTAC_VS_Voxi --yes --cleanup-tag
gh release create components-v2.0.0 --repo felixdroidhuerta/LQTAC_VS_Voxi --target tauri --title "Componentes 2.0.0" --notes "…"
```

## Lo que no hay que hacer

- No meter los modelos ni los entornos de Python en git: van solo como archivos de la Release.
- No cambiar los `id` (`qwen`, `voxi`), el prefijo `components-v` ni las rutas de `components.json`. VS Voxi solo acepta esas rutas.
- No añadir PyTorch a `engine/runtime/.venv_qwen`. El componente es, a propósito, solo OpenVINO, y PyTorch se usa únicamente para exportar, en un entorno aparte que no se publica.
- No marcar la Release como prerelease ni dejarla como borrador: VS Voxi la ignoraría.
- No publicar otra Release `components-v*` más reciente sin estos dos componentes. VS Voxi usa solo la más reciente, así que una nueva debe incluir todos los componentes que haya que ofrecer.

## Pendiente (no forma parte de esta publicación)

- Los componentes **MeloTTS y OpenVoice V2** (`melo`) y **Transcripción** (`stt`) todavía no se construyen en GitHub. Se preparan en un equipo con el motor anterior, con `build/build-components.ps1`.
- Para incluirlos más adelante, habrá que publicar una Release `components-v2.0.1` (o posterior) con los cuatro componentes.
