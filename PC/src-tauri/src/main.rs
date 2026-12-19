// Sembunyikan jendela konsol di Windows saat build release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clip;
mod layout;
mod dock;
mod mem;
mod lan;
mod phone;
mod paircode;
mod ext;
mod aset;
mod translate;
mod tg;
mod crypt;
mod lapangan;
mod care;
mod update;
#[cfg(windows)]
mod dockwin;
mod docs;
mod donasi;
mod google;
mod store;
#[cfg(windows)]
mod win;

use std::{
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sysinfo::System;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::ShortcutState;

use store::Store;

const SHORTCUT: &str = "ctrl+alt+b";
const SEARCH_SHORTCUT: &str = "ctrl+alt+space";
const DOCK_SHORTCUT: &str = "ctrl+alt+d";
/// Ukuran jendela pencarian (piksel logis, termasuk ruang bayangan).
const SEARCH_W: f64 = 680.0;
const SEARCH_H: f64 = 520.0;
/// Ukuran panel alat (piksel logis, termasuk ruang bayangan).
const PANEL_W: f64 = 440.0;
const PANEL_H: f64 = 640.0;

/// Posisi yang dipilih pengguna.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
    /// Memanjang horizontal, menempel tepat di atas/bawah taskbar Windows.
    Taskbar,
}

impl Side {
    fn parse(s: &str) -> Side {
        match s {
            "left" => Side::Left,
            "taskbar" => Side::Taskbar,
            _ => Side::Right,
        }
    }
}

#[derive(Clone, Copy)]
struct Dock {
    side: Side,
    reserve: bool,
    visible: bool,
    /// Tebal bar dalam piksel logis (lebar untuk kiri/kanan, tinggi untuk taskbar).
    size: f64,
}

struct AppState {
    sys: Mutex<System>,
    /// Daftar proses untuk widget "memori DeckCraft": dipisah dari `sys` supaya pembacaan proses
    /// yang berat tidak menahan widget CPU/RAM (dan thread utama).
    procs: Mutex<System>,
    own_cache: Mutex<(Instant, Vec<sysinfo::Pid>)>,
    dock: Mutex<Dock>,
    #[cfg_attr(not(windows), allow(dead_code))]
    screen_sig: Mutex<String>,
    alarm_gen: AtomicU64,
    panel: Mutex<PanelState>,
    reminders: Mutex<Vec<Reminder>>,
    fired: Mutex<std::collections::HashSet<String>>,
    capture: Mutex<Option<String>>,
    #[cfg_attr(not(windows), allow(dead_code))]
    icons: Mutex<std::collections::HashMap<String, String>>,
    settings_from: Mutex<Option<Instant>>,
}

#[derive(Deserialize, Serialize, Clone)]
struct Reminder {
    id: String,
    at: f64,
    title: String,
}

#[derive(Default)]
struct PanelState {
    tool: String,
    hidden_at: Option<Instant>,
    opened_at: Option<Instant>,
    from: String,
    /// titik tombol yang membuka panel (untuk menghitung ulang posisi saat melebar)
    anchor: (f64, f64),
    wide: bool,
}

#[derive(Serialize)]
struct PathInfo {
    kind: &'static str,
    name: String,
    path: String,
}

#[derive(Serialize)]
struct Stats {
    cpu: f32,
    mem_used: u64,
    mem_total: u64,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

// ---------- Item yang disematkan ----------

fn describe(path: &str) -> Option<PathInfo> {
    let p = Path::new(path);
    if !p.exists() {
        return None;
    }
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let kind = if p.is_dir() {
        "folder"
    } else if matches!(ext.as_str(), "exe" | "lnk" | "url" | "appref-ms" | "app") {
        "app"
    } else {
        "file"
    };
    // Hanya aplikasi yang dibuang ekstensinya (.exe/.lnk). Folder "1.0 NAMA FOLDER" tetap utuh.
    let name = if kind == "app" { p.file_stem().or_else(|| p.file_name()) } else { p.file_name() }
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string());
    Some(PathInfo { kind, name, path: path.to_string() })
}

#[tauri::command(async)]
fn inspect_path(path: String) -> Option<PathInfo> {
    describe(&path)
}

#[tauri::command(async)]
fn paths_exist(paths: Vec<String>) -> Vec<bool> {
    paths.iter().map(|p| Path::new(p).exists()).collect()
}

/// Pilih item lewat dialog Windows. `kind`: "app" | "folder" | "file" | "any".
#[tauri::command]
async fn pick_items(app: AppHandle, kind: String) -> Vec<PathInfo> {
    let dialog = app.dialog().file();
    let picked = match kind.as_str() {
        "folder" => dialog.set_title("Pilih folder").blocking_pick_folders(),
        "app" => {
            let mut d = dialog
                .set_title("Pilih aplikasi")
                .add_filter("Aplikasi & pintasan", &["exe", "lnk", "url", "appref-ms"]);
            let start_menu = Path::new(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs");
            if start_menu.exists() {
                d = d.set_directory(start_menu);
            }
            d.blocking_pick_files()
        }
        _ => dialog.set_title("Pilih file").blocking_pick_files(),
    };
    picked
        .unwrap_or_default()
        .into_iter()
        .filter_map(|f| f.into_path().ok())
        .filter_map(|p| describe(&p.to_string_lossy()))
        .collect()
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn encode_png(rgba: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(out)
}

/// Ikon asli dari Windows untuk aplikasi/file, sebagai data URL PNG.
/// Hasil disimpan di memori supaya bar, panel, dan pencarian tidak memuat ulang.
#[tauri::command]
async fn file_icon(app: AppHandle, path: String) -> Option<String> {
    #[cfg(windows)]
    {
        let key = path.to_lowercase();
        if let Some(hit) = app.state::<AppState>().icons.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned() {
            return Some(hit);
        }
        let p = path.clone();
        let png = tauri::async_runtime::spawn_blocking(move || win::icon_png(&p)).await.ok().flatten()?;
        let url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png));
        app.state::<AppState>().icons.lock().unwrap_or_else(|e| e.into_inner()).insert(key, url.clone());
        return Some(url);
    }
    #[cfg(not(windows))]
    {
        let _ = (app, path, base64::engine::general_purpose::STANDARD.encode(b""));
        None
    }
}

/// Pratinjau isi file (thumbnail) sebagai data URL.
#[tauri::command]
async fn file_thumb(path: String, size: u32) -> Option<String> {
    #[cfg(windows)]
    {
        let png = tauri::async_runtime::spawn_blocking(move || win::thumb_png(&path, size.clamp(32, 512) as i32)).await.ok().flatten()?;
        return Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)));
    }
    #[cfg(not(windows))]
    {
        let _ = (path, size);
        None
    }
}

