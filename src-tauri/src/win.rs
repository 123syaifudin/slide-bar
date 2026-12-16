//! Bagian khusus Windows: AppBar (menyisihkan ruang layar), ikon file, dan membuka file.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetMonitorInfoW, GetObjectW, MonitorFromWindow, ReleaseDC,
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, SHGetFileInfoW, SHGetImageList, ShellExecuteW, ABE_BOTTOM, ABE_LEFT, ABE_RIGHT,
    ABE_TOP, ABM_GETTASKBARPOS, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
    SHFILEINFOW, SHGFI_SYSICONINDEX, SHIL_EXTRALARGE,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO, SW_SHOWNORMAL, WM_APP};

static REGISTERED: AtomicBool = AtomicBool::new(false);

/// Persegi panjang dalam piksel fisik: (x, y, lebar, tinggi).
pub type Rect = (i32, i32, i32, i32);

fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn monitor_info(h: HWND) -> MONITORINFO {
    unsafe {
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        mi
    }
}

/// Tepi layar tempat Slide Bar menempel.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    fn abe(self) -> u32 {
        match self {
            Edge::Left => ABE_LEFT,
            Edge::Right => ABE_RIGHT,
            Edge::Top => ABE_TOP,
            Edge::Bottom => ABE_BOTTOM,
        }
    }
}

/// Tepi tempat taskbar Windows berada. Untuk mode "menempel taskbar":
/// taskbar di atas → bar di atas (tepat di bawah taskbar); selain itu → bawah.
pub fn taskbar_edge() -> Edge {
    let mut abd = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
    let ok = unsafe { SHAppBarMessage(ABM_GETTASKBARPOS, &mut abd) };
    if ok != 0 && abd.uEdge == ABE_TOP {
        Edge::Top
    } else {
        Edge::Bottom
    }
}

/// Daftarkan jendela sebagai AppBar sehingga jendela lain (termasuk yang
/// dimaksimalkan) tidak menutupinya. Windows otomatis menaruhnya tepat
/// di samping taskbar bila berada di tepi yang sama. Mengembalikan posisi akhir.
pub fn appbar_dock(raw: isize, edge: Edge, thickness: i32) -> Rect {
    let h = hwnd(raw);
    let mut abd = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: h,
        uCallbackMessage: WM_APP + 77,
        ..Default::default()
    };
    unsafe {
        if !REGISTERED.swap(true, Ordering::SeqCst) {
            SHAppBarMessage(ABM_NEW, &mut abd);
        }
        abd.uEdge = edge.abe();
        abd.rc = monitor_info(h).rcMonitor;
        fit(&mut abd.rc, edge, thickness);
        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
        fit(&mut abd.rc, edge, thickness);
        SHAppBarMessage(ABM_SETPOS, &mut abd);
    }
    let rc = abd.rc;
    (rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top)
}

fn fit(rc: &mut RECT, edge: Edge, t: i32) {
    match edge {
        Edge::Left => rc.right = rc.left + t,
        Edge::Right => rc.left = rc.right - t,
        Edge::Top => rc.bottom = rc.top + t,
        Edge::Bottom => rc.top = rc.bottom - t,
    }
}

/// Lepaskan ruang layar yang disisihkan.
pub fn appbar_remove(raw: isize) {
    if REGISTERED.swap(false, Ordering::SeqCst) {
        let mut abd = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: hwnd(raw),
            ..Default::default()
        };
        unsafe {
            SHAppBarMessage(ABM_REMOVE, &mut abd);
        }
    }
}

/// Posisi menempel di tepi layar tanpa menyisihkan ruang (mode melayang).
pub fn overlay_rect(raw: isize, edge: Edge, thickness: i32) -> Rect {
    let mut rc = monitor_info(hwnd(raw)).rcWork;
    fit(&mut rc, edge, thickness);
    (rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top)
}

/// Buka file / folder / aplikasi dengan program bawaannya.
pub fn open(path: &str) -> Result<(), String> {
    let p = wide(path);
    let r = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(p.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    if r.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!("Tidak bisa membuka {path}"))
    }
}

