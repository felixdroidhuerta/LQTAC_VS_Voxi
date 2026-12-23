//! Utilidades compartidas: errores, nombres de archivo, procesos externos.
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub type R<T> = Result<T, String>;

pub fn err<T>(message: impl Into<String>) -> R<T> {
    Err(message.into())
}

/// Memoria que queda libre en el equipo, en GB.
#[cfg(windows)]
pub fn free_memory_gb() -> Option<f64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut state: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    state.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    (unsafe { GlobalMemoryStatusEx(&mut state) } != 0).then(|| state.ullAvailPhys as f64 / 1024f64.powi(3))
}
#[cfg(not(windows))]
pub fn free_memory_gb() -> Option<f64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: f64 = text.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?.trim().trim_end_matches(" kB").parse().ok()?;
    Some(kb / 1024f64.powi(2))
}

pub fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

/// Fecha local legible para proyectos (AAAA-MM-DD HH:MM:SS, UTC por sencillez).
pub fn timestamp() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", rem / 3600, (rem % 3600) / 60, rem % 60)
}

pub fn iso_now() -> String {
    timestamp().replace(' ', "T") + "Z"
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Nombre seguro para archivos: solo letras ASCII, números, punto, guion y guion bajo.
pub fn safe_name(value: &str, fallback: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        let base = match c {
            'á' | 'à' | 'ä' | 'â' | 'Á' | 'À' | 'Ä' | 'Â' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'Ó' | 'Ò' | 'Ö' | 'Ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
            'ñ' => 'n',
            'Ñ' => 'N',
            'ç' | 'Ç' => 'c',
            other => other,
        };
        if base.is_ascii_alphanumeric() || matches!(base, '.' | '-' | '_') {
            out.push(base);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed: String = out.trim_matches(|c| c == '.' || c == '_').chars().take(80).collect();
    if trimmed.is_empty() { fallback.to_string() } else { trimmed }
}

/// Ruta nueva en la carpeta de salidas: <nombre>_<milisegundos><ext>.
pub fn output_file(dir: &Path, name: &str, ext: &str) -> PathBuf {
    let _ = std::fs::create_dir_all(dir);
    let ext = if ext.starts_with('.') { ext.to_string() } else { format!(".{ext}") };
    let base = safe_name(name, "voice_render");
    let mut candidate = dir.join(format!("{base}_{}{ext}", now_ms()));
    let mut n = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{base}_{}_{n}{ext}", now_ms()));
        n += 1;
    }
    candidate
}

pub fn unique_target(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let _ = std::fs::create_dir_all(dir);
    let mut target = dir.join(format!("{stem}{ext}"));
    let mut n = 2;
    while target.exists() {
        target = dir.join(format!("{stem}_{n}{ext}"));
        n += 1;
    }
    target
}

pub fn existing_file(value: Option<&str>) -> R<PathBuf> {
    let value = value.filter(|v| !v.trim().is_empty()).ok_or("Falta el archivo de audio.")?;
    let path = PathBuf::from(value);
    let path = std::fs::canonicalize(&path).unwrap_or(path);
    if !path.is_file() {
        return err(format!("No existe el audio: {}", path.display()));
    }
    Ok(strip_unc(path))
}

/// canonicalize en Windows devuelve \\?\C:\…; FFmpeg y Python prefieren la ruta normal.
pub fn strip_unc(path: PathBuf) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if !rest.starts_with("UNC") {
            return PathBuf::from(rest);
        }
    }
    path
}

pub struct Output {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

/// Ejecuta un proceso sin ventana de consola, con límite de tiempo.
pub async fn run(program: &Path, args: &[String], cwd: Option<&Path>, envs: &[(String, String)], timeout_secs: u64) -> R<Output> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    no_window(&mut cmd);
    let child = cmd.spawn().map_err(|e| format!("No se pudo ejecutar {}: {e}", program.display()))?;
    match tokio::time::timeout(Duration::from_secs(timeout_secs), child.wait_with_output()).await {
        Ok(Ok(out)) => Ok(Output { status: out.status.code().unwrap_or(-1), stdout: out.stdout, stderr: String::from_utf8_lossy(&out.stderr).to_string() }),
        Ok(Err(e)) => err(format!("{} falló: {e}", program.display())),
        Err(_) => err(format!("{} tardó demasiado y se ha detenido.", program.file_name().unwrap_or_default().to_string_lossy())),
    }
}

#[allow(unused_variables)]
pub fn no_window(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
}

pub fn tail(text: &str, max: usize) -> String {
    let t = text.trim();
    if t.len() <= max { t.to_string() } else { t[t.len() - max..].to_string() }
}

pub fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nombres_seguros() {
        assert_eq!(safe_name("Narración  de prueba!", "x"), "Narracion_de_prueba");
        assert_eq!(safe_name("../..", "x"), "x");
        assert_eq!(safe_name("", "fallback"), "fallback");
    }
    #[test]
    fn fechas() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20808), (2026, 12, 21));
    }
}
