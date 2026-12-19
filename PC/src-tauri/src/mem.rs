//! Penghemat memori: jendela yang jarang dipakai (panel, pencarian, pengaturan, pengambil warna)
//! dihancurkan setelah beberapa waktu disembunyikan, supaya proses WebView2-nya hilang dan
//! memorinya kembali ke Windows. Jendela dibuat ulang otomatis saat dibuka lagi.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use tauri::{AppHandle, Manager, WebviewWindow};

/// Argumen WebView2 yang dipakai semua jendela (satu proses render, tanpa jaringan latar).
pub const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --renderer-process-limit=1 --disable-background-networking";

#[derive(Default)]
pub struct MemState {
    gen: Arc<Mutex<HashMap<String, u64>>>,
}

fn bump(app: &AppHandle, label: &str) -> u64 {
    let st = app.state::<MemState>();
    let mut g = st.gen.lock().unwrap();
    let n = g.entry(label.to_string()).or_insert(0);
    *n += 1;
    *n
}

/// Jendela `label` baru saja disembunyikan: tutup total setelah `after` bila tidak dibuka lagi.
/// `None` = biarkan tetap hidup (hanya batalkan penutupan yang tertunda).
pub fn hidden(app: &AppHandle, label: &str, after: Option<Duration>) {
    let gen = bump(app, label);
    let Some(after) = after else { return };
    let app = app.clone();
    let label = label.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(after);
        let still = app.state::<MemState>().gen.lock().unwrap().get(&label).copied() == Some(gen);
        if !still {
            return;
        }
        if let Some(w) = app.get_webview_window(&label) {
            if !w.is_visible().unwrap_or(true) {
                let _ = w.destroy();
            }
        }
    });
}

/// Jendela `label` ditampilkan: batalkan penutupan yang tertunda.
pub fn shown(app: &AppHandle, label: &str) {
    bump(app, label);
}

/// Bar sedang disembunyikan (`low = true`): kosongkan working set supaya memori dikembalikan.
pub fn set_low(_window: &WebviewWindow, low: bool) {
    #[cfg(windows)]
    if low {
        use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        unsafe {
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }
    #[cfg(not(windows))]
    let _ = low;
}

/// Memori pribadi (byte) satu proses, seperti kolom "Memory" di Task Manager.
#[cfg(windows)]
pub fn private_memory(pid: u32) -> Option<u64> {
    use windows::Win32::{
        Foundation::CloseHandle,
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let ok = K32GetProcessMemoryInfo(h, &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb).as_bool();
        let _ = CloseHandle(h);
        if ok {
            Some(c.PrivateUsage as u64)
        } else {
            None
        }
    }
}
