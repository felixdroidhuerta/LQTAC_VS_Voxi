//! Microsoft Edge WebView2: VS Voxi y su instalador lo necesitan para mostrar sus ventanas.
//!
//! Se comprueba antes de abrir ninguna ventana. Si falta, se avisa con un cuadro de Windows y se
//! instala con el instalador oficial de Microsoft (necesita conexión). Sin WebView2 no se continúa.
//! El instalador de VS Voxi usa este mismo archivo (installer/src-tauri/src/main.rs).
use std::path::Path;

/// Identificador del entorno de ejecución WebView2 «Evergreen» en EdgeUpdate.
#[allow(dead_code)]
const CLIENT: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
/// Página oficial de descarga, por si no se puede usar el instalador incluido.
pub const DOWNLOAD_PAGE: &str = "https://developer.microsoft.com/microsoft-edge/webview2/";

/// Versión instalada de WebView2, o `None` si no está. Microsoft indica mirar `pv` en estas tres
/// claves (equipo de 64 bits, equipo de 32 bits y usuario); vacía o 0.0.0.0 significa que no está.
#[cfg(windows)]
pub fn version() -> Option<String> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;
    let places = [
        (HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{CLIENT}")),
        (HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{CLIENT}")),
        (HKEY_CURRENT_USER, format!(r"Software\Microsoft\EdgeUpdate\Clients\{CLIENT}")),
    ];
    places.iter().find_map(|(hive, path)| {
        let value: String = RegKey::predef(*hive).open_subkey(path).ok()?.get_value("pv").ok()?;
        let value = value.trim().to_string();
        (!value.is_empty() && value != "0.0.0.0").then_some(value)
    })
}

/// Fuera de Windows (desarrollo y pruebas) el navegador del sistema hace de WebView.
#[cfg(not(windows))]
pub fn version() -> Option<String> {
    Some("sistema".into())
}

#[cfg(windows)]
mod dialog {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDOK, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_OKCANCEL, MB_SETFOREGROUND};
    fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
    pub fn ask(title: &str, text: &str) -> bool {
        let (text, title) = (wide(text), wide(title));
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OKCANCEL | MB_ICONINFORMATION | MB_SETFOREGROUND) == IDOK }
    }
    pub fn error(title: &str, text: &str) {
        let (text, title) = (wide(text), wide(title));
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND) };
    }
}

#[cfg(not(windows))]
mod dialog {
    pub fn ask(_: &str, text: &str) -> bool { eprintln!("{text}"); false }
    pub fn error(_: &str, text: &str) { eprintln!("{text}"); }
}

/// Dónde está el instalador oficial de WebView2.
#[derive(Clone, Copy)]
pub enum Bootstrapper<'a> {
    /// Incluido dentro del ejecutable (instalador de VS Voxi).
    Embedded(&'a [u8]),
    /// Copiado junto al programa (tools\webview2).
    #[allow(dead_code)]
    File(&'a Path),
}

/// Comprueba WebView2 y, si falta, obliga a instalarlo. Devuelve `false` si no se puede continuar:
/// quien llama debe salir sin abrir ninguna ventana.
pub fn ensure(title: &str, what: &str, bootstrapper: Bootstrapper) -> bool {
    if version().is_some() {
        return true;
    }
    let question = format!(
        "{what} necesita Microsoft Edge WebView2 para mostrar sus ventanas y no está instalado en este equipo.\n\n\
         Pulsa Aceptar para instalarlo ahora. Es el componente oficial de Microsoft, ocupa unos 150 MB y necesita conexión a internet.\n\n\
         Sin WebView2 no se puede continuar."
    );
    if !dialog::ask(title, &question) {
        dialog::error(title, &format!("Sin Microsoft Edge WebView2 no se puede continuar.\n\nVuelve a intentarlo cuando quieras instalarlo, o descárgalo de:\n{DOWNLOAD_PAGE}"));
        return false;
    }
    match install(bootstrapper) {
        Ok(()) if version().is_some() => true,
        Ok(()) => {
            dialog::error(title, &format!("La instalación de WebView2 no se completó.\n\nComprueba la conexión a internet y vuelve a intentarlo, o instálalo desde:\n{DOWNLOAD_PAGE}"));
            false
        }
        Err(e) => {
            dialog::error(title, &format!("No se pudo instalar WebView2: {e}\n\nPuedes instalarlo desde:\n{DOWNLOAD_PAGE}"));
            false
        }
    }
}

/// Ejecuta el instalador oficial con su propia ventana de progreso y espera a que termine. Sin
/// permisos de administrador lo instala solo para el usuario actual.
fn install(bootstrapper: Bootstrapper) -> Result<(), String> {
    let temporary;
    let exe: &Path = match bootstrapper {
        Bootstrapper::File(path) if path.is_file() => path,
        Bootstrapper::File(_) => return Err("falta el instalador de WebView2 junto a VS Voxi (tools\\webview2)".into()),
        Bootstrapper::Embedded(bytes) if bytes.is_empty() => return Err("este instalador no incluye WebView2".into()),
        Bootstrapper::Embedded(bytes) => {
            temporary = std::env::temp_dir().join(format!("vs-voxi-webview2-{}.exe", std::process::id()));
            std::fs::write(&temporary, bytes).map_err(|e| e.to_string())?;
            &temporary
        }
    };
    let status = std::process::Command::new(exe).arg("/install").status().map_err(|e| e.to_string());
    if let Bootstrapper::Embedded(_) = bootstrapper {
        let _ = std::fs::remove_file(exe);
    }
    status?;
    // El registro puede tardar un momento en reflejar la instalación.
    for _ in 0..20 {
        if version().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    Ok(())
}
