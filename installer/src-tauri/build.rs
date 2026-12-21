//! Copia los dibujos de Voxi de la aplicación (src/assets) a la interfaz del instalador y comprueba
//! que existe la carga que prepara build/build-installer.ps1.
use std::fs;
use std::path::Path;

fn copy(from: &Path, to: &Path) {
    println!("cargo:rerun-if-changed={}", from.display());
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).expect("carpeta de recursos");
    }
    fs::copy(from, to).unwrap_or_else(|e| panic!("No se pudo copiar {}: {e}", from.display()));
}

fn main() {
    let app = Path::new("../../src/assets");
    let ui = Path::new("../ui/assets");
    for name in ["idle", "escuchando", "pensando", "procesando", "hablando", "exito", "aviso", "error", "durmiendo"] {
        copy(&app.join("voxi").join(format!("{name}.webp")), &ui.join("voxi").join(format!("{name}.webp")));
    }
    copy(&app.join("splash.webp"), &ui.join("fondo.webp"));
    copy(&app.join("voxi-logo.svg"), &ui.join("logo.svg"));
    for file in ["vsvoxi.zip", "version.txt", "webview2-setup.exe"] {
        println!("cargo:rerun-if-changed=payload/{file}");
        if !Path::new("payload").join(file).exists() {
            panic!("Falta payload/{file}. Crea el instalador con build\\build-installer.ps1");
        }
    }
    tauri_build::build();
}
