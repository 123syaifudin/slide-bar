//! Laporan diagnostik satu klik: versi, jendela, memori per proses, isi penyimpanan, cache, dan
//! catatan galat terakhir. Tidak memuat isi data pengguna (hanya nama kunci dan ukurannya).

#[cfg(windows)]
use std::sync::atomic::Ordering;
use std::{
    collections::VecDeque,
    fs,
    io::Write,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::{cache, mem, store::Store, AppState};

static START: OnceLock<Instant> = OnceLock::new();
static LOG: OnceLock<std::path::PathBuf> = OnceLock::new();
const LOG_MAX: u64 = 200 * 1024;

/// Siapkan berkas catatan dan catat penyebab bila aplikasi berhenti mendadak.
pub fn init(app: &AppHandle) {
    let _ = START.set(Instant::now());
    if let Ok(d) = app.path().app_data_dir() {
        let _ = fs::create_dir_all(&d);
        let p = d.join("deckcraft.log");
        if fs::metadata(&p).map(|m| m.len() > LOG_MAX).unwrap_or(false) {
            let _ = fs::rename(&p, d.join("deckcraft.old.log"));
        }
        let _ = LOG.set(p);
    }
    let old = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| {
        log(&format!("PANIC {i}"));
        old(i);
    }));
    log(&format!("mulai {}", app.package_info().version));
}

/// Perintah terakhir dari tampilan, untuk mencari penyebab macet (hanya namanya, bukan isinya).
static LAST: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

pub fn note(cmd: &str) {
    let mut l = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if l.back().is_some_and(|x| x == cmd) {
        return;
    }
    if l.len() >= 8 {
        l.pop_front();
    }
    l.push_back(cmd.into());
}

/// Periksa tiap 10 detik apakah thread utama dan pekerja masih menjawab. Bila tidak, catat perintah
/// terakhirnya di `deckcraft.log`, supaya macet di laptop pengguna bisa ditelusuri.
/// Thread utama yang benar-benar berhenti tidak bisa pulih sendiri: aplikasi dimulai ulang.
pub fn watch(app: AppHandle) {
    #[cfg(windows)]
    if let Some(h) = app.get_webview_window("main").and_then(|w| w.hwnd().ok()) {
        MAIN_HWND.store(h.0 as isize, Ordering::SeqCst);
    }
    let _ = std::thread::Builder::new().name("dc-jaga".into()).stack_size(256 * 1024).spawn(move || loop {
        std::thread::sleep(Duration::from_secs(10));
        for part in ["thread utama", "pekerja"] {
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            let t0 = Instant::now();
            if part == "pekerja" {
                tauri::async_runtime::spawn(async move { let _ = tx.send(()); });
            } else {
                let _ = app.run_on_main_thread(move || { let _ = tx.send(()); });
            }
            if rx.recv_timeout(Duration::from_secs(6)).is_err() {
                let l = LAST.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect::<Vec<_>>().join(", ");
                log(&format!("MACET: {part} tidak menjawab. Perintah terakhir: {l}"));
                let ok = rx.recv_timeout(Duration::from_secs(14)).is_ok();
                if ok {
                    log(&format!("pulih setelah {} detik", t0.elapsed().as_secs()));
                } else if part == "thread utama" && hung() {
                    restart(&app, "thread utama berhenti");
                }
            }
        }
    });
}

pub fn log(msg: &str) {
    let Some(p) = LOG.get() else { return };
    if let Ok(mut f) = fs::File::options().create(true).append(true).open(p) {
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "{at} {}", msg.replace('\n', " ⏎ ").chars().take(600).collect::<String>());
    }
}

#[cfg(windows)]
static MAIN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Menurut Windows sendiri ("Not responding"). Menu atau dialog yang terbuka tidak dihitung macet.
#[cfg(windows)]
fn hung() -> bool {
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsHungAppWindow};
    unsafe { IsHungAppWindow(HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _)).as_bool() }
}
#[cfg(not(windows))]
fn hung() -> bool {
    true
}

const RESTART_ENV: &str = "DECKCRAFT_PULIH";

fn epoch() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Dipanggil paling awal: tunggu proses lama benar-benar selesai sebelum memeriksa "sudah berjalan".
pub fn after_restart() {
    if std::env::var_os(RESTART_ENV).is_some() {
        std::thread::sleep(Duration::from_millis(1800));
    }
}

/// Simpan data lalu mulai ulang aplikasi. Paling sering sekali per 3 menit, supaya tidak berputar.
fn restart(app: &AppHandle, why: &str) {
    let last = std::env::var(RESTART_ENV).ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    if epoch().saturating_sub(last) < 180 {
        return log(&format!("{why}; tidak dimulai ulang karena baru saja dilakukan"));
    }
    log(&format!("{why}; aplikasi dimulai ulang"));
    if let Some(s) = app.try_state::<Arc<Store>>() {
        let s = s.inner().clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            s.flush_now();
            let _ = tx.send(());
        });
        let _ = rx.recv_timeout(Duration::from_secs(3));
    }
    let Ok(exe) = std::env::current_exe() else { return };
    if std::process::Command::new(exe).env(RESTART_ENV, epoch().to_string()).spawn().is_err() {
        return;
    }
    // thread utama sedang berhenti, jadi penutupan biasa bisa ikut menunggu selamanya
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    std::process::abort();
}

