//! Instalador y desinstalador de VS Voxi.
//!
//! Lleva dentro el programa (`payload/vsvoxi.zip`) y lo copia en la carpeta del usuario, sin pedir
//! permisos de administrador. Los componentes pesados (clonación, STT, la IA de Voxi) y la conexión
//! MCP con Claude y Codex los hace el propio VS Voxi (`--components-cli` y `--mcp-register`), con el
//! mismo código que usa dentro del programa. Se copia a sí mismo como `desinstalar.exe` y se
//! registra en «Aplicaciones instaladas». Al desinstalar borra solo lo que instaló.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;

const PAYLOAD: &[u8] = include_bytes!("../payload/vsvoxi.zip");
const VERSION: &str = include_str!("../payload/version.txt");
/// Instalador oficial de WebView2: lo usa `main` si falta y se deja también junto al programa.
pub const WEBVIEW2: &[u8] = include_bytes!("../payload/webview2-setup.exe");
const EXE: &str = "VS Voxi.exe";
const UNINSTALLER: &str = "desinstalar.exe";
/// Archivos de la versión anterior que seguían en uso al actualizar.
const ASIDE: &str = ".anterior";
const SHORTCUT: &str = "VS Voxi.lnk";
/// Entrada de «Aplicaciones instaladas», solo para este usuario.
const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\VS Voxi";
/// Entrada que dejaba el instalador anterior (Inno Setup): se sustituye por la nueva.
const LEGACY_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{6E0B8D52-3C1F-4B9A-9F3E-5A0D2C7B9E11}_is1";
/// Datos del navegador integrado de VS Voxi, en %LOCALAPPDATA%.
const APP_DATA: &str = "com.lqtac.vsvoxi";
const CANCELLED: &str = "cancelado";
const MCP_TARGETS: [&str; 3] = ["claude", "claude-desktop", "codex"];
#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;

/// Componentes opcionales: los mismos que `CATALOG` en src-tauri/src/components.rs.
const MODULES: [(&str, &str); 4] = [
    ("qwen", "engine/app/qwen_local_generate.py"),
    ("melo", "engine/app/melo_local_generate.py"),
    ("stt", "data/stt/bin"),
    ("voxi", "voxi/voxi.json"),
];

#[derive(Clone, PartialEq)]
enum Mode {
    Install,
    Uninstall(PathBuf),
}

