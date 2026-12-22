//! Pembantu khusus Windows: appbar, ikon & thumbnail file, media, volume, Start Menu, tangkap layar.
//!
//! Hanya dikompilasi di Windows (cara memeriksanya dari Linux: `PC/skrip/cek-windows.sh`).

#![cfg(windows)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

pub fn com_init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

// ---------------------------------------------------------------- appbar & layar

#[derive(Clone, Copy, PartialEq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

fn edge_code(e: Edge) -> u32 {
    match e {
        Edge::Left => ABE_LEFT,
        Edge::Top => ABE_TOP,
        Edge::Right => ABE_RIGHT,
        Edge::Bottom => ABE_BOTTOM,
    }
}

/// Sisi tempat taskbar Windows berada (bila bilah bergaya "Taskbar", ia menempel di sana).
pub fn taskbar_edge() -> Edge {
    taskbar_info().map(|(e, _, _)| e).unwrap_or(Edge::Bottom)
}

fn to_lay(e: Edge) -> crate::layout::Side {
    match e {
        Edge::Left => crate::layout::Side::Left,
        Edge::Right => crate::layout::Side::Right,
        Edge::Top => crate::layout::Side::Top,
        Edge::Bottom => crate::layout::Side::Bottom,
    }
}

fn to_r(r: RECT) -> crate::layout::R {
    crate::layout::R::new(r.left, r.top, r.right, r.bottom)
}

/// Sisi, kotak, dan status "sembunyi otomatis" taskbar Windows.
fn taskbar_info() -> Option<(Edge, RECT, bool)> {
    unsafe {
        let mut d = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, ..Default::default() };
        if SHAppBarMessage(ABM_GETTASKBARPOS, &mut d) == 0 {
            return None;
        }
        let edge = match d.uEdge {
            x if x == ABE_LEFT => Edge::Left,
            x if x == ABE_TOP => Edge::Top,
            x if x == ABE_RIGHT => Edge::Right,
            _ => Edge::Bottom,
        };
        let mut s = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, ..Default::default() };
        let state = SHAppBarMessage(ABM_GETSTATE, &mut s) as u32;
        Some((edge, d.rc, state & ABS_AUTOHIDE != 0))
    }
}

fn monitor_info(raw: isize) -> MONITORINFO {
    unsafe {
        let m = MonitorFromWindow(hwnd(raw), MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut mi);
        mi
    }
}

/// Seluruh monitor dikurangi taskbar Windows (tanpa memperhitungkan ruang yang disisihkan bilah sendiri).
fn usable_area(mi: &MONITORINFO) -> crate::layout::R {
    let tb = taskbar_info().map(|(e, rc, auto)| (to_lay(e), to_r(rc), auto));
    crate::layout::clamp_by_taskbar(to_r(mi.rcMonitor), tb)
}

/// Daftarkan jendela sebagai appbar (menyisihkan ruang layar). Mengembalikan x, y, lebar, tinggi.
/// Bilah selalu berhenti tepat di atas taskbar Windows, dan jendela lain serta notifikasi
/// sistem berhenti di tepi bilah.
pub fn appbar_dock(raw: isize, edge: Edge, thickness: i32) -> (i32, i32, i32, i32) {
    unsafe {
        let mi = monitor_info(raw);
        let area = usable_area(&mi);
        let mut d = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: hwnd(raw), uEdge: edge_code(edge), rc: mi.rcMonitor, ..Default::default() };
        let _ = SHAppBarMessage(ABM_NEW, &mut d); // aman bila sudah terdaftar
        // bangun kotak dari area yang sudah dipotong taskbar, lalu minta Windows menyetujuinya
        let (x, y, w, h) = crate::layout::strip(area, to_lay(edge), thickness);
        d.rc = RECT { left: x, top: y, right: x + w, bottom: y + h };
        let _ = SHAppBarMessage(ABM_QUERYPOS, &mut d);
        // ABM_QUERYPOS boleh menggeser sisi dalam; sisi tebal dikunci lagi
        let a2 = crate::layout::R::new(d.rc.left, d.rc.top, d.rc.right, d.rc.bottom);
        let a2 = crate::layout::clamp_by_taskbar(a2, taskbar_info().map(|(e, rc, auto)| (to_lay(e), to_r(rc), auto)));
        let (x, y, w, h) = crate::layout::strip(a2, to_lay(edge), thickness);
        d.rc = RECT { left: x, top: y, right: x + w, bottom: y + h };
        let _ = SHAppBarMessage(ABM_SETPOS, &mut d);
        (x, y, w, h)
    }
}

