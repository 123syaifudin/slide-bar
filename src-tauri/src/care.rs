//! Perawatan laptop: apa yang memenuhi disk, aplikasi yang ikut menyala saat Windows hidup,
//! dan aplikasi yang sedang paling berat (RAM/CPU).
//!
//! Prinsip keamanan:
//! - Hanya folder sementara & cache yang dikenal yang boleh dihapus permanen (dibuat ulang otomatis).
//! - File pribadi (Downloads lama, file besar, file kembar) hanya dipindah ke Recycle Bin.
//! - Folder sistem Windows & file program tidak pernah disentuh.
//! - Aplikasi ditutup dengan sopan (seperti klik ✕); "paksa tutup" hanya atas permintaan.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::AppState;

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from).filter(|p| p.exists())
}

fn home() -> Option<PathBuf> {
    env_path("USERPROFILE").or_else(|| env_path("HOME"))
}

fn modified_ms(md: &fs::Metadata) -> u64 {
    md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Lewati tautan/junction supaya tidak menghitung ganda atau keluar dari folder.
fn is_link(md: &fs::Metadata) -> bool {
    if md.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        return md.file_attributes() & 0x400 != 0; // FILE_ATTRIBUTE_REPARSE_POINT
    }
    #[allow(unreachable_code)]
    false
}

/// Jelajahi folder (tanpa mengikuti tautan). `f` dipanggil untuk setiap file.
fn walk(root: &Path, skip: &dyn Fn(&Path) -> bool, budget: &mut usize, f: &mut dyn FnMut(&Path, &fs::Metadata)) {
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            if *budget == 0 {
                return;
            }
            *budget -= 1;
            let p = e.path();
            let Ok(md) = fs::symlink_metadata(&p) else { continue };
            if is_link(&md) {
                continue;
            }
            if md.is_dir() {
                if depth < 30 && !skip(&p) {
                    stack.push((p, depth + 1));
                }
            } else {
                f(&p, &md);
            }
        }
    }
}

fn dir_size(p: &Path) -> (u64, u64) {
    let (mut size, mut count) = (0u64, 0u64);
    let mut budget = 300_000;
    walk(p, &|_| false, &mut budget, &mut |_, md| {
        size += md.len();
        count += 1;
    });
    (size, count)
}

/// Folder sementara & cache yang aman dihapus (aplikasi membuatnya ulang sendiri).
fn cache_dirs() -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    let mut push = |name: &str, p: PathBuf| {
        if p.is_dir() && !out.iter().any(|(_, x)| x == &p) {
            out.push((name.to_string(), p));
        }
    };
    if let Some(t) = env_path("TEMP").or_else(|| env_path("TMP")) {
        push("File sementara Windows (Temp)", t);
    }
    if let Some(w) = env_path("SystemRoot") {
        push("File sementara sistem", w.join("Temp"));
    }
    if let Some(l) = env_path("LOCALAPPDATA") {
        push("Laporan crash aplikasi", l.join("CrashDumps"));
        push("Cache grafis DirectX", l.join("D3DSCache"));
        push("Cache internet Windows", l.join("Microsoft").join("Windows").join("INetCache"));
        for (browser, base) in [("Chrome", l.join("Google").join("Chrome").join("User Data")), ("Edge", l.join("Microsoft").join("Edge").join("User Data")), ("Brave", l.join("BraveSoftware").join("Brave-Browser").join("User Data"))] {
            let Ok(rd) = fs::read_dir(&base) else { continue };
            for prof in rd.flatten() {
                let pn = prof.file_name().to_string_lossy().to_string();
                if pn != "Default" && !pn.starts_with("Profile") {
                    continue;
                }
                for sub in ["Cache", "Code Cache", "GPUCache"] {
                    push(&format!("Cache {browser} ({pn}) – {sub}"), prof.path().join(sub));
                }
            }
        }
    }
    if let Some(a) = env_path("APPDATA") {
        for app in ["discord", "Code", "Slack", "Microsoft\\Teams"] {
            for sub in ["Cache", "Code Cache", "GPUCache"] {
                push(&format!("Cache {} – {sub}", app.rsplit('\\').next().unwrap_or(app)), a.join(app).join(sub));
            }
        }
    }
    out
}

