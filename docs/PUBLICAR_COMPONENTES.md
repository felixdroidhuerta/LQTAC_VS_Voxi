# Publicar los componentes de VS Voxi

Cómo publicar en GitHub los componentes opcionales de VS Voxi, para que el instalador y la aplicación puedan descargarlos. El ejemplo es la versión **2.0.1**, la primera con los cuatro.

| Componente | Contenido | Descarga / instalado | Se construye con |
|---|---|---|---|
| `qwen` | Qwen3-TTS con OpenVINO en CPU: voces y clonación, sin PyTorch | 2,7 / 3,3 GB | `build/build-qwen-openvino.ps1` |
| `voxi` | llama.cpp y Qwen3-1.7B | 1,8 / 1,9 GB | `build/prepare-voxi-module.ps1` |
| `stt` | Whisper.cpp y faster-whisper con el modelo small | 1,0 / 1,1 GB | `build/build-stt.ps1` |
| `melo` | MeloTTS (seis idiomas) y OpenVoice V2, con PyTorch para CPU | 4,5 / 6,0 GB | `build/build-melo.ps1` |

`build/build-components.ps1` los empaqueta en ZIP por partes de 1 GB y escribe `components.json`, con el tamaño y el SHA-256 de cada parte.

Mientras se instala MeloTTS hacen falta unos 11 GB libres: el ZIP y los archivos descomprimidos ocupan sitio a la vez.

## Qué Release usan la app y el instalador

Los dos leen las Releases sin iniciar sesión, así que el repositorio tiene que ser público. Solo miran las que tienen etiqueta `components-v*`, no son borrador ni prerelease y contienen `components.json`.

- **La app** (`src-tauri/src/components.rs`) usa la de **número de versión más alto**.
- **El instalador** (`installer/ui/app.js`) usa la **primera que devuelve GitHub** para saber qué hay publicado.

Ninguno combina varias Releases, y por eso **cada Release debe incluir los cuatro componentes**. Publica siempre números de versión crecientes para que los dos elijan la misma.

La marca «Latest» de GitHub no influye en esta elección. Resérvala para la Release del instalador.

## Paso 1 · Antes de publicar

1. Los cambios de los componentes tienen que estar en la rama `tauri`.
2. En el pull request, la acción «Componentes» debe haber terminado bien: construye los cuatro en Windows, genera una voz por idioma, una clonación y dos transcripciones, y comprueba el paquete. No publica nada.
3. Decide qué pasa con Qwen y Voxi, en `REUTILIZAR` (al principio de `.github/workflows/components.yml`):
   - `components-v2.0.0`: copia sus archivos sin cambios. Conservan la versión 2.0.0 y quien ya los tiene no ve «Actualizar».
   - `''` (vacío): los construye otra vez con la versión nueva. Hazlo solo si han cambiado.

No borres la Release `components-v2.0.0` antes de que termine la nueva: de ahí salen Qwen y Voxi.

## Paso 2 · Crear la Release

Créala **sin archivos**, porque los sube la acción. No puede ser borrador ni prerelease.

```bash
gh release create components-v2.0.1 \
  --repo felixdroidhuerta/LQTAC_VS_Voxi \
  --target tauri \
  --latest=false \
  --title "Componentes 2.0.1" \
  --notes "Componentes opcionales de VS Voxi: Qwen3-TTS (OpenVINO), IA de Voxi, transcripción local (Whisper.cpp y faster-whisper) y MeloTTS con OpenVoice V2. Los archivos los sube la acción «Componentes» al terminar."
```

En la web: **Releases › Draft a new release**. Etiqueta `components-v2.0.1`, con «Create new tag on publish». Target: `tauri`. Desmarca «Set as the latest release» y pulsa **Publish release**.

Mientras la acción trabaja, la app sigue ofreciendo la Release anterior: `components.json` se sube al final.

## Paso 3 · Vigilar la acción «Componentes»

```bash
gh run list --repo felixdroidhuerta/LQTAC_VS_Voxi --workflow components.yml --limit 3
gh run watch <id> --repo felixdroidhuerta/LQTAC_VS_Voxi
```