pub fn appbar_remove(raw: isize) {
    unsafe {
        let mut d = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: hwnd(raw), ..Default::default() };
        let _ = SHAppBarMessage(ABM_REMOVE, &mut d);
    }
}

/// Posisi bilah tanpa menyisihkan ruang (mode "di belakang jendela"): tepat di atas taskbar.
pub fn overlay_rect(raw: isize, edge: Edge, thickness: i32) -> (i32, i32, i32, i32) {
    let mi = monitor_info(raw);
    crate::layout::strip(usable_area(&mi), to_lay(edge), thickness)
}

/// Tanda tangan konfigurasi layar: berubah bila resolusi, skala, taskbar, atau jumlah monitor berubah.
pub fn screen_signature(raw: isize) -> String {
    let mi = monitor_info(raw);
    let n = unsafe { GetSystemMetrics(SM_CMONITORS) };
    let (m, w) = (mi.rcMonitor, mi.rcWork);
    let tb = taskbar_info().map(|(e, r, a)| format!("{},{},{},{},{}", e as u8, r.left, r.top, r.right, r.bottom) + if a { "a" } else { "" }).unwrap_or_default();
    format!("{n}|{},{},{},{}|{},{},{},{}|{tb}", m.left, m.top, m.right, m.bottom, w.left, w.top, w.right, w.bottom)
}

// ---------------------------------------------------------------- buka & tampilkan

pub fn open(path: &str) -> Result<(), String> {
    unsafe {
        let p = wide(path);
        let r = ShellExecuteW(None, windows::core::w!("open"), PCWSTR(p.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        if (r.0 as isize) > 32 {
            Ok(())
        } else {
            Err(format!("Tidak bisa membuka: {path}"))
        }
    }
}

pub fn reveal(path: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let arg = format!("/select,\"{}\"", path.replace('/', "\\"));
    std::process::Command::new("explorer").raw_arg(arg).spawn().map(|_| ()).map_err(|e| e.to_string())
}

pub fn play_alert() {
    unsafe {
        let _ = MessageBeep(MB_ICONASTERISK);
    }
}

// ---------------------------------------------------------------- ikon & thumbnail

struct Bgra {
    w: i32,
    h: i32,
    px: Vec<u8>,
}

unsafe fn hbitmap_to_bgra(hbm: HBITMAP) -> Option<Bgra> {
    let mut bm = BITMAP::default();
    if GetObjectW(hbm.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut c_void)) == 0 {
        return None;
    }
    let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
    let mut bi = BITMAPINFO::default();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h; // atas ke bawah
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB.0;
    let mut px = vec![0u8; (w * h * 4) as usize];
    let dc = GetDC(None);
    let got = GetDIBits(dc, hbm, 0, h as u32, Some(px.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
    ReleaseDC(None, dc);
    if got == 0 {
        return None;
    }
    Some(Bgra { w, h, px })
}

fn bgra_to_png(b: &Bgra, premultiplied: bool) -> Option<Vec<u8>> {
    let mut rgba = Vec::with_capacity(b.px.len());
    let any_alpha = b.px.chunks_exact(4).any(|p| p[3] != 0);
    for p in b.px.chunks_exact(4) {
        let a = if any_alpha { p[3] } else { 255 };
        let (mut r, mut g, mut bl) = (p[2], p[1], p[0]);
        if premultiplied && a > 0 && a < 255 {
            let f = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            r = f(r);
            g = f(g);
            bl = f(bl);
        }
        rgba.extend_from_slice(&[r, g, bl, a]);
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, b.w as u32, b.h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut w = enc.write_header().ok()?;
        w.write_image_data(&rgba).ok()?;
    }
    Some(out)
}

fn shell_image(path: &str, size: i32, flags: SIIGBF) -> Option<Vec<u8>> {
    unsafe {
        com_init();
        let p = wide(path);
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(p.as_ptr()), None).ok()?;
        let hbm = f.GetImage(windows::Win32::Foundation::SIZE { cx: size, cy: size }, flags).ok()?;
        let b = hbitmap_to_bgra(hbm);
        let _ = DeleteObject(hbm.into());
        bgra_to_png(&b?, true)
    }
}

pub fn icon_png(path: &str) -> Option<Vec<u8>> {
    shell_image(path, 64, SIIGBF_ICONONLY).or_else(|| shell_image(path, 64, SIIGBF(0)))
}

pub fn thumb_png(path: &str, size: i32) -> Option<Vec<u8>> {
    shell_image(path, size, SIIGBF_THUMBNAILONLY).or_else(|| shell_image(path, size, SIIGBF(0)))
}

// ---------------------------------------------------------------- baca teks dari gambar (OCR Windows)

/// Teks di dalam gambar, memakai mesin OCR bawaan Windows (tanpa internet, tanpa model tambahan).
pub fn ocr(rgba: &[u8], w: u32, h: u32) -> Result<String, String> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    let e = |x: windows::core::Error| x.message().to_string();
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| "Paket bahasa OCR Windows belum terpasang (Settings › Time & language › Language)".to_string())?;
    let max = OcrEngine::MaxImageDimension().unwrap_or(10000);
    if w > max || h > max {
        return Err("Gambar terlalu besar untuk OCR".into());
    }
    let wr = DataWriter::new().map_err(e)?;
    wr.WriteBytes(rgba).map_err(e)?;
    let buf = wr.DetachBuffer().map_err(e)?;
    let bmp = SoftwareBitmap::CreateCopyFromBuffer(&buf, BitmapPixelFormat::Rgba8, w as i32, h as i32).map_err(e)?;
    let bmp = SoftwareBitmap::Convert(&bmp, BitmapPixelFormat::Bgra8).map_err(e)?;
    let r = engine.RecognizeAsync(&bmp).map_err(e)?.get().map_err(e)?;
    let mut out = String::new();
    for l in r.Lines().map_err(e)? {
        out.push_str(&l.Text().map(|t| t.to_string()).unwrap_or_default());
        out.push('\n');
    }
    Ok(out.trim_end().to_string())
}