/* =========================================================
   Penyimpanan
   ========================================================= */

#[tauri::command(async)]
pub fn care_disks() -> Vec<Value> {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let mut out: Vec<Value> = disks
        .list()
        .iter()
        .filter(|d| d.total_space() > 1_000_000_000)
        .map(|d| json!({ "mount": d.mount_point().to_string_lossy(), "name": d.name().to_string_lossy(), "total": d.total_space(), "free": d.available_space(), "removable": d.is_removable() }))
        .collect();
    out.sort_by(|a, b| a["mount"].as_str().cmp(&b["mount"].as_str()));
    out.dedup_by(|a, b| a["mount"] == b["mount"]);
    out
}

fn stage(app: &AppHandle, text: &str) {
    let _ = app.emit("care-progress", json!({ "stage": text }));
}

fn hash_file(p: &Path, limit: Option<u64>) -> Option<[u8; 32]> {
    let mut f = fs::File::open(p).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut left = limit.unwrap_or(u64::MAX);
    while left > 0 {
        let want = (buf.len() as u64).min(left) as usize;
        let n = f.read(&mut buf[..want]).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        left -= n as u64;
    }
    Some(h.finalize().into())
}

/// Pindai: file sementara & cache, Recycle Bin, Downloads lama, file besar, file kembar.
#[tauri::command(async)]
pub fn care_scan(app: AppHandle) -> Value {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);

    stage(&app, "Menghitung file sementara & cache…");
    let caches: Vec<Value> = cache_dirs()
        .into_iter()
        .map(|(name, p)| {
            let (size, count) = dir_size(&p);
            json!({ "name": name, "path": p.to_string_lossy(), "size": size, "count": count })
        })
        .filter(|v| v["size"].as_u64().unwrap_or(0) > 0)
        .collect();

    #[cfg(windows)]
    let (bin_count, bin_size) = crate::dockwin::recycle_info();
    #[cfg(not(windows))]
    let (bin_count, bin_size) = (0i64, 0i64);

    let Some(home) = home() else {
        return json!({ "caches": caches, "recycle": { "count": bin_count, "size": bin_size } });
    };
    stage(&app, "Memeriksa folder pribadi…");
    let downloads = app.path().download_dir().ok().unwrap_or_else(|| home.join("Downloads"));
    let appdata = home.join("AppData");
    let skip = |p: &Path| {
        let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        p.starts_with(&appdata) || n.starts_with('.') || n == "node_modules" || n == "$recycle.bin" || n == "windows" || n == "program files"
    };
    let mut big: Vec<(u64, String, u64)> = Vec::new();
    let mut old_dl: Vec<(u64, String, u64)> = Vec::new();
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut budget = 1_500_000usize;
    let mut seen = 0u64;
    walk(&home, &skip, &mut budget, &mut |p, md| {
        let len = md.len();
        seen += 1;
        if seen % 20_000 == 0 {
            stage(&app, &format!("Memeriksa folder pribadi… {} file", seen));
        }
        if len >= 200 * 1024 * 1024 {
            big.push((len, p.to_string_lossy().to_string(), modified_ms(md)));
        }
        if p.starts_with(&downloads) {
            let m = modified_ms(md);
            if m > 0 && now.saturating_sub(m) > 90 * 24 * 3600 * 1000 {
                old_dl.push((len, p.to_string_lossy().to_string(), m));
            }
        }
        if len >= 512 * 1024 {
            by_size.entry(len).or_default().push(p.to_path_buf());
        }
    });
    big.sort_by(|a, b| b.0.cmp(&a.0));
    big.truncate(40);
    old_dl.sort_by(|a, b| b.0.cmp(&a.0));
    let old_total: u64 = old_dl.iter().map(|x| x.0).sum();
    old_dl.truncate(300);

    // File kembar: ukuran sama → cek awal file → cek seluruh isi.
    stage(&app, "Mencari file kembar…");
    let mut groups: Vec<(u64, Vec<String>)> = Vec::new();
    let mut hashed_bytes = 0u64;
    let mut cands: Vec<(u64, Vec<PathBuf>)> = by_size.into_iter().filter(|(_, v)| v.len() > 1).collect();
    cands.sort_by(|a, b| (b.0 * (b.1.len() as u64 - 1)).cmp(&(a.0 * (a.1.len() as u64 - 1))));
    for (size, files) in cands {
        if groups.len() >= 80 || hashed_bytes > 40 * 1024 * 1024 * 1024 {
            break;
        }
        let mut quick: HashMap<[u8; 32], Vec<PathBuf>> = HashMap::new();
        for f in files {
            if let Some(h) = hash_file(&f, Some(64 * 1024)) {
                quick.entry(h).or_default().push(f);
            }
        }
        for (_, same) in quick.into_iter().filter(|(_, v)| v.len() > 1) {
            let mut full: HashMap<[u8; 32], Vec<PathBuf>> = HashMap::new();
            for f in same {
                hashed_bytes += size;
                if let Some(h) = hash_file(&f, None) {
                    full.entry(h).or_default().push(f);
                }
            }
            for (_, dup) in full.into_iter().filter(|(_, v)| v.len() > 1) {
                let mut paths: Vec<String> = dup.iter().map(|p| p.to_string_lossy().to_string()).collect();
                paths.sort_by_key(|p| p.len());
                groups.push((size, paths));
            }
        }
    }
    let dup_wasted: u64 = groups.iter().map(|(s, v)| s * (v.len() as u64 - 1)).sum();
    stage(&app, "Selesai");

    let files = |v: &[(u64, String, u64)]| -> Vec<Value> { v.iter().map(|(s, p, m)| json!({ "path": p, "size": s, "modified": m })).collect() };
    json!({
        "caches": caches,
        "recycle": { "count": bin_count, "size": bin_size },
        "downloads": { "total": old_total, "files": files(&old_dl) },
        "big": files(&big),
        "dupes": { "wasted": dup_wasted, "groups": groups.iter().map(|(s, v)| json!({ "size": s, "files": v })).collect::<Vec<_>>() },
    })
}