Si falla, mira el registro con `gh run view <id> --repo felixdroidhuerta/LQTAC_VS_Voxi --log-failed` y la tabla «Si algo falla».

## Paso 4 · Comprobar el resultado

1. La Release debe tener `components.json` y las partes de los cuatro componentes. Las de Qwen y Voxi conservan el nombre `qwen-2.0.0.zip.…` y `voxi-2.0.0.zip.…`.

   ```bash
   gh release view components-v2.0.1 --repo felixdroidhuerta/LQTAC_VS_Voxi --json assets --jq '.assets[] | "\(.name) \(.size)"'
   ```

2. `components.json` debe tener `"version": "2.0.1"` y cuatro componentes: `qwen`, `voxi`, `stt` y `melo`.

   ```bash
   gh release download components-v2.0.1 --repo felixdroidhuerta/LQTAC_VS_Voxi --pattern components.json --output - | python -m json.tool
   ```

3. En VS Voxi, abre Configuración › Componentes y pulsa «Buscar versiones». Instala «Transcripción local» y «MeloTTS y OpenVoice V2», y prueba una transcripción con cada motor, una voz Melo y una clonación con OpenVoice.

## Si algo falla

| Paso | Síntoma | Causa probable y solución |
|---|---|---|
| La acción no arranca | No aparece ninguna ejecución | La Release es borrador o prerelease, o la etiqueta no empieza por `components-v`. |
| Qwen y Voxi ya publicados | `release not found` o falta un archivo | La Release de `REUTILIZAR` no existe o no está completa. |
| Transcripción (STT) | No se publica `whisper-bin-x64.zip` | Esa versión de Whisper.cpp no lleva ejecutables. Cambia `WhisperVersion` en `build/build-stt.ps1`. |
| Transcripción (STT) | El SRT no contiene la transcripción esperada | Mira la salida del motor en el registro: suele faltar una DLL o un módulo en PyInstaller. |
| MeloTTS y OpenVoice V2 | `pip` no encuentra una versión | Vuelve a generar `engine-src/melo/requirements.txt` para Windows y Python 3.11. |
| STT o MeloTTS | «El SHA-256 … no coincide» | La descarga está dañada o el archivo ha cambiado. Reintenta y, si se repite, revisa el origen antes de cambiar el SHA-256. |
| Qwen3-TTS con OpenVINO (solo al reconstruir) | Fallo al exportar o versión no encontrada | Revisa `engine-src/qwen/requirements*.txt`. La exportación necesita Python 3.11 y `torch==2.11.0`. |
| IA de Voxi (solo al reconstruir) | No se encuentra `bin-win-cpu-x64.zip` | llama.cpp cambió el nombre de sus ZIP. Ajusta el patrón en `build/prepare-voxi-module.ps1`. |
| Empaquetar | Error de copia o de ZIP | Normalmente falta espacio. El paso «Versión y espacio» muestra el que había. |
| Publicar | `gh release upload` falla por permisos | En Settings › Actions › General, «Workflow permissions» debe permitir escritura. |

Para repetir, basta con «Re-run failed jobs», también después de subir una corrección a `tauri`. Solo si cambia `components.yml` hay que volver a crear la Release, porque GitHub usa el workflow del commit de la etiqueta.

## Licencias

- **MeloTTS y OpenVoice:** en `engine/runtime/openvoice/licenses`. `MODELOS.txt` indica la licencia y el origen de cada modelo.
- **Transcripción:** en `data/stt/licenses`.
- **BETO**, el modelo de español que usa MeloTTS: sus autores indican CC BY 4.0, pero no garantizan que todos sus datos de entrenamiento permitan el uso comercial. Tenlo en cuenta si vendes VS Voxi.

## Lo que no hay que hacer

- No meter los modelos ni los entornos de Python en git: van solo como archivos de la Release.
- No cambiar los `id`, el prefijo `components-v` ni las rutas de `components.json`: VS Voxi solo acepta esas.
- No añadir PyTorch a `engine/runtime/.venv_qwen`: Qwen es, a propósito, solo OpenVINO.
- No publicar una Release `components-v*` sin los cuatro componentes.