/// Proses tampilan WebView2 yang mati atau berhenti menanggapi tidak pulih sendiri: jendelanya tinggal
/// gambar yang tidak bisa diklik. Bilah dimuat ulang; jendela lain ditutup dan dibuat baru saat dibuka.
pub fn guard() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("jaga")
        .on_webview_ready(|w| {
            #[cfg(windows)]
            {
                let (app, label) = (w.app_handle().clone(), w.label().to_string());
                let _ = w.with_webview(move |p| unsafe {
                    use webview2_com::{Microsoft::Web::WebView2::Win32::*, ProcessFailedEventHandler};
                    let Ok(core) = p.controller().CoreWebView2() else { return };
                    let mut token = 0i64;
                    let h = ProcessFailedEventHandler::create(Box::new(move |core, args| {
                        let mut k = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                        if let Some(a) = args {
                            a.ProcessFailedKind(&mut k)?;
                        }
                        log(&format!("proses tampilan {label} gagal (jenis {})", k.0));
                        if k == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                            let app = app.clone();
                            std::thread::spawn(move || restart(&app, "WebView2 berhenti"));
                        } else if k == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED || k == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE {
                            if matches!(label.as_str(), "main" | "dock") {
                                if let Some(c) = core {
                                    c.Reload()?;
                                }
                            } else {
                                let (app, label) = (app.clone(), label.clone());
                                std::thread::spawn(move || app.get_webview_window(&label).map(|w| w.destroy()));
                            }
                        }
                        Ok(())
                    }));
                    let _ = core.add_ProcessFailed(&h, &mut token);
                });
            }
            #[cfg(not(windows))]
            let _ = w;
        })
        .build()
}

/// Galat dari halaman (dipanggil penangkap galat di `common.js`).
#[tauri::command]
pub fn diag_log(window: tauri::WebviewWindow, msg: String) {
    log(&format!("[{}] {msg}", window.label()));
}

#[tauri::command(async)]
pub fn diag_report(app: AppHandle) -> Value {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    // pemindaian terpisah: daftar proses lengkap dibuang lagi setelah laporan selesai
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_memory().with_cmd(UpdateKind::Always));
    let me = std::process::id();
    let mut total = 0;
    let mut procs: Vec<Value> = crate::care::own_tree(&sys)
        .into_iter()
        .filter_map(|pid| {
            let p = sys.process(pid)?;
            #[cfg(windows)]
            let m = mem::private_memory(pid.as_u32()).unwrap_or_else(|| p.memory());
            #[cfg(not(windows))]
            let m = p.memory();
            total += m;
            let kind = if pid.as_u32() == me { "inti Rust" } else { mem::proc_kind(&p.cmd().iter().map(|c| c.to_string_lossy()).collect::<Vec<_>>().join(" ")) };
            Some(json!({ "pid": pid.as_u32(), "kind": kind, "mem": m }))
        })
        .collect();
    procs.sort_by_key(|p| std::cmp::Reverse(p["mem"].as_u64()));
    let store = app.state::<Arc<Store>>();
    let sizes = store.sizes();
    let st = app.state::<AppState>();
    let tail = LOG.get().and_then(|p| fs::read_to_string(p).ok()).map(|t| {
        let l: Vec<&str> = t.lines().collect();
        l[l.len().saturating_sub(25)..].join("\n")
    });
    json!({
        "version": app.package_info().version.to_string(),
        "os": System::long_os_version(),
        "arch": std::env::consts::ARCH,
        "webview": tauri::webview_version().ok(),
        "uptime": START.get().map(|t| t.elapsed().as_secs()),
        "memTotal": total,
        "processes": procs,
        "windows": mem::windows_report(&app),
        "storeBytes": sizes.iter().map(|x| x.1).sum::<usize>(),
        "store": sizes.iter().take(8).map(|(k, n)| json!([k, n])).collect::<Vec<_>>(),
        "iconCache": st.icons.bytes(),
        "photoCache": app.state::<Arc<crate::tg::Tg>>().thumb_bytes(),
        "diskCache": cache::disk_size(&app),
        "log": tail,
    })
}

/// Kosongkan semua cache gambar (RAM dan disk). Data pengguna tidak tersentuh.
#[tauri::command(async)]
pub fn cache_clear(app: AppHandle) {
    app.state::<AppState>().icons.clear();
    app.state::<Arc<crate::tg::Tg>>().thumb_clear();
    cache::disk_clear(&app);
}