struct Setup {
    mode: Mode,
    child: Mutex<Option<Child>>,
    cancelled: AtomicBool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Client {
    id: &'static str,
    name: &'static str,
    /// El programa está en este equipo (existe su carpeta de configuración).
    detected: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    mode: &'static str,
    version: String,
    dir: String,
    /// Versión ya instalada, si la hay.
    installed: Option<String>,
    /// La versión instalada es la del instalador anterior (Inno Setup).
    legacy: bool,
    modules: Value,
    app_size: u64,
    free_disk: Option<u64>,
    running: bool,
    /// Accesos directos que ya existen: al actualizar se mantienen como estaban.
    shortcuts: Shortcuts,
    clients: Vec<Client>,
    /// Hay proyectos, voces o audios del usuario en la carpeta.
    user_data: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shortcuts {
    desktop: bool,
    start_menu: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    dir: String,
    desktop: bool,
    start_menu: bool,
}

#[derive(Clone, Serialize)]
struct Copying {
    done: u64,
    total: u64,
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn version() -> String {
    VERSION.trim().to_string()
}

// --- Registro de Windows -------------------------------------------------------------------------

#[cfg(windows)]
mod registry {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    pub fn read(key: &str, name: &str) -> Option<String> {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey(key).ok()?.get_value(name).ok()
    }

    pub fn write(values: &[(&str, &str)], numbers: &[(&str, u32)]) -> std::io::Result<()> {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(super::KEY)?;
        for (name, value) in values {
            key.set_value(name, value)?;
        }
        for (name, value) in numbers {
            key.set_value(name, value)?;
        }
        Ok(())
    }

    pub fn remove(key: &str) -> std::io::Result<()> {
        match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(key) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

/// Fuera de Windows (pruebas) el registro se guarda en un archivo de la carpeta temporal.
#[cfg(not(windows))]
mod registry {
    use serde_json::{json, Value};
    fn file() -> std::path::PathBuf {
        std::env::var_os("VSVOXI_SETUP_REGISTRY").map(Into::into).unwrap_or_else(|| std::env::temp_dir().join("vs-voxi-registro.json"))
    }
    fn load() -> Value {
        std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(json!({}))
    }
    pub fn read(key: &str, name: &str) -> Option<String> {
        load()[key][name].as_str().map(String::from).or_else(|| load()[key][name].as_u64().map(|n| n.to_string()))
    }
    pub fn write(values: &[(&str, &str)], numbers: &[(&str, u32)]) -> std::io::Result<()> {
        let mut all = load();
        for (name, value) in values {
            all[super::KEY][*name] = json!(value);
        }
        for (name, value) in numbers {
            all[super::KEY][*name] = json!(value);
        }
        std::fs::write(file(), all.to_string())
    }
    pub fn remove(key: &str) -> std::io::Result<()> {
        let mut all = load();
        if let Some(map) = all.as_object_mut() {
            map.remove(key);
        }
        std::fs::write(file(), all.to_string())
    }
}

// --- Utilidades ----------------------------------------------------------------------------------

/// Lo que ocupa el programa descomprimido, más la copia que queda como desinstalador.
fn app_size() -> u64 {
    let own = std::env::current_exe().ok().and_then(|p| fs::metadata(p).ok()).map_or(0, |m| m.len());
    let inside: u64 = zip::ZipArchive::new(Cursor::new(PAYLOAD))
        .map(|mut z| (0..z.len()).filter_map(|i| z.by_index(i).ok().map(|f| f.size())).sum())
        .unwrap_or(0);
    inside + own
}

/// El espacio libre se mide en la carpeta más cercana que ya exista.
fn free_disk(dir: &Path) -> Option<u64> {
    dir.ancestors().find(|p| p.exists()).and_then(crate::system::free_disk)
}

/// Un archivo en uso no se puede abrir para escribir.
fn in_use(path: &Path) -> bool {
    path.exists() && OpenOptions::new().write(true).open(path).is_err()
}

/// Lo que está en marcha desde la carpeta de VS Voxi, sin contar el desinstalador que nos abrió.
fn open_programs(dir: &Path) -> Vec<u32> {
    let own = |exe: &Path| exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case(UNINSTALLER));
    crate::system::processes_in(dir).into_iter().filter(|(_, exe)| !own(exe)).map(|(pid, _)| pid).collect()
}

/// La ventana de VS Voxi está abierta y puede haber trabajo sin guardar: solo se cierra si la persona lo pide.
/// El servidor MCP que Claude y Codex dejan en segundo plano no tiene ventana y se cierra sin preguntar.
fn window_open(dir: &Path) -> bool {
    open_programs(dir).into_iter().any(crate::system::has_window)
}

/// Cierra VS Voxi y sus motores. Devuelve si queda algo en marcha.
fn close_programs(dir: &Path) -> bool {
    for _ in 0..3 {
        let open = open_programs(dir);
        if open.is_empty() {
            return false;
        }
        open.into_iter().for_each(crate::system::terminate);
        // Windows tarda un instante en soltar el archivo.
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    !open_programs(dir).is_empty()
}

fn window_error() -> String {
    "La ventana de VS Voxi está abierta. Guarda lo que tengas a medias y ciérrala para seguir".into()
}

/// Mueve un archivo a la carpeta `ASIDE`. Windows no deja borrar ni sustituir un programa en marcha,
/// pero sí cambiarlo de sitio.
fn set_aside(dir: &Path, file: &Path) -> io::Result<PathBuf> {
    let place = dir.join(ASIDE);
    fs::create_dir_all(&place)?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let free = (0..).map(|i| place.join(format!("{i}-{name}"))).find(|p| !p.exists()).unwrap();
    fs::rename(file, &free)?;
    Ok(free)
}

/// Coloca `new` en `target`, aunque `target` sea un programa en marcha.
fn replace(dir: &Path, new: &Path, target: &Path) -> io::Result<()> {
    if fs::rename(new, target).is_ok() {
        return Ok(());
    }
    let old = target.exists().then(|| set_aside(dir, target)).transpose()?;
    fs::rename(new, target).inspect_err(|_| {
        if let Some(old) = old {
            let _ = fs::rename(old, target);
        }
    })
}

/// Aparta el programa, para que Claude o Codex no puedan volver a arrancarlo, y cierra lo que esté en marcha.
/// Si `job` falla, el programa vuelve a su sitio.
fn with_program_closed(dir: &Path, job: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let exe = dir.join(EXE);
    // Solo una carpeta con VS Voxi dentro: nunca se cierran programas de otra carpeta.
    if !exe.is_file() {
        return job();
    }
    let old = set_aside(dir, &exe).map_err(|e| format!("No se pudo apartar la versión anterior de VS Voxi: {e}"))?;
    close_programs(dir);
    let result = job();
    if result.is_err() && !exe.exists() {
        let _ = fs::rename(&old, &exe);
    }
    // Lo que siga en uso se borra en la próxima actualización o al desinstalar.
    let _ = fs::remove_dir_all(dir.join(ASIDE));
    result
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

fn default_dir(app: &AppHandle) -> PathBuf {
    let base = app.path().local_data_dir().unwrap_or_else(|_| std::env::temp_dir());
    base.join("Programs").join("VS Voxi")
}

/// Carpeta de una instalación anterior: la de este instalador o la del anterior (Inno Setup).
fn installed_dir() -> Option<(PathBuf, bool)> {
    let current = registry::read(KEY, "InstallLocation").map(|d| (PathBuf::from(d), false));
    let legacy = registry::read(LEGACY_KEY, "InstallLocation").map(|d| (PathBuf::from(d.trim_end_matches(['\\', '/']).to_string()), true));
    current.into_iter().chain(legacy).find(|(d, _)| d.join(EXE).exists())
}

fn installed_version(legacy: bool) -> String {
    registry::read(if legacy { LEGACY_KEY } else { KEY }, "DisplayVersion").unwrap_or_default()
}

fn shortcuts(app: &AppHandle) -> Vec<PathBuf> {
    let mut list = Vec::new();
    if let Ok(desktop) = app.path().desktop_dir() {
        list.push(desktop.join(SHORTCUT));
    }
    if let Ok(roaming) = app.path().data_dir() {
        list.push(roaming.join(r"Microsoft\Windows\Start Menu\Programs").join(SHORTCUT));
    }
    list
}

#[cfg(windows)]
fn make_shortcut(target: &Path, place: &Path) -> Result<(), String> {
    let failed = |e: mslnk::MSLinkError| format!("No se pudo crear el acceso directo: {e}");
    let mut link = mslnk::ShellLink::new(target).map_err(failed)?;
    link.set_working_dir(target.parent().map(|d| d.display().to_string()));
    link.set_icon_location(Some(target.display().to_string()));
    link.set_name(Some("Estudio de voz con Voxi".into()));
    link.create_lnk(place).map_err(failed)
}

#[cfg(not(windows))]
fn make_shortcut(target: &Path, place: &Path) -> Result<(), String> {
    fs::write(place, target.display().to_string()).map_err(text)
}

fn folder_size(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| match e.file_type() {
                    Ok(t) if t.is_dir() => folder_size(&e.path()),
                    _ => e.metadata().map_or(0, |m| m.len()),
                })
                .sum()
        })
        .unwrap_or(0)
}

/// Lo que ocupa la instalación, para «Aplicaciones instaladas» (en KB).
fn register_size(dir: &Path) {
    let kb = (folder_size(dir) / 1024).min(u32::MAX as u64) as u32;
    let _ = registry::write(&[], &[("EstimatedSize", kb)]);
}

fn modules(dir: &Path) -> Value {
    let mut map = serde_json::Map::new();
    for (id, check) in MODULES {
        let path = check.split('/').fold(dir.to_path_buf(), |p, s| p.join(s));
        map.insert(id.into(), json!(path.exists()));
    }
    Value::Object(map)
}

/// Carpetas de configuración de cada cliente MCP (las mismas que usa src-tauri/src/mcp_clients.rs).
fn clients() -> Vec<Client> {
    let home = home();
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    let codex = std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".codex"));
    vec![
        Client { id: "claude", name: "Claude Code", detected: home.join(".claude.json").exists() || home.join(".claude").is_dir() },
        Client { id: "claude-desktop", name: "Claude Desktop", detected: appdata.join("Claude").is_dir() },
        Client { id: "codex", name: "Codex", detected: codex.is_dir() },
    ]
}

/// Proyectos, voces y audios del usuario: se conservan al desinstalar salvo que pida borrarlos.
fn user_data(dir: &Path) -> bool {
    ["projects", "outputs", "voices"].iter().any(|d| fs::read_dir(dir.join("data").join(d)).map(|mut e| e.next().is_some()).unwrap_or(false))
}

/// Abre VS Voxi en uno de sus modos sin ventana.
fn vs_voxi(dir: &Path, arg: &str) -> Command {
    let mut command = Command::new(dir.join(EXE));
    command.arg(arg).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(NO_WINDOW);
    }
    command
}

