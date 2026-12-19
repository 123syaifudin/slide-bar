//! Pustaka Aset: berkas siap pakai (skrip, template, skill, font, gambar kerja) yang diterbitkan
//! di folder `aset/` pada repositori GitHub DeckCraft. Daftarnya diambil dari pohon repositori,
//! diunduh ke Downloads › Slide Bar › Aset. Berkas berbahaya (skrip/exe) ditandai `risky`
//! supaya tampilan memberi peringatan sebelum dijalankan.

use std::{
    fs,
    io::Read,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

const REPO: &str = "123syaifudin/slide-bar";

#[derive(Default)]
pub struct Aset {
    cache: Mutex<Option<(Instant, Vec<(String, u64)>, Value)>>,
}

fn enc_path(p: &str) -> String {
    p.split('/')
        .map(|seg| {
            let mut o = String::new();
            for b in seg.bytes() {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                    o.push(b as char);
                } else {
                    o.push_str(&format!("%{b:02X}"));
                }
            }
            o
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn risky(name: &str) -> bool {
    let e = name.rsplit('.').next().unwrap_or("").to_lowercase();
    matches!(e.as_str(), "bat" | "cmd" | "ps1" | "vbs" | "reg" | "exe" | "msi" | "js" | "jar" | "scr" | "lnk")
}

fn root(app: &AppHandle) -> PathBuf {
    app.path().download_dir().unwrap_or_else(|_| std::env::temp_dir()).join("Slide Bar").join("Aset")
}

fn tree() -> Result<(Vec<(String, u64)>, Value), String> {
    let ag = crate::update::agent();
    let v: Value = ag.get(&format!("https://api.github.com/repos/{REPO}/git/trees/HEAD?recursive=1")).set("Accept", "application/vnd.github+json").call().map_err(|e| format!("OFFLINE: {e}"))?.into_json().map_err(|e| e.to_string())?;
    let files: Vec<(String, u64)> = v["tree"].as_array().map(|a| a.iter().filter(|n| n["type"] == "blob").filter_map(|n| n["path"].as_str().filter(|p| p.starts_with("aset/")).map(|p| (p.to_string(), n["size"].as_u64().unwrap_or(0)))).collect()).unwrap_or_default();
    // keterangan opsional: aset/aset.json  { "kategori": {"desc","icon"}, "berkas": {"<id>": "deskripsi"} }
    let meta = ag.get(&format!("https://raw.githubusercontent.com/{REPO}/HEAD/aset/aset.json")).call().ok().and_then(|r| r.into_json::<Value>().ok()).unwrap_or(Value::Null);
    Ok((files, meta))
}

fn build(app: &AppHandle, files: &[(String, u64)], meta: &Value) -> Value {
    let base = root(app);
    let mut cats: Vec<String> = Vec::new();
    for (p, _) in files {
        let mut it = p.split('/');
        it.next();
        if let (Some(c), Some(_)) = (it.next(), it.next()) {
            if !cats.contains(&c.to_string()) {
                cats.push(c.to_string());
            }
        }
    }
    cats.sort();
    let categories: Vec<Value> = cats
        .iter()
        .map(|c| {
            // item = berkas langsung di kategori, atau subfolder (satu item "folder")
            let prefix = format!("aset/{c}/");
            let mut names: Vec<(String, bool, u64, usize)> = Vec::new();
            for (p, sz) in files.iter().filter(|(p, _)| p.starts_with(&prefix)) {
                let rest = &p[prefix.len()..];
                let first = rest.split('/').next().unwrap_or("");
                let is_dir = rest.contains('/');
                match names.iter_mut().find(|n| n.0 == first) {
                    Some(n) => {
                        n.2 += sz;
                        n.3 += 1;
                    }
                    None => names.push((first.to_string(), is_dir, *sz, 1)),
                }
            }
            let items: Vec<Value> = names
                .iter()
                .filter(|(n, ..)| !n.starts_with('.') && n != "aset.json")
                .map(|(n, dir, size, count)| {
                    let id = format!("aset/{c}/{n}");
                    let local = base.join(c).join(n);
                    let status = if local.exists() { "ok" } else { "none" };
                    let ext = if *dir { "folder".to_string() } else { n.rsplit('.').next().filter(|e| e.len() <= 6 && n.contains('.')).unwrap_or("").to_lowercase() };
                    json!({
                        "id": id, "name": n, "title": n.rsplit_once('.').map(|x| x.0).filter(|_| !*dir).unwrap_or(n).replace(['-', '_'], " "),
                        "desc": meta["berkas"][&id].as_str().unwrap_or(""), "kind": if *dir { "folder" } else { "file" }, "ext": ext, "size": size, "count": count,
                        "risky": !*dir && risky(n) || *dir && files.iter().any(|(p, _)| p.starts_with(&format!("{id}/")) && risky(p)),
                        "status": status, "local": local.to_string_lossy(),
                    })
                })
                .collect();
            json!({ "id": c, "name": c, "icon": meta["kategori"][c]["icon"].as_str().unwrap_or(""), "desc": meta["kategori"][c]["desc"].as_str().unwrap_or(""), "items": items })
        })
        .collect();
    json!({ "folder": base.to_string_lossy(), "categories": categories })
}

#[tauri::command(async)]
pub fn aset_list(app: AppHandle, st: State<Arc<Aset>>, force: Option<bool>) -> Result<Value, String> {
    let fresh = {
        let c = st.cache.lock().unwrap_or_else(|e| e.into_inner());
        c.as_ref().filter(|(t, ..)| !force.unwrap_or(false) && t.elapsed() < Duration::from_secs(600)).map(|(_, f, m)| (f.clone(), m.clone()))
    };
    let (files, meta) = match fresh {
        Some(x) => x,
        None => {
            let (f, m) = tree()?;
            *st.cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), f.clone(), m.clone()));
            (f, m)
        }
    };
    Ok(build(&app, &files, &meta))
}

