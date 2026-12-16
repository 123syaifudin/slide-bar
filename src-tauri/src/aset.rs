//! Aset: kumpulan file siap unduh (skrip .bat, skill, template, dll.) yang
//! dikelola langsung di GitHub.
//!
//! Cara mengelola (tanpa skrip apa pun):
//!   repo/aset/<Kategori>/<file>          → satu aset
//!   repo/aset/<Kategori>/<folder>/...    → satu aset berupa folder
//!   repo/aset/<Kategori>/_info.json      → opsional: ikon, deskripsi, urutan
//! Folder baru di dalam aset/ otomatis menjadi kategori baru.
//!
//! Daftar diambil dari Git tree API (satu permintaan, disimpan 10 menit).
//! Setiap file yang diunduh dicek sidik jarinya (git SHA-1) supaya sama persis
//! dengan yang ada di repo. File tidak pernah dijalankan otomatis.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use tauri::{AppHandle, Emitter, Manager};

const REPO: &str = "123syaifudin/slide-bar";
const ROOT: &str = "aset/";
const MAX_FILE: u64 = 200 << 20;

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: String,
    pub sha: String,
    pub size: u64,
}

#[derive(Default)]
pub struct Aset {
    cache: Mutex<Option<(Instant, Value, Vec<Entry>)>>,
}

/// Sidik jari ala git: SHA-1 dari "blob <panjang>\0<isi>".
pub fn git_sha(data: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", data.len()).as_bytes());
    h.update(data);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn enc_path(p: &str) -> String {
    p.split('/')
        .map(|seg| seg.bytes().map(|c| if c.is_ascii_alphanumeric() || b"-_.~".contains(&c) { (c as char).to_string() } else { format!("%{c:02X}") }).collect::<String>())
        .collect::<Vec<_>>()
        .join("/")
}

/* ---------------- Sumber: GitHub (atau folder lokal untuk uji) ---------------- */

fn local_root() -> Option<PathBuf> {
    std::env::var("SB_ASET_DIR").ok().map(PathBuf::from)
}

fn http_err(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(403, _) | ureq::Error::Status(429, _) => "Batas akses GitHub tercapai — coba lagi beberapa menit lagi".into(),
        ureq::Error::Status(404, _) => "Folder aset belum ada di GitHub".into(),
        ureq::Error::Status(c, _) => format!("GitHub menjawab {c}"),
        ureq::Error::Transport(_) => "Tidak ada koneksi internet".into(),
    }
}

fn walk(dir: &Path, base: &Path, out: &mut Vec<Entry>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, base, out);
        } else if let Ok(b) = fs::read(&p) {
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            out.push(Entry { path: rel, sha: git_sha(&b), size: b.len() as u64 });
        }
    }
}

/// Semua file di bawah aset/ (path relatif terhadap akar repo).
fn list_entries() -> Result<Vec<Entry>, String> {
    if let Some(root) = local_root() {
        let mut v = vec![];
        walk(&root.join("aset"), &root, &mut v);
        return Ok(v);
    }
    let url = format!("https://api.github.com/repos/{REPO}/git/trees/HEAD?recursive=1");
    let resp = crate::update::agent().get(&url).set("Accept", "application/vnd.github+json").call().map_err(http_err)?;
    let v: Value = resp.into_json().map_err(|_| "Jawaban GitHub tidak terbaca".to_string())?;
    Ok(v["tree"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["type"] == "blob")
        .filter_map(|t| {
            let path = t["path"].as_str()?;
            path.starts_with(ROOT).then(|| Entry { path: path.to_string(), sha: t["sha"].as_str().unwrap_or("").to_string(), size: t["size"].as_u64().unwrap_or(0) })
        })
        .collect())
}

fn read_limited(r: ureq::Response) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(r.into_reader(), MAX_FILE + 1), &mut buf).map_err(|_| "Unduhan terputus".to_string())?;
    Ok(buf)
}

