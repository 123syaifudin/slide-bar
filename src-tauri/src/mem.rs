//! Menjaga Slide Bar tetap ringan di memori.
//!
//! 1. Semua jendela berbagi SATU proses tampilan WebView2 (`--renderer-process-limit=1`).
//! 2. Jendela yang sedang tersembunyi diminta memakai memori sesedikit mungkin.
//! 3. Jendela yang lama tidak dipakai (panel, pengaturan, pencarian, pengambil warna)
//!    ditutup total, lalu dibuat lagi saat dibutuhkan.
//! 4. Angka pemakaian memori dihitung seperti Task Manager (memori pribadi), bukan
//!    menjumlahkan memori bersama yang terhitung berkali-kali.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Manager};

/// Argumen WebView2 yang sama untuk semua jendela (harus identik supaya berbagi proses).
pub const BROWSER_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --renderer-process-limit=1 --disable-background-networking";

#[derive(Default)]
pub struct MemState {
    gen: Mutex<HashMap<String, u64>>,
}

/// Minta WebView2 memakai memori rendah (saat jendela tersembunyi) atau normal.
pub fn set_low(w: &tauri::WebviewWindow, low: bool) {
    #[cfg(windows)]
    {
        let _ = w.with_webview(move |wv| unsafe {
            use webview2_com::Microsoft::Web::WebView2::Win32::{
                ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
            };
            use windows_core_62::Interface;
            if let Ok(core) = wv.controller().CoreWebView2() {
                if let Ok(c) = core.cast::<ICoreWebView2_19>() {
                    let level = if low { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
                    let _ = c.SetMemoryUsageTargetLevel(level);
                }
            }
        });
    }
    #[cfg(not(windows))]
    let _ = (w, low);
}

fn bump(app: &AppHandle, label: &str) -> u64 {
    let st = app.state::<MemState>();
    let mut g = st.gen.lock().unwrap();
    let e = g.entry(label.to_string()).or_insert(0);
    *e += 1;
    *e
}

/// Jendela baru saja ditampilkan: kembalikan ke mode normal dan batalkan penutupan otomatis.
pub fn shown(app: &AppHandle, label: &str) {
    bump(app, label);
    if let Some(w) = app.get_webview_window(label) {
        set_low(&w, false);
    }
}

/// Jendela baru saja disembunyikan: hemat memori sekarang, dan tutup total bila
/// tidak dibuka lagi dalam waktu `close_after`.
pub fn hidden(app: &AppHandle, label: &str, close_after: Option<Duration>) {
    let g = bump(app, label);
    if let Some(w) = app.get_webview_window(label) {
        set_low(&w, true);
    }
    let Some(delay) = close_after else { return };
    let app = app.clone();
    let label = label.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        let same = app.state::<MemState>().gen.lock().unwrap().get(&label).copied() == Some(g);
        if !same {
            return;
        }
        let h = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(w) = h.get_webview_window(&label) {
                if !w.is_visible().unwrap_or(true) {
                    let _ = w.destroy();
                }
            }
        });
    });
}

/// Memori pribadi sebuah proses (sama dengan kolom "Memory" di Task Manager).
#[cfg(windows)]
pub fn private_memory(pid: u32) -> Option<u64> {
    use std::mem::size_of;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut ex2 = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        let mut out = None;
        if GetProcessMemoryInfo(h, &mut ex2 as *mut _ as *mut PROCESS_MEMORY_COUNTERS, ex2.cb).is_ok() && ex2.PrivateWorkingSetSize > 0 {
            out = Some(ex2.PrivateWorkingSetSize as u64);
        } else {
            // Windows lama: pakai "private bytes"
            let mut ex = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
            if GetProcessMemoryInfo(h, &mut ex as *mut _ as *mut PROCESS_MEMORY_COUNTERS, ex.cb).is_ok() {
                out = Some(ex.PrivateUsage as u64);
            }
        }
        let _ = CloseHandle(h);
        out
    }
}