/// Hapus isi folder sementara/cache. Hanya folder dari daftar aman yang diterima.
/// File yang sedang dipakai aplikasi dilewati.
#[tauri::command(async)]
pub fn care_clean_dirs(app: AppHandle, paths: Vec<String>) -> Value {
    let allowed: HashSet<PathBuf> = cache_dirs().into_iter().map(|(_, p)| p).collect();
    let (mut freed, mut skipped) = (0u64, 0u64);
    for (i, p) in paths.iter().enumerate() {
        let dir = PathBuf::from(p);
        if !allowed.contains(&dir) {
            continue;
        }
        stage(&app, &format!("Membersihkan {}/{}…", i + 1, paths.len()));
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let ep = e.path();
            let Ok(md) = fs::symlink_metadata(&ep) else { continue };
            if is_link(&md) {
                // tautan: hapus tautannya saja, jangan isinya
                let _ = if md.is_dir() { fs::remove_dir(&ep) } else { fs::remove_file(&ep) };
                continue;
            }
            if md.is_dir() {
                let (size, _) = dir_size(&ep);
                match fs::remove_dir_all(&ep) {
                    Ok(_) => freed += size,
                    Err(_) => {
                        // sebagian file sedang dipakai: hapus yang bisa saja
                        let mut budget = 200_000;
                        walk(&ep, &|_| false, &mut budget, &mut |f, m| {
                            if fs::remove_file(f).is_ok() {
                                freed += m.len();
                            } else {
                                skipped += 1;
                            }
                        });
                    }
                }
            } else if fs::remove_file(&ep).is_ok() {
                freed += md.len();
            } else {
                skipped += 1;
            }
        }
    }
    json!({ "freed": freed, "skipped": skipped })
}

