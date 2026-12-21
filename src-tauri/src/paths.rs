//! Carpetas de VS Voxi. Una sola resolución para la ventana, el modo MCP y Voxi.
//!
//! Instalado (instalador o portable):
//!   <raíz>/VS Voxi.exe
//!   <raíz>/tools/ffmpeg/ffmpeg.exe        FFmpeg (solo audio)
//!   <raíz>/engine/                        motores locales opcionales (componentes qwen y melo, con su Python)
//!   <raíz>/voxi/                          IA de Voxi (componente)
//!   <raíz>/components/                    registro de componentes instalados
//!   <raíz>/data/                          proyectos, salidas, voces clonadas, STT, MCP, Voxi
//! Desarrollo: la raíz es el repositorio; el motor Python antiguo se busca en ..\LQTAC_VS.
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Layout {
    pub install_root: PathBuf,
    pub engine_root: PathBuf,
    pub data_root: PathBuf,
    pub outputs: PathBuf,
    pub projects: PathBuf,
    pub stt: PathBuf,
    pub voices: PathBuf,
    pub mcp: PathBuf,
    pub voxi_data: PathBuf,
    pub components: PathBuf,
    pub voxi_root: PathBuf,
    pub installed: bool,
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn install_root() -> (PathBuf, bool) {
    if let Some(root) = env_path("VSVOXI_ROOT") {
        return (root, true);
    }
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."));
    let installed = ["build-info.json", "tools", "engine", "components"].iter().any(|m| exe_dir.join(m).exists());
    if installed || !cfg!(debug_assertions) {
        return (exe_dir, true);
    }
    // cargo run / tauri dev: src-tauri está dentro del repositorio.
    (PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().map(Path::to_path_buf).unwrap_or(exe_dir), false)
}

impl Layout {
    pub fn resolve() -> Layout {
        let (root, installed) = install_root();
        Layout::from_root(&root, installed)
    }

    pub fn from_root(root: &Path, installed: bool) -> Layout {
        let engine_candidates = [
            env_path("LQTAC_VOICE_SOURCE_ROOT"),
            Some(root.join("engine")),
            root.parent().map(|p| p.join("LQTAC_VS")),
        ];
        let engine_root = engine_candidates.iter().flatten().find(|p| p.exists()).cloned().unwrap_or_else(|| root.join("engine"));
        let data_root = env_path("LQTAC_VOICE_DATA_ROOT").unwrap_or_else(|| root.join("data"));
        Layout {
            install_root: root.to_path_buf(),
            engine_root,
            outputs: env_path("LQTAC_VOICE_OUTPUT_ROOT").unwrap_or_else(|| data_root.join("outputs")),
            projects: data_root.join("projects"),
            stt: env_path("LQTAC_STT_ROOT").unwrap_or_else(|| data_root.join("stt")),
            voices: data_root.join("voices"),
            mcp: data_root.join("mcp"),
            voxi_data: data_root.join("voxi"),
            components: root.join("components"),
            voxi_root: env_path("VOXI_ROOT").unwrap_or_else(|| root.join("voxi")),
            data_root,
            installed,
        }
    }

    pub fn ensure_dirs(&self) {
        for dir in [&self.outputs, &self.projects, &self.voices, &self.mcp, &self.voxi_data] {
            let _ = std::fs::create_dir_all(dir);
        }
    }

    /// FFmpeg: el de la app, el del motor antiguo o el del sistema.
    pub fn ffmpeg(&self) -> Option<PathBuf> {
        let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        let candidates = [
            env_path("VSVOXI_FFMPEG"),
            Some(self.install_root.join("tools").join("ffmpeg").join(exe)),
            Some(self.engine_root.join("tools").join("ffmpeg").join("bin").join("ffmpeg.exe")),
            Some(self.engine_root.join("tools").join("ffmpeg").join("ffmpeg.exe")),
        ];
        if let Some(found) = candidates.iter().flatten().find(|p| p.exists()) {
            return Some(found.clone());
        }
        which(exe)
    }

    /// Python de un entorno local (componentes qwen y melo).
    pub fn venv_python(&self, venv: &str) -> Option<PathBuf> {
        let base = self.engine_root.join("runtime").join(venv);
        [base.join("Scripts").join("python.exe"), base.join("bin").join("python3")].into_iter().find(|p| p.exists())
    }

    pub fn engine_script(&self, name: &str) -> PathBuf {
        self.engine_root.join("app").join(name)
    }

    /// Los modelos de Hugging Face de los motores locales viajan con la app (y se borran con ella).
    pub fn hf_home(&self) -> Option<PathBuf> {
        if self.installed && self.engine_root.starts_with(&self.install_root) {
            Some(self.engine_root.join("runtime").join("hf_cache"))
        } else {
            None
        }
    }
}

pub fn which(exe: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join(exe)).find(|p| p.is_file())
}