#[tauri::command(async)]
fn open_item(app: AppHandle, path: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        bar_back_soon(&app);
        return win::open(&path);
    }
    #[cfg(not(windows))]
    {
        let _ = &app;
        let cmd = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        std::process::Command::new(cmd).arg(&path).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
}

#[tauri::command]
fn reveal_item(app: AppHandle, path: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        bar_back_soon(&app);
        return win::reveal(&path);
    }
    #[cfg(not(windows))]
    {
        let _ = &app;
        let parent = Path::new(&path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or(path);
        let cmd = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        std::process::Command::new(cmd).arg(&parent).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
}

// ---------- Widget sistem ----------

#[tauri::command(async)]
fn system_stats(state: State<AppState>) -> Stats {
    let mut sys = state.sys.lock().unwrap_or_else(|e| e.into_inner());
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    Stats { cpu: sys.global_cpu_usage(), mem_used: sys.used_memory(), mem_total: sys.total_memory() }
}

/// Status baterai dari Windows. `None` = komputer tanpa baterai (PC desktop).
#[tauri::command]
fn battery_status() -> Option<Value> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut st = SYSTEM_POWER_STATUS::default();
        unsafe { GetSystemPowerStatus(&mut st).ok()? };
        // 128 = tidak ada baterai, 255 = tidak diketahui
        if st.BatteryFlag & 128 != 0 || st.BatteryLifePercent > 100 {
            return None;
        }
        let ac = st.ACLineStatus == 1;
        let charging = st.BatteryFlag & 8 != 0 || (ac && st.BatteryLifePercent < 100);
        return Some(serde_json::json!({ "level": st.BatteryLifePercent, "charging": charging, "ac": ac }));
    }
    #[cfg(not(windows))]
    None
}

/// Memori & CPU yang dipakai DeckCraft sendiri: proses utama + proses WebView2 (tampilan).
/// Hanya proses milik DeckCraft yang dibaca ulang; seluruh daftar proses dipindai sekali per menit.
#[tauri::command(async)]
fn app_usage(state: State<AppState>) -> Value {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate};
    let mut sys = state.procs.lock().unwrap_or_else(|e| e.into_inner());
    let mut cache = state.own_cache.lock().unwrap_or_else(|e| e.into_inner());
    let kind = ProcessRefreshKind::nothing().with_memory().with_cpu();
    if cache.1.is_empty() || cache.0.elapsed() > Duration::from_secs(60) {
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        // proses utama + mesin tampilan WebView2 saja; aplikasi yang dibuka lewat DeckCraft
        // (mis. SketchUp dari Dock) tidak ikut dihitung walau Windows mencatatnya sebagai "anak"
        cache.1 = care::own_tree(&sys).into_iter().collect();
        cache.0 = Instant::now();
    } else {
        let ids = cache.1.clone();
        sys.refresh_processes_specifics(ProcessesToUpdate::Some(&ids), true, kind);
    }
    let me = Pid::from_u32(std::process::id());
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f32;
    let (mut total, mut core, mut cpu, mut n) = (0u64, 0u64, 0f32, 0usize);
    for pid in &cache.1 {
        if let Some(p) = sys.process(*pid) {
            n += 1;
            // Seperti Task Manager: hanya memori pribadi tiap proses. Menjumlahkan
            // "working set" akan menghitung memori bersama WebView2 berkali-kali.
            #[cfg(windows)]
            let m = mem::private_memory(pid.as_u32()).unwrap_or_else(|| p.memory());
            #[cfg(not(windows))]
            let m = p.memory();
            total += m;
            cpu += p.cpu_usage();
            if *pid == me {
                core = m;
            }
        }
    }
    serde_json::json!({
        "total": total,
        "core": core,
        "view": total.saturating_sub(core),
        "processes": n,
        "cpu": cpu / cpus,
    })
}

/// Pengguna sedang aktif (dipanggil halaman, dibatasi).
#[tauri::command]
fn mem_touch() {
    mem::touch();
}

/// Daftar proses DeckCraft (inti + WebView2), disegarkan paling sering tiap 60 detik.
fn own_pids(app: &AppHandle) -> Vec<u32> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate};
    let state = app.state::<AppState>();
    let mut sys = state.procs.lock().unwrap_or_else(|e| e.into_inner());
    let mut cache = state.own_cache.lock().unwrap_or_else(|e| e.into_inner());
    if cache.1.is_empty() || cache.0.elapsed() > Duration::from_secs(60) {
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_memory().with_cpu());
        cache.1 = care::own_tree(&sys).into_iter().collect();
        cache.0 = Instant::now();
    }
    cache.1.iter().map(|p| p.as_u32()).collect()
}

/// Saat DeckCraft didiamkan >45 detik: kosongkan working set seluruh prosesnya (sekali per masa diam).
fn start_idle_trim(app: AppHandle) {
    mem::touch();
    std::thread::spawn(move || {
        let mut trimmed = false;
        loop {
            std::thread::sleep(Duration::from_secs(15));
            if mem::idle_secs() < 45 {
                trimmed = false;
            } else if !trimmed {
                trimmed = true;
                mem::trim_pids(&own_pids(&app));
            }
        }
    });
}

// ---------- Posisi bar ----------

fn apply_dock(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else { return };
    let state = app.state::<AppState>();
    let dock = *state.dock.lock().unwrap_or_else(|e| e.into_inner());
    let scale = window.scale_factor().unwrap_or(1.0);
    let thickness = (dock.size.clamp(80.0, 600.0) * scale).round() as i32;

    #[cfg(windows)]
    {
        let Ok(hwnd) = window.hwnd() else { return };
        let raw = hwnd.0 as isize;
        if !dock.visible {
            win::appbar_remove(raw);
            let _ = window.hide();
            mem::set_low(&window, true);
            return;
        }
        let edge = match dock.side {
            Side::Left => win::Edge::Left,
            Side::Right => win::Edge::Right,
            Side::Taskbar => win::taskbar_edge(),
        };
        let (x, y, w, h) = if dock.reserve {
            win::appbar_dock(raw, edge, thickness)
        } else {
            win::appbar_remove(raw);
            win::overlay_rect(raw, edge, thickness)
        };
        let _ = window.set_size(tauri::PhysicalSize::new(w.max(1) as u32, h.max(1) as u32));
        let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
        *state.screen_sig.lock().unwrap_or_else(|e| e.into_inner()) = win::screen_signature(raw);
        if !dock.reserve {
            // langsung disisipkan ke belakang (ini sekaligus melepas "selalu di atas");
            // set_always_on_top(false) dulu membuat bar naik sesaat ke atas Explorer
            dockwin::send_to_back(raw);
        }
    }

    #[cfg(not(windows))]
    {
        if !dock.visible {
            let _ = window.hide();
            return;
        }
        if let Ok(Some(m)) = window.current_monitor() {
            let (pos, size) = (m.position(), m.size());
            let (x, y, w, h) = match dock.side {
                Side::Left => (pos.x, pos.y, thickness, size.height as i32),
                Side::Right => (pos.x + size.width as i32 - thickness, pos.y, thickness, size.height as i32),
                Side::Taskbar => (pos.x, pos.y + size.height as i32 - thickness, size.width as i32, thickness),
            };
            let _ = window.set_size(tauri::PhysicalSize::new(w as u32, h as u32));
            let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
        }
    }

    let was_visible = window.is_visible().unwrap_or(false);
    if !was_visible {
        let _ = window.show();
        mem::set_low(&window, false);
    }
    if !was_visible {
        let _ = app.emit_to("main", "bar-show", ());
    }
}