/// Pindahkan file pribadi ke Recycle Bin (masih bisa dipulihkan).
#[tauri::command(async)]
pub fn care_recycle(app: AppHandle, paths: Vec<String>) -> Result<Value, String> {
    let paths: Vec<String> = paths.into_iter().filter(|p| Path::new(p).is_file()).collect();
    let total: u64 = paths.iter().filter_map(|p| fs::metadata(p).ok()).map(|m| m.len()).sum();
    #[cfg(windows)]
    {
        for (i, chunk) in paths.chunks(100).enumerate() {
            stage(&app, &format!("Memindahkan ke Recycle Bin… {}/{}", (i * 100 + chunk.len()).min(paths.len()), paths.len()));
            crate::dockwin::recycle(chunk)?;
        }
        return Ok(json!({ "moved": paths.len(), "size": total }));
    }
    #[cfg(not(windows))]
    {
        let _ = (app, total);
        Err("Hanya tersedia di Windows".into())
    }
}

/* =========================================================
   Aplikasi yang ikut menyala saat Windows hidup
   ========================================================= */

#[cfg(windows)]
mod reg {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn root(name: &str) -> HKEY {
        if name == "HKLM" {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        }
    }

    /// Semua nilai (nama, data mentah, tipe) dalam sebuah kunci.
    pub fn values(root: HKEY, path: &str) -> Vec<(String, Vec<u8>, u32)> {
        let mut out = Vec::new();
        unsafe {
            let mut key = HKEY::default();
            let p = wide(path);
            if RegOpenKeyExW(root, PCWSTR(p.as_ptr()), None, KEY_READ, &mut key) != ERROR_SUCCESS {
                return out;
            }
            let mut i = 0u32;
            loop {
                let mut name = vec![0u16; 512];
                let mut nlen = name.len() as u32;
                let mut data = vec![0u8; 4096];
                let mut dlen = data.len() as u32;
                let mut ty = 0u32;
                let r = RegEnumValueW(key, i, Some(windows::core::PWSTR(name.as_mut_ptr())), &mut nlen, None, Some(&mut ty), Some(data.as_mut_ptr()), Some(&mut dlen));
                if r != ERROR_SUCCESS {
                    break;
                }
                data.truncate(dlen as usize);
                out.push((String::from_utf16_lossy(&name[..nlen as usize]), data, ty));
                i += 1;
            }
            let _ = RegCloseKey(key);
        }
        out
    }

    pub fn utf16_string(data: &[u8]) -> String {
        let u: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let end = u.iter().position(|c| *c == 0).unwrap_or(u.len());
        String::from_utf16_lossy(&u[..end])
    }