/// Pengguna sedang presentasi, main game, atau memakai aplikasi layar penuh → jangan ganggu.
pub fn busy_fullscreen() -> bool {
    unsafe { SHQueryUserNotificationState().map(|s| s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE).unwrap_or(false) }
}

// ---------------------------------------------------------------- media

pub struct Media {
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
}

fn session() -> Option<windows::Media::Control::GlobalSystemMediaTransportControlsSession> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as M;
    M::RequestAsync().ok()?.get().ok()?.GetCurrentSession().ok()
}

pub fn media_info() -> Option<Media> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as S;
    let s = session()?;
    let p = s.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let title = p.Title().ok()?.to_string();
    if title.is_empty() {
        return None;
    }
    let playing = s.GetPlaybackInfo().ok().and_then(|i| i.PlaybackStatus().ok()).map(|st| st == S::Playing).unwrap_or(false);
    Some(Media { title, artist: p.Artist().map(|a| a.to_string()).unwrap_or_default(), app: s.SourceAppUserModelId().map(|a| a.to_string()).unwrap_or_default(), playing })
}

pub fn media_thumb() -> Option<(String, Vec<u8>)> {
    use windows::Storage::Streams::DataReader;
    let s = session()?;
    let p = s.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let stream = p.Thumbnail().ok()?.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()? as u32;
    if size == 0 || size > 8 * 1024 * 1024 {
        return None;
    }
    let ct = stream.ContentType().map(|c| c.to_string()).unwrap_or_else(|_| "image/jpeg".into());
    let r = DataReader::CreateDataReader(&stream).ok()?;
    r.LoadAsync(size).ok()?.get().ok()?;
    let mut buf = vec![0u8; size as usize];
    r.ReadBytes(&mut buf).ok()?;
    Some((ct, buf))
}

pub fn media_control(action: &str) -> bool {
    let Some(s) = session() else { return false };
    let r = match action {
        "prev" => s.TrySkipPreviousAsync(),
        "next" => s.TrySkipNextAsync(),
        "play" => s.TryPlayAsync(),
        "pause" => s.TryPauseAsync(),
        _ => s.TryTogglePlayPauseAsync(),
    };
    r.ok().and_then(|o| o.get().ok()).unwrap_or(false)
}

// ---------------------------------------------------------------- volume

fn endpoint() -> Option<IAudioEndpointVolume> {
    unsafe {
        com_init();
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
    }
}

pub fn volume_get() -> Option<(f32, bool)> {
    unsafe {
        let e = endpoint()?;
        Some((e.GetMasterVolumeLevelScalar().ok()?, e.GetMute().ok()?.as_bool()))
    }
}

pub fn volume_set(level: Option<f32>, mute: Option<bool>) -> bool {
    unsafe {
        let Some(e) = endpoint() else { return false };
        let mut ok = true;
        if let Some(l) = level {
            ok &= e.SetMasterVolumeLevelScalar(l.clamp(0.0, 1.0), std::ptr::null()).is_ok();
        }
        if let Some(m) = mute {
            ok &= e.SetMute(m, std::ptr::null()).is_ok();
        }
        ok
    }
}

// ---------------------------------------------------------------- Start Menu & berkas terbaru