/// Tampilkan file di File Explorer dengan file tersebut terpilih.
pub fn reveal(path: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{path}\""))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Ambil ikon asli sebuah file/aplikasi sebagai PNG.
/// Cara utama memakai mesin ikon yang sama dengan File Explorer (IShellItemImageFactory),
/// sehingga ikon aplikasi Store, pintasan, dan file modern tampil benar dan tajam.
pub fn icon_png(path: &str) -> Option<Vec<u8>> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    shell_image_png(path, 96).or_else(|| sysimagelist_png(path))
}

/// Pratinjau isi file (thumbnail foto/PDF/video seperti di Explorer), atau ikonnya bila tidak ada.
pub fn thumb_png(path: &str, px: i32) -> Option<Vec<u8>> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    shell_image(path, px, false).or_else(|| icon_png(path))
}

fn shell_image_png(path: &str, px: i32) -> Option<Vec<u8>> {
    shell_image(path, px, true)
}

fn shell_image(path: &str, px: i32, icon_only: bool) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY};
    unsafe {
        let p = wide(path);
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(p.as_ptr()), None).ok()?;
        let flags = if icon_only { SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK } else { SIIGBF_BIGGERSIZEOK };
        let hbmp = factory.GetImage(SIZE { cx: px, cy: px }, flags).ok()?;
        let out = bitmap_to_png(hbmp, true);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        out
    }
}

