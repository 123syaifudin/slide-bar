//! Perawatan PC: disk, pembersihan cache & file besar/kembar, aplikasi startup, dan
//! pemantau aplikasi yang memakan RAM. Pembersihan hanya menyentuh folder cache yang
//! dikenali; file pribadi selalu dipindah ke Recycle Bin (bukan dihapus permanen).

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sysinfo::{Pid, System};
use tauri::{AppHandle, Emitter, State};

use crate::AppState;

// ----------------------------------------------------------------------------
// Pembantu
// ----------------------------------------------------------------------------

/// Jalankan skrip PowerShell tanpa jendela. Hanya ada di Windows.
pub fn ps(script: &str) -> Result<String, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
            .creation_flags(0x0800_0000)
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = script;
        Err("Hanya tersedia di Windows".into())
    }
}

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from).filter(|p| p.exists())
}

#[allow(dead_code)]
fn modified_ms(p: &Path) -> u64 {
    fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Ukuran & jumlah file dalam folder (rekursif, tanpa mengikuti tautan).
fn dir_stats(p: &Path, deadline: Instant) -> (u64, u64) {
    let (mut size, mut count) = (0u64, 0u64);
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        if Instant::now() > deadline {
            break;
        }
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(e.path());
            } else if let Ok(m) = e.metadata() {
                size += m.len();
                count += 1;
            }
        }
    }
    (size, count)
}

/// Daftar folder cache yang aman dibersihkan: (nama, path).
fn cache_dirs() -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = Vec::new();
    let local = env_path("LOCALAPPDATA");
    if let Some(t) = std::env::var_os("TEMP").map(PathBuf::from).filter(|p| p.exists()) {
        v.push(("File sementara Windows (Temp)".into(), t));
    }
    if let Some(w) = env_path("WINDIR") {
        let t = w.join("Temp");
        if t.exists() {
            v.push(("Temp sistem Windows".into(), t));
        }
    }
    if let Some(l) = &local {
        let c = [
            ("Cache grafis DirectX", l.join("D3DSCache")),
            ("Laporan crash aplikasi", l.join("CrashDumps")),
            ("Cache thumbnail Windows", l.join("Microsoft").join("Windows").join("Explorer")),
        ];
        for (n, p) in c {
            if p.exists() {
                v.push((n.into(), p));
            }
        }
        for (browser, rel) in [("Chrome", "Google/Chrome/User Data"), ("Edge", "Microsoft/Edge/User Data"), ("Brave", "BraveSoftware/Brave-Browser/User Data")] {
            let base = l.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            let Ok(rd) = fs::read_dir(&base) else { continue };
            for prof in rd.flatten() {
                let name = prof.file_name().to_string_lossy().into_owned();
                if name != "Default" && !name.starts_with("Profile ") {
                    continue;
                }
                for sub in ["Cache", "Code Cache", "GPUCache"] {
                    let p = prof.path().join(sub);
                    if p.exists() {
                        v.push((format!("Cache {browser} ({name}) – {sub}"), p));
                    }
                }
            }
        }
    }
    v
}

fn is_cache_dir(p: &str) -> bool {
    let want = Path::new(p);
    cache_dirs().iter().any(|(_, d)| d == want)
}

fn clear_dir(p: &Path) -> (u64, u64) {
    let (mut freed, mut skipped) = (0u64, 0u64);
    let Ok(rd) = fs::read_dir(p) else { return (0, 0) };
    for e in rd.flatten() {
        let path = e.path();
        let Ok(ft) = e.file_type() else { continue };
        let size = if ft.is_dir() { dir_stats(&path, Instant::now() + Duration::from_secs(20)).0 } else { e.metadata().map(|m| m.len()).unwrap_or(0) };
        let ok = if ft.is_dir() && !ft.is_symlink() { fs::remove_dir_all(&path).is_ok() } else { fs::remove_file(&path).is_ok() };
        if ok {
            freed += size;
        } else {
            skipped += 1; // sedang dipakai aplikasi lain
        }
    }
    (freed, skipped)
}

// ----------------------------------------------------------------------------
// Disk & pemindaian
// ----------------------------------------------------------------------------

#[tauri::command(async)]
pub fn care_disks() -> Vec<Value> {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    disks
        .list()
        .iter()
        .filter(|d| d.total_space() > 0)
        .map(|d| {
            let mount = d.mount_point().to_string_lossy().into_owned();
            let label = d.name().to_string_lossy().into_owned();
            json!({ "mount": mount, "name": if label.is_empty() { mount.clone() } else { label }, "total": d.total_space(), "free": d.available_space(), "removable": d.is_removable() })
        })
        .collect()
}