fn collect_lnk(dir: &Path, depth: u32, out: &mut Vec<(String, String)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() && depth < 3 {
            collect_lnk(&p, depth + 1, out);
        } else if p.extension().map(|x| x.eq_ignore_ascii_case("lnk")).unwrap_or(false) {
            let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let low = name.to_lowercase();
            if low.contains("uninstall") || low.starts_with("hapus") || low.contains("readme") {
                continue;
            }
            out.push((name, p.to_string_lossy().into_owned()));
        }
    }
}

pub fn start_menu_apps() -> Vec<(String, String)> {
    let mut v = Vec::new();
    for var in ["APPDATA", "ProgramData"] {
        if let Some(b) = std::env::var_os(var) {
            collect_lnk(&PathBuf::from(b).join("Microsoft/Windows/Start Menu/Programs"), 0, &mut v);
        }
    }
    v.sort_by_key(|(n, _)| n.to_lowercase());
    v.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
    v
}

pub fn recent_files(n: usize) -> Vec<(String, String, u64)> {
    let Some(b) = std::env::var_os("APPDATA") else { return vec![] };
    let dir = PathBuf::from(b).join("Microsoft/Windows/Recent");
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut v: Vec<(String, String, u64)> = rd
        .flatten()
        .filter(|e| e.path().extension().map(|x| x.eq_ignore_ascii_case("lnk")).unwrap_or(false))
        .filter_map(|e| {
            let at = e.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
            let p = e.path();
            let name = p.file_stem()?.to_string_lossy().into_owned();
            Some((name, p.to_string_lossy().into_owned(), at))
        })
        .collect();
    v.sort_by(|a, b| b.2.cmp(&a.2));
    v.truncate(n);
    v
}

/// Target sebuah pintasan .lnk (huruf kecil), atau string kosong.
pub fn resolve_lnk(path: &str) -> String {
    unsafe {
        com_init();
        let Ok(link): Result<IShellLinkW, _> = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) else { return String::new() };
        let Ok(file) = link.cast::<windows::Win32::System::Com::IPersistFile>() else { return String::new() };
        let p = wide(path);
        if file.Load(PCWSTR(p.as_ptr()), STGM_READ).is_err() {
            return String::new();
        }
        let mut buf = [0u16; 520];
        let mut fd = windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW::default();
        if link.GetPath(&mut buf, &mut fd, 0).is_err() {
            return String::new();
        }
        let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..n]).to_lowercase()
    }
}

// ---------------------------------------------------------------- Recycle Bin

pub fn recycle_info() -> (u64, u64) {
    unsafe {
        let mut i = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
        if SHQueryRecycleBinW(PCWSTR::null(), &mut i).is_ok() {
            (i.i64NumItems as u64, i.i64Size as u64)
        } else {
            (0, 0)
        }
    }
}

pub fn recycle_empty() -> bool {
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND).is_ok() }
}

// ---------------------------------------------------------------- tangkap layar (pipet warna)

/// Gambar RGBA seluruh monitor yang sedang dipegang kursor + sudut kiri-atas monitor itu (x, y).
pub fn capture_cursor_monitor() -> Option<(Vec<u8>, i32, i32, i32, i32)> {
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).ok()?;
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return None;
        }
        let r = mi.rcMonitor;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        let ok = BitBlt(mem, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY).is_ok();
        SelectObject(mem, old);
        let out = if ok { hbitmap_to_bgra(bmp) } else { None };
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        let mut rgba = out?.px;
        // tukar BGRA → RGBA di tempat: layar 4K = 33 MB, tidak perlu salinan kedua
        for p in rgba.chunks_exact_mut(4) {
            p.swap(0, 2);
            p[3] = 255;
        }
        Some((rgba, w, h, r.left, r.top))
    }
}

/// Benar bila aplikasi penyalin meminta isinya tidak direkam (pengelola kata sandi, mode penyamaran).
pub fn clip_private() -> bool {
    use windows::{
        core::w,
        Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW},
    };
    [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory"), w!("Clipboard Viewer Ignore")]
        .into_iter()
        .any(|n| unsafe {
            let f = RegisterClipboardFormatW(n);
            f != 0 && IsClipboardFormatAvailable(f).is_ok()
        })
}

/// Tekan satu tombol presentasi (dari remote HP).
pub fn press_key(name: &str) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VK_ESCAPE, VK_F5, VK_LEFT, VK_RIGHT};
    let (vk, ext) = match name {
        "left" => (VK_LEFT, true),
        "right" => (VK_RIGHT, true),
        "f5" => (VK_F5, false),
        "esc" => (VK_ESCAPE, false),
        _ => return false,
    };
    let base = if ext { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
    let mk = |f| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: f, ..Default::default() } } };
    unsafe { SendInput(&[mk(base), mk(base | KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32) == 2 }
}
