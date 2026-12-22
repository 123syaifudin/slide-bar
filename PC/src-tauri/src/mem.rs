//! Penghemat memori.
//!
//! Tiga lapis, dari yang paling murah:
//! 1. Jendela yang disembunyikan diminta WebView2 memakai target memori RENDAH
//!    (`MemoryUsageTargetLevel`): cache gambar, skrip, dan GPU-nya dilepas, tetapi halamannya
//!    tetap berjalan sehingga sinkron dan pengingat di bilah tidak berhenti.
//! 2. Jendela sementara (panel, pencarian, pengaturan, pengambil layar) DIHANCURKAN beberapa
//!    detik setelah ditutup, bukan sekadar disembunyikan. Jendela dibuat ulang saat dibuka lagi.
//! 3. Saat DeckCraft didiamkan, working set seluruh prosesnya dikembalikan ke Windows sekali.
//!
//! Semua penutupan tertunda dikerjakan satu thread saja (dulu satu thread per penutupan).

use std::{
    collections::HashMap,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager, WebviewWindow};

/// Argumen WebView2 yang dipakai SEMUA jendela. Harus sama persis dengan `additionalBrowserArgs`
/// di `tauri.conf.json`: argumen berbeda membuat WebView2 menolak membuat jendela (kosong/hitam).
/// Kesamaannya dijaga tes `args_sama_dengan_tauri_conf`.
///
/// `--renderer-process-limit=1`   satu proses tampilan untuk semua jendela
/// `BackForwardCache` dkk. mati   fitur peramban yang tidak pernah dipakai aplikasi ini
/// `--js-flags=--optimize-for-size`   mesin JavaScript memilih hemat memori daripada kecepatan
pub const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate,MediaRouter,OptimizationHints,BackForwardCache,SpareRendererForSitePerProcess --renderer-process-limit=1 --disable-background-networking --js-flags=--optimize-for-size";

#[derive(Default)]
struct Sched {
    /// label → waktu jendela itu dihancurkan bila tidak dibuka lagi
    due: HashMap<String, Instant>,
    running: bool,
}

#[derive(Default)]
pub struct MemState {
    s: Arc<(Mutex<Sched>, Condvar)>,
}

/// Jendela `label` baru saja disembunyikan: turunkan memorinya, lalu tutup total setelah `after`
/// bila tidak dibuka lagi. `None` = biarkan hidup (hanya hemat).
pub fn hidden(app: &AppHandle, label: &str, after: Option<Duration>) {
    if let Some(w) = app.get_webview_window(label) {
        set_low(&w, true);
    }
    let st = app.state::<MemState>().s.clone();
    let mut g = st.0.lock().unwrap_or_else(|e| e.into_inner());
    match after {
        None => {
            g.due.remove(label);
        }
        Some(d) => {
            g.due.insert(label.to_string(), Instant::now() + d);
            if !std::mem::replace(&mut g.running, true) {
                let (app, st) = (app.clone(), st.clone());
                let _ = std::thread::Builder::new().name("dc-tutup".into()).stack_size(128 * 1024).spawn(move || reaper(app, st));
            }
        }
    }
    drop(g);
    st.1.notify_all();
}

/// Hancurkan jendela yang jatuh tempo; thread berhenti sendiri bila tidak ada lagi yang ditunggu.
fn reaper(app: AppHandle, st: Arc<(Mutex<Sched>, Condvar)>) {
    let mut g = st.0.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let now = Instant::now();
        let ready: Vec<String> = g.due.iter().filter(|(_, t)| **t <= now).map(|(l, _)| l.clone()).collect();
        if !ready.is_empty() {
            for l in &ready {
                g.due.remove(l);
            }
            drop(g);
            for l in ready {
                if let Some(w) = app.get_webview_window(&l) {
                    if !w.is_visible().unwrap_or(true) {
                        let _ = w.destroy();
                    }
                }
            }
            g = st.0.lock().unwrap_or_else(|e| e.into_inner());
            continue;
        }
        let Some(next) = g.due.values().min().copied() else {
            g.running = false;
            return;
        };
        g = st.1.wait_timeout(g, next.saturating_duration_since(now)).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// Jendela `label` ditampilkan: batalkan penutupan yang tertunda dan kembalikan performa normal.
pub fn shown(app: &AppHandle, label: &str) {
    app.state::<MemState>().s.0.lock().unwrap_or_else(|e| e.into_inner()).due.remove(label);
    if let Some(w) = app.get_webview_window(label) {
        set_low(&w, false);
    }
}

/// Minta WebView2 menghemat memori jendela ini (`low`) atau kembali normal.
/// Halaman tetap berjalan. Runtime WebView2 lama yang belum punya fungsi ini diabaikan diam-diam.
pub fn set_low(window: &WebviewWindow, low: bool) {
    #[cfg(windows)]
    {
        let _ = window.with_webview(move |wv| {
            use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL};
            use windows_core_62::Interface;
            unsafe {
                let Ok(core) = wv.controller().CoreWebView2() else { return };
                let Ok(c19) = core.cast::<ICoreWebView2_19>() else { return };
                let _ = c19.SetMemoryUsageTargetLevel(if low { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL });
            }
        });
    }
    #[cfg(not(windows))]
    let _ = (window, low);
}