/// Ambil isi file dan pastikan sidik jarinya sama dengan di repo.
fn fetch_verified(e: &Entry) -> Result<Vec<u8>, String> {
    if e.size > MAX_FILE {
        return Err("File terlalu besar (maks 200 MB)".into());
    }
    if let Some(root) = local_root() {
        let b = fs::read(root.join(&e.path)).map_err(|e| e.to_string())?;
        return if git_sha(&b) == e.sha { Ok(b) } else { Err("File berubah — muat ulang daftar aset".into()) };
    }
    let raw = format!("https://raw.githubusercontent.com/{REPO}/HEAD/{}", enc_path(&e.path));
    if let Ok(r) = crate::update::agent().get(&raw).call() {
        if let Ok(b) = read_limited(r) {
            if git_sha(&b) == e.sha {
                return Ok(b);
            }
        }
    }
    // Salinan raw kadang tertinggal beberapa menit setelah file diganti: ambil langsung per sidik jari.
    let api = format!("https://api.github.com/repos/{REPO}/git/blobs/{}", e.sha);
    let r = crate::update::agent().get(&api).set("Accept", "application/vnd.github.raw").call().map_err(http_err)?;
    let b = read_limited(r)?;
    if git_sha(&b) != e.sha {
        return Err("Isi file tidak cocok dengan repo — dibatalkan demi keamanan".into());
    }
    Ok(b)
}

/* ---------------- Menyusun daftar ---------------- */

const RISKY: &[&str] = &["bat", "cmd", "ps1", "vbs", "js", "reg", "exe", "msi", "scr", "com", "jar", "hta", "lnk", "wsf", "psm1"];

pub fn is_risky(name: &str) -> bool {
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    RISKY.contains(&ext.as_str())
}

fn hidden(seg: &str) -> bool {
    seg.starts_with('_') || seg.starts_with('.')
}

fn pretty(name: &str) -> String {
    let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| name.into());
    stem.replace(['_', '-'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Susun kategori & aset dari daftar file. `info` = isi _info.json per kategori.
pub fn build(entries: &[Entry], info: &HashMap<String, Value>) -> Value {
    // kategori → (nama aset → daftar file)
    let mut cats: BTreeMap<String, BTreeMap<String, Vec<&Entry>>> = BTreeMap::new();
    for e in entries {
        let rest = &e.path[ROOT.len()..];
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() < 2 || parts.iter().any(|p| hidden(p)) {
            continue; // file langsung di aset/, atau tersembunyi (_info.json, .gitkeep)
        }
        cats.entry(parts[0].to_string()).or_default().entry(parts[1].to_string()).or_default().push(e);
    }
    let mut out = vec![];
    for (cat, items) in cats {
        let inf = info.get(&cat).cloned().unwrap_or(json!({}));
        let descs = &inf["file"];
        let mut list = vec![];
        for (name, files) in items {
            let folder = files.len() > 1 || files[0].path.matches('/').count() > 2;
            let size: u64 = files.iter().map(|f| f.size).sum();
            let ext = if folder { "folder".to_string() } else { Path::new(&name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default() };
            list.push(json!({
                "id": format!("{ROOT}{cat}/{name}"),
                "name": name,
                "title": inf["judul"][&name].as_str().map(String::from).unwrap_or_else(|| pretty(&name)),
                "desc": descs[&name].as_str().unwrap_or(""),
                "kind": if folder { "folder" } else { "file" },
                "ext": ext,
                "size": size,
                "count": files.len(),
                "risky": files.iter().any(|f| is_risky(&f.path)),
            }));
        }
        out.push(json!({
            "id": cat,
            "name": inf["nama"].as_str().unwrap_or(&cat),
            "icon": inf["ikon"].as_str().unwrap_or(""),
            "desc": inf["deskripsi"].as_str().unwrap_or(""),
            "order": inf["urutan"].as_i64().unwrap_or(100),
            "items": list,
        }));
    }
    out.sort_by(|a, b| a["order"].as_i64().cmp(&b["order"].as_i64()).then(a["name"].as_str().unwrap_or("").to_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_lowercase())));
    json!({ "categories": out })
}

fn load(st: &Aset, force: bool) -> Result<(Value, Vec<Entry>), String> {
    if !force {
        if let Some((t, v, e)) = st.cache.lock().unwrap().as_ref() {
            if t.elapsed() < Duration::from_secs(600) {
                return Ok((v.clone(), e.clone()));
            }
        }
    }
    let entries = list_entries()?;
    let mut info = HashMap::new();
    for e in entries.iter().filter(|e| e.path.ends_with("/_info.json") && e.path[ROOT.len()..].matches('/').count() == 1) {
        let cat = e.path[ROOT.len()..].split('/').next().unwrap_or("").to_string();
        if let Ok(b) = fetch_verified(e) {
            if let Ok(v) = serde_json::from_slice::<Value>(&b) {
                info.insert(cat, v);
            }
        }
    }
    let mut v = build(&entries, &info);
    // Ikon kategori dari folder aset/_ikon/<Nama Kategori>.svg|png (opsional)
    let mut icons: HashMap<String, String> = HashMap::new();
    for e in entries.iter().filter(|e| e.path.starts_with(&format!("{ROOT}_ikon/")) && e.path.matches('/').count() == 2 && e.size <= 150 * 1024) {
        let name = e.path.rsplit('/').next().unwrap_or("");
        let p = Path::new(name);
        let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mime = match ext.as_str() {
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            _ => continue,
        };
        let stem = p.file_stem().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        if let Ok(b) = fetch_verified(e) {
            use base64::Engine;
            icons.insert(stem, format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&b)));
        }
    }
    for c in v["categories"].as_array_mut().into_iter().flatten() {
        let key = c["id"].as_str().unwrap_or("").to_lowercase();
        if let Some(img) = icons.get(&key) {
            c["img"] = json!(img);
        }
    }
    *st.cache.lock().unwrap() = Some((Instant::now(), v.clone(), entries.clone()));
    Ok((v, entries))
}

