//! Bagian Windows untuk Dock: daftar jendela, berpindah jendela, pratinjau langsung (DWM),
//! pemberitahuan dari shell (jendela baru / minta perhatian), Recycle Bin, dan pintasan .lnk.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

use windows::core::{w, Interface, BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWMWA_CLOAKED, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, GetAsyncKeyState, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VK_LBUTTON, VK_MENU,
};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHEmptyRecycleBinW, SHFileOperationW, SHQueryRecycleBinW, ShellExecuteW, ShellLink,
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW, SHQUERYRBINFO,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, FindWindowExW, HWND_BOTTOM, DispatchMessageW, EnumChildWindows, EnumWindows, GetClassNameW,
    GetCursorPos, GetForegroundWindow, GetMessageW, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, GW_HWNDPREV, GW_HWNDNEXT, IsWindow, IsWindowVisible,
    EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    PostMessageW, RegisterClassW, RegisterShellHookWindow, RegisterWindowMessageW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, GWL_EXSTYLE, GW_OWNER, HWND_TOPMOST, MSG,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOOWNERZORDER, SWP_NOSENDCHANGING, WS_EX_TOPMOST, SW_MINIMIZE, SW_RESTORE, SW_SHOWNOACTIVATE, SW_SHOWNORMAL,
    WINDOW_EX_STYLE, WM_CLOSE, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn class_of(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn pid_of(h: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

fn exe_of_pid(pid: u32) -> String {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(p);
        if ok {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }
}

unsafe extern "system" fn collect(h: HWND, lp: LPARAM) -> BOOL {
    let v = &mut *(lp.0 as *mut Vec<HWND>);
    v.push(h);
    BOOL(1)
}

/// Aplikasi Store (UWP) dibungkus ApplicationFrameHost: cari proses aslinya di jendela anak.
fn uwp_exe(h: HWND, host_pid: u32) -> Option<String> {
    let mut kids: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumChildWindows(Some(h), Some(collect), LPARAM(&mut kids as *mut _ as isize));
    }
    kids.into_iter().map(pid_of).find(|p| *p != host_pid && *p != 0).map(exe_of_pid)
}

pub struct WinInfo {
    pub hwnd: isize,
    pub title: String,
    pub exe: String,
    pub min: bool,
}

/// Jendela yang biasa tampil di taskbar (bukan jendela alat, bukan milik Slide Bar sendiri).
pub fn list_windows(own_pid: u32) -> Vec<WinInfo> {
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize));
    }
    let mut out = Vec::new();
    for h in all {
        unsafe {
            if !IsWindowVisible(h).as_bool() {
                continue;
            }
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            let owned = GetWindow(h, GW_OWNER).map(|o| !o.0.is_null()).unwrap_or(false);
            let app_window = ex & WS_EX_APPWINDOW.0 != 0;
            if (owned || ex & WS_EX_TOOLWINDOW.0 != 0) && !app_window {
                continue;
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut c_void, 4);
            if cloaked != 0 {
                continue;
            }
            let len = GetWindowTextLengthW(h);
            if len <= 0 {
                continue;
            }
            let class = class_of(h);
            if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow") {
                continue;
            }
            let pid = pid_of(h);
            if pid == own_pid {
                continue;
            }
            let mut buf = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(h, &mut buf);
            let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
            let mut exe = exe_of_pid(pid);
            if exe.to_lowercase().ends_with("applicationframehost.exe") {
                if let Some(real) = uwp_exe(h, pid) {
                    exe = real;
                }
            }
            out.push(WinInfo { hwnd: h.0 as isize, title, exe, min: IsIconic(h).as_bool() });
        }
    }
    out
}

pub fn foreground() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

/// Pindah ke jendela. Dock tidak mengambil fokus, jadi pakai trik tombol Alt supaya
/// Windows mengizinkan jendela lain dibawa ke depan.
pub fn activate(raw: isize) {
    let h = hwnd(raw);
    unsafe {
        if !IsWindow(Some(h)).as_bool() {
            return;
        }
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_EXTENDEDKEY, 0);
        keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
        let _ = SetForegroundWindow(h);
    }
}