/// Mode "di belakang jendela": bilah tidak menyisihkan ruang layar dan selalu
/// kembali ke lapisan paling bawah (tepat di atas desktop) begitu Anda beralih ke
/// jendela lain — jadi Explorer, browser, dll. bisa menutupinya. Panel alat,
/// pencarian, dan pengaturan tetap muncul di atas karena jendelanya "selalu di atas".
fn bar_layer_watch(app: AppHandle) {
    #[cfg(windows)]
    std::thread::spawn(move || {
        // Anti-kedip: bar hanya dikirim ke belakang saat jendela depan BERGANTI (atau tiap ~4 dtk
        // sebagai pengaman), bukan setiap 350 ms — penataan ulang z-order berulang itulah yang
        // membuat bar berkedip di atas/bawah File Explorer atau file yang sedang dibuka.
        let mut last_fg: isize = 0;
        let mut last_behind = false;
        let mut ticks: u32 = 0;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(250));
            ticks = ticks.wrapping_add(1);
            let behind = {
                let st = app.state::<AppState>();
                let d = st.dock.lock().unwrap_or_else(|e| e.into_inner());
                d.visible && !d.reserve
            };
            let Some(w) = app.get_webview_window("main") else { continue };
            let Ok(h) = w.hwnd() else { continue };
            let raw = h.0 as isize;
            if behind != last_behind || ticks % 16 == 0 {
                dockwin::back_mode(raw, behind);
            }
            if !behind {
                last_behind = behind;
                continue;
            }
            let fg = dockwin::foreground();
            // sedang dipakai (diklik/diketik) → biarkan di depan sampai fokus pindah
            if fg == raw {
                last_fg = fg;
                last_behind = behind;
                continue;
            }
            if fg != last_fg || behind != last_behind || ticks % 16 == 0 {
                dockwin::send_to_back(raw);
            }
            last_fg = fg;
            last_behind = behind;
        }
    });
    #[cfg(not(windows))]
    let _ = app;
}

/// Setelah membuka file/aplikasi dari bar: langsung kembalikan bar ke belakang,
/// supaya bar tidak sempat tampil di atas jendela yang baru dibuka.
#[cfg_attr(not(windows), allow(dead_code))]
fn bar_back_soon(app: &AppHandle) {
    #[cfg(windows)]
    {
        let behind = {
            let st = app.state::<AppState>();
            let d = st.dock.lock().unwrap_or_else(|e| e.into_inner());
            d.visible && !d.reserve
        };
        if !behind {
            return;
        }
        let Some(w) = app.get_webview_window("main") else { return };
        let Ok(h) = w.hwnd() else { return };
        let raw = h.0 as isize;
        dockwin::send_to_back(raw);
        std::thread::spawn(move || {
            for wait in [80u64, 150, 300, 600] {
                std::thread::sleep(std::time::Duration::from_millis(wait));
                if dockwin::foreground() != raw {
                    dockwin::send_to_back(raw);
                }
            }
        });
    }
    #[cfg(not(windows))]
    let _ = app;
}

