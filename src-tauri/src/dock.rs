//! Dock melayang ala Mac: jendela "dock" yang muncul di tepi layar berlawanan dengan taskbar.
//! Bagian ini mengatur jendelanya (posisi, sembunyi otomatis, layar penuh) dan perintah
//! yang dipakai tampilan Dock (daftar jendela, pindah jendela, pratinjau, Recycle Bin).

use std::sync::Mutex;
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

#[cfg(windows)]
use crate::dockwin;

#[derive(Default)]
pub struct DockCtl {
    pub enabled: bool,
    pub autohide: bool,
    pub top: bool,
    pub shown: bool,
    pub hold: bool,
    /// Kotak jendela dalam piksel fisik (x, y, w, h).
    pub rect: (i32, i32, i32, i32),
    /// Batas monitor (x, y, w, h) fisik.
    pub mon: (i32, i32, i32, i32),
    pub thumbs: Vec<isize>,
    pub hide_req: Option<Instant>,
    /// Disembunyikan sendiri oleh pengguna (menu / Ctrl+Alt+D) saat mode "Selalu tampil".
    pub user_hidden: bool,
    pub pos: String,
    /// Ukuran logis terakhir dari tampilan + geseran dari tepi layar.
    pub logical: (f64, f64, f64),
}

#[derive(Default)]
pub struct DockState(pub Mutex<DockCtl>);

fn top_for(pos: &str) -> bool {
    match pos {
        "top" => true,
        "bottom" => false,
        _ => {
            // Otomatis: berlawanan dengan taskbar Windows.
            #[cfg(windows)]
            {
                matches!(crate::win::taskbar_edge(), crate::win::Edge::Bottom)
            }
            #[cfg(not(windows))]
            {
                true
            }
        }
    }
}

fn ensure_window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    if let Some(w) = app.get_webview_window("dock") {
        return Some(w);
    }
    let w = WebviewWindowBuilder::new(app, "dock", WebviewUrl::App("dock.html".into()))
        .title("Slide Bar Dock")
        .inner_size(600.0, 140.0)
        .decorations(false)
        .transparent(true)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(false)
        .shadow(false)
        .focused(false)
        .visible(false)
        .additional_browser_args(crate::mem::BROWSER_ARGS)
        .build()
        .ok()?;
    #[cfg(windows)]
    if let Ok(h) = w.hwnd() {
        dockwin::make_noactivate(h.0 as isize);
    }
    Some(w)
}

fn clear_thumbs(ctl: &mut DockCtl) {
    #[cfg(windows)]
    for t in ctl.thumbs.drain(..) {
        dockwin::thumb_unregister(t);
    }
    #[cfg(not(windows))]
    ctl.thumbs.clear();
}

pub fn show(app: &AppHandle) {
    let Some(w) = app.get_webview_window("dock") else { return };
    {
        let st = app.state::<DockState>();
        let mut c = st.0.lock().unwrap();
        c.shown = true;
        c.hide_req = None;
        c.user_hidden = false;
    }
    #[cfg(windows)]
    if let Ok(h) = w.hwnd() {
        dockwin::show_noactivate(h.0 as isize);
        // Selalu di belakang folder, browser, dan aplikasi yang terbuka.
        if !app.state::<DockState>().0.lock().unwrap().hold {
            dockwin::send_to_back(h.0 as isize);
        }
    }
    #[cfg(not(windows))]
    let _ = w.show();
    crate::mem::set_low(&w, false);
    let _ = app.emit_to("dock", "dock-reveal", ());
}

fn hide(app: &AppHandle) {
    let st = app.state::<DockState>();
    let mut c = st.0.lock().unwrap();
    clear_thumbs(&mut c);
    c.shown = false;
    c.hold = false;
    c.hide_req = None;
    if let Some(w) = app.get_webview_window("dock") {
        let _ = w.hide();
        crate::mem::set_low(&w, true);
    }
}