fn walk_files(roots: &[PathBuf], max_depth: usize, deadline: Instant, mut f: impl FnMut(&Path, u64, u64)) {
    let mut stack: Vec<(PathBuf, usize)> = roots.iter().map(|r| (r.clone(), 0)).collect();
    while let Some((d, depth)) = stack.pop() {
        if Instant::now() > deadline {
            return;
        }
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let path = e.path();
            if ft.is_dir() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if depth < max_depth && !matches!(name.as_str(), "appdata" | "node_modules" | ".git" | "$recycle.bin" | "windows" | "program files") {
                    stack.push((path, depth + 1));
                }
            } else if let Ok(m) = e.metadata() {
                f(&path, m.len(), m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0));
            }
        }
    }
}

fn hash_file(p: &Path, partial: bool) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = fs::File::open(p).ok()?;
    let mut h = Sha256::new();
    let len = f.metadata().ok()?.len();
    let mut buf = vec![0u8; 256 * 1024];
    if partial {
        let n = f.read(&mut buf).ok()?;
        h.update(&buf[..n]);
        if len > 512 * 1024 {
            f.seek(SeekFrom::Start(len - 128 * 1024)).ok()?;
            let n = f.read(&mut buf[..128 * 1024]).ok()?;
            h.update(&buf[..n]);
        }
    } else {
        loop {
            let n = f.read(&mut buf).ok()?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[tauri::command(async)]
pub fn care_scan(app: AppHandle) -> Result<Value, String> {
    let stage = |s: &str| {
        let _ = app.emit("care-progress", json!({ "stage": s }));
    };
    let deadline = Instant::now() + Duration::from_secs(90);
    stage("Memeriksa cache & file sementara…");
    let caches: Vec<Value> = cache_dirs()
        .into_iter()
        .map(|(name, path)| {
            let (size, count) = dir_stats(&path, Instant::now() + Duration::from_secs(15));
            json!({ "name": name, "path": path.to_string_lossy(), "size": size, "count": count })
        })
        .filter(|c| c["size"].as_u64().unwrap_or(0) > 0)
        .collect();

    stage("Memeriksa Recycle Bin…");
    let recycle = ps("$s=(New-Object -ComObject Shell.Application).NameSpace(10).Items();$n=0;$z=0;foreach($i in $s){$n++;$z+=[int64]$i.Size};\"$n|$z\"")
        .ok()
        .and_then(|o| o.trim().split_once('|').map(|(a, b)| (a.parse::<u64>().unwrap_or(0), b.parse::<u64>().unwrap_or(0))))
        .unwrap_or((0, 0));

    let home = env_path("USERPROFILE").or_else(|| env_path("HOME"));
    let dl = home.as_ref().map(|h| h.join("Downloads")).filter(|p| p.exists());
    stage("Memeriksa folder Download…");
    let mut dl_total = 0u64;
    let mut dl_files: Vec<(PathBuf, u64, u64)> = Vec::new();
    if let Some(d) = &dl {
        walk_files(&[d.clone()], 3, deadline, |p, s, m| {
            dl_total += s;
            if s > 50 * 1024 * 1024 && now_ms().saturating_sub(m) > 90 * 86_400_000 {
                dl_files.push((p.to_path_buf(), s, m));
            }
        });
    }
    dl_files.sort_by(|a, b| b.1.cmp(&a.1));
    dl_files.truncate(12);

    stage("Mencari file besar…");
    let user_dirs: Vec<PathBuf> = home.iter().flat_map(|h| ["Documents", "Desktop", "Videos", "Pictures", "Music"].map(|d| h.join(d))).filter(|p| p.exists()).collect();
    let mut big: Vec<(PathBuf, u64, u64)> = Vec::new();
    walk_files(&user_dirs, 6, deadline, |p, s, m| {
        if s > 500 * 1024 * 1024 {
            big.push((p.to_path_buf(), s, m));
        }
    });
    big.sort_by(|a, b| b.1.cmp(&a.1));
    big.truncate(12);

    stage("Mencari file kembar…");
    let mut roots = user_dirs.clone();
    if let Some(d) = &dl {
        roots.push(d.clone());
    }
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut seen = 0usize;
    walk_files(&roots, 6, deadline, |p, s, _| {
        if s >= 1024 * 1024 && seen < 40_000 {
            seen += 1;
            by_size.entry(s).or_default().push(p.to_path_buf());
        }
    });
    let mut groups: Vec<(u64, Vec<String>)> = Vec::new();
    for (size, files) in by_size.into_iter().filter(|(_, f)| f.len() > 1) {
        if Instant::now() > deadline + Duration::from_secs(40) {
            break;
        }
        let mut by_part: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for f in files {
            if let Some(h) = hash_file(&f, true) {
                by_part.entry(h).or_default().push(f);
            }
        }
        for (_, cand) in by_part.into_iter().filter(|(_, f)| f.len() > 1) {
            let mut by_full: HashMap<String, Vec<String>> = HashMap::new();
            for f in cand {
                if let Some(h) = hash_file(&f, false) {
                    by_full.entry(h).or_default().push(f.to_string_lossy().into_owned());
                }
            }
            for (_, same) in by_full.into_iter().filter(|(_, f)| f.len() > 1) {
                groups.push((size, same));
            }
        }
    }
    groups.sort_by(|a, b| (b.0 * (b.1.len() as u64 - 1)).cmp(&(a.0 * (a.1.len() as u64 - 1))));
    let wasted: u64 = groups.iter().map(|(s, f)| s * (f.len() as u64 - 1)).sum();
    groups.truncate(30);
    let item = |(p, s, m): &(PathBuf, u64, u64)| json!({ "path": p.to_string_lossy(), "size": s, "modified": m });
    Ok(json!({
        "caches": caches,
        "recycle": { "count": recycle.0, "size": recycle.1 },
        "downloads": { "total": dl_total, "files": dl_files.iter().map(item).collect::<Vec<_>>() },
        "big": big.iter().map(item).collect::<Vec<_>>(),
        "dupes": { "wasted": wasted, "groups": groups.iter().map(|(s, f)| json!({ "size": s, "files": f })).collect::<Vec<_>>() },
    }))
}

#[tauri::command(async)]
pub fn care_clean_dirs(paths: Vec<String>) -> Result<Value, String> {
    let (mut freed, mut skipped) = (0u64, 0u64);
    for p in paths {
        if p == "RECYCLE" || p == "recycle" {
            let _ = ps("Clear-RecycleBin -Force -ErrorAction SilentlyContinue");
            continue;
        }
        if !is_cache_dir(&p) {
            return Err("Folder itu bukan cache yang dikenali — dibatalkan".into());
        }
        let (f, s) = clear_dir(Path::new(&p));
        freed += f;
        skipped += s;
    }
    Ok(json!({ "freed": freed, "skipped": skipped }))
}

/// Pindahkan file ke Recycle Bin (bisa dikembalikan).
#[tauri::command(async)]
pub fn care_recycle(paths: Vec<String>) -> Result<Value, String> {
    let size: u64 = paths.iter().map(|p| fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum();
    let existing: Vec<&String> = paths.iter().filter(|p| Path::new(p).is_file()).collect();
    if existing.is_empty() {
        return Ok(json!({ "moved": 0, "size": 0 }));
    }
    recycle_files(&existing.iter().map(|s| s.as_str()).collect::<Vec<_>>())?;
    Ok(json!({ "moved": existing.len(), "size": size }))
}

/// Kirim file ke Recycle Bin lewat PowerShell (VisualBasic FileSystem). Dipakai juga oleh Dock.
pub fn recycle_files(paths: &[&str]) -> Result<(), String> {
    let list = paths.iter().map(|p| format!("'{}'", p.replace('\'', "''"))).collect::<Vec<_>>().join(",");
    let script = format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic;foreach($p in @({list})){{if(Test-Path -LiteralPath $p -PathType Container){{[Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($p,'OnlyErrorDialogs','SendToRecycleBin')}}else{{[Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p,'OnlyErrorDialogs','SendToRecycleBin')}}}}"
    );
    ps(&script).map(|_| ())
}

// ----------------------------------------------------------------------------
// Startup
// ----------------------------------------------------------------------------

/// Baris keluaran `reg query` → (nama, jenis, nilai).
#[allow(dead_code)]
pub fn parse_reg(out: &str) -> Vec<(String, String, String)> {
    out.lines()
        .filter_map(|l| {
            let l = l.trim_end();
            if !l.starts_with("    ") {
                return None;
            }
            let t = l.trim_start();
            for kind in ["REG_EXPAND_SZ", "REG_SZ", "REG_BINARY", "REG_DWORD"] {
                let pat = format!("    {kind}    ");
                if let Some(i) = t.find(&pat) {
                    return Some((t[..i].trim().to_string(), kind.to_string(), t[i + pat.len()..].trim().to_string()));
                }
                if let Some(name) = t.strip_suffix(&format!("    {kind}")) {
                    return Some((name.trim().to_string(), kind.to_string(), String::new()));
                }
            }
            None
        })
        .collect()
}

fn reg_query(key: &str) -> Vec<(String, String, String)> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Ok(o) = std::process::Command::new("reg").args(["query", key]).creation_flags(0x0800_0000).output() {
            return parse_reg(&String::from_utf8_lossy(&o.stdout));
        }
    }
    let _ = key;
    Vec::new()
}

/// Nilai StartupApproved: byte pertama genap (02/06) = aktif, ganjil (03/07) = nonaktif.
fn approved(hive: &str, folder: bool, name: &str) -> bool {
    let sub = if folder { "StartupFolder" } else { "Run" };
    let key = format!("{hive}\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\{sub}");
    reg_query(&key).into_iter().find(|(n, ..)| n.eq_ignore_ascii_case(name)).map(|(_, _, v)| v.len() >= 2 && u8::from_str_radix(&v[..2], 16).map(|b| b % 2 == 0).unwrap_or(true)).unwrap_or(true)
}

fn exe_of(cmd: &str) -> String {
    let c = cmd.trim();
    if let Some(rest) = c.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("").to_string();
    }
    match c.to_lowercase().find(".exe") {
        Some(i) => c[..i + 4].to_string(),
        None => c.split_whitespace().next().unwrap_or("").to_string(),
    }
}