/// Tutup dengan sopan semua jendela milik proses-proses ini (seperti menekan ✕).
pub fn close_windows_of(pids: &std::collections::HashSet<u32>) -> usize {
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize));
    }
    let mut n = 0;
    for h in all {
        unsafe {
            if !IsWindowVisible(h).as_bool() || !pids.contains(&pid_of(h)) {
                continue;
            }
            if GetWindow(h, GW_OWNER).map(|o| !o.0.is_null()).unwrap_or(false) {
                continue;
            }
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            n += 1;
        }
    }
    n
}

pub fn minimize(raw: isize) {
    unsafe {
        let _ = ShowWindow(hwnd(raw), SW_MINIMIZE);
    }
}

pub fn close(raw: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(raw)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// Jendela Dock: tidak mencuri fokus saat diklik, tidak tampil di Alt+Tab.
pub fn make_noactivate(raw: isize) {
    unsafe {
        let h = hwnd(raw);
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) as isize);
    }
}

pub fn show_noactivate(raw: isize) {
    unsafe {
        let _ = ShowWindow(hwnd(raw), SW_SHOWNOACTIVATE);
    }
}

/// Jendela desktop yang memuat ikon-ikon desktop (Progman atau WorkerW).
fn desktop_host() -> Option<HWND> {
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize));
        all.into_iter().find(|h| FindWindowExW(Some(*h), None, w!("SHELLDLL_DefView"), PCWSTR::null()).map(|c| !c.0.is_null()).unwrap_or(false))
    }
}

/// Taruh jendela di lapisan paling belakang, tepat di atas desktop: semua jendela lain
/// (folder, browser, aplikasi) selalu menutupinya, tetapi tetap terlihat di atas wallpaper.
///
/// Penting: TIDAK memakai HWND_NOTOPMOST lebih dulu. Langkah itu menaikkan jendela ke
/// puncak lapisan biasa (di atas Explorer) sesaat sebelum diturunkan — itulah yang
/// terlihat sebagai "kedip". Menyisipkan langsung di bawah jendela lain sudah otomatis
/// melepas status "selalu di atas".
pub fn send_to_back(raw: isize) {
    unsafe {
        let h = hwnd(raw);
        // sudah paling belakang → jangan diatur ulang (mengatur ulang terus membuat berkedip)
        if at_back(h) {
            return;
        }
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING;
        let after = desktop_host().and_then(|host| GetWindow(host, GW_HWNDPREV).ok()).filter(|p| !p.0.is_null() && *p != h);
        match after {
            // "after" = jendela tepat di atas desktop; bar disisipkan di bawahnya.
            Some(prev) if !is_topmost(prev) => {
                let _ = SetWindowPos(h, Some(prev), 0, 0, 0, 0, flags);
            }
            _ => {
                let _ = SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
            }
        }
    }
}

/// Jendela memakai "selalu di atas"?
pub fn is_topmost(h: HWND) -> bool {
    unsafe { (GetWindowLongPtrW(h, GWL_EXSTYLE) as u32) & WS_EX_TOPMOST.0 != 0 }
}


fn is_cloaked(h: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut c_void, 4);
    }
    cloaked != 0
}

