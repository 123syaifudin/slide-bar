//! Laporan diagnostik satu klik: versi, jendela, memori per proses, isi penyimpanan, cache, dan
//! catatan galat terakhir. Tidak memuat isi data pengguna (hanya nama kunci dan ukurannya).

use std::{
    fs,
    io::Write,
    sync::{Arc, OnceLock},
    time::Instant,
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

pub fn log(msg: &str) {
    let Some(p) = LOG.get() else { return };
    if let Ok(mut f) = fs::File::options().create(true).append(true).open(p) {
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "{at} {}", msg.replace('\n', " ⏎ ").chars().take(600).collect::<String>());
    }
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