#[tauri::command(async)]
pub fn care_startup() -> Vec<Value> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing().with_memory().with_exe(sysinfo::UpdateKind::OnlyIfNotSet));
    let mem_of = |exe: &str| -> u64 {
        let want = exe.to_lowercase();
        sys.processes().values().filter(|p| p.exe().map(|e| e.to_string_lossy().to_lowercase() == want).unwrap_or(false)).map(|p| p.memory()).sum()
    };
    let mut out = Vec::new();
    for (hive, admin) in [("HKCU", false), ("HKLM", true)] {
        for (name, _, val) in reg_query(&format!("{hive}\\Software\\Microsoft\\Windows\\CurrentVersion\\Run")) {
            let exe = exe_of(&val);
            out.push(json!({ "id": format!("{hive}|Run|{name}"), "name": name, "path": exe, "enabled": approved(hive, false, &name), "admin": admin, "running": mem_of(&exe) }));
        }
    }
    let mut folders: Vec<(&str, bool, Option<PathBuf>)> = vec![("HKCU", false, env_path("APPDATA").map(|a| a.join("Microsoft/Windows/Start Menu/Programs/Startup")))];
    folders.push(("HKLM", true, env_path("PROGRAMDATA").map(|a| a.join("Microsoft/Windows/Start Menu/Programs/StartUp"))));
    for (hive, admin, dir) in folders {
        let Some(dir) = dir else { continue };
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let file = e.file_name().to_string_lossy().into_owned();
            if file.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let name = Path::new(&file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(file.clone());
            out.push(json!({ "id": format!("{hive}|StartupFolder|{file}"), "name": name, "path": e.path().to_string_lossy(), "enabled": approved(hive, true, &file), "admin": admin, "running": 0 }));
        }
    }
    out.sort_by(|a, b| b["running"].as_u64().cmp(&a["running"].as_u64()));
    out
}