/// Pintasan Ctrl+Alt+D: munculkan / sembunyikan Dock.
pub fn toggle(app: &AppHandle) {
    let (enabled, shown) = {
        let c = app.state::<DockState>();
        let c = c.0.lock().unwrap();
        (c.enabled, c.shown)
    };
    if !enabled {
        return;
    }
    if shown {
        let _ = app.emit_to("dock", "dock-hide-req", serde_json::json!({ "force": true, "user": true }));
    } else {
        show(app);
    }
}

#[derive(Serialize)]
pub struct DockConfigOut {
    top: bool,
}

/// Aktifkan / matikan Dock dan atur cara tampilnya.
#[tauri::command]
pub fn dock_config(app: AppHandle, state: State<DockState>, enabled: bool, autohide: bool, pos: String) -> DockConfigOut {
    let top = top_for(&pos);
    {
        let mut c = state.0.lock().unwrap();
        c.enabled = enabled;
        c.autohide = autohide;
        c.top = top;
        c.pos = pos.clone();
    }
    if !enabled {
        hide(&app);
        // Jendela ditutup supaya memori benar-benar kembali (0 MB saat Dock mati).
        if let Some(w) = app.get_webview_window("dock") {
            let _ = w.destroy();
        }
        return DockConfigOut { top };
    }
    let created = app.get_webview_window("dock").is_none();
    if ensure_window(&app).is_some() {
        let _ = app.emit_to("dock", "dock-config", serde_json::json!({ "top": top, "autohide": autohide }));
        if !autohide && !created {
            show(&app);
        }
    }
    DockConfigOut { top }
}

/// Atur ukuran jendela Dock (piksel logis) dan tempelkan di tengah tepi layar.
#[tauri::command]
pub fn dock_layout(app: AppHandle, state: State<DockState>, w: f64, h: f64, offset: Option<f64>) {
    let offset = offset.unwrap_or(0.0).clamp(0.0, 400.0);
    state.0.lock().unwrap().logical = (w, h, offset);
    layout(&app, w, h, offset);
}

fn layout(app: &AppHandle, w: f64, h: f64, offset: f64) {
    let state = app.state::<DockState>();
    let Some(win) = app.get_webview_window("dock") else { return };
    let monitor = app.primary_monitor().ok().flatten().or_else(|| win.current_monitor().ok().flatten());
    let Some(m) = monitor else { return };
    let scale = m.scale_factor();
    let wa = m.work_area();
    let (ax, ay, aw, ah) = if wa.size.width > 0 {
        (wa.position.x, wa.position.y, wa.size.width as i32, wa.size.height as i32)
    } else {
        (m.position().x, m.position().y, m.size().width as i32, m.size().height as i32)
    };
    let pw = ((w * scale) as i32).min(aw);
    let ph = ((h * scale) as i32).min(ah);
    let mut c = state.0.lock().unwrap();
    let x = ax + (aw - pw) / 2;
    // Geser menjauh dari tepi layar sesuai pengaturan, tetap di dalam layar.
    let off = ((offset * scale) as i32).min((ah - ph).max(0));
    let y = if c.top { ay + off } else { ay + ah - ph - off };
    let _ = win.set_size(tauri::PhysicalSize::new(pw as u32, ph as u32));
    let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
    c.rect = (x, y, pw, ph);
    c.mon = (m.position().x, m.position().y, m.size().width as i32, m.size().height as i32);
}

#[tauri::command]
pub fn dock_show(app: AppHandle) {
    show(&app);
}

#[tauri::command]
pub fn dock_hide(app: AppHandle, force: Option<bool>, user: Option<bool>) {
    let autohide = app.state::<DockState>().0.lock().unwrap().autohide;
    if autohide || force.unwrap_or(false) {
        hide(&app);
        app.state::<DockState>().0.lock().unwrap().user_hidden = user.unwrap_or(false);
    }
}