    pub fn set_binary(root: HKEY, path: &str, name: &str, data: &[u8]) -> Result<(), String> {
        unsafe {
            let mut key = HKEY::default();
            let p = wide(path);
            if RegCreateKeyExW(root, PCWSTR(p.as_ptr()), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut key, None) != ERROR_SUCCESS {
                return Err("Butuh hak administrator — atur lewat Task Manager › Startup".into());
            }
            let n = wide(name);
            let r = RegSetValueExW(key, PCWSTR(n.as_ptr()), None, REG_BINARY, Some(data));
            let _ = RegCloseKey(key);
            if r == ERROR_SUCCESS {
                Ok(())
            } else {
                Err("Butuh hak administrator — atur lewat Task Manager › Startup".into())
            }
        }
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg_attr(not(windows), allow(dead_code))]
const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
#[cfg_attr(not(windows), allow(dead_code))]
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

/// Ambil path .exe dari baris perintah ("C:\..\app.exe" --flag).
#[cfg_attr(not(windows), allow(dead_code))]
fn exe_from_command(cmd: &str) -> String {
    let c = cmd.trim();
    let raw = if let Some(rest) = c.strip_prefix('"') {
        rest.split('"').next().unwrap_or("").to_string()
    } else {
        let low = c.to_lowercase();
        match low.find(".exe") {
            Some(i) => c[..i + 4].to_string(),
            None => c.split_whitespace().next().unwrap_or("").to_string(),
        }
    };
    // %LOCALAPPDATA% dll.
    let mut out = raw.clone();
    for (k, v) in std::env::vars() {
        let pat = format!("%{}%", k);
        if out.to_lowercase().contains(&pat.to_lowercase()) {
            let i = out.to_lowercase().find(&pat.to_lowercase()).unwrap();
            out = format!("{}{}{}", &out[..i], v, &out[i + pat.len()..]);
        }
    }
    out
}

fn pretty_name(name: &str) -> String {
    let n = name.trim_end_matches(".lnk").trim_end_matches(".exe");
    let known = [
        ("msedge", "Microsoft Edge"), ("chrome", "Google Chrome"), ("onedrive", "OneDrive"), ("discord", "Discord"), ("spotify", "Spotify"),
        ("steam", "Steam"), ("teams", "Microsoft Teams"), ("ms-teams", "Microsoft Teams"), ("msedgewebview2", "Edge WebView2 (dipakai aplikasi lain)"),
        ("explorer", "File Explorer / Windows"), ("sketchup", "SketchUp"), ("figma", "Figma"), ("code", "Visual Studio Code"), ("excel", "Microsoft Excel"),
        ("winword", "Microsoft Word"), ("powerpnt", "Microsoft PowerPoint"), ("acad", "AutoCAD"), ("slide-bar", "Slide Bar"), ("whatsapp", "WhatsApp"),
    ];
    let low = n.to_lowercase();
    known.iter().find(|(k, _)| *k == low).map(|(_, v)| v.to_string()).unwrap_or_else(|| n.to_string())
}

/// Memori yang sedang dipakai sebuah aplikasi (semua prosesnya), dari nama file .exe.
#[cfg_attr(not(windows), allow(dead_code))]
fn mem_by_exe(sys: &sysinfo::System) -> HashMap<String, u64> {
    let mut m: HashMap<String, u64> = HashMap::new();
    for (pid, p) in sys.processes() {
        let name = p.name().to_string_lossy().to_lowercase();
        #[cfg(windows)]
        let mem = crate::mem::private_memory(pid.as_u32()).unwrap_or_else(|| p.memory());
        #[cfg(not(windows))]
        let mem = {
            let _ = pid;
            p.memory()
        };
        *m.entry(name).or_default() += mem;
    }
    m
}

#[tauri::command(async)]
pub fn care_startup(state: State<AppState>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    #[cfg(windows)]
    {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate};
        let mem = {
            let mut sys = state.sys.lock().unwrap();
            sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_memory().with_exe(sysinfo::UpdateKind::OnlyIfNotSet));
            mem_by_exe(&sys)
        };
        let approved = |scope: &str, kind: &str| -> HashMap<String, bool> {
            reg::values(reg::root(scope), &format!(r"{APPROVED}\{kind}"))
                .into_iter()
                .map(|(n, d, _)| (n.to_lowercase(), d.first().map(|b| b % 2 == 0).unwrap_or(true)))
                .collect()
        };
        let mut push = |scope: &str, kind: &str, name: String, target: String, admin: bool| {
            let on = approved(scope, kind).get(&name.to_lowercase()).copied().unwrap_or(true);
            let exe_name = Path::new(&target).file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            out.push(json!({
                "id": format!("{scope}|{kind}|{name}"),
                "name": pretty_name(&name),
                "raw": name,
                "path": target,
                "enabled": on,
                "admin": admin,
                "running": mem.get(&exe_name).copied().unwrap_or(0),
            }));
        };
        for (scope, path, kind) in [("HKCU", RUN, "Run"), ("HKLM", RUN, "Run"), ("HKLM", RUN32, "Run32")] {
            for (name, data, ty) in reg::values(reg::root(scope), path) {
                if ty != 1 && ty != 2 {
                    continue; // REG_SZ / REG_EXPAND_SZ
                }
                push(scope, kind, name, exe_from_command(&reg::utf16_string(&data)), scope == "HKLM");
            }
        }
        let folders = [
            ("HKCU", env_path("APPDATA").map(|a| a.join(r"Microsoft\Windows\Start Menu\Programs\Startup"))),
            ("HKLM", env_path("ProgramData").map(|a| a.join(r"Microsoft\Windows\Start Menu\Programs\StartUp"))),
        ];
        for (scope, dir) in folders {
            let Some(dir) = dir else { continue };
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.eq_ignore_ascii_case("desktop.ini") {
                    continue;
                }
                let p = e.path().to_string_lossy().to_string();
                let target = if name.to_lowercase().ends_with(".lnk") { crate::dockwin::resolve_lnk(&p).unwrap_or(p.clone()) } else { p.clone() };
                push(scope, "StartupFolder", name, target, scope == "HKLM");
            }
        }
    }
    #[cfg(not(windows))]
    let _ = &state;
    out.sort_by(|a, b| b["running"].as_u64().cmp(&a["running"].as_u64()));
    out
}