// --- Instalar ------------------------------------------------------------------------------------

fn install(app: &AppHandle, options: &Options) -> Result<(), String> {
    let dir = PathBuf::from(options.dir.trim());
    if !dir.is_absolute() {
        return Err("Elige una carpeta completa, por ejemplo C:\\Users\\…\\VS Voxi".into());
    }
    fs::create_dir_all(&dir).map_err(|e| format!("No se puede usar esa carpeta: {e}"))?;
    if window_open(&dir) {
        return Err(window_error());
    }
    with_program_closed(&dir, || copy_program(app, options, &dir))
}

fn copy_program(app: &AppHandle, options: &Options, dir: &Path) -> Result<(), String> {
    let legacy = registry::read(LEGACY_KEY, "InstallLocation").is_some();
    let mut archive = zip::ZipArchive::new(Cursor::new(PAYLOAD)).map_err(text)?;
    let total: u64 = (0..archive.len()).filter_map(|i| archive.by_index(i).ok().map(|f| f.size())).sum::<u64>() + WEBVIEW2.len() as u64;
    let mut done = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(text)?;
        let Some(name) = entry.enclosed_name() else { continue };
        let target = dir.join(&name);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(text)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("No se pudo crear {}: {e}", parent.display()))?;
        }
        // Se escribe aparte y se sustituye al final: un corte no deja un programa a medias.
        let temporary = PathBuf::from(format!("{}.nuevo", target.display()));
        let mut out = File::create(&temporary).map_err(|e| format!("No se pudo escribir en la carpeta: {e}"))?;
        done += io::copy(&mut entry, &mut out).map_err(text)?;
        drop(out);
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&temporary, fs::Permissions::from_mode(mode));
        }
        replace(dir, &temporary, &target).map_err(|e| format!("No se pudo colocar {}: {e}", name.display()))?;
        let _ = app.emit("copia", Copying { done, total });
    }
    // WebView2 junto al programa: VS Voxi lo usa si algún día falta en el equipo.
    if !WEBVIEW2.is_empty() {
        let place = dir.join("tools").join("webview2");
        fs::create_dir_all(&place).map_err(text)?;
        fs::write(place.join("MicrosoftEdgeWebview2Setup.exe"), WEBVIEW2).map_err(text)?;
    }
    let _ = app.emit("copia", Copying { done: total, total });
    let own = std::env::current_exe().map_err(text)?;
    let uninstaller = dir.join(UNINSTALLER);
    if own != uninstaller {
        let temporary = dir.join(format!("{UNINSTALLER}.nuevo"));
        fs::copy(&own, &temporary).and_then(|_| replace(dir, &temporary, &uninstaller)).map_err(|e| format!("No se pudo preparar el desinstalador: {e}"))?;
    }
    let exe = dir.join(EXE);
    let (exe_s, dir_s) = (exe.display().to_string(), dir.display().to_string());
    let uninstall = format!("\"{}\" --desinstalar", uninstaller.display());
    let version = version();
    registry::write(
        &[
            ("DisplayName", "VS Voxi"),
            ("DisplayVersion", &version),
            ("Publisher", "LQTAC Solutions"),
            ("DisplayIcon", &exe_s),
            ("InstallLocation", &dir_s),
            ("UninstallString", &uninstall),
        ],
        &[("NoModify", 1), ("NoRepair", 1)],
    )
    .map_err(|e| format!("No se pudo registrar VS Voxi en Windows: {e}"))?;
    // La instalación anterior (Inno Setup) queda sustituida: se quita su entrada y su desinstalador.
    if legacy {
        let _ = registry::remove(LEGACY_KEY);
        for name in ["unins000.exe", "unins000.dat", "unins000.msg"] {
            let _ = fs::remove_file(dir.join(name));
        }
    }
    let places = shortcuts(app);
    for (place, wanted) in places.iter().zip([options.desktop, options.start_menu]) {
        if wanted {
            if let Some(parent) = place.parent() {
                let _ = fs::create_dir_all(parent);
            }
            make_shortcut(&exe, place)?;
        } else if place.exists() {
            let _ = fs::remove_file(place);
        }
    }
    register_size(&dir);
    Ok(())
}