/// Menu, pratinjau, atau seret sedang terbuka: jangan sembunyikan otomatis.
#[tauri::command]
pub fn dock_hold(app: AppHandle, state: State<DockState>, hold: bool) {
    let shown = {
        let mut c = state.0.lock().unwrap();
        let changed = c.hold != hold;
        c.hold = hold;
        if hold {
            c.hide_req = None;
        }
        c.shown && changed
    };
    // Menu / pratinjau / tumpukan harus terlihat: sementara ke depan, lalu kembali ke belakang.
    #[cfg(windows)]
    if shown {
        if let Some(h) = app.get_webview_window("dock").and_then(|w| w.hwnd().ok()) {
            if hold {
                dockwin::bring_front(h.0 as isize);
            } else {
                dockwin::send_to_back(h.0 as isize);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (app, shown);
}

/// Kotak pencarian aplikasi di Dock butuh keyboard: izinkan Dock mengambil fokus sementara.
#[tauri::command]
pub fn dock_keyboard(app: AppHandle, on: bool) {
    #[cfg(windows)]
    if let Some(h) = app.get_webview_window("dock").and_then(|w| w.hwnd().ok()) {
        dockwin::set_keyboard(h.0 as isize, on);
    }
    #[cfg(not(windows))]
    let _ = (app, on);
}

#[derive(Serialize)]
pub struct WinOut {
    hwnd: i64,
    title: String,
    exe: String,
    min: bool,
    active: bool,
}

/// Jendela aplikasi yang sedang terbuka.
#[tauri::command]
pub fn dock_windows() -> Vec<WinOut> {
    #[cfg(windows)]
    {
        let fg = dockwin::foreground();
        return dockwin::list_windows(std::process::id())
            .into_iter()
            .map(|w| WinOut { active: w.hwnd == fg, hwnd: w.hwnd as i64, title: w.title, exe: w.exe, min: w.min })
            .collect();
    }
    #[cfg(not(windows))]
    Vec::new()
}

/// Pindah ke jendela. `toggle`: bila jendela itu sudah di depan, minimalkan (seperti taskbar).
#[tauri::command]
pub fn dock_focus(hwnd: i64, toggle: bool) {
    #[cfg(windows)]
    {
        let h = hwnd as isize;
        let front = dockwin::foreground() == h;
        let min = dockwin::list_windows(std::process::id()).iter().any(|w| w.hwnd == h && w.min);
        if toggle && front && !min {
            dockwin::minimize(h);
        } else {
            dockwin::activate(h);
        }
    }
    #[cfg(not(windows))]
    let _ = (hwnd, toggle);
}

#[tauri::command]
pub fn dock_minimize(hwnd: i64) {
    #[cfg(windows)]
    dockwin::minimize(hwnd as isize);
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// Tutup jendela dengan sopan (aplikasi tetap bisa menanyakan "simpan perubahan?").
#[tauri::command]
pub fn dock_close(hwnd: i64) {
    #[cfg(windows)]
    dockwin::close(hwnd as isize);
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// Tujuan pintasan .lnk → file .exe, supaya aplikasi yang disematkan dikenali saat terbuka.
#[tauri::command]
pub async fn dock_resolve(paths: Vec<String>) -> Vec<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        paths
            .iter()
            .map(|p| {
                let low = p.to_lowercase();
                if low.ends_with(".exe") {
                    return Some(p.clone());
                }
                #[cfg(windows)]
                if low.ends_with(".lnk") {
                    return dockwin::resolve_lnk(p);
                }
                None
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub fn dock_open_with(app_path: String, file: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        return dockwin::open_with(&app_path, &file);
    }
    #[cfg(not(windows))]
    {
        let _ = (app_path, file);
        Err("Hanya tersedia di Windows".into())
    }
}

#[derive(Deserialize)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct ThumbReq {
    hwnd: i64,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// Gambar pratinjau langsung beberapa jendela ke dalam jendela Dock (koordinat piksel fisik).
#[tauri::command]
pub fn dock_thumbs(app: AppHandle, state: State<DockState>, items: Vec<ThumbReq>) -> Vec<Option<[i32; 2]>> {
    let mut c = state.0.lock().unwrap();
    clear_thumbs(&mut c);
    #[cfg(windows)]
    {
        let Some(dest) = app.get_webview_window("dock").and_then(|w| w.hwnd().ok()) else { return Vec::new() };
        let mut out = Vec::new();
        for it in items {
            match dockwin::thumb_register(dest.0 as isize, it.hwnd as isize, it.x, it.y, it.w, it.h) {
                Some((t, w, h)) => {
                    c.thumbs.push(t);
                    out.push(Some([w, h]));
                }
                None => out.push(None),
            }
        }
        return out;
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        items.iter().map(|_| None).collect()
    }
}

#[tauri::command]
pub fn dock_thumbs_clear(state: State<DockState>) {
    clear_thumbs(&mut state.0.lock().unwrap());
}

#[derive(Serialize)]
pub struct DirEntryOut {
    name: String,
    path: String,
    dir: bool,
    modified: u64,
}

/// Isi folder untuk "tumpukan" Dock, terbaru dulu.
#[tauri::command]
pub async fn dock_list_dir(path: String, limit: usize) -> Result<Vec<DirEntryOut>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let rd = std::fs::read_dir(&path).map_err(|_| "Folder tidak bisa dibuka".to_string())?;
        let mut v: Vec<DirEntryOut> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini") || name.starts_with("~$") {
                    return None;
                }
                let md = e.metadata().ok()?;
                let modified = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0);
                Some(DirEntryOut { name, path: e.path().to_string_lossy().to_string(), dir: md.is_dir(), modified })
            })
            .collect();
        v.sort_by(|a, b| b.modified.cmp(&a.modified));
        v.truncate(limit.clamp(1, 60));
        Ok(v)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
pub struct BinOut {
    count: i64,
    size: i64,
}

#[tauri::command]
pub fn dock_recycle_info() -> BinOut {
    #[cfg(windows)]
    {
        let (count, size) = dockwin::recycle_info();
        return BinOut { count, size };
    }
    #[cfg(not(windows))]
    BinOut { count: 0, size: 0 }
}

/// Pindahkan file ke Recycle Bin (masih bisa dipulihkan).
#[tauri::command]
pub async fn dock_recycle(paths: Vec<String>) -> Result<(), String> {
    #[cfg(windows)]
    {
        return tauri::async_runtime::spawn_blocking(move || dockwin::recycle(&paths)).await.map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    {
        let _ = paths;
        Err("Hanya tersedia di Windows".into())
    }
}

/// Kosongkan Recycle Bin — Windows menampilkan konfirmasinya sendiri.
#[tauri::command]
pub async fn dock_recycle_empty(app: AppHandle) -> Result<(), String> {
    dock_hold(app.clone(), app.state::<DockState>(), true);
    #[cfg(windows)]
    let r = tauri::async_runtime::spawn_blocking(dockwin::recycle_empty).await.map_err(|e| e.to_string())?;
    #[cfg(not(windows))]
    let r: Result<(), String> = Err("Hanya tersedia di Windows".into());
    dock_hold(app.clone(), app.state::<DockState>(), false);
    r
}

/// Pemantau ringan: munculkan Dock saat kursor menempel di tepi layar, sembunyikan saat
/// kursor pergi, dan menyingkir saat ada aplikasi layar penuh. Hanya membaca posisi kursor.
pub fn start(app: AppHandle) {
    #[cfg(windows)]
    {
        let h = app.clone();
        dockwin::start_shell_hook(move |code, hwnd| {
            if h.get_webview_window("dock").is_some() {
                let _ = h.emit_to("dock", "dock-shell", serde_json::json!({ "code": code, "hwnd": hwnd as i64 }));
            }
        });
    }
    std::thread::spawn(move || {
        let own = std::process::id();
        let mut edge_since: Option<Instant> = None;
        let mut last_inside = Instant::now();
        let mut last_fs_check = Instant::now();
        let mut fullscreen = false;
        let mut last_relayout = Instant::now();
        loop {
            let (enabled, autohide, top, shown, hold, rect, mon, hide_req, user_hidden) = {
                let st = app.state::<DockState>();
                let c = st.0.lock().unwrap();
                (c.enabled, c.autohide, c.top, c.shown, c.hold, c.rect, c.mon, c.hide_req, c.user_hidden)
            };
            if !enabled || rect.2 == 0 {
                std::thread::sleep(Duration::from_millis(400));
                continue;
            }
            // Tiap 3 detik: taskbar dipindah / resolusi berubah / baru menyala setelah laptop
            // hidup (taskbar belum siap) → Dock menyesuaikan posisi sendiri.
            if last_relayout.elapsed() > Duration::from_secs(3) {
                last_relayout = Instant::now();
                let (pos, logical, old_top) = {
                    let st = app.state::<DockState>();
                    let c = st.0.lock().unwrap();
                    (c.pos.clone(), c.logical, c.top)
                };
                let new_top = top_for(&pos);
                if new_top != old_top {
                    app.state::<DockState>().0.lock().unwrap().top = new_top;
                    let _ = app.emit_to("dock", "dock-config", serde_json::json!({ "top": new_top, "autohide": autohide }));
                }
                if logical.0 > 0.0 {
                    let h = app.clone();
                    let _ = app.run_on_main_thread(move || {
                        layout(&h, logical.0, logical.1, logical.2);
                        #[cfg(windows)]
                        {
                            let (shown, hold) = {
                                let st = h.state::<DockState>();
                                let c = st.0.lock().unwrap();
                                (c.shown, c.hold)
                            };
                            if shown && !hold {
                                if let Some(w) = h.get_webview_window("dock").and_then(|w| w.hwnd().ok()) {
                                    dockwin::send_to_back(w.0 as isize);
                                }
                            }
                        }
                    });
                }
            }
            #[cfg(windows)]
            {
                if last_fs_check.elapsed() > Duration::from_millis(900) {
                    last_fs_check = Instant::now();
                    fullscreen = dockwin::foreground_fullscreen(own);
                    if fullscreen && shown && !hold {
                        // Video / game / presentasi layar penuh: Dock menyingkir.
                        let _ = app.emit_to("dock", "dock-hide-req", serde_json::json!({ "force": true }));
                        app.state::<DockState>().0.lock().unwrap().hide_req = Some(Instant::now());
                    } else if !fullscreen && !shown && !autohide && !user_hidden {
                        let h = app.clone();
                        let _ = app.run_on_main_thread(move || show(&h));
                    }
                }
                let (cx, cy) = dockwin::cursor();
                if !shown {
                    let at_edge = if top { cy <= mon.1 + 1 } else { cy >= mon.1 + mon.3 - 2 };
                    let margin = 60;
                    let in_span = cx >= rect.0 - margin && cx <= rect.0 + rect.2 + margin;
                    if autohide && at_edge && in_span && !fullscreen {
                        let since = *edge_since.get_or_insert_with(Instant::now);
                        // Jeda singkat supaya tidak muncul tak sengaja; lebih lama saat sedang menyeret.
                        let need = if dockwin::left_button_down() { 650 } else { 220 };
                        if since.elapsed() >= Duration::from_millis(need) {
                            edge_since = None;
                            last_inside = Instant::now();
                            let h = app.clone();
                            let _ = app.run_on_main_thread(move || show(&h));
                        }
                    } else {
                        edge_since = None;
                    }
                    std::thread::sleep(Duration::from_millis(if autohide { 60 } else { 300 }));
                    continue;
                }
                let inside = cx >= rect.0 - 4 && cx <= rect.0 + rect.2 + 4 && cy >= rect.1 - 4 && cy <= rect.1 + rect.3 + 4;
                if inside || hold {
                    last_inside = Instant::now();
                } else if autohide && hide_req.is_none() && last_inside.elapsed() > Duration::from_millis(700) {
                    let _ = app.emit_to("dock", "dock-hide-req", ());
                    app.state::<DockState>().0.lock().unwrap().hide_req = Some(Instant::now());
                }
                // Cadangan: bila tampilan tidak menjawab, sembunyikan langsung.
                if let Some(t) = hide_req {
                    if t.elapsed() > Duration::from_millis(1500) {
                        let h = app.clone();
                        let _ = app.run_on_main_thread(move || hide(&h));
                    }
                }
            }
            #[cfg(not(windows))]
            {
                let _ = (own, top, hold, mon, hide_req, user_hidden, &mut edge_since, &mut last_inside, &mut last_fs_check, &mut fullscreen, autohide, shown);
            }
            std::thread::sleep(Duration::from_millis(120));
        }
    });
}
