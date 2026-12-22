//! Dock melayang bergaya macOS (opsional): jendela transparan di tepi atas/bawah layar yang
//! muncul saat kursor menyentuh tepi, berisi aplikasi sematan, jendela terbuka, tumpukan folder,
//! musik, dan Recycle Bin. Jendelanya baru dibuat saat dock dinyalakan pertama kali.

use std::{
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};

use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindowBuilder};

#[derive(Default)]
struct Inner {
    enabled: bool,
    autohide: bool,
    top: bool,
    pos: String,
    hold: bool,
    shown: bool,
    /// ukuran logis jendela & jarak dari tepi
    layout: (f64, f64, f64),
    thumbs: Vec<isize>,
    hot_ticks: u32,
    out_since: Option<Instant>,
    hook_started: bool,
}

#[derive(Default)]
pub struct DockState {
    inner: Mutex<Inner>,
}

const LABEL: &str = "dock";

fn ensure_window(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(w) = app.get_webview_window(LABEL) {
        return Ok(w);
    }
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("dock.html".into()))
        .title("DeckCraft Dock")
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(false)
        // HARUS sama dengan jendela lain: argumen berbeda membuat WebView2 menolak membuat
        // tampilan (jendela ada tetapi kosong/tidak muncul).
        .additional_browser_args(crate::mem::BROWSER_ARGS)
        .inner_size(600.0, 120.0)
        .build()
        .map_err(|e| e.to_string())
}

/// Ukuran awal (logis) sebelum tampilan sempat melaporkan ukuran sebenarnya.
const DEFAULT_LAYOUT: (f64, f64) = (760.0, 150.0);

/// Tempatkan jendela di tengah tepi layar sesuai ukuran & jarak yang dilaporkan tampilan.
/// Posisi dihitung dari area kerja, jadi dock bawah berada tepat di atas taskbar (dan di atas
/// bilah bila bilah menyisihkan ruang), bukan tersembunyi di belakang taskbar.
fn place(app: &AppHandle, st: &DockState) {
    let Some(w) = app.get_webview_window(LABEL) else { return };
    let (mut lw, mut lh, off, top) = {
        let i = st.inner.lock().unwrap_or_else(|e| e.into_inner());
        (i.layout.0, i.layout.1, i.layout.2, i.top)
    };
    if lw < 1.0 || lh < 1.0 {
        (lw, lh) = DEFAULT_LAYOUT;
    }
    let Ok(Some(m)) = app.primary_monitor() else { return };
    let sc = m.scale_factor();
    let (pw, ph) = ((lw * sc).round() as i32, (lh * sc).round() as i32);
    let wa = m.work_area();
    let (ax, ay, aw, ah) = (wa.position.x, wa.position.y, wa.size.width as i32, wa.size.height as i32);
    let x = ax + (aw - pw) / 2;
    let gap = (off * sc).round() as i32;
    let y = if top { ay + gap } else { ay + ah - ph - gap };
    let _ = w.set_size(PhysicalSize::new(pw as u32, ph as u32));
    let _ = w.set_position(PhysicalPosition::new(x, y));
}

fn decide_top(app: &AppHandle, pos: &str) -> bool {
    match pos {
        "top" => true,
        "bottom" => false,
        _ => {
            // otomatis: bila bilah utama sudah di bawah (gaya Taskbar), dock pindah ke atas
            let st = app.state::<crate::AppState>();
            let d = st.dock.lock().unwrap_or_else(|e| e.into_inner());
            d.visible && d.side == crate::Side::Taskbar
        }
    }
}

#[tauri::command(async)]
pub fn dock_config(app: AppHandle, state: State<DockState>, enabled: bool, autohide: bool, pos: String) -> Result<Value, String> {
    if !enabled {
        let _ = dock_thumbs_clear(state.clone());
        {
            let mut i = state.inner.lock().unwrap_or_else(|e| e.into_inner());
            i.enabled = false;
            i.shown = false;
        }
        if let Some(w) = app.get_webview_window(LABEL) {
            // dimatikan = jendelanya dihapus total, bukan disembunyikan
            let _ = w.destroy();
        }
        return Ok(json!({ "top": false }));
    }
    let top = decide_top(&app, &pos);
    let start_hook = {
        let mut i = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        i.enabled = true;
        i.autohide = autohide;
        i.top = top;
        i.pos = pos;
        !std::mem::replace(&mut i.hook_started, true)
    };
    let w = ensure_window(&app)?;
    place(&app, &state);
    let _ = w.emit("dock-config", json!({ "top": top }));
    if !autohide {
        show(&app, &state, false);
    }
    #[cfg(windows)]
    if start_hook {
        let a = app.clone();
        crate::dockwin::shell_hook(move |code, hwnd| {
            let _ = a.emit_to(LABEL, "dock-shell", json!({ "code": code, "hwnd": hwnd }));
        });
    }
    #[cfg(not(windows))]
    let _ = start_hook;
    Ok(json!({ "top": top }))
}