/// Registra VS Voxi como servidor MCP en los clientes elegidos, con el propio VS Voxi.
fn connect(dir: &Path, targets: &[String]) -> Result<Vec<Value>, String> {
    let targets: Vec<&str> = targets.iter().map(String::as_str).filter(|t| MCP_TARGETS.contains(t)).collect();
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    let output = vs_voxi(dir, &format!("--mcp-register={}", targets.join(","))).output().map_err(|e| format!("No se pudo abrir VS Voxi para conectar el MCP: {e}"))?;
    let results: Vec<Value> = String::from_utf8_lossy(&output.stdout).lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    if results.is_empty() {
        return Err("VS Voxi no respondió al conectar el MCP".into());
    }
    Ok(results)
}

/// Descarga componentes con el propio VS Voxi y reenvía su avance a la ventana.
fn download(app: &AppHandle, setup: &Setup, dir: &Path, ids: &[String]) -> Result<Value, String> {
    let ids: Vec<&str> = ids.iter().map(String::as_str).filter(|id| MODULES.iter().any(|(m, _)| m == id)).collect();
    if ids.is_empty() {
        return Ok(json!([]));
    }
    setup.cancelled.store(false, SeqCst);
    let mut child = vs_voxi(dir, &format!("--components-cli={}", ids.join(","))).spawn().map_err(|e| format!("No se pudo abrir VS Voxi para descargar: {e}"))?;
    let output = child.stdout.take().ok_or("VS Voxi no respondió")?;
    *setup.child.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
    let mut results = None;
    let mut fatal = None;
    for line in BufReader::new(output).lines() {
        let Ok(line) = line else { break };
        let Ok(value) = serde_json::from_str::<Value>(&line) else { continue };
        match value["phase"].as_str() {
            Some("result") => results = Some(value["results"].clone()),
            Some("fatal") => fatal = value["error"].as_str().map(String::from),
            _ => {
                let _ = app.emit("modulo", value);
            }
        }
    }
    let _ = setup.child.lock().unwrap_or_else(|e| e.into_inner()).take().map(|mut c| c.wait());
    register_size(dir);
    if setup.cancelled.load(SeqCst) {
        return Err(CANCELLED.into());
    }
    if let Some(message) = fatal {
        return Err(message);
    }
    results.ok_or_else(|| "La descarga se interrumpió. Puedes seguir más tarde desde VS Voxi, en Configuración › Componentes".into())
}