fn files_of<'a>(entries: &'a [Entry], id: &str) -> Vec<&'a Entry> {
    entries.iter().filter(|e| e.path == id || e.path.starts_with(&format!("{id}/"))).filter(|e| !e.path[ROOT.len()..].split('/').any(hidden)).collect()
}

/* ---------------- Tujuan unduhan ---------------- */

fn dest_root(app: &AppHandle) -> PathBuf {
    app.path().download_dir().unwrap_or_else(|_| std::env::temp_dir()).join("Slide Bar").join("Aset")
}

fn safe_seg(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let t = t.trim().trim_end_matches('.').to_string();
    if t.is_empty() || t == ".." || t == "." {
        "_".into()
    } else {
        t
    }
}

/// path repo "aset/Kat/nama[/...]" → path lokal di Downloads\Slide Bar\Aset\Kat\nama[\...]
fn local_path(root: &Path, repo_path: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for seg in repo_path[ROOT.len()..].split('/') {
        p.push(safe_seg(seg));
    }
    p
}

/// Status tiap aset: "none" (belum), "ok" (sudah & sama), "update" (versi di repo berubah).
fn status(root: &Path, entries: &[Entry], id: &str) -> &'static str {
    let files = files_of(entries, id);
    let mut any = false;
    let mut all_same = true;
    for f in files {
        let lp = local_path(root, &f.path);
        match fs::read(&lp) {
            Ok(b) => {
                any = true;
                if git_sha(&b) != f.sha {
                    all_same = false;
                }
            }
            Err(_) => all_same = false,
        }
    }
    if !any {
        "none"
    } else if all_same {
        "ok"
    } else {
        "update"
    }
}

/* ---------------- Perintah ---------------- */

#[tauri::command(async)]
pub fn aset_list(app: AppHandle, force: Option<bool>) -> Result<Value, String> {
    let st = app.state::<Arc<Aset>>();
    let (mut v, entries) = load(&st, force.unwrap_or(false))?;
    let root = dest_root(&app);
    for c in v["categories"].as_array_mut().into_iter().flatten() {
        for it in c["items"].as_array_mut().into_iter().flatten() {
            let id = it["id"].as_str().unwrap_or("").to_string();
            it["status"] = json!(status(&root, &entries, &id));
            it["local"] = json!(local_path(&root, &id).to_string_lossy());
        }
    }
    v["folder"] = json!(root.to_string_lossy());
    Ok(v)
}