/// Sementara di depan (saat menu / pratinjau Dock sedang terbuka).
pub fn bring_front(raw: isize) {
    unsafe {
        let _ = SetWindowPos(hwnd(raw), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Izinkan Dock menerima ketikan (kotak pencarian aplikasi), atau kembali tidak mengambil fokus.
pub fn set_keyboard(raw: isize, on: bool) {
    unsafe {
        let h = hwnd(raw);
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let na = WS_EX_NOACTIVATE.0 as isize;
        SetWindowLongPtrW(h, GWL_EXSTYLE, if on { ex & !na } else { ex | na });
        if on {
            keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_EXTENDEDKEY, 0);
            keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
            let _ = SetForegroundWindow(h);
        }
    }
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

pub fn left_button_down() -> bool {
    unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 }
}

/// Aplikasi di depan sedang layar penuh (video, game, presentasi)?
pub fn foreground_fullscreen(own_pid: u32) -> bool {
    unsafe {
        let h = GetForegroundWindow();
        if h.0.is_null() || pid_of(h) == own_pid {
            return false;
        }
        if matches!(class_of(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() {
            return false;
        }
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let m = mi.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

/* ---------- Pratinjau jendela langsung (DWM thumbnail) ---------- */

/// Daftarkan pratinjau `src` digambar di jendela `dest` dalam kotak (x, y, w, h) piksel fisik.
/// Ukuran mengikuti rasio jendela asli; hasilnya (handle, w, h) yang dipakai.
pub fn thumb_register(dest: isize, src: isize, bx: i32, by: i32, bw: i32, bh: i32) -> Option<(isize, i32, i32)> {
    unsafe {
        let t = DwmRegisterThumbnail(hwnd(dest), hwnd(src)).ok()?;
        let size = DwmQueryThumbnailSourceSize(t).ok()?;
        let (sw, sh) = (size.cx.max(1) as f64, size.cy.max(1) as f64);
        let k = (bw as f64 / sw).min(bh as f64 / sh);
        let (w, h) = ((sw * k) as i32, (sh * k) as i32);
        let x = bx + (bw - w) / 2;
        let y = by + (bh - h) / 2;
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT { left: x, top: y, right: x + w, bottom: y + h },
            opacity: 255,
            fVisible: BOOL(1),
            fSourceClientAreaOnly: BOOL(0),
            ..Default::default()
        };
        if DwmUpdateThumbnailProperties(t, &props).is_err() {
            let _ = DwmUnregisterThumbnail(t);
            return None;
        }
        Some((t, w, h))
    }
}

pub fn thumb_unregister(t: isize) {
    unsafe {
        let _ = DwmUnregisterThumbnail(t);
    }
}

/* ---------- Pemberitahuan shell ---------- */

static SHELL_MSG: AtomicU32 = AtomicU32::new(0);
static SHELL_CB: OnceLock<Box<dyn Fn(u32, isize) + Send + Sync>> = OnceLock::new();
static SESSION_END: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Dipanggil saat Windows akan dimatikan / keluar akun: simpan data sekarang juga.
pub fn on_session_end(cb: impl Fn() + Send + Sync + 'static) {
    let _ = SESSION_END.set(Box::new(cb));
}

unsafe extern "system" fn shell_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    const WM_QUERYENDSESSION: u32 = 0x0011;
    const WM_ENDSESSION: u32 = 0x0016;
    if m == WM_QUERYENDSESSION || m == WM_ENDSESSION {
        if let Some(cb) = SESSION_END.get() {
            cb();
        }
        return LRESULT(if m == WM_QUERYENDSESSION { 1 } else { 0 });
    }
    let sm = SHELL_MSG.load(Ordering::Relaxed);
    if sm != 0 && m == sm {
        if let Some(cb) = SHELL_CB.get() {
            cb(wp.0 as u32, lp.0);
        }
        return LRESULT(0);
    }
    DefWindowProcW(h, m, wp, lp)
}

/// Jalankan jendela tersembunyi yang menerima kabar dari Windows: jendela dibuat/ditutup/aktif,
/// dan jendela yang "minta perhatian" (ikon taskbar berkedip). Kode: 1 dibuat, 2 ditutup,
/// 4 / 0x8004 aktif, 6 judul berubah, 0x8006 minta perhatian.
pub fn start_shell_hook(cb: impl Fn(u32, isize) + Send + Sync + 'static) {
    if SHELL_CB.set(Box::new(cb)).is_err() {
        return;
    }
    std::thread::spawn(|| unsafe {
        let Ok(inst) = GetModuleHandleW(None) else { return };
        let class = w!("SlideBarShellHook");
        let wc = WNDCLASSW { lpfnWndProc: Some(shell_proc), hInstance: inst.into(), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("Slide Bar Dock"), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst.into()), None)
        else {
            return;
        };
        SHELL_MSG.store(RegisterWindowMessageW(w!("SHELLHOOK")), Ordering::Relaxed);
        let _ = RegisterShellHookWindow(h);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

/* ---------- Recycle Bin ---------- */

pub fn recycle_info() -> (i64, i64) {
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = SHQueryRecycleBinW(PCWSTR::null(), &mut info);
    }
    (info.i64NumItems, info.i64Size)
}

/// Pindahkan ke Recycle Bin (bisa dipulihkan).
pub fn recycle(paths: &[String]) -> Result<(), String> {
    let mut from: Vec<u16> = Vec::new();
    for p in paths {
        from.extend(p.encode_utf16());
        from.push(0);
    }
    from.push(0);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    let r = unsafe { SHFileOperationW(&mut op) };
    if r == 0 && !op.fAnyOperationsAborted.as_bool() {
        Ok(())
    } else {
        Err("File tidak bisa dipindah ke Recycle Bin".into())
    }
}

/// Kosongkan Recycle Bin. Windows sendiri menampilkan konfirmasi sebelum menghapus permanen.
pub fn recycle_empty() -> Result<(), String> {
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), 0) }.map_err(|e| e.message().to_string())
}

/* ---------- Pintasan & membuka file ---------- */

/// Tujuan sebuah pintasan .lnk (biasanya file .exe).
pub fn resolve_lnk(path: &str) -> Option<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = link.cast().ok()?;
        let w = wide(path);
        pf.Load(PCWSTR(w.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let n = buf.iter().position(|c| *c == 0).unwrap_or(0);
        if n == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..n]))
    }
}