fn valid_id(id: &str) -> bool {
    id.starts_with("aset/") && id.split('/').count() >= 3 && !id.contains("..") && !id.contains('\\') && !id.contains(':') && id.len() < 300
}

#[tauri::command(async)]
pub fn aset_download(app: AppHandle, st: State<Arc<Aset>>, id: String) -> Result<Value, String> {
    if !valid_id(&id) {
        return Err("Aset tidak valid".into());
    }
    let list: Vec<(String, u64)> = {
        let have = st.cache.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(_, f, _)| f.clone());
        match have {
            Some(f) => f,
            None => tree()?.0,
        }
    };
    let prefix = format!("{id}/");
    let targets: Vec<&(String, u64)> = list.iter().filter(|(p, _)| *p == id || p.starts_with(&prefix)).collect();
    if targets.is_empty() {
        return Err("Aset tidak ditemukan di repositori".into());
    }
    let dest_root = root(&app);
    let total: u64 = targets.iter().map(|(_, s)| *s).sum();
    let mut done = 0u64;
    let ag = crate::update::agent();
    let _ = app.emit("aset-progress", json!({ "id": id, "done": 0, "total": total, "end": false, "ok": true }));
    let mut last_path = dest_root.clone();
    for (p, _) in &targets {
        let rel = &p["aset/".len()..];
        let out = dest_root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(d) = out.parent() {
            fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let resp = ag.get(&format!("https://raw.githubusercontent.com/{REPO}/HEAD/{}", enc_path(p))).call().map_err(|e| {
            let _ = app.emit("aset-progress", json!({ "id": id, "done": done, "total": total, "end": true, "ok": false }));
            format!("OFFLINE: {e}")
        })?;
        let mut buf = Vec::new();
        resp.into_reader().take(200 * 1024 * 1024).read_to_end(&mut buf).map_err(|e| e.to_string())?;
        fs::write(&out, &buf).map_err(|e| e.to_string())?;
        done += buf.len() as u64;
        last_path = out;
        let _ = app.emit("aset-progress", json!({ "id": id, "done": done, "total": total.max(done), "end": false, "ok": true }));
    }
    let item_path = {
        let rel = &id["aset/".len()..];
        dest_root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
    };
    let _ = last_path;
    let _ = app.emit("aset-progress", json!({ "id": id, "done": total, "total": total, "end": true, "ok": true }));
    let is_risky = targets.iter().any(|(p, _)| risky(p));
    Ok(json!({ "path": item_path.to_string_lossy(), "risky": is_risky, "folder": item_path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default() }))
}

/// Isi berkas teks (maks. 20 KB) untuk dilihat sebelum diunduh/dijalankan.
#[tauri::command(async)]
pub fn aset_preview(id: String) -> Result<String, String> {
    if !valid_id(&id) {
        return Err("Aset tidak valid".into());
    }
    let resp = crate::update::agent().get(&format!("https://raw.githubusercontent.com/{REPO}/HEAD/{}", enc_path(&id))).call().map_err(|e| format!("OFFLINE: {e}"))?;
    let mut buf = Vec::new();
    resp.into_reader().take(20 * 1024).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    if buf.contains(&0) {
        return Err("Berkas ini bukan teks, tidak bisa dipratinjau".into());
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}