/// Turunkan/kembalikan semua jendela sekaligus (dipakai saat DeckCraft didiamkan).
/// Jendela yang sedang tampil hanya diturunkan bila `include_visible`.
pub fn set_all_low(app: &AppHandle, low: bool, include_visible: bool) {
    for w in app.webview_windows().into_values() {
        let vis = w.is_visible().unwrap_or(true);
        if low && vis && !include_visible {
            continue;
        }
        if !low && !vis {
            continue;
        }
        set_low(&w, low);
    }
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
        ok.then_some(c.PrivateUsage as u64)
    }
}

/// Waktu (ms sejak epoch) terakhir pengguna aktif di salah satu jendela DeckCraft.
static LAST_ACTIVE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Dipanggil halaman (dibatasi tiap beberapa detik) saat ada gerakan mouse atau ketikan.
pub fn touch() {
    LAST_ACTIVE.store(now_ms(), std::sync::atomic::Ordering::Relaxed);
}

/// Sudah berapa detik tidak ada aktivitas.
pub fn idle_secs() -> u64 {
    now_ms().saturating_sub(LAST_ACTIVE.load(std::sync::atomic::Ordering::Relaxed)) / 1000
}

/// Kembalikan memori yang tidak terpakai ke Windows untuk proses `pids`.
#[cfg(windows)]
pub fn trim_pids(pids: &[u32]) {
    use windows::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, SetProcessWorkingSetSize, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA},
    };
    for pid in pids {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, *pid) {
                let _ = SetProcessWorkingSetSize(h, usize::MAX, usize::MAX);
                let _ = CloseHandle(h);
            }
        }
    }
}
#[cfg(not(windows))]
pub fn trim_pids(_pids: &[u32]) {}

// ------------------------------------------------------------------ laporan diagnostik

/// Jenis proses WebView2 dari baris perintahnya (`--type=renderer`, `gpu-process`, `utility` …).
pub fn proc_kind(cmd: &str) -> &'static str {
    match cmd.split("--type=").nth(1).map(|s| s.split([' ', '"']).next().unwrap_or("")) {
        Some("renderer") => "tampilan",
        Some("gpu-process") => "grafis",
        Some("utility") => "layanan",
        Some("crashpad-handler") => "pelapor galat",
        Some(_) => "lainnya",
        None => "induk WebView2",
    }
}

/// Jendela yang sedang ada beserta statusnya.
pub fn windows_report(app: &AppHandle) -> Value {
    let due = app.state::<MemState>().s.0.lock().unwrap_or_else(|e| e.into_inner()).due.keys().cloned().collect::<Vec<_>>();
    let mut v: Vec<Value> = app.webview_windows().iter().map(|(l, w)| json!({ "label": l, "visible": w.is_visible().unwrap_or(false), "closing": due.contains(l) })).collect();
    v.sort_by(|a, b| a["label"].as_str().cmp(&b["label"].as_str()));
    json!(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_sama_dengan_tauri_conf() {
        let c: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        for w in c["app"]["windows"].as_array().unwrap() {
            assert_eq!(w["additionalBrowserArgs"].as_str().unwrap(), BROWSER_ARGS, "argumen WebView2 harus sama di semua jendela");
        }
    }

    #[test]
    fn jenis_proses() {
        assert_eq!(proc_kind("msedgewebview2.exe --type=renderer --lang=id"), "tampilan");
        assert_eq!(proc_kind("\"x\" \"--type=gpu-process\""), "grafis");
        assert_eq!(proc_kind("msedgewebview2.exe --embedded-browser-webview=1"), "induk WebView2");
    }
}