fn show(app: &AppHandle, st: &DockState, emit: bool) {
    let Ok(w) = ensure_window(app) else { return };
    place(app, st);
    {
        let mut i = st.inner.lock().unwrap_or_else(|e| e.into_inner());
        i.shown = true;
        i.out_since = None;
    }
    crate::mem::set_low(&w, false);
    let _ = w.show();
    let _ = w.set_always_on_top(true);
    if emit {
        let _ = w.emit("dock-reveal", ());
    }
}

#[tauri::command]
pub fn dock_show(app: AppHandle, state: State<DockState>) {
    if state.inner.lock().unwrap_or_else(|e| e.into_inner()).enabled {
        show(&app, &state, true);
    }
}

/// Dipanggil tampilan setelah animasi keluar selesai.
#[tauri::command]
pub fn dock_hide(app: AppHandle, state: State<DockState>, force: bool, user: bool) {
    let _ = user;
    let (auto, hold) = {
        let i = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        (i.autohide, i.hold)
    };
    if hold && !force {
        return;
    }
    if auto || force {
        state.inner.lock().unwrap_or_else(|e| e.into_inner()).shown = false;
        if let Some(w) = app.get_webview_window(LABEL) {
            let _ = w.hide();
            crate::mem::set_low(&w, true);
        }
    }
}

#[tauri::command]
pub fn dock_hold(state: State<DockState>, hold: bool) {
    let mut i = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    i.hold = hold;
    i.out_since = None;
}

#[tauri::command]
pub fn dock_layout(app: AppHandle, state: State<DockState>, w: f64, h: f64, offset: f64) {
    state.inner.lock().unwrap_or_else(|e| e.into_inner()).layout = (w.clamp(40.0, 4000.0), h.clamp(40.0, 2000.0), offset.clamp(0.0, 400.0));
    place(&app, &state);
}

/// Ketik di dalam dock (mis. nama pintasan) butuh fokus; selain itu dock tidak mencuri fokus.
#[tauri::command]
pub fn dock_keyboard(app: AppHandle, on: bool) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.set_focusable(on);
        if on {
            let _ = w.set_focus();
        }
    }
}

/// Keadaan dock untuk diagnosis di Pengaturan. `force` = paksa tampil di posisi bawaan.
#[tauri::command(async)]
pub fn dock_debug(app: AppHandle, state: State<DockState>, force: bool) -> Value {
    let (enabled, shown, auto, top, layout) = {
        let i = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        (i.enabled, i.shown, i.autohide, i.top, i.layout)
    };
    if force {
        {
            let mut i = state.inner.lock().unwrap_or_else(|e| e.into_inner());
            i.enabled = true;
        }
        show(&app, &state, true);
    }
    let w = app.get_webview_window(LABEL);
    let pos = w.as_ref().and_then(|w| w.outer_position().ok()).map(|p| json!([p.x, p.y]));
    let size = w.as_ref().and_then(|w| w.outer_size().ok()).map(|p| json!([p.width, p.height]));
    let mon = app.primary_monitor().ok().flatten().map(|m| {
        let wa = m.work_area();
        json!({ "size": [m.size().width, m.size().height], "work": [wa.position.x, wa.position.y, wa.size.width, wa.size.height], "scale": m.scale_factor() })
    });
    json!({
        "enabled": enabled,
        "window": w.is_some(),
        "visible": w.as_ref().and_then(|w| w.is_visible().ok()),
        "shown": shown,
        "autohide": auto,
        "top": top,
        "layout": [layout.0, layout.1, layout.2],
        "pos": pos,
        "size": size,
        "monitor": mon,
    })
}

/// Tombol Win+D atau pintasan yang memanggil dock.
pub fn toggle(app: &AppHandle) {
    let st = app.state::<DockState>();
    let (enabled, shown) = {
        let i = st.inner.lock().unwrap_or_else(|e| e.into_inner());
        (i.enabled, i.shown)
    };
    if !enabled {
        return;
    }
    if shown {
        let _ = app.emit_to(LABEL, "dock-hide-req", json!({ "force": true, "user": true }));
    } else {
        show(app, &st, true);
    }
}

/// Posisi kursor tanpa menyinggahi thread utama (di Windows).
fn cursor(app: &AppHandle) -> Option<(f64, f64)> {
    #[cfg(windows)]
    {
        let _ = app;
        crate::dockwin::cursor().map(|(x, y)| (x as f64, y as f64))
    }
    #[cfg(not(windows))]
    app.cursor_position().ok().map(|p| (p.x, p.y))
}