/// Dipanggil berkala oleh bar: tempel ulang bila susunan layar berubah.
#[tauri::command]
fn refresh_dock(app: AppHandle) {
    #[cfg(windows)]
    {
        let Some(window) = app.get_webview_window("main") else { return };
        let Ok(hwnd) = window.hwnd() else { return };
        let state = app.state::<AppState>();
        if !state.dock.lock().unwrap_or_else(|e| e.into_inner()).visible {
            return;
        }
        let sig = win::screen_signature(hwnd.0 as isize);
        let changed = *state.screen_sig.lock().unwrap_or_else(|e| e.into_inner()) != sig;
        if changed {
            apply_dock(&app);
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

fn release_dock(app: &AppHandle) {
    #[cfg(windows)]
    if let Some(window) = app.get_webview_window("main") {
        if let Ok(hwnd) = window.hwnd() {
            win::appbar_remove(hwnd.0 as isize);
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

fn set_visible(app: &AppHandle, visible: Option<bool>) {
    let target = {
        let state = app.state::<AppState>();
        let dock = state.dock.lock().unwrap_or_else(|e| e.into_inner());
        visible.unwrap_or(!dock.visible)
    };
    if target {
        app.state::<AppState>().dock.lock().unwrap_or_else(|e| e.into_inner()).visible = true;
        apply_dock(app);
    } else {
        // Beri waktu animasi keluar di tampilan sebelum jendela disembunyikan.
        app.state::<AppState>().dock.lock().unwrap_or_else(|e| e.into_inner()).visible = false;
        let _ = app.emit_to("main", "bar-hide", ());
        hide_panel_now(app);
        hide_settings_now(app);
        let handle = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            let h = handle.clone();
            let _ = handle.run_on_main_thread(move || {
                if !h.state::<AppState>().dock.lock().unwrap_or_else(|e| e.into_inner()).visible {
                    apply_dock(&h);
                }
            });
        });
    }
}

#[tauri::command]
fn set_dock(app: AppHandle, side: String, reserve: bool, size: f64) {
    {
        let state = app.state::<AppState>();
        let mut dock = state.dock.lock().unwrap_or_else(|e| e.into_inner());
        dock.side = Side::parse(&side);
        dock.reserve = reserve;
        dock.size = size;
    }
    hide_panel_now(&app);
    apply_dock(&app);
}

#[tauri::command]
fn set_blur(app: AppHandle, enabled: bool) {
    apply_blur(&app, enabled);
}

fn apply_blur(app: &AppHandle, enabled: bool) {
    #[cfg(windows)]
    if let Some(w) = app.get_webview_window("main") {
        use tauri::window::{Effect, EffectsBuilder};
        let effects = enabled.then(|| EffectsBuilder::new().effect(Effect::Acrylic).build());
        let _ = w.set_effects(effects);
    }
    #[cfg(not(windows))]
    let _ = (app, enabled);
}

#[tauri::command]
fn hide_bar(app: AppHandle) {
    set_visible(&app, Some(false));
}

#[tauri::command]
fn show_bar(app: AppHandle) {
    set_visible(&app, Some(true));
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    release_dock(&app);
    app.state::<Arc<Store>>().flush();
    app.exit(0);
}

#[tauri::command]
fn get_autostart(app: AppHandle) -> bool {
    app.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command]
fn set_autostart(app: AppHandle, enabled: bool) -> Result<(), String> {
    let al = app.autolaunch();
    if enabled { al.enable() } else { al.disable() }.map_err(|e| e.to_string())
}

// ---------- Jendela pengaturan (melayang di samping bar, seperti panel alat) ----------

const SETTINGS_W: f64 = 470.0;
const SETTINGS_H: f64 = 740.0;

fn hide_settings_now(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("settings") {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
            *app.state::<AppState>().settings_from.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            mem::hidden(app, "settings", Some(Duration::from_secs(25)));
        }
    }
}

#[tauri::command]
fn hide_settings(app: AppHandle) {
    hide_settings_now(&app);
}

/// Buka pengaturan. `ax`,`ay` = titik tombol yang diklik (piksel logis di dalam bar).
#[tauri::command]
async fn open_settings(app: AppHandle, ax: Option<f64>, ay: Option<f64>) -> Result<(), String> {
    hide_panel_now(&app);
    hide_search_now(&app);
    let existing = app.get_webview_window("settings");
    let visible = existing.as_ref().map(|w| w.is_visible().unwrap_or(false)).unwrap_or(false);
    let just_hidden = app
        .state::<AppState>()
        .settings_from
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .map(|t| t.elapsed() < Duration::from_millis(350))
        .unwrap_or(false);
    if visible || just_hidden {
        // klik tombol ⚙ lagi = tutup
        if visible {
            let _ = app.emit_to("settings", "settings-close", ());
        }
        return Ok(());
    }

    let main = app.get_webview_window("main").ok_or("bar tidak ditemukan")?;
    let scale = main.scale_factor().unwrap_or(1.0);
    let ms = main.outer_size().map_err(|e| e.to_string())?;
    let (ax, ay) = (ax.unwrap_or(ms.width as f64 / scale / 2.0), ay.unwrap_or(60.0));
    // tinggi menyesuaikan layar kecil
    let mon_h = main.current_monitor().ok().flatten().map(|m| m.work_area().size.height as f64 / scale).unwrap_or(900.0);
    let h = SETTINGS_H.min(mon_h - 24.0).max(420.0);
    let (x, y, from) = place_popover(&app, SETTINGS_W, h, ax, ay)?;

    let win = match existing {
        Some(w) => w,
        None => WebviewWindowBuilder::new(&app, "settings", WebviewUrl::App(format!("settings.html#from={from}").into()))
            .title("Pengaturan DeckCraft")
            .inner_size(SETTINGS_W, h)
            .decorations(false)
            .transparent(true)
            .resizable(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .shadow(false)
            .visible(false)
            .additional_browser_args(mem::BROWSER_ARGS)
            .build()
            .map_err(|e| e.to_string())?,
    };
    let _ = win.set_size(tauri::PhysicalSize::new((SETTINGS_W * scale) as u32, (h * scale) as u32));
    let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
    let _ = app.emit_to("settings", "settings-open", serde_json::json!({ "from": from }));
    let _ = win.show();
    mem::shown(&app, "settings");
    let _ = win.set_focus();
    Ok(())
}

/// Hitung posisi jendela melayang (panel/pengaturan) di samping bar, dekat titik anchor.
/// Mengembalikan (x, y) piksel fisik dan arah munculnya animasi.
/// Ukuran jendela popup dipaskan ke layar (komputer kecil / skala Windows tinggi):
/// tinggi maks. 92% layar (menyisakan taskbar), lebar maks. 96%. Tidak pernah membesar.
fn fit_panel(app: &AppHandle, w: f64, h: f64) -> (f64, f64) {
    let Some(main) = app.get_webview_window("main") else { return (w, h) };
    let scale = main.scale_factor().unwrap_or(1.0).max(0.5);
    match main.current_monitor() {
        Ok(Some(m)) => {
            let (mw, mh) = (m.size().width as f64 / scale, m.size().height as f64 / scale);
            (w.min(mw * 0.96).max(320.0_f64.min(w)), h.min(mh * 0.92).max(420.0_f64.min(h)))
        }
        _ => (w, h),
    }
}

fn place_popover(app: &AppHandle, w: f64, h: f64, ax: f64, ay: f64) -> Result<(i32, i32, &'static str), String> {
    let main = app.get_webview_window("main").ok_or("bar tidak ditemukan")?;
    let scale = main.scale_factor().unwrap_or(1.0);
    let mp = main.outer_position().map_err(|e| e.to_string())?;
    let ms = main.outer_size().map_err(|e| e.to_string())?;
    let (pw, ph) = ((w * scale) as i32, (h * scale) as i32);
    let gap = (2.0 * scale) as i32;
    let (ax, ay) = (mp.x + (ax * scale) as i32, mp.y + (ay * scale) as i32);
    let side = app.state::<AppState>().dock.lock().unwrap_or_else(|e| e.into_inner()).side;
    let (mx, my, mw, mh) = match main.current_monitor() {
        Ok(Some(m)) => (m.position().x, m.position().y, m.size().width as i32, m.size().height as i32),
        _ => (0, 0, 1920, 1080),
    };
    let bar_below_center = mp.y + ms.height as i32 / 2 > my + mh / 2;
    let (mut x, mut y, from) = match side {
        Side::Right => (mp.x - pw - gap, ay - (60.0 * scale) as i32, "right"),
        Side::Left => (mp.x + ms.width as i32 + gap, ay - (60.0 * scale) as i32, "left"),
        Side::Taskbar if bar_below_center => (ax - pw / 2, mp.y - ph - gap, "bottom"),
        Side::Taskbar => (ax - pw / 2, mp.y + ms.height as i32 + gap, "top"),
    };
    x = x.clamp(mx, (mx + mw - pw).max(mx));
    y = y.clamp(my, (my + mh - ph).max(my));
    Ok((x, y, from))
}

// ---------- Jendela layar penuh untuk alat lebar (TeCloud, Catatan Lapangan) ----------

fn tool_label(id: &str) -> String {
    let clean: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(60).collect();
    format!("tool-{clean}")
}

/// Buka (atau tampilkan) alat di jendela biasa seukuran layar, lengkap dengan
/// tombol minimalkan/maksimalkan/tutup Windows — seperti File Explorer.
// async: di Windows, membuat jendela dari perintah sinkron membuat aplikasi macet
#[tauri::command]
async fn tool_window(app: AppHandle, id: String, title: String) -> Result<(), String> {
    let label = tool_label(&id);
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        hide_panel_now(&app);
        return Ok(());
    }
    let title: String = title.chars().filter(|c| !c.is_control()).take(60).collect();
    let w = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(format!("toolwin.html#{}", id.replace(['#', '?'], "")).into()))
        .title(format!("{title} — DeckCraft"))
        .inner_size(1280.0, 820.0)
        .min_inner_size(820.0, 560.0)
        .resizable(true)
        .decorations(true)
        .maximized(true)
        .visible(true)
        .additional_browser_args(mem::BROWSER_ARGS)
        .build()
        .map_err(|e| e.to_string())?;
    let _ = app.emit("tool-window", serde_json::json!({ "id": id, "open": true }));
    let app2 = app.clone();
    let id2 = id.clone();
    w.on_window_event(move |e| {
        if let tauri::WindowEvent::Destroyed = e {
            let _ = app2.emit("tool-window", serde_json::json!({ "id": id2, "open": false }));
        }
    });
    let _ = w.set_focus();
    hide_panel_now(&app);
    Ok(())
}

#[tauri::command]
fn tool_window_close(app: AppHandle, id: String) {
    if let Some(w) = app.get_webview_window(&tool_label(&id)) {
        let _ = w.close();
    }
}

// ---------- Panel alat (melayang di samping bar) ----------

fn hide_panel_now(app: &AppHandle) {
    if let Some(p) = app.get_webview_window("panel") {
        if p.is_visible().unwrap_or(false) {
            let _ = p.hide();
            app.state::<AppState>().panel.lock().unwrap_or_else(|e| e.into_inner()).hidden_at = Some(Instant::now());
            mem::hidden(app, "panel", Some(Duration::from_secs(60)));
        }
    }
}

/// Panel memberi tahu bahwa ia menutup diri (setelah animasi keluar).
/// Diabaikan bila panel baru saja dibuka lagi (klik cepat pindah alat).
#[tauri::command]
fn hide_panel(app: AppHandle) {
    let recent = app.state::<AppState>().panel.lock().unwrap_or_else(|e| e.into_inner()).opened_at.map(|t| t.elapsed() < Duration::from_millis(300)).unwrap_or(false);
    if !recent {
        hide_panel_now(&app);
    }
}

/// Buka panel alat. `ax`,`ay` = titik tombol yang diklik (piksel logis di dalam bar).
#[tauri::command]
async fn open_panel(app: AppHandle, tool: String, ax: f64, ay: f64) -> Result<(), String> {
    let state = app.state::<AppState>();
    let existing = app.get_webview_window("panel");

    // Klik tombol yang sama saat panel terbuka = tutup (toggle).
    {
        let ps = state.panel.lock().unwrap_or_else(|e| e.into_inner());
        let visible = existing.as_ref().map(|p| p.is_visible().unwrap_or(false)).unwrap_or(false);
        let just_hidden = ps.hidden_at.map(|t| t.elapsed() < Duration::from_millis(350)).unwrap_or(false);
        if ps.tool == tool && (just_hidden || visible) {
            drop(ps);
            if visible {
                let _ = app.emit_to("panel", "panel-close", ());
            }
            return Ok(());
        }
    }

    hide_settings_now(&app);
    hide_search_now(&app);
    let scale = app.get_webview_window("main").and_then(|m| m.scale_factor().ok()).unwrap_or(1.0);
    let wide = tool_is_wide(&app, &tool);
    let (w, h) = fit_panel(&app, panel_w(wide), PANEL_H);
    let (pw, ph) = ((w * scale) as i32, (h * scale) as i32);
    let (x, y, from) = place_popover(&app, w, h, ax, ay)?;

    {
        let mut ps = state.panel.lock().unwrap_or_else(|e| e.into_inner());
        ps.tool = tool.clone();
        ps.hidden_at = None;
        ps.opened_at = Some(Instant::now());
        ps.from = from.to_string();
        ps.anchor = (ax, ay);
        ps.wide = wide;
    }

    let panel = match existing {
        Some(p) => {
            let _ = app.emit_to("panel", "panel-open", serde_json::json!({ "tool": tool, "from": from }));
            p
        }
        None => WebviewWindowBuilder::new(&app, "panel", WebviewUrl::App(format!("panel.html#{tool}:{from}").into()))
            .title("DeckCraft")
            .inner_size(PANEL_W, PANEL_H)
            .decorations(false)
            .transparent(true)
            .resizable(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .shadow(false)
            .visible(false)
            .additional_browser_args(mem::BROWSER_ARGS)
            .build()
            .map_err(|e| e.to_string())?,
    };
    let _ = panel.set_size(tauri::PhysicalSize::new(pw as u32, ph as u32));
    let _ = panel.set_position(tauri::PhysicalPosition::new(x, y));
    let _ = panel.show();
    let _ = panel.set_focus();
    mem::shown(&app, "panel");
    Ok(())
}

/// Lebar panel: alat tertentu (manifest "wide": true) memakai panel 2× lebih lebar.
fn panel_w(wide: bool) -> f64 {
    if wide {
        PANEL_W * 2.0 - 24.0 // ruang bayangan tidak ikut digandakan
    } else {
        PANEL_W
    }
}

fn tool_is_wide(app: &AppHandle, tool: &str) -> bool {
    tool == "store" || tool.strip_prefix("x-").map(|id| app.state::<Arc<Store>>().get("exts")[id]["wide"].as_bool() == Some(true)).unwrap_or(false)
}

/// Panel meminta lebar baru saat berpindah ke/dari alat lebar.
#[tauri::command]
fn panel_resize(app: AppHandle, wide: bool) -> Result<(), String> {
    let state = app.state::<AppState>();
    let (ax, ay) = {
        let mut ps = state.panel.lock().unwrap_or_else(|e| e.into_inner());
        if ps.wide == wide {
            return Ok(());
        }
        ps.wide = wide;
        ps.anchor
    };
    let Some(panel) = app.get_webview_window("panel") else { return Ok(()) };
    let scale = app.get_webview_window("main").and_then(|m| m.scale_factor().ok()).unwrap_or(1.0);
    let (w, h) = fit_panel(&app, panel_w(wide), PANEL_H);
    let (x, y, _) = place_popover(&app, w, h, ax, ay)?;
    let _ = panel.set_size(tauri::PhysicalSize::new((w * scale) as u32, (h * scale) as u32));
    let _ = panel.set_position(tauri::PhysicalPosition::new(x, y));
    Ok(())
}

// ---------- Alarm timer fokus ----------

/// Jadwalkan alarm pada waktu `at_ms` (epoch ms); `None` membatalkan.
/// Saat berbunyi: suara Windows, bar ditampilkan, event "timer-done".
#[tauri::command]
fn schedule_alarm(app: AppHandle, at_ms: Option<f64>) {
    let state = app.state::<AppState>();
    let gen = state.alarm_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let Some(at) = at_ms else { return };
    let at = at.max(0.0) as u64;
    std::thread::spawn(move || {
        loop {
            if app.state::<AppState>().alarm_gen.load(Ordering::SeqCst) != gen {
                return; // dibatalkan / diganti
            }
            if now_ms() >= at {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        #[cfg(windows)]
        win::play_alert();
        let h = app.clone();
        let _ = app.run_on_main_thread(move || {
            set_visible(&h, Some(true));
            let _ = h.emit("timer-done", ());
        });
    });
}

// ---------- Pengingat ----------

/// Ganti daftar pengingat yang dijadwalkan (dikirim ulang oleh bar setiap to-do berubah).
#[tauri::command]
fn set_reminders(state: State<AppState>, list: Vec<Reminder>) {
    *state.reminders.lock().unwrap_or_else(|e| e.into_inner()) = list;
}

fn start_reminder_thread(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(1000));
        let now = now_ms() as f64;
        let due: Vec<Reminder> = {
            let state = app.state::<AppState>();
            let list = state.reminders.lock().unwrap_or_else(|e| e.into_inner());
            let mut fired = state.fired.lock().unwrap_or_else(|e| e.into_inner());
            list.iter()
                .filter(|r| r.at <= now && fired.insert(format!("{}@{}", r.id, r.at as u64)))
                .cloned()
                .collect()
        };
        if due.is_empty() {
            continue;
        }
        #[cfg(windows)]
        win::play_alert();
        let h = app.clone();
        let _ = app.run_on_main_thread(move || {
            set_visible(&h, Some(true));
            for r in due {
                let _ = h.emit_to("main", "reminder-due", r);
            }
        });
    });
}

// ---------- Musik & volume ----------

#[derive(Serialize)]
struct MediaOut {
    title: String,
    artist: String,
    app: String,
    playing: bool,
    thumb: Option<String>,
}

#[tauri::command(async)]
fn media_info(with_thumb: bool) -> Option<MediaOut> {
    #[cfg(windows)]
    {
        let m = win::media_info()?;
        let thumb = if with_thumb {
            win::media_thumb().map(|(ct, b)| format!("data:{ct};base64,{}", base64::engine::general_purpose::STANDARD.encode(b)))
        } else {
            None
        };
        return Some(MediaOut { title: m.title, artist: m.artist, app: m.app, playing: m.playing, thumb });
    }
    #[cfg(not(windows))]
    {
        let _ = with_thumb;
        None
    }
}

#[tauri::command(async)]
fn media_control(action: String) -> bool {
    #[cfg(windows)]
    return win::media_control(&action);
    #[cfg(not(windows))]
    {
        let _ = action;
        false
    }
}

#[derive(Serialize)]
struct VolumeOut {
    level: f32,
    muted: bool,
}

#[tauri::command(async)]
fn volume_get() -> Option<VolumeOut> {
    #[cfg(windows)]
    return win::volume_get().map(|(level, muted)| VolumeOut { level, muted });
    #[cfg(not(windows))]
    None
}

#[tauri::command(async)]
fn volume_set(level: Option<f32>, mute: Option<bool>) -> bool {
    #[cfg(windows)]
    return win::volume_set(level, mute);
    #[cfg(not(windows))]
    {
        let _ = (level, mute);
        false
    }
}

// ---------- Pencarian cepat (Spotlight) ----------

fn open_search_inner(app: &AppHandle) -> Result<(), String> {
    hide_panel_now(app);
    hide_settings_now(app);
    let existing = app.get_webview_window("search");
    if let Some(w) = &existing {
        if w.is_visible().unwrap_or(false) {
            let _ = app.emit_to("search", "search-close", ());
            return Ok(());
        }
    }
    let win = match existing {
        Some(w) => {
            let _ = app.emit_to("search", "search-open", ());
            w
        }
        None => WebviewWindowBuilder::new(app, "search", WebviewUrl::App("search.html".into()))
            .title("Cari")
            .inner_size(SEARCH_W, SEARCH_H)
            .decorations(false)
            .transparent(true)
            .resizable(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .shadow(false)
            .visible(false)
            .additional_browser_args(mem::BROWSER_ARGS)
            .build()
            .map_err(|e| e.to_string())?,
    };
    // Di tengah area kerja layar (tidak termasuk taskbar & ruang yang disisihkan bar),
    // sehingga tidak pernah tertutup bar.
    let monitor = app
        .get_webview_window("main")
        .and_then(|m| m.current_monitor().ok().flatten())
        .or_else(|| win.primary_monitor().ok().flatten());
    if let Some(m) = monitor {
        let scale = m.scale_factor();
        let wa = m.work_area();
        let (ax, ay, aw, ah) = if wa.size.width > 0 {
            (wa.position.x, wa.position.y, wa.size.width as i32, wa.size.height as i32)
        } else {
            (m.position().x, m.position().y, m.size().width as i32, m.size().height as i32)
        };
        let (w, h) = ((SEARCH_W * scale) as i32, (SEARCH_H * scale) as i32);
        let x = ax + (aw - w) / 2;
        // kotak pencarian sedikit di atas titik tengah, seperti Spotlight
        let y = (ay + (ah - h) / 2 - (40.0 * scale) as i32).max(ay);
        let _ = win.set_size(tauri::PhysicalSize::new(w as u32, h as u32));
        let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
    }
    let _ = win.show();
    let _ = win.set_focus();
    mem::shown(app, "search");
    Ok(())
}

#[tauri::command]
async fn open_search(app: AppHandle) -> Result<(), String> {
    open_search_inner(&app)
}

fn hide_search_now(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("search") {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
            mem::hidden(app, "search", Some(Duration::from_secs(60)));
        }
    }
}

#[tauri::command]
fn hide_search(app: AppHandle) {
    hide_search_now(&app);
}

#[derive(Serialize)]
#[cfg_attr(not(windows), allow(dead_code))]
struct SearchSource {
    name: String,
    path: String,
    at: u64,
}

/// Aplikasi di Start Menu dan file yang baru dibuka (untuk pencarian).
#[tauri::command(async)]
fn search_sources() -> serde_json::Value {
    #[cfg(windows)]
    {
        let apps: Vec<SearchSource> = win::start_menu_apps().into_iter().map(|(name, path)| SearchSource { name, path, at: 0 }).collect();
        let recent: Vec<SearchSource> = win::recent_files(40).into_iter().map(|(name, path, at)| SearchSource { name, path, at }).collect();
        return serde_json::json!({ "apps": apps, "recent": recent });
    }
    #[cfg(not(windows))]
    serde_json::json!({ "apps": [], "recent": [] })
}

// ---------- Pengambil warna layar ----------

#[tauri::command]
async fn pick_color(app: AppHandle) -> Result<(), String> {
    hide_panel_now(&app);
    std::thread::sleep(Duration::from_millis(220)); // tunggu panel benar-benar hilang dari layar
    #[cfg(windows)]
    {
        let (rgba, w, h, x, y) = tauri::async_runtime::spawn_blocking(win::capture_cursor_monitor)
            .await
            .ok()
            .flatten()
            .ok_or("Gagal menangkap layar")?;
        let png = encode_png_fast(&rgba, w as u32, h as u32).ok_or("Gagal memproses gambar")?;
        let url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png));
        *app.state::<AppState>().capture.lock().unwrap_or_else(|e| e.into_inner()) = Some(url);
        let win = match app.get_webview_window("picker") {
            Some(p) => p,
            None => WebviewWindowBuilder::new(&app, "picker", WebviewUrl::App("picker.html".into()))
                .title("Ambil warna")
                .decorations(false)
                .resizable(false)
                .skip_taskbar(true)
                .always_on_top(true)
                .shadow(false)
                .visible(false)
                .additional_browser_args(mem::BROWSER_ARGS)
                .build()
                .map_err(|e| e.to_string())?,
        };
        let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
        let _ = win.set_size(tauri::PhysicalSize::new(w as u32, h as u32));
        let _ = app.emit_to("picker", "picker-start", ());
        let _ = win.show();
        let _ = win.set_focus();
        return Ok(());
    }
    #[cfg(not(windows))]
    Err("Hanya tersedia di Windows".into())
}