// --- Desinstalar ---------------------------------------------------------------------------------

/// Desde la carpeta instalada no se puede borrar el propio desinstalador: se copia a una carpeta
/// temporal y continúa desde allí.
fn relaunch_from_temp(dir: &Path) -> io::Result<()> {
    let own = std::env::current_exe()?;
    let place = std::env::temp_dir().join(format!("desinstalar-vs-voxi-{}", std::process::id()));
    fs::create_dir_all(&place)?;
    fs::copy(&own, place.join(UNINSTALLER))?;
    Command::new(place.join(UNINSTALLER)).arg("--desinstalar").arg(dir).spawn()?;
    Ok(())
}

fn remove_path(path: &Path) -> Result<(), String> {
    let mut tries = 0;
    loop {
        let result = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
        match result {
            // Un programa recién cerrado o el antivirus pueden retener el archivo un momento.
            Err(e) if e.kind() != io::ErrorKind::NotFound && tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(format!("No se pudo borrar {}: {e}", path.display())),
            _ => return Ok(()),
        }
    }
}

fn uninstall(app: &AppHandle, dir: &Path, delete_data: bool) -> Result<(), String> {
    if window_open(dir) {
        return Err(window_error());
    }
    // Primero se quita la conexión MCP de Claude y Codex, mientras VS Voxi sigue ahí.
    if dir.join(EXE).exists() {
        let _ = vs_voxi(dir, &format!("--mcp-unregister={}", MCP_TARGETS.join(","))).output();
    }
    with_program_closed(dir, || remove_program(app, dir, delete_data))
}