/// Pemantau tepi layar: munculkan dock saat kursor menyentuh tepi, sembunyikan saat menjauh.
/// Hanya bekerja saat dock menyala dan memakai mode sembunyi otomatis.
pub fn start(app: AppHandle) {
    let _ = std::thread::Builder::new().name("dc-dock".into()).stack_size(256 * 1024).spawn(move || {
        let mut mon: Option<(Instant, f64, f64, f64, f64)> = None;
        loop {
            let st = app.state::<DockState>();
            let (enabled, auto, shown, hold, top) = {
                let i = st.inner.lock().unwrap_or_else(|e| e.into_inner());
                (i.enabled, i.autohide, i.shown, i.hold, i.top)
            };
            if !enabled || !auto {
                std::thread::sleep(Duration::from_millis(2000));
                continue;
            }
            std::thread::sleep(Duration::from_millis(110));
            // ukuran monitor jarang berubah: ditanyakan ulang tiap 5 dtk saja
            if mon.is_none_or(|m| m.0.elapsed() > Duration::from_secs(5)) {
                mon = app.primary_monitor().ok().flatten().map(|m| (Instant::now(), m.position().x as f64, m.position().y as f64, m.size().width as f64, m.size().height as f64));
            }
            let (Some(cur), Some((_, mx, my, mw, mh))) = (cursor(&app), mon) else { continue };
            let (cx, cy) = (cur.0 - mx, cur.1 - my);
            let at_edge = cx > mw * 0.2 && cx < mw * 0.8 && if top { (-1.0..=1.0).contains(&cy) } else { cy >= mh - 2.0 && cy <= mh };
            if !shown {
                let mut i = st.inner.lock().unwrap_or_else(|e| e.into_inner());
                i.hot_ticks = if at_edge { i.hot_ticks + 1 } else { 0 };
                if i.hot_ticks >= 3 {
                    i.hot_ticks = 0;
                    drop(i);
                    show(&app, &st, true);
                }
                continue;
            }
            if hold || at_edge {
                st.inner.lock().unwrap_or_else(|e| e.into_inner()).out_since = None;
                continue;
            }
            let inside = app.get_webview_window(LABEL).and_then(|w| Some((w.outer_position().ok()?, w.outer_size().ok()?))).map(|(p, s)| {
                let pad = 28.0;
                cur.0 >= p.x as f64 - pad && cur.0 <= (p.x + s.width as i32) as f64 + pad && cur.1 >= p.y as f64 - pad && cur.1 <= (p.y + s.height as i32) as f64 + pad
            });
            let mut i = st.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inside == Some(true) {
                i.out_since = None;
            } else {
                let since = *i.out_since.get_or_insert_with(Instant::now);
                if since.elapsed() > Duration::from_millis(700) {
                    i.out_since = None;
                    drop(i);
                    let _ = app.emit_to(LABEL, "dock-hide-req", json!({ "force": false, "user": false }));
                }
            }
        }
    });
}

// ---------------------------------------------------------------- jendela terbuka

fn own_exe() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default()
}

#[tauri::command(async)]
pub fn dock_windows() -> Vec<Value> {
    #[cfg(windows)]
    {
        let me = own_exe();
        return crate::dockwin::list_windows(&[]).into_iter().filter(|w| w.exe.to_lowercase() != me).map(|w| json!({ "hwnd": w.hwnd, "title": w.title, "exe": w.exe, "min": w.min, "active": w.active })).collect();
    }
    #[cfg(not(windows))]
    {
        let _ = own_exe();
        Vec::new()
    }
}

#[tauri::command(async)]
pub fn dock_focus(hwnd: i64, toggle: bool) {
    #[cfg(windows)]
    crate::dockwin::focus(hwnd as isize, toggle);
    #[cfg(not(windows))]
    let _ = (hwnd, toggle);
}

#[tauri::command(async)]
pub fn dock_minimize(hwnd: i64) {
    #[cfg(windows)]
    crate::dockwin::minimize(hwnd as isize);
    #[cfg(not(windows))]
    let _ = hwnd;
}