/// Gambar layar yang baru ditangkap (diambil sekali, lalu dibuang dari memori).
#[tauri::command]
fn picker_data(state: State<AppState>) -> Option<String> {
    state.capture.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[tauri::command]
fn picker_done(app: AppHandle) {
    if let Some(w) = app.get_webview_window("picker") {
        let _ = w.hide();
        // jarang dipakai: tutup total supaya memorinya kembali
        mem::hidden(&app, "picker", Some(Duration::from_secs(2)));
    }
    app.state::<AppState>().capture.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(p) = app.get_webview_window("panel") {
        let from = app.state::<AppState>().panel.lock().unwrap_or_else(|e| e.into_inner()).from.clone();
        let _ = app.emit_to("panel", "panel-open", serde_json::json!({ "tool": "color", "from": from }));
        let _ = p.show();
        let _ = p.set_focus();
        app.state::<AppState>().panel.lock().unwrap_or_else(|e| e.into_inner()).opened_at = Some(Instant::now());
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn encode_png_fast(rgba: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(out)
}

// ---------- Mulai ----------

/// Terapkan pengaturan posisi/ukuran bar langsung dari sisi Rust setiap kali pengaturan disimpan,
/// supaya perubahan dari jendela Pengaturan tetap berlaku walau halaman bar sedang sibuk.
pub(crate) fn sync_dock_from_settings(app: &AppHandle, s: &Value) {
    if !s.is_object() {
        return;
    }
    let want = saved_dock(s);
    let changed = {
        let st = app.state::<AppState>();
        let mut d = st.dock.lock().unwrap_or_else(|e| e.into_inner());
        let c = d.side != want.side || d.reserve != want.reserve || (d.size - want.size).abs() > 0.5;
        if c {
            d.side = want.side;
            d.reserve = want.reserve;
            d.size = want.size;
        }
        c
    };
    if changed {
        hide_panel_now(app);
        let h = app.clone();
        let _ = app.run_on_main_thread(move || apply_dock(&h));
    }
}

fn saved_dock(s: &Value) -> Dock {
    let side = Side::parse(s["side"].as_str().unwrap_or("right"));
    let preset = match (side, s["size"].as_str().unwrap_or("m")) {
        (Side::Taskbar, "s") => 120.0,
        (Side::Taskbar, "l") => 168.0,
        (Side::Taskbar, _) => 144.0,
        (_, "s") => 280.0,
        (_, "l") => 380.0,
        _ => 320.0,
    };
    // Ukuran khusus dari slider di Pengaturan
    let custom = if side == Side::Taskbar { s["thickH"].as_f64() } else { s["thickV"].as_f64() };
    let size = custom.filter(|v| *v >= 80.0).unwrap_or(preset);
    Dock { side, reserve: s["reserve"].as_bool().unwrap_or(true), visible: true, size }
}

fn main() {
    let app = tauri::Builder::default()
        // Cegah dua DeckCraft berjalan bersamaan; buka lagi = tampilkan yang sudah ada.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            set_visible(app, Some(true));
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(AppState {
            sys: Mutex::new(System::new()),
            procs: Mutex::new(System::new()),
            own_cache: Mutex::new((Instant::now(), Vec::new())),
            dock: Mutex::new(Dock { side: Side::Right, reserve: true, visible: true, size: 320.0 }),
            screen_sig: Mutex::new(String::new()),
            alarm_gen: AtomicU64::new(0),
            panel: Mutex::new(PanelState::default()),
            reminders: Mutex::new(Vec::new()),
            fired: Mutex::new(std::collections::HashSet::new()),
            capture: Mutex::new(None),
            icons: Mutex::new(std::collections::HashMap::new()),
            settings_from: Mutex::new(None),
        })
        .manage(google::Google::default())
        .manage(dock::DockState::default())
        .manage(mem::MemState::default())
        .manage(Arc::new(lan::Lan::default()))
        .manage(Arc::new(phone::Phone::default()))
        .manage(Arc::new(ext::Ext::default()))
        .manage(Arc::new(aset::Aset::default()))
        .manage(Arc::new(tg::Tg::default()))
        .manage(Arc::new(donasi::Donasi::default()))
        .setup(|app| {
            let handle = app.handle().clone();
            start_idle_trim(handle.clone());
            let store = Store::load(&handle);
            let settings = store.get("settings");
            app.manage(store);
            tg::autostart(&handle, app.state::<Arc<tg::Tg>>().inner().clone());
            *app.state::<AppState>().dock.lock().unwrap_or_else(|e| e.into_inner()) = saved_dock(&settings);

            // Efek kaca buram (Acrylic) khas Windows 10/11.
            apply_blur(&handle, settings["blur"].as_bool().unwrap_or(true));

            // Ikon di system tray.
            let toggle = MenuItem::with_id(app, "toggle", "Tampilkan / Sembunyikan  (Ctrl+Alt+B)", true, None::<&str>)?;
            let search_item = MenuItem::with_id(app, "search", "Cari…  (Ctrl+Alt+Spasi)", true, None::<&str>)?;
            let settings_item = MenuItem::with_id(app, "settings", "Pengaturan…", true, None::<&str>)?;
            let about = MenuItem::with_id(app, "about", "Tentang DeckCraft", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Keluar", true, None::<&str>)?;
            let sep = tauri::menu::PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(app, &[&toggle, &search_item, &settings_item, &sep, &about, &quit])?;
            let mut tray = TrayIconBuilder::with_id("main")
                .tooltip("DeckCraft")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, e| match e.id.as_ref() {
                    "toggle" => set_visible(app, None),
                    "settings" | "about" => {
                        let h = app.clone();
                        let about = e.id.as_ref() == "about";
                        tauri::async_runtime::spawn(async move {
                            let _ = open_settings(h.clone(), None, None).await;
                            if about {
                                std::thread::sleep(Duration::from_millis(400));
                                let _ = h.emit_to("settings", "settings-goto", "about");
                            }
                        });
                    }
                    "search" => {
                        let h = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = open_search_inner(&h);
                        });
                    }
                    "quit" => quit_app(app.clone()),
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                        set_visible(tray.app_handle(), None);
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;

            clip::start(handle.clone());
            start_reminder_thread(handle.clone());

            // Pintasan keyboard global. Bila bentrok dengan aplikasi lain, DeckCraft tetap
            // berjalan dan memberi tahu pengguna (bukan gagal terbuka).
            {
                use tauri_plugin_global_shortcut::GlobalShortcutExt;
                let gs = app.global_shortcut();
                let mut failed = Vec::new();
                if gs
                    .on_shortcut(SHORTCUT, |app, _s, e| {
                        if e.state == ShortcutState::Pressed {
                            set_visible(app, None);
                        }
                    })
                    .is_err()
                {
                    failed.push("Ctrl+Alt+B");
                }
                if gs
                    .on_shortcut(SEARCH_SHORTCUT, |app, _s, e| {
                        if e.state == ShortcutState::Pressed {
                            let h = app.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = open_search_inner(&h);
                            });
                        }
                    })
                    .is_err()
                {
                    failed.push("Ctrl+Alt+Spasi");
                }
                if gs
                    .on_shortcut(DOCK_SHORTCUT, |app, _s, e| {
                        if e.state == ShortcutState::Pressed {
                            dock::toggle(app);
                        }
                    })
                    .is_err()
                {
                    failed.push("Ctrl+Alt+D");
                }
                if !failed.is_empty() {
                    let text = format!("Pintasan {} sedang dipakai aplikasi lain", failed.join(" & "));
                    store::set_and_emit(&handle, "notice", serde_json::json!({ "text": text, "at": now_ms() }), "rust");
                }
            }
            apply_dock(&handle);

            // Windows dimatikan / keluar akun: simpan semua pengaturan saat itu juga.
            #[cfg(windows)]
            {
                let h = handle.clone();
                dockwin::on_session_end(move || {
                    if let Some(store) = h.try_state::<Arc<Store>>() {
                        store.flush_now();
                    }
                });
            }
            // Berbagi di jaringan yang sama (aktif hanya bila dinyalakan pengguna).
            lan::start(handle.clone());
            phone::start(handle.clone());
            ext::start(handle.clone());

            // Dock melayang (opsional). Saat mati, jendelanya tidak dibuat sama sekali.
            dock::start(handle.clone());
            bar_layer_watch(handle.clone());
            let d = &settings["dock"];
            if d["enabled"].as_bool().unwrap_or(false) {
                let _ = dock::dock_config(
                    handle.clone(),
                    handle.state::<dock::DockState>(),
                    true,
                    d["mode"].as_str() != Some("always"),
                    d["pos"].as_str().unwrap_or("auto").to_string(),
                );
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::ScaleFactorChanged { .. } if window.label() == "main" => apply_dock(window.app_handle()),
            // Jendela panel tidak benar-benar ditutup, hanya disembunyikan.
            WindowEvent::CloseRequested { api, .. } if matches!(window.label(), "panel" | "search" | "picker" | "settings" | "dock") => {
                api.prevent_close();
                let _ = window.hide();
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            store::state_get,
            donasi::dev_info,
            ext::ext_photo,
            store::state_set,
            clip::copy_text,
            google::google_login,
            google::google_logout,
            google::drive_pull,
            google::drive_push,
            google::google_request,
            docs::pdf_info,
            docs::pdf_merge,
            docs::pdf_split,
            docs::pdf_arrange,
            docs::images_to_pdf,
            docs::pdf_compress,
            docs::pdf_fit,
            docs::image_fit,
            docs::receipt_pdf,
            docs::pdf_stamp,
            docs::pdf_thumbs,
            docs::pdf_to_images,
            docs::office_to_pdf,
            docs::image_info,
            docs::image_process,
            docs::file_meta,
            docs::rename_files,
            docs::qr_matrix,
            docs::save_png,
            docs::copy_png,
            docs::pick_files,
            docs::backup_export,
            docs::backup_import,
            set_reminders,
            media_info,
            media_control,
            volume_get,
            volume_set,
            open_search,
            hide_search,
            search_sources,
            pick_color,
            picker_data,
            picker_done,
            inspect_path,
            paths_exist,
            pick_items,
            file_icon,
            file_thumb,
            open_item,
            reveal_item,
            system_stats,
            battery_status,
            app_usage,
            set_dock,
            refresh_dock,
            set_blur,
            hide_bar,
            show_bar,
            quit_app,
            get_autostart,
            set_autostart,
            open_settings,
            hide_settings,
            open_panel,
            hide_panel,
            schedule_alarm,
            dock::dock_config,
            dock::dock_layout,
            dock::dock_show,
            dock::dock_debug,
            mem_touch,
            dock::dock_hide,
            dock::dock_hold,
            dock::dock_windows,
            dock::dock_focus,
            dock::dock_minimize,
            dock::dock_close,
            dock::dock_resolve,
            dock::dock_open_with,
            dock::dock_thumbs,
            dock::dock_thumbs_clear,
            dock::dock_list_dir,
            dock::dock_recycle_info,
            dock::dock_recycle,
            dock::dock_recycle_empty,
            dock::dock_keyboard,
            lan::lan_config,
            lan::lan_info,
            lan::lan_peers,
            lan::lan_answer,
            lan::lan_forget,
            lan::lan_chat,
            lan::lan_send,
            lan::lan_list,
            lan::lan_download,
            phone::phone_config,
            paircode::pair_code_new,
            paircode::pair_code_cancel,
            phone::phone_info,
            phone::phone_offer,
            phone::phone_unoffer,
            phone::phone_clip,
            phone::phone_reset,
            ext::ext_catalog,
            ext::ext_install,
            ext::ext_check_updates,
            ext::ext_remove,
            ext::ext_source,
            ext::ext_pdf,
            ext::ext_dev_add,
            ext::ext_shot,
            aset::aset_list,
            aset::aset_download,
            aset::aset_preview,
            translate::translate_text,
            tg::tg,
            tg::tg_sync,
            tool_window,
            tool_window_close,
            lapangan::lap,
            panel_resize,
            care::care_disks,
            care::care_scan,
            care::care_clean_dirs,
            care::care_recycle,
            care::care_startup,
            care::care_startup_set,
            care::care_apps,
            care::care_close,
            update::update_check,
            update::update_install,
            update::update_install_version,
            update::update_releases,
            update::update_releases_hp
        ])
        .build(tauri::generate_context!())
        .expect("gagal menjalankan DeckCraft");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            release_dock(app);
            if let Some(store) = app.try_state::<Arc<Store>>() {
                store.flush();
            }
        }
    });
}
