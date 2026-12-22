//! Otomasi — bagian inti: mengawasi folder dan aplikasi yang dibuka, lalu memberi tahu bilah.
//!
//! Aturannya (`automations` di Store) dijalankan di `otomasi-inti.js`. Di sini hanya hal yang perlu
//! Windows: menunggu berkas baru (tanpa memeriksa berulang) dan memindahkan berkas. Tanpa aturan
//! yang aktif tidak ada satu pun thread yang hidup.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::store::Store;

static WATCH: Mutex<Option<HashMap<PathBuf, Arc<AtomicBool>>>> = Mutex::new(None);
static APPS: Mutex<Option<(HashSet<String>, HashSet<u32>)>> = Mutex::new(None);

/// Berkas yang masih diunduh atau berkas sementara Office tidak dihitung sebagai berkas baru.
pub fn is_partial(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with("~$") || n.starts_with('.') || [".crdownload", ".part", ".partial", ".tmp", ".download", ".opdownload", ".!ut"].iter().any(|e| n.ends_with(e)) || n == "desktop.ini" || n == "thumbs.db"
}

fn list(dir: &Path) -> HashSet<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false) && !is_partial(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .take(20_000)
        .collect()
}

/// Tunggu isi folder berubah. `true` = berubah, `false` = waktu habis (untuk memeriksa tanda henti).
#[cfg(windows)]
struct Changes(windows::Win32::Foundation::HANDLE);
#[cfg(windows)]
impl Changes {
    fn new(dir: &Path) -> Option<Self> {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Storage::FileSystem::{FindFirstChangeNotificationW, FILE_NOTIFY_CHANGE_FILE_NAME};
        let w: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        unsafe { FindFirstChangeNotificationW(windows::core::PCWSTR(w.as_ptr()), false, FILE_NOTIFY_CHANGE_FILE_NAME).ok().map(Changes) }
    }
    fn wait(&self) -> bool {
        use windows::Win32::{Foundation::WAIT_OBJECT_0, Storage::FileSystem::FindNextChangeNotification, System::Threading::WaitForSingleObject};
        unsafe {
            let hit = WaitForSingleObject(self.0, 15_000) == WAIT_OBJECT_0;
            if hit {
                let _ = FindNextChangeNotification(self.0);
            }
            hit
        }
    }
}
#[cfg(windows)]
impl Drop for Changes {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Storage::FileSystem::FindCloseChangeNotification(self.0);
        }
    }
}
#[cfg(not(windows))]
struct Changes;
#[cfg(not(windows))]
impl Changes {
    fn new(_: &Path) -> Option<Self> {
        Some(Changes)
    }
    fn wait(&self) -> bool {
        std::thread::sleep(Duration::from_millis(400));
        true
    }
}

/// Ukuran berkas berhenti berubah dan bisa dibuka = selesai ditulis.
fn settled(p: &Path) -> bool {
    let mut last = u64::MAX;
    for _ in 0..240 {
        let Ok(m) = p.metadata() else { return false };
        if m.len() == last && m.len() > 0 && std::fs::OpenOptions::new().read(true).append(true).open(p).is_ok() {
            return true;
        }
        last = m.len();
        std::thread::sleep(Duration::from_millis(500));
    }
    false
}

fn watch(dir: PathBuf, stop: Arc<AtomicBool>, found: impl Fn(&Path) + Send + 'static) {
    let _ = std::thread::Builder::new().name("dc-otomasi".into()).stack_size(256 * 1024).spawn(move || {
        let Some(c) = Changes::new(&dir) else { return };
        let mut seen = list(&dir);
        while !stop.load(Ordering::Relaxed) {
            if !c.wait() {
                continue;
            }
            std::thread::sleep(Duration::from_millis(150)); // beberapa berkas sekaligus = satu putaran
            let mut now = list(&dir);
            for p in now.difference(&seen).cloned().collect::<Vec<_>>() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                if settled(&p) {
                    found(&p);
                } else {
                    now.remove(&p); // belum selesai ditulis: diperiksa lagi pada perubahan berikutnya
                }
            }
            seen = now;
        }
    });
}

/// Samakan pengawas dengan aturan yang aktif. Dipanggil saat mulai dan setiap aturan berubah.
pub fn sync(app: &AppHandle) {
    let Some(st) = app.try_state::<Arc<Store>>() else { return };
    let (dirs, apps) = st.with("automations", |v| {
        let on: Vec<&Value> = v.as_array().into_iter().flatten().filter(|r| r["on"].as_bool() == Some(true)).collect();
        let dirs: HashSet<PathBuf> = on.iter().filter(|r| r["when"]["type"] == "file").filter_map(|r| r["when"]["dir"].as_str()).filter(|d| !d.is_empty()).map(PathBuf::from).take(12).collect();
        let apps: HashSet<String> = on.iter().filter(|r| r["when"]["type"] == "app").filter_map(|r| r["when"]["exe"].as_str()).map(|s| s.to_lowercase()).collect();
        (dirs, apps)
    });
    let mut g = WATCH.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::new);
    m.retain(|d, s| dirs.contains(d) || {
        s.store(true, Ordering::Relaxed);
        false
    });
    for d in dirs {
        if !d.is_dir() || m.contains_key(&d) {
            continue;
        }
        let stop = Arc::new(AtomicBool::new(false));
        m.insert(d.clone(), stop.clone());
        let (a, dir) = (app.clone(), d.to_string_lossy().into_owned());
        watch(d, stop, move |p| {
            let _ = a.emit_to("main", "auto-event", json!({ "type": "file", "dir": dir, "path": p.to_string_lossy() }));
        });
    }
    let mut g = APPS.lock().unwrap_or_else(|e| e.into_inner());
    *g = if apps.is_empty() { None } else { Some((apps, g.take().map(|x| x.1).unwrap_or_default())) };
}

