# VS Voxi · Voice Studio by LQTAC

<img src="assets/voxi-icon.png" alt="Voxi" width="120" align="right" />

VS Voxi es la edición de Voice Studio con **Voxi**, un asistente con IA local que habla contigo por escrito y usa las herramientas MCP del programa por ti. Parte de [LQTAC_VS_Electron](https://github.com/felixdroidhuerta/LQTAC_VS_Electron) (se conserva su historial) y mantiene todas sus herramientas: generación con Edge, Azure, Qwen, MeloTTS y Matxa; clonador; STT; editor con FX, fusión, conversión e IDTAG; proyectos `.tacvs`; y el servidor MCP para Claude y Codex.

## Novedades frente a VS Electron

- **Voxi**: panel flotante con el personaje (9 expresiones), modelo local con llama.cpp + Qwen3, como Qbit en Cinema Studio, y acceso a las 18 herramientas MCP de Voice Studio. Puede usar también otros servidores MCP, por ejemplo Cinema Studio. Consulta datos por su cuenta, pero **pide permiso antes de crear cualquier archivo** y no puede borrar proyectos.
- **Instalador ligero** (Inno Setup) con desinstalador. Lleva la app y el motor de voz base; los componentes pesados (Qwen3 y clonación, MeloTTS y OpenVoice, STT, IA de Voxi) se eligen en el asistente y se descargan de las Releases con comprobación SHA-256. También se instalan y desinstalan después desde **Configuración → Componentes**.
- **Construcción más eficiente**: `build/build-app.cjs` es incremental (una recompilación sin cambios tarda menos de un segundo), copia el motor con una lista de lo necesario (sin modelos, venvs opcionales, descargas, registros, ffplay ni perfiles personales) y quita de Electron los idiomas que no se usan. Ya no depende de una carpeta fija en Documentos.
- **Ejecución más eficiente**: un único puente Python compartido por la ventana, el MCP y Voxi, que atiende varias peticiones a la vez (una clonación larga ya no bloquea el editor). El análisis de onda es unas 2 veces más rápido, la lista de proyectos ya no pasa FFmpeg por cada proyecto cada vez que se abre, la conversión por lotes hace 3 archivos a la vez y el motor arranca mientras se pinta la ventana.
- Colores, icono e instalador con la identidad de Voxi.

## Uso

Instala `VS_Voxi_Setup_<versión>.exe` desde **Releases**. No necesita administrador. La carpeta instalada también sirve como portable. El manual (Ayuda → Manual) explica Voxi y los componentes.

## Desarrollo

```powershell
pnpm install
pnpm start          # usa el motor Python de ..\LQTAC_VS (o $env:LQTAC_VOICE_SOURCE_ROOT)
pnpm test           # pruebas de rutas, componentes, MCP real y bucle de Voxi
pnpm mcp            # servidor MCP stdio
```

Para probar Voxi en desarrollo, prepara su módulo y cópialo como `voxi\` en la raíz del repositorio:

```powershell
powershell -File build\prepare-voxi-module.ps1 -FromQbit "C:\ruta\Cinema Studio\qbit"   # o -Model <archivo .gguf>
Copy-Item voxi-module voxi -Recurse
```

## Publicar una versión

```powershell
# 1. Instalador (necesita Inno Setup 6: winget install JRSoftware.InnoSetup)
CREAR_INSTALADOR_VS_VOXI.bat                      # → release-output\VS_Voxi_Setup_<versión>.exe
# 2. Componentes opcionales (solo cuando cambian)
powershell -File build\build-components.ps1 -Version 1.0.0 -Stt <carpeta data\stt> -Voxi voxi-module
gh release create components-v1.0.0 --repo felixdroidhuerta/LQTAC_VS_Voxi output\components-1.0.0\*
```

`developer.md` explica la arquitectura y `FUNCIONAMIENTO.md` recoge lo que hace cada función, cómo se ha validado y sus límites.