fn remove_program(app: &AppHandle, dir: &Path, delete_data: bool) -> Result<(), String> {
    // Solo lo que puso el instalador o creó VS Voxi junto a él, nunca la carpeta entera a ciegas.
    let mut gone: Vec<PathBuf> = [EXE, ASIDE, "tools", "docs", "build-info.json", "components", "engine", "voxi", "unins000.exe", "unins000.dat", "unins000.msg"]
        .iter()
        .map(|f| dir.join(f))
        .collect();
    let data = dir.join("data");
    if delete_data {
        gone.push(data.clone());
    } else {
        // `data/voxi` se conserva: guarda lo que Voxi ha aprendido y sus ajustes.
        gone.extend(["stt", "mcp"].iter().map(|d| data.join(d)));
    }
    gone.push(dir.join(UNINSTALLER));
    gone.extend(shortcuts(app));
    let total = gone.len() as u64 + 1;
    for (i, path) in gone.iter().enumerate() {
        remove_path(path)?;
        let _ = app.emit("copia", Copying { done: i as u64 + 1, total });
    }
    let _ = fs::remove_dir(&data);
    let _ = fs::remove_dir(dir);
    registry::remove(KEY).map_err(|e| format!("No se pudo quitar VS Voxi de la lista de Windows: {e}"))?;
    let _ = registry::remove(LEGACY_KEY);
    // Datos del navegador integrado: solo si VS Voxi no está abierto desde otra carpeta.
    if let Ok(local) = app.path().local_data_dir() {
        let data = local.join(APP_DATA);
        if !in_use(&data.join("EBWebView").join("lockfile")) {
            let _ = fs::remove_dir_all(&data);
        }
    }
    let _ = app.emit("copia", Copying { done: total, total });
    Ok(())
}

/// La copia temporal del desinstalador y los datos de su ventana se borran tras cerrarse.
#[cfg(windows)]
fn clean_after_exit(data: &Path) {
    use std::os::windows::process::CommandExt;
    let Some(place) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) else { return };
    let temporary = place.file_name().is_some_and(|n| n.to_string_lossy().starts_with("desinstalar-vs-voxi-"));
    if !temporary || !place.starts_with(std::env::temp_dir()) {
        return;
    }
    let script = format!("ping -n 4 127.0.0.1 >NUL & rmdir /S /Q \"{}\" & rmdir /S /Q \"{}\"", place.display(), data.display());
    let _ = Command::new("cmd").arg("/D").arg("/C").raw_arg(script).creation_flags(NO_WINDOW).spawn();
}

#[cfg(not(windows))]
fn clean_after_exit(_: &Path) {}

// --- Órdenes para la ventana ---------------------------------------------------------------------

async fn blocking<T: Send + 'static>(job: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(job).await.map_err(text)?
}

#[tauri::command]
fn status(app: AppHandle, setup: State<'_, Setup>) -> Status {
    let (dir, mode, legacy) = match &setup.mode {
        Mode::Uninstall(dir) => (dir.clone(), "uninstall", false),
        Mode::Install => match installed_dir() {
            Some((dir, legacy)) => (dir, "install", legacy),
            None => (default_dir(&app), "install", false),
        },
    };
    let installed = dir.join(EXE).exists().then(|| installed_version(legacy));
    let places = shortcuts(&app);
    let exists = |i: usize| places.get(i).is_some_and(|p| p.exists());
    Status {
        mode,
        version: version(),
        installed,
        legacy,
        modules: modules(&dir),
        app_size: app_size(),
        free_disk: free_disk(&dir),
        running: window_open(&dir),
        shortcuts: Shortcuts { desktop: exists(0), start_menu: exists(1) },
        clients: clients(),
        user_data: user_data(&dir),
        dir: dir.display().to_string(),
    }
}

#[tauri::command]
fn space(dir: String) -> Option<u64> {
    free_disk(Path::new(&dir))
}

/// Comprueba que se puede escribir en la carpeta (o en la primera que exista por encima). Las
/// carpetas del sistema, como Archivos de programa, piden permisos de administrador: ni el
/// instalador ni VS Voxi, al descargar componentes, los tienen.
#[tauri::command]
fn writable(dir: String) -> bool {
    let mut place = PathBuf::from(dir);
    while !place.is_dir() {
        if !place.pop() {
            return false;
        }
    }
    let probe = place.join(format!(".vs-voxi-prueba-{}", std::process::id()));
    let ok = fs::write(&probe, b"").is_ok();
    let _ = fs::remove_file(&probe);
    ok
}