#[tauri::command(async)]
pub fn care_startup_set(id: String, enabled: bool) -> Result<(), String> {
    let parts: Vec<&str> = id.splitn(3, '|').collect();
    let [hive, kind, name] = parts[..] else { return Err("ID startup tidak valid".into()) };
    if !matches!(hive, "HKCU" | "HKLM") || !matches!(kind, "Run" | "StartupFolder") || name.is_empty() || name.contains('"') {
        return Err("ID startup tidak valid".into());
    }
    let key = format!("{hive}\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\{kind}");
    let data = if enabled { "020000000000000000000000" } else { "030000000000000000000000" };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("reg").args(["add", &key, "/v", name, "/t", "REG_BINARY", "/d", data, "/f"]).creation_flags(0x0800_0000).output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(if hive == "HKLM" { "Perlu hak administrator untuk mengubah aplikasi startup seluruh pengguna".into() } else { "Gagal mengubah pengaturan startup".into() });
        }
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        let _ = (key, data);
        Err("Hanya tersedia di Windows".into())
    }
}

// ----------------------------------------------------------------------------
// Aplikasi berjalan
// ----------------------------------------------------------------------------

/// Proses DeckCraft sendiri + mesin tampilan WebView2-nya (bukan aplikasi yang dibukanya).
pub fn own_tree(sys: &System) -> HashSet<Pid> {
    let me = Pid::from_u32(std::process::id());
    let mut set = HashSet::new();
    set.insert(me);
    loop {
        let before = set.len();
        for (pid, p) in sys.processes() {
            let is_view = p.name().to_string_lossy().to_lowercase().contains("webview2");
            if is_view && p.parent().map(|pp| set.contains(&pp)).unwrap_or(false) {
                set.insert(*pid);
            }
        }
        if set.len() == before {
            break;
        }
    }
    set
}