/// Buka `file` dengan aplikasi `app` (file .exe atau pintasan).
pub fn open_with(app: &str, file: &str) -> Result<(), String> {
    let a = wide(app);
    let params = wide(&format!("\"{}\"", file));
    let r = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(a.as_ptr()), PCWSTR(params.as_ptr()), PCWSTR::null(), SW_SHOWNORMAL) };
    if r.0 as isize > 32 {
        Ok(())
    } else {
        Err("Aplikasi tidak bisa membuka file ini".into())
    }
}

/* ---------- Mode "di belakang jendela": bar kembali ke belakang seketika ---------- */

static BACK_BAR: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static BACK_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static BACK_HOOK: OnceLock<()> = OnceLock::new();

/// Apakah jendela sudah berada tepat di atas desktop (tidak ada jendela terlihat di bawahnya)?
fn at_back(h: HWND) -> bool {
    unsafe {
        let host = desktop_host();
        let mut cur = GetWindow(h, GW_HWNDNEXT);
        for _ in 0..512 {
            match cur {
                Ok(n) if !n.0.is_null() => {
                    if Some(n) == host {
                        return true;
                    }
                    if IsWindowVisible(n).as_bool() && !IsIconic(n).as_bool() && !is_cloaked(n) && has_area(n) {
                        return false;
                    }
                    cur = GetWindow(n, GW_HWNDNEXT);
                }
                _ => return true,
            }
        }
        false
    }
}

fn has_area(h: HWND) -> bool {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r).is_ok() && r.right - r.left > 1 && r.bottom - r.top > 1 }
}

/// Jendela milik shell (desktop, taskbar, menu Start, pencarian) — saat ini aktif,
/// bar memang sudah tampak benar; tidak perlu digeser (menggeser malah berkedip).
fn shell_window(h: HWND) -> bool {
    matches!(
        class_of(h).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow" | "NotifyIconOverflowWindow" | "TopLevelWindowForOverflowXamlIsland" | "XamlExplorerHostIslandWindow" | "ForegroundStaging" | "MultitaskingViewFrame" | "TaskSwitcherWnd"
    )
}

static BACK_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, fg: HWND, _: i32, _: i32, _: u32, _: u32) {
    if !BACK_ON.load(Ordering::SeqCst) {
        return;
    }
    let bar = BACK_BAR.load(Ordering::SeqCst);
    if bar == 0 || fg.0 as isize == bar || shell_window(fg) {
        return;
    }
    // Explorer/aplikasi sering berganti fokus beberapa kali saat membuka jendela.
    // Turunkan sekali sekarang (tanpa menaikkan), lalu sekali lagi setelah fokus tenang.
    send_to_back(bar);
    if !BACK_PENDING.swap(true, Ordering::SeqCst) {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            BACK_PENDING.store(false, Ordering::SeqCst);
            let bar = BACK_BAR.load(Ordering::SeqCst);
            if BACK_ON.load(Ordering::SeqCst) && bar != 0 && foreground() != bar {
                send_to_back(bar);
            }
        });
    }
}

/// Dipanggil berkala oleh bar: catat mode & pasang pemantau jendela aktif (sekali).
/// Begitu jendela lain menjadi aktif, bar langsung ke belakang — tanpa jeda yang
/// membuat bar sempat "berkedip" di atas file/aplikasi yang baru dibuka.
pub fn back_mode(bar: isize, on: bool) {
    BACK_BAR.store(bar, Ordering::SeqCst);
    BACK_ON.store(on, Ordering::SeqCst);
    if !on {
        return;
    }
    BACK_HOOK.get_or_init(|| {
        std::thread::spawn(|| unsafe {
            let _hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        });
    });
}