/// Dipanggil Windows tiap jendela depan berganti. Memberi tahu sekali per proses baru.
#[cfg(windows)]
pub fn on_foreground(app: &AppHandle) {
    let mut g = APPS.lock().unwrap_or_else(|e| e.into_inner());
    let Some((want, seen)) = g.as_mut() else { return };
    let Some((pid, exe)) = crate::dockwin::foreground_app() else { return };
    let name = exe.rsplit('\\').next().unwrap_or("").to_lowercase();
    if seen.len() > 4000 {
        seen.clear();
    }
    if want.contains(&name) && seen.insert(pid) {
        let _ = app.emit_to("main", "auto-event", json!({ "type": "app", "exe": name }));
    }
}

fn group_of(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "heic" | "tif" | "tiff" | "ico" | "psd" => "Gambar",
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" => "Video",
        "mp3" | "wav" | "flac" | "m4a" | "ogg" | "aac" => "Audio",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "csv" | "rtf" | "odt" => "Dokumen",
        "zip" | "rar" | "7z" | "tar" | "gz" | "iso" => "Arsip",
        "exe" | "msi" | "msix" | "apk" => "Installer",
        "dwg" | "dxf" | "skp" | "rvt" | "ifc" | "kml" | "kmz" | "shp" | "stl" | "step" => "Gambar Teknik",
        _ => "Lainnya",
    }
}

/// Pindahkan berkas ke `to`. `by_type` = masukkan ke subfolder menurut jenisnya. Tidak pernah menimpa.
#[tauri::command(async)]
pub fn auto_move(path: String, to: String, by_type: bool) -> Result<String, String> {
    let p = PathBuf::from(&path);
    let mut dir = PathBuf::from(&to);
    if !p.is_file() {
        return Err("Berkas tidak ditemukan".into());
    }
    if !dir.is_dir() {
        return Err("Folder tujuan tidak ditemukan".into());
    }
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if by_type {
        dir = dir.join(group_of(&ext));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    if p.parent() == Some(dir.as_path()) {
        return Ok(path);
    }
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = dir.join(p.file_name().ok_or("Berkas tidak ditemukan")?);
    let mut n = 2;
    while out.exists() {
        out = dir.join(if ext.is_empty() { format!("{stem} ({n})") } else { format!("{stem} ({n}).{ext}") });
        n += 1;
    }
    if std::fs::rename(&p, &out).is_err() {
        // beda drive: salin dulu, hapus asalnya hanya bila salinannya utuh
        let len = p.metadata().map(|m| m.len()).unwrap_or(0);
        let ok = std::fs::copy(&p, &out).map(|n| n == len).unwrap_or(false);
        if !ok {
            let _ = std::fs::remove_file(&out);
            return Err("Berkas tidak bisa dipindahkan".into());
        }
        std::fs::remove_file(&p).map_err(|e| e.to_string())?;
    }
    Ok(out.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dc-auto-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn pindah_tanpa_menimpa() {
        let d = tmp("pindah");
        for _ in 0..2 {
            std::fs::write(d.join("a.pdf"), "x").unwrap();
            auto_move(d.join("a.pdf").to_string_lossy().into(), d.to_string_lossy().into(), true).unwrap();
        }
        assert!(d.join("Dokumen/a.pdf").exists() && d.join("Dokumen/a (2).pdf").exists() && !d.join("a.pdf").exists());
        assert!(auto_move("tidak-ada".into(), d.to_string_lossy().into(), false).is_err());
        assert!(is_partial("film.mp4.crdownload") && is_partial("~$a.docx") && !is_partial("a.docx"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn berkas_baru_terdeteksi_sekali() {
        let d = tmp("awasi");
        std::fs::write(d.join("lama.txt"), "x").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        watch(d.clone(), stop.clone(), move |p| tx.send(p.file_name().unwrap().to_string_lossy().into_owned()).unwrap());
        std::thread::sleep(Duration::from_millis(300));
        std::fs::write(d.join("x.crdownload"), "x").unwrap();
        std::fs::write(d.join("baru.txt"), "isi").unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(8)).unwrap(), "baru.txt");
        assert!(rx.recv_timeout(Duration::from_millis(1200)).is_err());
        stop.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(d);
    }
}