#[tauri::command(async)]
pub fn care_apps(state: State<AppState>) -> Value {
    let mut sys = state.sys.lock().unwrap_or_else(|e| e.into_inner());
    sys.refresh_memory();
    sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing().with_memory().with_cpu().with_exe(sysinfo::UpdateKind::OnlyIfNotSet));
    let own = own_tree(&sys);
    let cpus = sys.cpus().len().max(1) as f32;
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase();
    struct Acc {
        name: String,
        exe: String,
        mem: u64,
        cpu: f32,
        pids: Vec<u32>,
        system: bool,
        own: bool,
    }
    let mut map: HashMap<String, Acc> = HashMap::new();
    for (pid, p) in sys.processes() {
        let exe = p.exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let pname = p.name().to_string_lossy().into_owned();
        let key = if exe.is_empty() { pname.to_lowercase() } else { exe.to_lowercase() };
        let is_own = own.contains(pid);
        let system = exe.is_empty() || exe.to_lowercase().starts_with(&win);
        let a = map.entry(if is_own { "__own".into() } else { key }).or_insert_with(|| Acc {
            name: if is_own { "DeckCraft".into() } else { Path::new(&exe).file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|_| !exe.is_empty()).unwrap_or_else(|| pname.trim_end_matches(".exe").to_string()) },
            exe: exe.clone(),
            mem: 0,
            cpu: 0.0,
            pids: Vec::new(),
            system,
            own: is_own,
        });
        a.mem += p.memory();
        a.cpu += p.cpu_usage() / cpus;
        a.pids.push(pid.as_u32());
    }
    let mut apps: Vec<&Acc> = map.values().filter(|a| a.mem > 8 * 1024 * 1024).collect();
    apps.sort_by(|a, b| b.mem.cmp(&a.mem));
    apps.truncate(40);
    json!({
        "total": sys.total_memory(), "used": sys.used_memory(),
        "apps": apps.iter().map(|a| json!({ "name": a.name, "exe": a.exe, "mem": a.mem, "cpu": (a.cpu * 10.0).round() / 10.0, "count": a.pids.len(), "pids": a.pids, "system": a.system, "own": a.own })).collect::<Vec<_>>(),
    })
}

#[tauri::command(async)]
pub fn care_close(state: State<AppState>, pids: Vec<u32>, force: bool) -> Result<Value, String> {
    let mut sys = state.sys.lock().unwrap_or_else(|e| e.into_inner());
    sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet));
    let own = own_tree(&sys);
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase();
    let mut closed = 0;
    for pid in pids {
        let p = Pid::from_u32(pid);
        if own.contains(&p) {
            continue;
        }
        let Some(proc_) = sys.process(p) else { continue };
        let exe = proc_.exe().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if exe.is_empty() || exe.starts_with(&win) {
            continue; // proses sistem tidak pernah ditutup dari sini
        }
        if force {
            if proc_.kill() {
                closed += 1;
            }
        } else if graceful_close(pid) {
            closed += 1;
        }
    }
    Ok(json!({ "closed": closed }))
}

fn graceful_close(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        return std::process::Command::new("taskkill").args(["/PID", &pid.to_string()]).creation_flags(0x0800_0000).output().map(|o| o.status.success()).unwrap_or(false);
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_run_key() {
        let out = "\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\n    Discord    REG_SZ    \"C:\\Users\\A\\AppData\\Local\\Discord\\Update.exe\" --processStart Discord.exe\n    OneDrive    REG_SZ    \"C:\\x\\OneDrive.exe\" /background\n\n";
        let v = parse_reg(out);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].0, "Discord");
        assert_eq!(exe_of(&v[0].2), "C:\\Users\\A\\AppData\\Local\\Discord\\Update.exe");
    }

    #[test]
    fn parse_approved_binary() {
        let out = "    Discord    REG_BINARY    0300000000000000000000000\n    Steam    REG_BINARY    020000000000000000000000\n";
        let v = parse_reg(out);
        assert_eq!(v[0].2.len() >= 2 && u8::from_str_radix(&v[0].2[..2], 16).unwrap() % 2 == 1, true);
        assert_eq!(u8::from_str_radix(&v[1].2[..2], 16).unwrap() % 2, 0);
    }

    #[test]
    fn exe_without_quotes() {
        assert_eq!(exe_of("C:\\Program Files\\App\\app.exe /min"), "C:\\Program Files\\App\\app.exe");
    }
}