/// La persona ha pulsado «Cerrar VS Voxi». Devuelve si su ventana sigue abierta.
#[tauri::command]
async fn close_running(dir: String) -> Result<bool, String> {
    blocking(move || {
        let dir = Path::new(&dir);
        // Solo una carpeta con VS Voxi dentro: nunca se cierran programas de otra carpeta.
        if dir.join(EXE).is_file() {
            close_programs(dir);
        }
        Ok(window_open(dir))
    })
    .await
}

#[tauri::command]
async fn is_window_open(dir: String) -> Result<bool, String> {
    blocking(move || Ok(window_open(Path::new(&dir)))).await
}

#[tauri::command]
async fn pick_folder(app: AppHandle, current: String) -> Option<String> {
    let start = PathBuf::from(&current);
    let start = start.ancestors().find(|p| p.is_dir()).map(Path::to_path_buf);
    let mut dialog = app.dialog().file().set_title("Carpeta donde instalar VS Voxi");
    if let Some(start) = start {
        dialog = dialog.set_directory(start);
    }
    let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_folder()).await.ok().flatten()?;
    picked.into_path().ok().map(|p| {
        let p = p.display().to_string();
        if p.to_lowercase().trim_end_matches(['\\', '/']).ends_with("vs voxi") { p } else { format!("{}{}VS Voxi", p.trim_end_matches(['\\', '/']), std::path::MAIN_SEPARATOR) }
    })
}

#[tauri::command]
async fn install_app(app: AppHandle, options: Options) -> Result<(), String> {
    blocking(move || install(&app, &options)).await
}

#[tauri::command]
async fn connect_mcp(dir: String, targets: Vec<String>) -> Result<Vec<Value>, String> {
    blocking(move || connect(Path::new(&dir), &targets)).await
}

#[tauri::command]
async fn install_modules(app: AppHandle, dir: String, ids: Vec<String>) -> Result<Value, String> {
    blocking(move || {
        let setup = app.state::<Setup>();
        download(&app, &setup, Path::new(&dir), &ids)
    })
    .await
}

#[tauri::command]
fn cancel(setup: State<'_, Setup>) {
    setup.cancelled.store(true, SeqCst);
    if let Some(child) = setup.child.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let _ = child.kill();
    }
}

#[tauri::command]
fn open_app(dir: String) -> Result<(), String> {
    let dir = PathBuf::from(dir);
    let mut command = Command::new(dir.join(EXE));
    command.current_dir(&dir).stdout(Stdio::null()).stderr(Stdio::null());
    command.spawn().map(drop).map_err(|e| format!("No se pudo abrir VS Voxi: {e}"))
}

#[tauri::command]
async fn uninstall_app(app: AppHandle, delete_data: bool) -> Result<(), String> {
    blocking(move || {
        let Mode::Uninstall(dir) = app.state::<Setup>().mode.clone() else {
            return Err("Este programa se abrió para instalar".into());
        };
        uninstall(&app, &dir, delete_data)
    })
    .await
}

#[tauri::command]
fn minimize(window: tauri::WebviewWindow) {
    let _ = window.minimize();
}

#[tauri::command]
fn close(window: tauri::WebviewWindow) {
    let _ = window.close();
}

/// Carpeta de datos de la ventana: junto al ejecutable cuando corre desde la carpeta temporal
/// (la copia del desinstalador la borra entera al terminar).
fn window_data() -> PathBuf {
    let temp = std::env::temp_dir();
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .filter(|d| d.starts_with(&temp) && d.file_name().is_some_and(|n| n.to_string_lossy().starts_with("desinstalar-vs-voxi-")))
        .map_or_else(|| temp.join("vs-voxi-instalador"), |d| d.join("ventana"))
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let mode = match (args.get(1).map(String::as_str), args.get(2)) {
        (Some("--desinstalar"), Some(dir)) => Mode::Uninstall(PathBuf::from(dir)),
        (Some("--desinstalar"), None) => {
            let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
            if relaunch_from_temp(&dir).is_ok() {
                return;
            }
            Mode::Uninstall(dir)
        }
        _ => Mode::Install,
    };
    let title = if mode == Mode::Install { "Instalar VS Voxi" } else { "Desinstalar VS Voxi" };
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Setup { mode, child: Mutex::new(None), cancelled: AtomicBool::new(false) })
        .setup(move |app| {
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title(title)
                .inner_size(900.0, 600.0)
                .resizable(false)
                .maximizable(false)
                .decorations(false)
                .center()
                .background_color(tauri::window::Color(11, 8, 22, 255))
                .data_directory(window_data())
                .build()?;
            #[cfg(debug_assertions)]
            if let Ok(Ok(script)) = std::env::var("VSVOXI_SETUP_SMOKE").map(fs::read_to_string) {
                // Solo en desarrollo: recorrido automático de las pantallas (installer/test).
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                    let _ = window.eval(&script);
                });
            }
            #[cfg(not(debug_assertions))]
            let _ = window;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            status, space, writable, close_running, is_window_open, pick_folder, install_app, connect_mcp, install_modules, cancel, open_app, uninstall_app, minimize, close, test_log, test_shot
        ])
        .build(tauri::generate_context!())
        .expect("error al iniciar el instalador de VS Voxi")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                cancel(app.state::<Setup>());
                if matches!(app.state::<Setup>().mode, Mode::Uninstall(_)) {
                    clean_after_exit(&window_data());
                }
            }
        });
}