/// Nyalakan / matikan aplikasi dari daftar startup — cara yang sama dengan Task Manager,
/// sehingga bisa dikembalikan kapan saja dan aplikasinya tidak dihapus.
#[tauri::command(async)]
pub fn care_startup_set(id: String, enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut parts = id.splitn(3, '|');
        let (scope, kind, name) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        if !matches!(kind, "Run" | "Run32" | "StartupFolder") || name.is_empty() {
            return Err("Data tidak valid".into());
        }
        let mut data = vec![if enabled { 2u8 } else { 3u8 }, 0, 0, 0];
        let ft: u64 = if enabled { 0 } else { (SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() / 100).unwrap_or(0) as u64) + 116_444_736_000_000_000 };
        data.extend_from_slice(&ft.to_le_bytes());
        return reg::set_binary(reg::root(scope), &format!(r"{APPROVED}\{kind}"), name, &data);
    }
    #[cfg(not(windows))]
    {
        let _ = (id, enabled);
        Err("Hanya tersedia di Windows".into())
    }
}

/* =========================================================
   Aplikasi yang sedang paling berat
   ========================================================= */

const CRITICAL: &[&str] = &[
    "system", "idle", "registry", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "svchost.exe",
    "fontdrvhost.exe", "dwm.exe", "memory compression", "secure system", "lsaiso.exe", "explorer.exe", "sihost.exe", "ctfmon.exe",
    "audiodg.exe", "spoolsv.exe", "msmpeng.exe", "searchindexer.exe", "taskhostw.exe", "runtimebroker.exe", "startmenuexperiencehost.exe",
    "shellexperiencehost.exe", "searchhost.exe", "textinputhost.exe", "conhost.exe",
];

/// Proses milik Slide Bar sendiri: proses utama + mesin tampilannya (WebView2).
/// Aplikasi yang DIBUKA lewat Slide Bar (mis. SketchUp dari Dock) juga tercatat sebagai
/// "anak" di Windows, tetapi itu bukan bagian Slide Bar — jadi tidak ikut dihitung.
pub fn own_tree(sys: &sysinfo::System) -> HashSet<sysinfo::Pid> {
    let me = sysinfo::Pid::from_u32(std::process::id());
    let mut set = HashSet::from([me]);
    let is_view = |p: &sysinfo::Process| {
        let n = p.name().to_string_lossy().to_lowercase();
        n.starts_with("msedgewebview2") || n.starts_with("webkitwebprocess") || n.starts_with("webkitnetworkprocess")
    };
    loop {
        let before = set.len();
        for (pid, p) in sys.processes() {
            if is_view(p) && p.parent().map(|par| set.contains(&par)).unwrap_or(false) {
                set.insert(*pid);
            }
        }
        if set.len() == before {
            return set;
        }
    }
}

