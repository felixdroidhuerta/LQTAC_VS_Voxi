//! Consultas al sistema que no tiene la biblioteca estándar.
use std::path::{Path, PathBuf};

/// Espacio libre en la unidad de `dir` (que debe existir).
#[cfg(windows)]
pub fn free_disk(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

#[cfg(not(windows))]
pub fn free_disk(_: &Path) -> Option<u64> {
    None
}

/// Programas en marcha cuyo ejecutable está dentro de `dir`: la ventana de VS Voxi, el servidor MCP que
/// arrancan Claude o Codex sin ventana y los motores locales. No cuenta este proceso.
pub fn processes_in(dir: &Path) -> Vec<(u32, PathBuf)> {
    let Ok(dir) = std::fs::canonicalize(dir) else { return Vec::new() };
    all_processes()
        .into_iter()
        .filter(|(pid, exe)| *pid != std::process::id() && inside(exe, &dir))
        .collect()
}

/// Si el programa se ha movido estando en marcha, Windows puede dar aún su ruta anterior: vale la de su carpeta.
fn inside(exe: &Path, dir: &Path) -> bool {
    std::fs::canonicalize(exe).or_else(|_| std::fs::canonicalize(exe.parent().unwrap_or(exe))).is_ok_and(|e| e.starts_with(dir))
}

/// El proceso tiene alguna ventana visible, también minimizada.
#[cfg(windows)]
pub fn has_window(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};
    unsafe extern "system" fn look(window: HWND, data: LPARAM) -> i32 {
        let search = &mut *(data as *mut (u32, bool));
        let mut owner = 0;
        GetWindowThreadProcessId(window, &mut owner);
        search.1 = owner == search.0 && IsWindowVisible(window) != 0;
        (!search.1) as i32
    }
    let mut search = (pid, false);
    unsafe { EnumWindows(Some(look), &mut search as *mut _ as LPARAM) };
    search.1
}

#[cfg(not(windows))]
pub fn has_window(_: u32) -> bool {
    false
}

#[cfg(windows)]
fn all_processes() -> Vec<(u32, PathBuf)> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut found = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            // Los procesos de otros usuarios no se pueden consultar: se pasan por alto.
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
            if !process.is_null() {
                let mut buffer = [0u16; 1024];
                let mut length = buffer.len() as u32;
                if QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length) != 0 {
                    found.push((entry.th32ProcessID, PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length as usize]))));
                }
                CloseHandle(process);
            }
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    found
}

/// Cierra un proceso y espera a que termine (5 s como mucho).
#[cfg(windows)]
pub fn terminate(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
        if !process.is_null() {
            if TerminateProcess(process, 1) != 0 {
                WaitForSingleObject(process, 5000);
            }
            CloseHandle(process);
        }
    }
}

#[cfg(not(windows))]
fn all_processes() -> Vec<(u32, PathBuf)> {
    let Ok(list) = std::fs::read_dir("/proc") else { return Vec::new() };
    list.flatten().filter_map(|e| Some((e.file_name().to_str()?.parse().ok()?, std::fs::read_link(e.path().join("exe")).ok()?))).collect()
}

#[cfg(not(windows))]
pub fn terminate(pid: u32) {
    let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
}