/// Un venv guarda en pyvenv.cfg la ruta absoluta del Python con el que se creó; al instalar el componente en otra
/// carpeta deja de existir. Se apunta al Python que trae el propio componente.
pub fn repair_venv_homes(engine_root: &Path) -> Vec<String> {
    let mut fixed = Vec::new();
    let runtime = engine_root.join("runtime");
    let Ok(entries) = std::fs::read_dir(&runtime) else { return fixed };
    let version_re = regex::Regex::new(r"(?m)^\s*version(?:_info)?\s*=\s*(\d+)\.(\d+)").unwrap();
    let home_re = regex::Regex::new(r"(?m)^(\s*home\s*=\s*)(.*?)\s*$").unwrap();
    let exe_re = regex::Regex::new(r"(?m)^(\s*executable\s*=\s*)(.*?)\s*$").unwrap();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with(".venv") || !entry.path().is_dir() {
            continue;
        }
        let cfg = entry.path().join("pyvenv.cfg");
        let Ok(text) = std::fs::read_to_string(&cfg) else { continue };
        let Some(caps) = version_re.captures(&text) else { continue };
        let home = engine_root.join("tools").join("python").join(format!("Python{}{}", &caps[1], &caps[2]));
        if !home.join("python.exe").exists() {
            continue;
        }
        let current = home_re.captures(&text).map(|c| c[2].to_string()).unwrap_or_default();
        if Path::new(&current) == home {
            continue;
        }
        let home_s = home.to_string_lossy().to_string();
        let exe_s = home.join("python.exe").to_string_lossy().to_string();
        let next = home_re.replace(&text, |c: &regex::Captures| format!("{}{}", &c[1], home_s)).to_string();
        let next = exe_re.replace(&next, |c: &regex::Captures| format!("{}{}", &c[1], exe_s)).to_string();
        if std::fs::write(&cfg, next).is_ok() {
            fixed.push(name);
        }
    }
    fixed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_instalado() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("engine")).unwrap();
        let l = Layout::from_root(dir.path(), true);
        assert_eq!(l.engine_root, dir.path().join("engine"));
        assert_eq!(l.projects, dir.path().join("data").join("projects"));
        assert_eq!(l.voxi_root, dir.path().join("voxi"));
        assert_eq!(l.hf_home(), Some(dir.path().join("engine").join("runtime").join("hf_cache")));
    }

    #[test]
    fn repara_pyvenv() {
        let dir = tempfile::tempdir().unwrap();
        let engine = dir.path();
        std::fs::create_dir_all(engine.join("tools/python/Python312")).unwrap();
        std::fs::write(engine.join("tools/python/Python312/python.exe"), "").unwrap();
        std::fs::create_dir_all(engine.join("runtime/.venv_qwen")).unwrap();
        std::fs::write(engine.join("runtime/.venv_qwen/pyvenv.cfg"), "home = C:\\otro\\Python312\nversion = 3.12.10\nexecutable = C:\\otro\\Python312\\python.exe\n").unwrap();
        assert_eq!(repair_venv_homes(engine), vec![".venv_qwen".to_string()]);
        let cfg = std::fs::read_to_string(engine.join("runtime/.venv_qwen/pyvenv.cfg")).unwrap();
        assert!(cfg.contains(&engine.join("tools").join("python").join("Python312").to_string_lossy().to_string()));
        assert!(repair_venv_homes(engine).is_empty());
    }
}