/// Cara cadangan: daftar ikon sistem 48x48.
fn sysimagelist_png(path: &str) -> Option<Vec<u8>> {
    unsafe {
        let p = wide(path);
        let mut info = SHFILEINFOW::default();
        let ok = SHGetFileInfoW(
            PCWSTR(p.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        );
        if ok == 0 {
            return None;
        }
        let list: IImageList = SHGetImageList(SHIL_EXTRALARGE as i32).ok()?;
        let icon = list.GetIcon(info.iIcon, ILD_TRANSPARENT.0).ok()?;
        let png = hicon_to_png(icon);
        let _ = DestroyIcon(icon);
        png
    }
}

/// Ubah HBITMAP 32-bit menjadi PNG. `premultiplied`: warna sudah dikali alfa.
unsafe fn bitmap_to_png(hbmp: windows::Win32::Graphics::Gdi::HBITMAP, premultiplied: bool) -> Option<Vec<u8>> {
    let mut bmp = BITMAP::default();
    GetObjectW(HGDIOBJ(hbmp.0), size_of::<BITMAP>() as i32, Some(&mut bmp as *mut BITMAP as *mut c_void));
    let (w, h) = (bmp.bmWidth, bmp.bmHeight.abs());
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let hdc = GetDC(None);
    let lines = GetDIBits(hdc, hbmp, 0, h as u32, Some(buf.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
    ReleaseDC(None, hdc);
    if lines <= 0 {
        return None;
    }
    let has_alpha = buf.chunks_exact(4).any(|px| px[3] != 0);
    for px in buf.chunks_exact_mut(4) {
        px.swap(0, 2); // BGRA -> RGBA
        if !has_alpha {
            px[3] = 255;
        } else if premultiplied && px[3] > 0 && px[3] < 255 {
            let a = px[3] as u32;
            for c in 0..3 {
                px[c] = ((px[c] as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    // Lewati gambar yang seluruhnya kosong (ikon gagal dimuat)
    if has_alpha && buf.chunks_exact(4).all(|px| px[3] == 0) {
        return None;
    }
    crate::encode_png(&buf, w as u32, h as u32)
}

unsafe fn hicon_to_png(icon: HICON) -> Option<Vec<u8>> {
    let mut ii = ICONINFO::default();
    GetIconInfo(icon, &mut ii).ok()?;
    let mut bmp = BITMAP::default();
    GetObjectW(
        HGDIOBJ(ii.hbmColor.0),
        size_of::<BITMAP>() as i32,
        Some(&mut bmp as *mut BITMAP as *mut c_void),
    );
    let (w, h) = (bmp.bmWidth, bmp.bmHeight);
    let mut result = None;
    if w > 0 && h > 0 {
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let hdc = GetDC(None);
        let lines = GetDIBits(hdc, ii.hbmColor, 0, h as u32, Some(buf.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, hdc);
        if lines > 0 {
            let has_alpha = buf.chunks_exact(4).any(|px| px[3] != 0);
            for px in buf.chunks_exact_mut(4) {
                px.swap(0, 2); // BGRA -> RGBA
                if !has_alpha {
                    px[3] = 255;
                }
            }
            result = crate::encode_png(&buf, w as u32, h as u32);
        }
    }
    let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
    let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
    result
}

// ---------- Clipboard ----------

/// Nomor urut clipboard; berubah setiap kali isinya berubah (murah untuk dicek).
pub fn clipboard_seq() -> u32 {
    unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

/// True bila isi clipboard ditandai pribadi (mis. oleh pengelola kata sandi).
pub fn clipboard_is_private() -> bool {
    use windows::Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW};
    unsafe {
        for name in [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("CanIncludeInClipboardHistory"),
            w!("Clipboard Viewer Ignore"),
        ] {
            let f = RegisterClipboardFormatW(name);
            if f != 0 && IsClipboardFormatAvailable(f).is_ok() {
                return true;
            }
        }
    }
    false
}

// ---------- Suara ----------

/// Bunyikan suara notifikasi Windows.
pub fn play_alert() {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
    use windows::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;
    unsafe {
        let ok = PlaySoundW(w!("Notification.Reminder"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT).as_bool()
            || PlaySoundW(w!("SystemNotification"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT).as_bool();
        if !ok {
            let _ = MessageBeep(MB_ICONASTERISK);
        }
    }
}

// ---------- Layar ----------

/// Ringkasan susunan layar (ukuran monitor + posisi taskbar). Bila berubah
/// (resolusi diganti, monitor dicolok, taskbar dipindah), bar ditempel ulang.
pub fn screen_signature(raw: isize) -> String {
    let mi = monitor_info(hwnd(raw));
    let mut abd = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
    unsafe {
        SHAppBarMessage(ABM_GETTASKBARPOS, &mut abd);
    }
    let m = mi.rcMonitor;
    let t = abd.rc;
    format!("{},{},{},{}|{}|{},{},{},{}", m.left, m.top, m.right, m.bottom, abd.uEdge, t.left, t.top, t.right, t.bottom)
}

// ---------- Musik (Windows Media Controls) ----------

pub struct Media {
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
}

fn media_session() -> windows::core::Result<windows::Media::Control::GlobalSystemMediaTransportControlsSession> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Mgr;
    Mgr::RequestAsync()?.get()?.GetCurrentSession()
}

/// Lagu/video yang sedang diputar (Spotify, YouTube di browser, dll.).
pub fn media_info() -> Option<Media> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as St;
    let s = media_session().ok()?;
    let props = s.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let playing = s.GetPlaybackInfo().and_then(|p| p.PlaybackStatus()).map(|st| st == St::Playing).unwrap_or(false);
    let app = s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
    Some(Media {
        title: props.Title().map(|h| h.to_string()).unwrap_or_default(),
        artist: props.Artist().map(|h| h.to_string()).unwrap_or_default(),
        app,
        playing,
    })
}

/// Sampul album sebagai (tipe MIME, bytes).
pub fn media_thumb() -> Option<(String, Vec<u8>)> {
    use windows::Storage::Streams::DataReader;
    let s = media_session().ok()?;
    let props = s.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()? as u32;
    if size == 0 || size > 8_000_000 {
        return None;
    }
    let ct = stream.ContentType().map(|h| h.to_string()).unwrap_or_else(|_| "image/jpeg".into());
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let op: windows_future::IAsyncOperation<u32> = windows::core::Interface::cast(&reader.LoadAsync(size).ok()?).ok()?;
    op.get().ok()?;
    let mut buf = vec![0u8; size as usize];
    reader.ReadBytes(&mut buf).ok()?;
    Some((ct, buf))
}

pub fn media_control(action: &str) -> bool {
    let Ok(s) = media_session() else { return false };
    let op = match action {
        "next" => s.TrySkipNextAsync(),
        "prev" => s.TrySkipPreviousAsync(),
        _ => s.TryTogglePlayPauseAsync(),
    };
    op.and_then(|o| o.get()).unwrap_or(false)
}

// ---------- Volume ----------

fn endpoint() -> windows::core::Result<windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume> {
    use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
        dev.Activate(CLSCTX_ALL, None)
    }
}

/// (volume 0..1, bisu)
pub fn volume_get() -> Option<(f32, bool)> {
    let ep = endpoint().ok()?;
    unsafe { Some((ep.GetMasterVolumeLevelScalar().ok()?, ep.GetMute().ok()?.as_bool())) }
}

pub fn volume_set(level: Option<f32>, mute: Option<bool>) -> bool {
    let Ok(ep) = endpoint() else { return false };
    unsafe {
        if let Some(l) = level {
            let _ = ep.SetMasterVolumeLevelScalar(l.clamp(0.0, 1.0), std::ptr::null());
            if l > 0.0 {
                let _ = ep.SetMute(false, std::ptr::null());
            }
        }
        if let Some(m) = mute {
            let _ = ep.SetMute(m, std::ptr::null());
        }
    }
    true
}

// ---------- Tangkapan layar (untuk pengambil warna) ----------

/// Tangkap monitor tempat kursor berada. Mengembalikan (rgba, lebar, tinggi, x, y).
pub fn capture_cursor_monitor() -> Option<(Vec<u8>, i32, i32, i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, MonitorFromPoint, SelectObject, CAPTUREBLT,
        MONITOR_DEFAULTTONEAREST, SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).ok()?;
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return None;
        }
        let r = mi.rcMonitor;
        let (x, y, w, h) = (r.left, r.top, r.right - r.left, r.bottom - r.top);
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let ok = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT).is_ok();
        SelectObject(mem, old);
        let mut out = None;
        if ok {
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut buf = vec![0u8; (w * h * 4) as usize];
            if GetDIBits(mem, bmp, 0, h as u32, Some(buf.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS) > 0 {
                for px in buf.chunks_exact_mut(4) {
                    px.swap(0, 2);
                    px[3] = 255;
                }
                out = Some((buf, w, h, x, y));
            }
        }
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        out
    }
}

// ---------- Daftar aplikasi Start Menu & file terbaru (untuk pencarian) ----------

fn walk(dir: &std::path::Path, depth: u32, out: &mut Vec<std::path::PathBuf>, exts: &[&str]) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                walk(&p, depth - 1, out, exts);
            }
        } else if let Some(ext) = p.extension().and_then(|x| x.to_str()) {
            if exts.iter().any(|x| x.eq_ignore_ascii_case(ext)) {
                out.push(p);
            }
        }
    }
}

pub fn start_menu_apps() -> Vec<(String, String)> {
    let mut roots = vec![std::path::PathBuf::from(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs")];
    if let Ok(ad) = std::env::var("APPDATA") {
        roots.push(std::path::Path::new(&ad).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    let mut files = Vec::new();
    for r in roots {
        walk(&r, 4, &mut files, &["lnk", "url", "appref-ms"]);
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for f in files {
        let name = f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let low = name.to_lowercase();
        if low.contains("uninstall") || low.contains("hapus instal") || low.starts_with("readme") || !seen.insert(low) {
            continue;
        }
        out.push((name, f.to_string_lossy().to_string()));
    }
    out
}

/// File yang baru dibuka (folder Recent milik Windows), terbaru dulu.
pub fn recent_files(limit: usize) -> Vec<(String, String, u64)> {
    let Ok(ad) = std::env::var("APPDATA") else { return vec![] };
    let dir = std::path::Path::new(&ad).join(r"Microsoft\Windows\Recent");
    let mut files = Vec::new();
    walk(&dir, 0, &mut files, &["lnk"]);
    let mut v: Vec<(String, String, u64)> = files
        .into_iter()
        .filter_map(|p| {
            let t = p.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
            let name = p.file_stem()?.to_string_lossy().to_string();
            Some((name, p.to_string_lossy().to_string(), t))
        })
        .collect();
    v.sort_by(|a, b| b.2.cmp(&a.2));
    v.truncate(limit);
    v
}

// ---------- PDF → gambar (mesin PDF bawaan Windows) ----------

/// Render halaman PDF (indeks mulai 0) menjadi PNG. `width` = lebar piksel; bila None dipakai `dpi`.
/// `each(index, png, total)` dipanggil per halaman. Mengembalikan jumlah halaman dokumen.
pub fn pdf_render(path: &str, pages: Option<&[u32]>, width: Option<u32>, dpi: f64, mut each: impl FnMut(u32, Vec<u8>, u32)) -> Result<u32, String> {
    use windows::core::HSTRING;
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
    use windows::Win32::System::Com::COINIT_MULTITHREADED;
    let err = |e: windows::core::Error| {
        let m = e.message().to_string();
        if m.to_lowercase().contains("password") { "PDF ini dikunci kata sandi".to_string() } else { format!("Gagal membaca PDF: {m}") }
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path)).map_err(err)?.get().map_err(err)?;
    let doc = PdfDocument::LoadFromFileAsync(&file).map_err(err)?.get().map_err(err)?;
    let count = doc.PageCount().map_err(err)?;
    let all: Vec<u32> = (0..count).collect();
    let list = pages.unwrap_or(&all);
    let total = list.len() as u32;
    for &i in list {
        if i >= count {
            continue;
        }
        let page = doc.GetPage(i).map_err(err)?;
        let size = page.Size().map_err(err)?;
        let (pw, ph) = (size.Width.max(1.0) as f64, size.Height.max(1.0) as f64);
        let w = width.unwrap_or(((pw * dpi / 96.0).round() as u32).clamp(16, 12000));
        let h = ((w as f64) * ph / pw).round().max(1.0) as u32;
        let opts = PdfPageRenderOptions::new().map_err(err)?;
        opts.SetDestinationWidth(w).map_err(err)?;
        opts.SetDestinationHeight(h).map_err(err)?;
        let stream = InMemoryRandomAccessStream::new().map_err(err)?;
        page.RenderWithOptionsToStreamAsync(&stream, &opts).map_err(err)?.get().map_err(err)?;
        let n = stream.Size().map_err(err)? as u32;
        let input = stream.GetInputStreamAt(0).map_err(err)?;
        let reader = DataReader::CreateDataReader(&input).map_err(err)?;
        let op: windows_future::IAsyncOperation<u32> = windows::core::Interface::cast(&reader.LoadAsync(n).map_err(err)?).map_err(err)?;
        op.get().map_err(err)?;
        let mut buf = vec![0u8; n as usize];
        reader.ReadBytes(&mut buf).map_err(err)?;
        each(i, buf, total);
    }
    Ok(count)
}

// ---------- Office → PDF (lewat Microsoft Office yang terpasang) ----------

pub fn office_to_pdf(input: &str, output: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let ext = std::path::Path::new(input).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let script = match ext.as_str() {
        "doc" | "docx" | "rtf" | "odt" => "$a=New-Object -ComObject Word.Application;$a.Visible=$false;$a.DisplayAlerts=0;try{$d=$a.Documents.Open($env:SB_IN,$false,$true);$d.ExportAsFixedFormat($env:SB_OUT,17);$d.Close($false)}finally{$a.Quit()}",
        "xls" | "xlsx" | "csv" | "ods" => "$a=New-Object -ComObject Excel.Application;$a.Visible=$false;$a.DisplayAlerts=$false;try{$w=$a.Workbooks.Open($env:SB_IN,0,$true);$w.ExportAsFixedFormat(0,$env:SB_OUT);$w.Close($false)}finally{$a.Quit()}",
        "ppt" | "pptx" | "odp" => "$a=New-Object -ComObject PowerPoint.Application;try{$p=$a.Presentations.Open($env:SB_IN,$true,$false,$false);$p.SaveAs($env:SB_OUT,32);$p.Close()}finally{$a.Quit()}",
        _ => return Err("Format ini tidak didukung (gunakan Word, Excel, atau PowerPoint)".into()),
    };
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .env("SB_IN", input)
        .env("SB_OUT", output)
        .creation_flags(0x0800_0000) // tanpa jendela konsol
        .output()
        .map_err(|e| e.to_string())?;
    if std::path::Path::new(output).exists() {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&out.stderr).to_string();
        if msg.contains("80040154") || msg.to_lowercase().contains("comobject") {
            Err("Microsoft Office tidak ditemukan di laptop ini".into())
        } else {
            Err("Gagal mengubah ke PDF. Pastikan file tidak sedang dibuka.".into())
        }
    }
}