/// Unduh satu aset (file atau folder). Mengembalikan path lokalnya.
#[tauri::command(async)]
pub fn aset_download(app: AppHandle, id: String) -> Result<Value, String> {
    let st = app.state::<Arc<Aset>>();
    let (_, entries) = load(&st, false)?;
    let files = files_of(&entries, &id);
    if files.is_empty() || !id.starts_with(ROOT) || id.contains("..") {
        return Err("Aset tidak ditemukan — muat ulang daftar".into());
    }
    let root = dest_root(&app);
    let total: u64 = files.iter().map(|f| f.size).sum();
    let mut done = 0u64;
    let tmp = root.join(format!(".unduh-{}", crate::phone::rand_token(4)));
    let _ = fs::create_dir_all(&tmp);
    let res = (|| -> Result<(), String> {
        let mut staged = vec![];
        for f in &files {
            let _ = app.emit("aset-progress", json!({ "id": id, "done": done, "total": total, "file": f.path.rsplit('/').next() }));
            let b = fetch_verified(f)?;
            done += f.size;
            let t = tmp.join(format!("{}", staged.len()));
            fs::write(&t, &b).map_err(|e| format!("Gagal menyimpan: {e}"))?;
            staged.push((t, local_path(&root, &f.path)));
        }
        // semua lolos verifikasi → baru dipindah ke tempatnya
        for (t, dst) in staged {
            if let Some(p) = dst.parent() {
                fs::create_dir_all(p).map_err(|e| format!("Gagal membuat folder: {e}"))?;
            }
            let _ = fs::remove_file(&dst);
            fs::rename(&t, &dst).or_else(|_| fs::copy(&t, &dst).map(|_| ())).map_err(|e| format!("Gagal menyimpan: {e}"))?;
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    let _ = app.emit("aset-progress", json!({ "id": id, "done": total, "total": total, "end": true, "ok": res.is_ok() }));
    res?;
    let local = local_path(&root, &id);
    Ok(json!({ "path": local.to_string_lossy(), "risky": files.iter().any(|f| is_risky(&f.path)), "folder": local.parent().map(|p| p.to_string_lossy().to_string()) }))
}

/// Pratinjau isi teks (skrip, catatan) sebelum diunduh — maks 64 KB.
#[tauri::command(async)]
pub fn aset_preview(app: AppHandle, id: String) -> Result<String, String> {
    let st = app.state::<Arc<Aset>>();
    let (_, entries) = load(&st, false)?;
    let f = entries.iter().find(|e| e.path == id).ok_or("Pratinjau hanya untuk satu file")?;
    if f.size > 64 * 1024 {
        return Err("File terlalu besar untuk dipratinjau".into());
    }
    let b = fetch_verified(f)?;
    if b.iter().take(4096).any(|&c| c == 0) {
        return Err("Bukan file teks".into());
    }
    Ok(String::from_utf8_lossy(&b).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    // uji yang memakai SB_ASET_DIR tidak boleh berjalan bersamaan
    static ENV: Mutex<()> = Mutex::new(());

    #[test]
    fn sha_and_build() {
        assert_eq!(git_sha(b"hello\n"), "ce013625030ba8dba906f756967f9e9ca394464a");
        assert_eq!(enc_path("aset/Skrip Windows/Bersih #1.bat"), "aset/Skrip%20Windows/Bersih%20%231.bat");
        let e = |p: &str| Entry { path: p.into(), sha: "x".into(), size: 10 };
        let entries = vec![
            e("aset/Skrip Windows/bersihkan_temp.bat"),
            e("aset/Skrip Windows/_info.json"),
            e("aset/Skill Claude/rab-helper/SKILL.md"),
            e("aset/Skill Claude/rab-helper/scripts/hitung.py"),
            e("aset/Skill Claude/notulen.skill"),
            e("aset/README.md"),
            e("aset/_draft/x.txt"),
            e("aset/Template/.gitkeep"),
        ];
        let mut info = HashMap::new();
        info.insert("Skrip Windows".to_string(), json!({ "ikon": "⚙️", "urutan": 1, "file": { "bersihkan_temp.bat": "Hapus file sementara" } }));
        let v = build(&entries, &info);
        let cats = v["categories"].as_array().unwrap();
        assert_eq!(cats.len(), 2, "{v}");
        assert_eq!(cats[0]["id"], "Skrip Windows");
        assert_eq!(cats[0]["items"][0]["title"], "bersihkan temp");
        assert_eq!(cats[0]["items"][0]["desc"], "Hapus file sementara");
        assert_eq!(cats[0]["items"][0]["risky"], true);
        let sk = &cats[1]["items"];
        let rab = sk.as_array().unwrap().iter().find(|i| i["name"] == "rab-helper").unwrap();
        assert_eq!(rab["kind"], "folder");
        assert_eq!(rab["count"], 2);
        assert!(safe_seg("..") == "_" && safe_seg("a:b") == "a_b");
    }

    /// Folder aset/ sungguhan di repo (jalankan dengan SB_ASET_REAL=<akar repo>).
    #[test]
    fn real_folder() {
        let Ok(real) = std::env::var("SB_ASET_REAL") else { return };
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        // salin aset/ ke folder sementara + satu ikon kategori kustom
        let root = std::env::temp_dir().join(format!("sbreal-{}", crate::phone::rand_token(4)));
        fn cp(a: &Path, b: &Path) {
            fs::create_dir_all(b).unwrap();
            for e in fs::read_dir(a).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() { cp(&p, &b.join(e.file_name())) } else { fs::copy(&p, b.join(e.file_name())).unwrap(); }
            }
        }
        cp(&Path::new(&real).join("aset"), &root.join("aset"));
        fs::create_dir_all(root.join("aset/_ikon")).unwrap();
        fs::write(root.join("aset/_ikon/skrip windows.svg"), "<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
        std::env::set_var("SB_ASET_DIR", &root);
        let (v, _) = load(&Aset::default(), true).unwrap();
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
        assert_eq!(v["categories"][0]["icon"], "skrip");
        assert_eq!(v["categories"][0]["items"].as_array().unwrap().len(), 3);
        assert!(v["categories"][0]["img"].as_str().unwrap_or("").starts_with("data:image/svg+xml;base64,"), "ikon dari _ikon/");
        assert!(v["categories"].as_array().unwrap().iter().all(|c| c["id"] != "_ikon"));
    }

    /// Alur lengkap dengan folder lokal sebagai pengganti GitHub.
    #[test]
    fn local_download_flow() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("sbaset-{}", crate::phone::rand_token(4)));
        let repo = root.join("repo");
        fs::create_dir_all(repo.join("aset/Skrip/paket/sub")).unwrap();
        fs::write(repo.join("aset/Skrip/a.bat"), "@echo off\r\necho halo\r\n").unwrap();
        fs::write(repo.join("aset/Skrip/paket/x.txt"), "x").unwrap();
        fs::write(repo.join("aset/Skrip/paket/sub/y.txt"), "y").unwrap();
        std::env::set_var("SB_ASET_DIR", &repo);
        let entries = list_entries().unwrap();
        assert_eq!(entries.len(), 3);
        let a = entries.iter().find(|e| e.path.ends_with("a.bat")).unwrap();
        assert_eq!(fetch_verified(a).unwrap(), b"@echo off\r\necho halo\r\n");
        let dest = root.join("unduh");
        assert_eq!(status(&dest, &entries, "aset/Skrip/paket"), "none");
        for f in files_of(&entries, "aset/Skrip/paket") {
            let lp = local_path(&dest, &f.path);
            fs::create_dir_all(lp.parent().unwrap()).unwrap();
            fs::write(lp, fetch_verified(f).unwrap()).unwrap();
        }
        assert_eq!(status(&dest, &entries, "aset/Skrip/paket"), "ok");
        assert!(dest.join("Skrip/paket/sub/y.txt").exists());
        fs::write(dest.join("Skrip/paket/x.txt"), "lama").unwrap();
        assert_eq!(status(&dest, &entries, "aset/Skrip/paket"), "update");
        // file diubah setelah daftar dibuat → ditolak
        fs::write(repo.join("aset/Skrip/a.bat"), "jahat").unwrap();
        assert!(fetch_verified(a).is_err());
        std::env::remove_var("SB_ASET_DIR");
        let _ = fs::remove_dir_all(&root);
    }
}