#[tauri::command(async)]
pub fn dock_close(hwnd: i64) {
    #[cfg(windows)]
    crate::dockwin::close(hwnd as isize);
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// Path sematan (.exe/.lnk) → path .exe (huruf kecil); kosong bila tak bisa ditentukan.
#[tauri::command(async)]
pub fn dock_resolve(paths: Vec<String>) -> Vec<String> {
    paths
        .into_iter()
        .map(|p| {
            let low = p.to_lowercase();
            if low.ends_with(".exe") {
                low
            } else if low.ends_with(".lnk") {
                #[cfg(windows)]
                {
                    crate::win::resolve_lnk(&p)
                }
                #[cfg(not(windows))]
                String::new()
            } else {
                String::new()
            }
        })
        .collect()
}

#[tauri::command(async)]
pub fn dock_open_with(app_path: String, file: String) -> Result<(), String> {
    if !Path::new(&file).exists() {
        return Err("File tidak ditemukan".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let low = app_path.to_lowercase();
        let mut c = if low.ends_with(".lnk") { std::process::Command::new("cmd") } else { std::process::Command::new(&app_path) };
        if low.ends_with(".lnk") {
            c.args(["/c", "start", "", &app_path]);
        }
        return c.arg(&file).creation_flags(0x0800_0000).spawn().map(|_| ()).map_err(|e| e.to_string());
    }
    #[cfg(not(windows))]
    std::process::Command::new(&app_path).arg(&file).spawn().map(|_| ()).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- thumbnail jendela (DWM)

#[derive(Deserialize)]
#[allow(dead_code)]
pub struct ThumbReq {
    hwnd: i64,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

#[tauri::command]
pub fn dock_thumbs_clear(state: State<DockState>) -> Result<(), String> {
    let old = std::mem::take(&mut state.inner.lock().unwrap_or_else(|e| e.into_inner()).thumbs);
    #[cfg(windows)]
    for t in old {
        crate::dockwin::thumb_unregister(t);
    }
    #[cfg(not(windows))]
    let _ = old;
    Ok(())
}

#[tauri::command(async)]
pub fn dock_thumbs(app: AppHandle, state: State<DockState>, items: Vec<ThumbReq>) -> Vec<bool> {
    let _ = dock_thumbs_clear(state.clone());
    #[cfg(windows)]
    {
        let Some(w) = app.get_webview_window(LABEL) else { return vec![false; items.len()] };
        let Ok(dest) = w.hwnd() else { return vec![false; items.len()] };
        let mut ok = Vec::new();
        let mut keep = Vec::new();
        for it in &items {
            match crate::dockwin::thumb_register(dest.0 as isize, it.hwnd as isize, it.x, it.y, it.w, it.h) {
                Some(t) => {
                    keep.push(t);
                    ok.push(true);
                }
                None => ok.push(false),
            }
        }
        state.inner.lock().unwrap_or_else(|e| e.into_inner()).thumbs = keep;
        return ok;
    }
    #[cfg(not(windows))]
    {
        let _ = &app;
        items.iter().map(|_| false).collect()
    }
}

// ---------------------------------------------------------------- tumpukan folder & Recycle Bin

#[tauri::command(async)]
pub fn dock_list_dir(path: String, limit: Option<usize>) -> Result<Vec<Value>, String> {
    let rd = std::fs::read_dir(&path).map_err(|_| "Folder tidak bisa dibuka".to_string())?;
    let mut v: Vec<(u64, Value)> = rd
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            let at = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
            let name = e.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case("desktop.ini") || name.eq_ignore_ascii_case("thumbs.db") {
                return None;
            }
            Some((at, json!({ "name": name, "path": e.path().to_string_lossy(), "dir": m.is_dir() })))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(v.into_iter().take(limit.unwrap_or(15).clamp(1, 60)).map(|(_, j)| j).collect())
}

#[tauri::command(async)]
pub fn dock_recycle_info() -> Value {
    #[cfg(windows)]
    {
        let (count, size) = crate::win::recycle_info();
        return json!({ "count": count, "size": size });
    }
    #[cfg(not(windows))]
    json!({ "count": 0, "size": 0 })
}

/// Seret file ke ikon sampah: dipindah ke Recycle Bin (bisa dikembalikan).
#[tauri::command(async)]
pub fn dock_recycle(paths: Vec<String>) -> Result<(), String> {
    let refs: Vec<&str> = paths.iter().map(|s| s.as_str()).filter(|p| Path::new(p).exists()).collect();
    if refs.is_empty() {
        return Ok(());
    }
    crate::care::recycle_files(&refs)
}

#[tauri::command(async)]
pub fn dock_recycle_empty() -> Result<(), String> {
    #[cfg(windows)]
    return if crate::win::recycle_empty() { Ok(()) } else { Err("Gagal mengosongkan Recycle Bin".into()) };
    #[cfg(not(windows))]
    Err("Hanya tersedia di Windows".into())
}

// `LogicalSize` dipakai agar impor stabil di semua target.
#[allow(dead_code)]
fn _size(w: f64, h: f64) -> LogicalSize<f64> {
    LogicalSize::new(w, h)
}