#[tauri::command(async)]
pub fn care_apps(state: State<AppState>) -> Value {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
    let mut sys = state.sys.lock().unwrap();
    sys.refresh_memory();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_memory().with_cpu().with_exe(UpdateKind::OnlyIfNotSet));
    let cpus = sys.cpus().len().max(1) as f32;
    let mine = own_tree(&sys);
    let win_dir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase();
    struct G {
        name: String,
        exe: String,
        mem: u64,
        cpu: f32,
        pids: Vec<u32>,
        system: bool,
        own: bool,
    }
    let mut groups: HashMap<String, G> = HashMap::new();
    for (pid, p) in sys.processes() {
        let name = p.name().to_string_lossy().to_string();
        let low = name.to_lowercase();
        let exe = p.exe().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
        #[cfg(windows)]
        let mem = crate::mem::private_memory(pid.as_u32()).unwrap_or_else(|| p.memory());
        #[cfg(not(windows))]
        let mem = p.memory();
        let own = mine.contains(pid);
        let key = if own { "slide-bar".to_string() } else { low.clone() };
        let system = CRITICAL.contains(&low.as_str()) || exe.is_empty() || exe.to_lowercase().starts_with(&win_dir);
        let g = groups.entry(key).or_insert_with(|| G { name: if own { "Slide Bar".into() } else { pretty_name(&name) }, exe: exe.clone(), mem: 0, cpu: 0.0, pids: vec![], system, own });
        g.mem += mem;
        g.cpu += p.cpu_usage() / cpus;
        g.pids.push(pid.as_u32());
        if g.exe.is_empty() {
            g.exe = exe;
        }
        g.system &= system;
    }
    let mut list: Vec<G> = groups.into_values().collect();
    list.sort_by(|a, b| b.mem.cmp(&a.mem));
    let apps: Vec<Value> = list
        .iter()
        .take(25)
        .map(|g| json!({ "name": g.name, "exe": g.exe, "mem": g.mem, "cpu": g.cpu, "count": g.pids.len(), "pids": g.pids, "system": g.system, "own": g.own }))
        .collect();
    json!({ "total": sys.total_memory(), "used": sys.used_memory(), "apps": apps })
}

/// Tutup aplikasi. Tanpa `force`: seperti menekan ✕ (aplikasi masih bisa bertanya "simpan?").
/// Dengan `force`: hentikan prosesnya (perubahan yang belum disimpan bisa hilang).
#[tauri::command(async)]
pub fn care_close(state: State<AppState>, pids: Vec<u32>, force: bool) -> Result<Value, String> {
    let sys = state.sys.lock().unwrap();
    let mine = own_tree(&sys);
    let win_dir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase();
    let mut targets = Vec::new();
    for pid in pids {
        let sp = sysinfo::Pid::from_u32(pid);
        let Some(p) = sys.process(sp) else { continue };
        let low = p.name().to_string_lossy().to_lowercase();
        let exe = p.exe().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if mine.contains(&sp) || CRITICAL.contains(&low.as_str()) || exe.is_empty() || exe.starts_with(&win_dir) {
            return Err("Proses Windows / Slide Bar tidak boleh ditutup dari sini".into());
        }
        targets.push(sp);
    }
    if force {
        let n = targets.iter().filter(|pid| sys.process(**pid).map(|p| p.kill()).unwrap_or(false)).count();
        return Ok(json!({ "killed": n }));
    }
    #[cfg(windows)]
    {
        let set: HashSet<u32> = targets.iter().map(|p| p.as_u32()).collect();
        let n = crate::dockwin::close_windows_of(&set);
        return Ok(json!({ "closed": n }));
    }
    #[cfg(not(windows))]
    Ok(json!({ "closed": 0 }))
}

#[cfg(test)]
mod tests {
    /// Aplikasi yang dibuka oleh Slide Bar tidak boleh terhitung sebagai Slide Bar.
    #[test]
    fn launched_apps_not_counted() {
        let mut child = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let mut sys = sysinfo::System::new();
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        let set = super::own_tree(&sys);
        let _ = child.kill();
        assert!(set.contains(&sysinfo::Pid::from_u32(std::process::id())));
        assert!(!set.contains(&sysinfo::Pid::from_u32(child.id())), "anak yang bukan WebView2 ikut terhitung");
    }
}
