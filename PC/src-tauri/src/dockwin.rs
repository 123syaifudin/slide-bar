//! Pembantu Win32 untuk bilah dan dock: urutan lapisan jendela, daftar jendela terbuka,
//! thumbnail DWM, hook shell, dan penanda sesi berakhir.
//!
//! Hanya dikompilasi di Windows (cara memeriksanya dari Linux: `PC/skrip/cek-windows.sh`).

#![cfg(windows)]

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::core::PCWSTR;
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::DataExchange::AddClipboardFormatListener;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

fn h(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Kirim jendela ke lapisan paling bawah tanpa mengambil fokus.
pub fn send_to_back(raw: isize) {
    unsafe {
        let _ = SetWindowPos(h(raw), Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// `behind` = bilah berada di belakang jendela lain; selain itu ia ikut lapisan "selalu di atas".
pub fn back_mode(raw: isize, behind: bool) {
    unsafe {
        let after = if behind { HWND_BOTTOM } else { HWND_TOPMOST };
        let _ = SetWindowPos(h(raw), Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

pub fn foreground() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

// ---------------------------------------------------------------- jendela terbuka

pub struct WinInfo {
    pub hwnd: isize,
    pub title: String,
    pub exe: String,
    pub min: bool,
    pub active: bool,
}

fn exe_of(hw: HWND) -> String {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hw, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 520];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        if ok {
            String::from_utf16_lossy(&buf[..n as usize])
        } else {
            String::new()
        }
    }
}

/// Proses jendela depan: (pid, lokasi exe).
pub fn foreground_app() -> Option<(u32, String)> {
    unsafe {
        let hw = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(hw, Some(&mut pid));
        let exe = exe_of(hw);
        (pid != 0 && !exe.is_empty()).then_some((pid, exe))
    }
}

struct Collect {
    out: Vec<WinInfo>,
    own: Vec<isize>,
    fg: isize,
}

unsafe extern "system" fn enum_cb(hw: HWND, lp: LPARAM) -> BOOL {
    let c = &mut *(lp.0 as *mut Collect);
    if !IsWindowVisible(hw).as_bool() {
        return true.into();
    }
    let ex = GetWindowLongW(hw, GWL_EXSTYLE) as u32;
    let owner = GetWindow(hw, GW_OWNER).unwrap_or_default();
    if (ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0) || (!owner.0.is_null() && ex & WS_EX_APPWINDOW.0 == 0) || ex & WS_EX_NOACTIVATE.0 != 0 {
        return true.into();
    }
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(hw, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut c_void, 4);
    if cloaked != 0 {
        return true.into();
    }
    let len = GetWindowTextLengthW(hw);
    if len == 0 {
        return true.into();
    }
    let mut t = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(hw, &mut t);
    let title = String::from_utf16_lossy(&t[..n as usize]);
    if title == "Program Manager" || title.is_empty() {
        return true.into();
    }
    let raw = hw.0 as isize;
    if c.own.contains(&raw) {
        return true.into();
    }
    c.out.push(WinInfo { hwnd: raw, title, exe: exe_of(hw), min: IsIconic(hw).as_bool(), active: raw == c.fg });
    true.into()
}

pub fn list_windows(own: &[isize]) -> Vec<WinInfo> {
    let mut c = Collect { out: Vec::new(), own: own.to_vec(), fg: foreground() };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut c as *mut _ as isize));
    }
    c.out.retain(|w| !w.exe.is_empty());
    c.out
}

/// Fokuskan jendela; `toggle` meminimalkan bila jendela itu sudah aktif.
pub fn focus(raw: isize, toggle: bool) {
    unsafe {
        let hw = h(raw);
        if toggle && foreground() == raw && !IsIconic(hw).as_bool() {
            let _ = ShowWindow(hw, SW_MINIMIZE);
            return;
        }
        if IsIconic(hw).as_bool() {
            let _ = ShowWindow(hw, SW_RESTORE);
        }
        // trik Alt agar SetForegroundWindow diizinkan
        keybd(true);
        let _ = SetForegroundWindow(hw);
        keybd(false);
    }
}

fn keybd(down: bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    unsafe {
        let flags = if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
        keybd_event(VK_MENU.0 as u8, 0, flags, 0);
    }
}

pub fn minimize(raw: isize) {
    unsafe {
        let _ = ShowWindow(h(raw), SW_MINIMIZE);
    }
}

pub fn close(raw: isize) {
    unsafe {
        let _ = PostMessageW(Some(h(raw)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

// ---------------------------------------------------------------- thumbnail DWM

/// Pasang thumbnail hidup `src` ke `dest` pada kotak (piksel klien). Mengembalikan pegangannya.
pub fn thumb_register(dest: isize, src: isize, x: i32, y: i32, w: i32, hh: i32) -> Option<isize> {
    unsafe {
        let t = DwmRegisterThumbnail(h(dest), h(src)).ok()?;
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
            rcDestination: RECT { left: x, top: y, right: x + w, bottom: y + hh },
            opacity: 255,
            fVisible: true.into(),
            ..Default::default()
        };
        if DwmUpdateThumbnailProperties(t, &props).is_err() {
            let _ = DwmUnregisterThumbnail(t);
            return None;
        }
        Some(t)
    }
}

pub fn thumb_unregister(handle: isize) {
    unsafe {
        let _ = DwmUnregisterThumbnail(handle);
    }
}

// ---------------------------------------------------------------- hook shell & akhir sesi

type ShellCb = Box<dyn Fn(u32, isize) + Send + Sync>;
static SHELL_CB: OnceLock<ShellCb> = OnceLock::new();
static END_CB: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static SHELL_MSG: OnceLock<u32> = OnceLock::new();

unsafe extern "system" fn wndproc(hw: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_QUERYENDSESSION || msg == WM_ENDSESSION {
        if let Some(f) = END_CB.get() {
            f();
        }
        return LRESULT(1);
    }
    if Some(&msg) == SHELL_MSG.get() {
        if let Some(f) = SHELL_CB.get() {
            f(wp.0 as u32, lp.0);
        }
        return LRESULT(0);
    }
    DefWindowProcW(hw, msg, wp, lp)
}

fn spawn_hidden_window(class: &'static str, shell: bool) {
    std::thread::spawn(move || unsafe {
        let hi = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let cls = wide(class);
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hi.into(), lpszClassName: PCWSTR(cls.as_ptr()), ..Default::default() };
        RegisterClassW(&wc);
        let Ok(hw) = CreateWindowExW(WINDOW_EX_STYLE(0), PCWSTR(cls.as_ptr()), PCWSTR(cls.as_ptr()), WINDOW_STYLE(0), 0, 0, 0, 0, None, None, Some(hi.into()), None) else { return };
        if shell {
            let m = RegisterWindowMessageW(windows::core::w!("SHELLHOOK"));
            let _ = SHELL_MSG.set(m);
            let _ = RegisterShellHookWindow(hw);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

type Cb = Box<dyn Fn() + Send + Sync>;
static CLIP_CB: OnceLock<Cb> = OnceLock::new();
static FG_CB: OnceLock<Cb> = OnceLock::new();

unsafe extern "system" fn clip_proc(hw: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        if let Some(f) = CLIP_CB.get() {
            f();
        }
        return LRESULT(0);
    }
    DefWindowProcW(hw, msg, wp, lp)
}

unsafe extern "system" fn fg_proc(_h: HWINEVENTHOOK, _ev: u32, _hw: HWND, _obj: i32, _child: i32, _th: u32, _t: u32) {
    if let Some(f) = FG_CB.get() {
        f();
    }
}

/// Satu thread penunggu untuk dua peristiwa Windows: isi clipboard berubah dan jendela depan
/// berganti. Menggantikan dua thread yang dulu bangun beberapa kali per detik.
pub fn watch_events(on_clip: impl Fn() + Send + Sync + 'static, on_foreground: impl Fn() + Send + Sync + 'static) {
    if CLIP_CB.set(Box::new(on_clip)).is_err() || FG_CB.set(Box::new(on_foreground)).is_err() {
        return;
    }
    let _ = std::thread::Builder::new().name("dc-peristiwa".into()).stack_size(256 * 1024).spawn(|| unsafe {
        let hi = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let cls = wide("SlideBarClipWatch");
        let wc = WNDCLASSW { lpfnWndProc: Some(clip_proc), hInstance: hi.into(), lpszClassName: PCWSTR(cls.as_ptr()), ..Default::default() };
        RegisterClassW(&wc);
        if let Ok(hw) = CreateWindowExW(WINDOW_EX_STYLE(0), PCWSTR(cls.as_ptr()), PCWSTR(cls.as_ptr()), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(hi.into()), None) {
            let _ = AddClipboardFormatListener(hw);
        }
        let _hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(fg_proc), 0, 0, WINEVENT_OUTOFCONTEXT);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    });
}

/// Posisi kursor (piksel fisik) langsung dari Windows, tanpa menyinggahi thread utama.
pub fn cursor() -> Option<(i32, i32)> {
    let mut p = windows::Win32::Foundation::POINT::default();
    unsafe { GetCursorPos(&mut p).ok()? };
    Some((p.x, p.y))
}

/// Kotak jendela sebenarnya di layar: kiri, atas, lebar, tinggi.
pub fn rect(raw: isize) -> Option<(i32, i32, i32, i32)> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h(raw), &mut r).ok()? };
    Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
}

/// Pasang jendela tepat pada kotak itu (tanpa mengubah urutan lapisan atau fokus).
pub fn place(raw: isize, x: i32, y: i32, w: i32, hh: i32) {
    unsafe {
        let _ = SetWindowPos(h(raw), None, x, y, w, hh, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}

/// Panggil `f` saat Windows dimatikan atau pengguna keluar akun.
pub fn on_session_end(f: impl Fn() + Send + Sync + 'static) {
    if END_CB.set(Box::new(f)).is_ok() {
        spawn_hidden_window("SlideBarSessionWatch", false);
    }
}

/// Terima peristiwa shell (jendela dibuat/ditutup/diaktifkan/minta perhatian): f(kode, hwnd).
pub fn shell_hook(f: impl Fn(u32, isize) + Send + Sync + 'static) {
    if SHELL_CB.set(Box::new(f)).is_ok() {
        spawn_hidden_window("SlideBarShellHook", true);
    }
}