/// Solo en desarrollo: mensajes y capturas del recorrido automático (en la versión final no hacen nada).
#[tauri::command]
fn test_log(text: String) {
    if cfg!(debug_assertions) {
        eprintln!("[instalador] {text}");
    }
}

#[tauri::command]
fn test_shot(name: String) {
    if !cfg!(debug_assertions) {
        return;
    }
    if let Some(dir) = std::env::var_os("VSVOXI_SHOTS") {
        let file = PathBuf::from(dir).join(format!("{name}.png"));
        let _ = Command::new("import").args(["-window", "root"]).arg(file).status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modulos_coinciden_con_el_catalogo_de_vs_voxi() {
        let catalog = include_str!("../../../src-tauri/src/components.rs");
        for (id, check) in MODULES {
            assert!(catalog.contains(&format!("id: \"{id}\"")), "{id} no está en el catálogo");
            assert!(catalog.contains(&format!("check: \"{check}\"")), "la comprobación de {id} no coincide");
        }
        assert_eq!(catalog.matches("Entry { id:").count(), MODULES.len());
    }

    #[test]
    fn cierra_solo_lo_que_esta_en_su_carpeta() {
        let (ours, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        // Un programa cualquiera que tarda un minuto hace de VS Voxi en segundo plano.
        let (program, args): (PathBuf, &[&str]) = if cfg!(windows) {
            (PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32").join("ping.exe"), &["-n", "60", "127.0.0.1"])
        } else {
            (fs::canonicalize("/bin/sleep").unwrap(), &["60"])
        };
        let start = |dir: &Path| {
            let exe = dir.join(EXE);
            fs::copy(&program, &exe).unwrap();
            Command::new(exe).args(args).stdout(Stdio::null()).spawn().unwrap()
        };
        assert!(open_programs(ours.path()).is_empty());
        let (mut mine, mut foreign) = (start(ours.path()), start(other.path()));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(open_programs(ours.path()).len(), 1);
        assert!(!window_open(ours.path()), "un programa sin ventana no debe bloquear");
        let exe = ours.path().join(EXE);

        // Aunque siga en marcha se puede sustituir.
        let new = ours.path().join("nuevo");
        fs::write(&new, "versión nueva").unwrap();
        replace(ours.path(), &new, &exe).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "versión nueva");
        assert!(mine.try_wait().unwrap().is_none());

        // En Linux el proceso terminado sigue en la lista hasta que su padre lo recoge.
        let waiter = std::thread::spawn(move || mine.wait().unwrap());
        // Si algo falla, el programa vuelve a su sitio; mientras tanto nadie puede arrancarlo.
        let failed = with_program_closed(ours.path(), || {
            assert!(!exe.exists());
            Err("fallo".into())
        });
        assert_eq!(failed, Err("fallo".into()));
        assert_eq!(fs::read_to_string(&exe).unwrap(), "versión nueva");
        assert!(!waiter.join().unwrap().success());
        assert!(open_programs(ours.path()).is_empty());
        assert!(!ours.path().join(ASIDE).exists());
        assert!(foreign.try_wait().unwrap().is_none(), "ha cerrado un programa de otra carpeta");
        let _ = foreign.kill();
        let _ = foreign.wait();
    }

    #[test]
    fn carga_contiene_el_programa() {
        let mut zip = zip::ZipArchive::new(Cursor::new(PAYLOAD)).unwrap();
        assert!(zip.by_name(EXE).is_ok(), "la carga no lleva {EXE}");
    }
}
