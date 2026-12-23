//! Alat tambahan (Toko Alat): alat resmi yang dipasang dari GitHub tanpa
//! memperbarui DeckCraft.
//!
//! - Katalog: `katalog/katalog.json` di repo GitHub (diterbitkan otomatis dari folder `Shop/`)
//!   + tanda tangan Ed25519 `katalog.json.sig` (kunci katalog, atau kunci pembaruan aplikasi).
//!   Katalog yang tidak bertanda tangan sah ditolak.
//! - Setiap file alat dikunci sidik jari SHA-256 di katalog, dan dicek ulang
//!   setiap kali dibuka (berkas yang diubah di disk tidak akan dijalankan).
//! - Alat berjalan di kotak pasir (iframe tanpa akses Tauri, tanpa internet);
//!   hanya bisa memakai fungsi kecil yang disediakan panel.
//! - Pembaruan otomatis: dicek saat aplikasi dibuka lalu tiap 6 jam.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use lopdf::{dictionary, Document, Object, Stream};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};

use crate::docs::{pdf_text, sanitize, text_width, unique_path};
use crate::store::{self, Store};

/// Katalog baru (diterbitkan otomatis oleh GitHub Actions dari folder Shop/).
/// Folder lama `alat/` dibekukan untuk DeckCraft ≤ 0.16.0.
const CATALOG_BASE: &str = "https://raw.githubusercontent.com/123syaifudin/slide-bar/HEAD/katalog/";
/// Kunci publik katalog (pasangan kunci rahasia di GitHub Secrets). Kunci pembaruan aplikasi
/// tetap offline dan juga diterima, supaya katalog bisa ditandatangani manual bila perlu.
const CATALOG_KEY: &str = "4fuV49e9BJ3oHUNmNrIwEBcxdDwZgSPD9pvOHI/nkDg=";
const SIG_PREFIX: &str = "slidebar-katalog|";

#[derive(Default)]
pub struct Ext {
    cache: Mutex<Option<(Instant, Value)>>,
    shots: Shots,
}

/// Tangkapan layar Shop di RAM paling banyak 8 MB.
struct Shots(crate::cache::Lru);
impl Default for Shots {
    fn default() -> Self {
        Shots(crate::cache::Lru::new(8 << 20))
    }
}

/// Alamat katalog (bisa diganti untuk uji coba lewat SB_EXT_CATALOG: folder lokal atau URL).
fn base() -> String {
    let b = std::env::var("SB_EXT_CATALOG").unwrap_or_else(|_| CATALOG_BASE.into());
    if b.ends_with('/') || b.ends_with('\\') {
        b
    } else {
        format!("{b}/")
    }
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    if !url.starts_with("http") {
        return fs::read(url).map_err(|e| format!("Gagal membaca {url}: {e}"));
    }
    let resp = crate::update::agent().get(url).call().map_err(|e| match e {
        ureq::Error::Status(404, _) => "Katalog alat belum tersedia di GitHub".to_string(),
        ureq::Error::Status(c, _) => format!("GitHub menjawab {c}"),
        ureq::Error::Transport(_) => "Tidak ada koneksi internet".to_string(),
    })?;
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut resp.into_reader().take_limit(40 << 20), &mut buf).map_err(|_| "Unduhan terputus".to_string())?;
    Ok(buf)
}

trait TakeLimit: std::io::Read + Sized {
    fn take_limit(self, n: u64) -> std::io::Take<Self> {
        std::io::Read::take(self, n)
    }
}
impl<T: std::io::Read> TakeLimit for T {}

pub fn sha256_hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// Periksa tanda tangan katalog, lalu baca isinya.
pub fn verify_catalog(bytes: &[u8], sig_b64: &str) -> Result<Value, String> {
    let b64 = base64::engine::general_purpose::STANDARD;
    let sig: [u8; 64] = b64.decode(sig_b64.trim()).ok().and_then(|v| v.try_into().ok()).ok_or("Tanda tangan katalog tidak valid")?;
    let mut msg = SIG_PREFIX.as_bytes().to_vec();
    msg.extend_from_slice(bytes);
    let ok = [CATALOG_KEY, crate::update::PUBLIC_KEY].iter().any(|k| {
        b64.decode(k)
            .ok()
            .and_then(|v| <[u8; 32]>::try_from(v).ok())
            .and_then(|k| VerifyingKey::from_bytes(&k).ok())
            .is_some_and(|key| key.verify(&msg, &Signature::from_bytes(&sig)).is_ok())
    });
    if !ok {
        return Err("Tanda tangan katalog tidak cocok — katalog ditolak demi keamanan".into());
    }
    let v: Value = serde_json::from_slice(bytes).map_err(|_| "Katalog rusak")?;
    if !v["tools"].is_array() {
        return Err("Katalog rusak".into());
    }
    Ok(v)
}

fn load_catalog() -> Result<Value, String> {
    let b = base();
    let bytes = fetch(&format!("{b}katalog.json"))?;
    let sig = fetch(&format!("{b}katalog.json.sig"))?;
    verify_catalog(&bytes, &String::from_utf8_lossy(&sig))
}

fn app_version(app: &AppHandle) -> String {
    app.package_info().version.to_string()
}

fn compatible(app: &AppHandle, t: &Value) -> bool {
    let min = t["min_app"].as_str().unwrap_or("0.0.0");
    !crate::update::is_newer(min, &app_version(app))
}

fn safe_id(id: &str) -> Result<String, String> {
    if !id.is_empty() && id.len() <= 48 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        Ok(id.to_string())
    } else {
        Err("Nama alat tidak valid".into())
    }
}

fn ext_dir(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    let d = app.path().app_data_dir().map_err(|e| e.to_string())?.join("alat").join(safe_id(id)?);
    Ok(d)
}

fn catalog_cached(app: &AppHandle, force: bool) -> Result<Value, String> {
    let st = app.state::<Arc<Ext>>();
    if !force {
        if let Some((t, v)) = st.cache.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if t.elapsed() < Duration::from_secs(600) {
                return Ok(v.clone());
            }
        }
    }
    let v = load_catalog()?;
    *st.cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), v.clone()));
    Ok(v)
}

fn installed(app: &AppHandle) -> Value {
    let v = app.state::<Arc<Store>>().get("exts");
    if v.is_object() {
        v
    } else {
        json!({})
    }
}

/// Unduh, periksa, dan pasang satu alat dari data katalog.
fn install_tool(app: &AppHandle, t: &Value) -> Result<Value, String> {
    let id = safe_id(t["id"].as_str().unwrap_or(""))?;
    if !compatible(app, t) {
        return Err(format!("Alat ini butuh DeckCraft {} atau lebih baru. Perbarui DeckCraft dulu.", t["min_app"].as_str().unwrap_or("?")));
    }
    let file = t["file"].as_str().ok_or("Katalog rusak")?;
    if file.contains("..") || file.starts_with('/') || file.contains(':') {
        return Err("Katalog rusak".into());
    }
    let bytes = fetch(&format!("{}{}", base(), file)).map_err(|e| if e.contains("belum tersedia") { format!("File alat belum ada di GitHub: alat/{file}") } else { e })?;
    let want = t["sha256"].as_str().unwrap_or("").to_lowercase();
    if want.len() != 64 || sha256_hex(&bytes) != want {
        return Err("File alat tidak cocok dengan katalog — dibatalkan demi keamanan".into());
    }
    let dir = ext_dir(app, &id)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // simpan versi yang sedang dipakai supaya bisa dikembalikan ("Kembali ke versi sebelumnya")
    let old = installed(app)[&id].clone();
    let has_old = old["version"].is_string() && old["sha256"] != t["sha256"] && fs::copy(dir.join("index.html"), dir.join("sebelumnya.html")).is_ok();
    let tmp = dir.join("index.html.tmp");
    fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    fs::rename(&tmp, dir.join("index.html")).map_err(|e| e.to_string())?;
    let mut meta = json!({});
    for k in ["id", "name", "short", "desc", "version", "author", "g", "svg", "notes", "sha256", "min_app", "wide", "perms", "subtitle", "kategori", "net"] {
        meta[k] = t[k].clone();
    }
    if has_old {
        let mut p = old.clone();
        if let Some(o) = p.as_object_mut() {
            o.remove("prev");
        }
        meta["prev"] = p;
    } else if old["sha256"] == t["sha256"] && old["prev"].is_object() {
        meta["prev"] = old["prev"].clone();
    }
    meta["installed_at"] = json!(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0));
    let st = app.state::<Arc<Store>>();
    let v = st.update("exts", |v| {
        if !v.is_object() {
            *v = json!({});
        }
        v[&id] = meta.clone();
    });
    store::emit_changed(app, "exts", v, "rust");
    Ok(meta)
}

/// Periksa pembaruan semua alat yang terpasang (diam-diam).
fn auto_update(app: &AppHandle) {
    let inst = installed(app);
    let Some(map) = inst.as_object() else { return };
    if map.is_empty() {
        return;
    }
    let Ok(cat) = catalog_cached(app, true) else { return };
    for t in cat["tools"].as_array().into_iter().flatten() {
        let id = t["id"].as_str().unwrap_or("");
        let Some(cur) = map.get(id) else { continue };
        if cur["dev"].as_bool() == Some(true) {
            continue; // alat uji coba tidak pernah ditimpa katalog
        }
        if cur["skip"].is_string() && cur["skip"] == t["version"] {
            continue; // pengguna baru saja kembali dari versi ini; tunggu versi berikutnya
        }
        let (newv, oldv) = (t["version"].as_str().unwrap_or(""), cur["version"].as_str().unwrap_or("0.0.0"));
        if crate::update::is_newer(newv, oldv) && compatible(app, t) {
            if let Ok(meta) = install_tool(app, t) {
                let _ = app.emit("ext-updated", json!({ "id": id, "name": meta["name"], "version": newv, "from": oldv, "notes": meta["notes"] }));
            }
        }
    }
}

pub fn start(app: AppHandle) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(25));
        loop {
            auto_update(&app);
            std::thread::sleep(Duration::from_secs(6 * 3600));
        }
    });
}

/* ---------------- Perintah ---------------- */

/// Daftar alat di katalog + status terpasang.
#[tauri::command(async)]
pub fn ext_catalog(app: AppHandle, force: Option<bool>) -> Result<Value, String> {
    let cat = catalog_cached(&app, force.unwrap_or(false))?;
    let inst = installed(&app);
    let list: Vec<Value> = cat["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| safe_id(t["id"].as_str().unwrap_or("")).is_ok() && !t["id"].as_str().unwrap_or("").starts_with("dev-"))
        .map(|t| {
            let mut x = t.clone();
            let id = t["id"].as_str().unwrap_or("");
            x["installed"] = inst[id]["version"].clone();
            x["compatible"] = json!(compatible(&app, t));
            x["update"] = json!(inst[id]["version"].as_str().map(|v| crate::update::is_newer(t["version"].as_str().unwrap_or(""), v)).unwrap_or(false));
            x
        })
        .collect();
    Ok(json!({ "tools": list }))
}

#[tauri::command(async)]
pub fn ext_install(app: AppHandle, id: String) -> Result<Value, String> {
    let cat = catalog_cached(&app, false)?;
    let t = cat["tools"].as_array().into_iter().flatten().find(|t| t["id"].as_str() == Some(id.as_str())).cloned().ok_or("Alat tidak ada di katalog")?;
    install_tool(&app, &t)
}

#[tauri::command(async)]
pub fn ext_check_updates(app: AppHandle) {
    auto_update(&app);
}

/// Hapus alat. Data proyek alat ikut dihapus hanya bila diminta.
#[tauri::command]
pub fn ext_remove(app: AppHandle, id: String, wipe: Option<bool>) -> Result<(), String> {
    let dir = ext_dir(&app, &id)?;
    let _ = fs::remove_dir_all(&dir);
    let st = app.state::<Arc<Store>>();
    let v = st.update("exts", |v| {
        if let Some(o) = v.as_object_mut() {
            o.remove(&id);
        }
    });
    store::emit_changed(&app, "exts", v, "rust");
    if wipe.unwrap_or(false) {
        store::set_and_emit(&app, &format!("ext:{id}"), Value::Null, "rust");
    }
    Ok(())
}

/// Kembalikan alat ke versi sebelum pembaruan terakhir. Versi yang ditinggalkan tidak dipasang
/// lagi secara otomatis sampai ada versi yang lebih baru.
#[tauri::command(async)]
pub fn ext_rollback(app: AppHandle, id: String) -> Result<Value, String> {
    let cur = installed(&app)[&id].clone();
    let mut prev = cur["prev"].clone();
    let dir = ext_dir(&app, &id)?;
    let file = dir.join("sebelumnya.html");
    let bytes = fs::read(&file).map_err(|_| "Versi sebelumnya tidak tersimpan".to_string())?;
    if !prev.is_object() || Some(sha256_hex(&bytes).as_str()) != prev["sha256"].as_str() {
        return Err("Versi sebelumnya tidak tersimpan".into());
    }
    fs::rename(&file, dir.join("index.html")).map_err(|e| e.to_string())?;
    prev["skip"] = cur["version"].clone();
    let v = app.state::<Arc<Store>>().update("exts", |v| v[&id] = prev.clone());
    store::emit_changed(&app, "exts", v, "rust");
    Ok(prev)
}

const SAVE_MAX: usize = 64 << 20;

/// Simpan berkas buatan alat (data URL) ke Dokumen › Slide Bar › <nama alat>. Mengembalikan path.
#[tauri::command(async)]
pub fn ext_save(app: AppHandle, id: String, name: String, data_url: String) -> Result<String, String> {
    let meta = installed(&app)[&id].clone();
    let tool = meta["name"].as_str().ok_or("Alat belum terpasang")?.to_string();
    if data_url.len() > SAVE_MAX * 4 / 3 + 200 {
        return Err("Berkas lebih dari 64 MB".into());
    }
    let bytes = crate::docs::decode_data_url(&data_url)?;
    let (stem, ext) = save_name(&name)?;
    let dir = app.path().document_dir().map_err(|e| e.to_string())?.join("Slide Bar").join(sanitize(&tool));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let out = unique_path(&dir, &stem, &ext);
    fs::write(&out, bytes).map_err(|e| format!("Gagal menyimpan: {e}"))?;
    Ok(out.to_string_lossy().to_string())
}

/// Hanya jenis berkas yang tidak bisa menjalankan apa pun saat diklik dua kali.
pub fn save_name(name: &str) -> Result<(String, String), String> {
    const OK: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "svg", "pdf", "txt", "csv", "json", "md", "kml", "kmz", "gpx", "geojson", "dxf", "ics", "xlsx", "docx", "pptx", "zip", "webm", "mp4", "mp3", "wav"];
    let (stem, ext) = name.trim().rsplit_once('.').ok_or("Nama berkas harus berakhiran, mis. laporan.csv")?;
    let ext = ext.to_lowercase();
    if !OK.contains(&ext.as_str()) {
        return Err(format!("Jenis berkas .{ext} tidak boleh disimpan alat"));
    }
    Ok((sanitize(&stem.chars().take(100).collect::<String>()), ext))
}

/// Pengguna memilih satu berkas lewat dialog Windows; isinya diberikan ke alat (maks. 64 MB).
/// `accept` = daftar akhiran, mis. ".json,.csv".
#[tauri::command]
pub async fn ext_pick(app: AppHandle, accept: String) -> Result<Option<Value>, String> {
    use tauri_plugin_dialog::DialogExt;
    let exts: Vec<String> = accept.split(',').filter_map(|x| x.trim().strip_prefix('.')).filter(|x| !x.is_empty() && x.len() <= 8 && x.chars().all(|c| c.is_ascii_alphanumeric())).map(|x| x.to_lowercase()).collect();
    let mut d = app.dialog().file();
    if !exts.is_empty() {
        d = d.add_filter("File", &exts.iter().map(String::as_str).collect::<Vec<_>>());
    }
    let Some(p) = d.blocking_pick_file().and_then(|f| f.into_path().ok()) else { return Ok(None) };
    if fs::metadata(&p).map(|m| m.len() as usize > SAVE_MAX).unwrap_or(true) {
        return Err("Berkas lebih dari 64 MB".into());
    }
    let b = fs::read(&p).map_err(|_| "Tidak bisa dibaca".to_string())?;
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(Some(json!({ "name": name, "size": b.len(), "b64": base64::engine::general_purpose::STANDARD.encode(b) })))
}

/// Tangkapan layar alat untuk halaman detail Shop (dicek sidik jarinya, disimpan di memori).
#[tauri::command(async)]
pub fn ext_shot(app: AppHandle, id: String, file: String) -> Result<String, String> {
    let key = format!("{id}/{file}");
    if let Some(v) = app.state::<Arc<Ext>>().shots.0.get(&key) {
        return Ok(v);
    }
    let cat = catalog_cached(&app, false)?;
    let t = cat["tools"].as_array().into_iter().flatten().find(|t| t["id"].as_str() == Some(id.as_str())).ok_or("Alat tidak ada di katalog")?;
    let shot = t["shots"].as_array().into_iter().flatten().find(|x| x["file"].as_str() == Some(file.as_str())).ok_or("Gambar tidak ada")?;
    if file.contains("..") || file.contains(':') || file.starts_with('/') {
        return Err("Nama gambar tidak valid".into());
    }
    let bytes = fetch(&format!("{}{}", base(), file))?;
    if bytes.len() > 3 << 20 || sha256_hex(&bytes) != shot["sha256"].as_str().unwrap_or("") {
        return Err("Gambar tidak cocok dengan katalog".into());
    }
    let mime = if file.to_lowercase().ends_with(".png") { "image/png" } else if file.to_lowercase().ends_with(".webp") { "image/webp" } else { "image/jpeg" };
    let url = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes));
    app.state::<Arc<Ext>>().shots.0.put(&key, url.clone());
    Ok(url)
}

/* ---------------- Mode pengembang ---------------- */

/// Baca alat dari file di laptop (belum diperiksa). Bila ada manifest.json di
/// folder yang sama, nama/ikon/versi diambil dari sana. Alat ini hanya ada di
/// laptop ini, tetap berjalan di kotak pasir yang sama, dan tidak ikut
/// diperbarui otomatis.
pub fn dev_meta(html_path: &std::path::Path) -> Result<Value, String> {
    let meta_fs = fs::metadata(html_path).map_err(|_| "File tidak ditemukan".to_string())?;
    if meta_fs.len() > 3 << 20 {
        return Err("File alat terlalu besar (maks 3 MB)".into());
    }
    let src = fs::read(html_path).map_err(|e| format!("Gagal membaca file: {e}"))?;
    let text = String::from_utf8(src).map_err(|_| "File harus berformat teks UTF-8".to_string())?;
    if !text.to_ascii_lowercase().contains("<") {
        return Err("Ini bukan file HTML".into());
    }
    let dir = html_path.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    let mf: Value = fs::read_to_string(dir.join("manifest.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(json!({}));
    let has_manifest = mf.as_object().map(|o| !o.is_empty()).unwrap_or(false);
    // id: dari manifest, atau dari nama folder/file
    let raw_id = mf["id"].as_str().map(String::from).unwrap_or_else(|| {
        let stem = html_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if stem.eq_ignore_ascii_case("index") {
            dir.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or(stem)
        } else {
            stem
        }
    });
    let clean: String = raw_id.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>().split('-').filter(|x| !x.is_empty()).collect::<Vec<_>>().join("-");
    let clean: String = clean.chars().take(40).collect();
    let id = safe_id(&format!("dev-{}", if clean.is_empty() { "alat".into() } else { clean }))?;
    let name = mf["name"].as_str().filter(|s| !s.trim().is_empty()).map(String::from).unwrap_or_else(|| raw_id.clone());
    let mut m = json!({
        "id": id,
        "name": name,
        "short": mf["short"].as_str().unwrap_or(&name.chars().take(12).collect::<String>()),
        "desc": mf["desc"].as_str().unwrap_or("Alat yang sedang dicoba dari file di laptop ini."),
        "version": mf["version"].as_str().unwrap_or("dev"),
        "author": mf["author"].as_str().unwrap_or(""),
        "g": if mf["g"].is_array() { mf["g"].clone() } else { json!(["#a1a1a6", "#636366"]) },
        "svg": mf["svg"].as_str().unwrap_or("<path d=\"M9 3h6M10 3v6l-5 9a2 2 0 0 0 1.8 3h10.4a2 2 0 0 0 1.8-3l-5-9V3\"/><path d=\"M7.5 15h9\"/>"),
        "dev": true,
        "dev_path": html_path.to_string_lossy(),
        "has_manifest": has_manifest,
        "size": text.len(),
    });
    m["min_app"] = mf["min_app"].clone();
    m["wide"] = json!(mf["wide"].as_bool() == Some(true));
    m["net"] = if mf["net"].is_array() { mf["net"].clone() } else { json!([]) };
    m["perms"] = if mf["perms"].is_array() { mf["perms"].clone() } else { json!([]) };
    Ok(m)
}

#[tauri::command]
pub fn ext_dev_add(app: AppHandle, path: String) -> Result<Value, String> {
    let p = PathBuf::from(&path);
    let html = if p.is_dir() { p.join("index.html") } else { p };
    let mut meta = dev_meta(&html)?;
    meta["installed_at"] = json!(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0));
    let id = meta["id"].as_str().unwrap_or("").to_string();
    let st = app.state::<Arc<Store>>();
    let v = st.update("exts", |v| {
        if !v.is_object() {
            *v = json!({});
        }
        v[&id] = meta.clone();
    });
    store::emit_changed(&app, "exts", v, "rust");
    Ok(meta)
}

/// Isi alat untuk dijalankan di kotak pasir. Sidik jari dicek ulang.
#[tauri::command(async)]
pub fn ext_source(app: AppHandle, id: String) -> Result<String, String> {
    let meta = installed(&app)[&id].clone();
    if meta["dev"].as_bool() == Some(true) {
        let p = meta["dev_path"].as_str().ok_or("Alat belum terpasang")?;
        let b = fs::read(p).map_err(|_| format!("File alat tidak ditemukan:\n{p}\nMungkin sudah dipindah atau dihapus."))?;
        if b.len() > 3 << 20 {
            return Err("File alat terlalu besar (maks 3 MB)".into());
        }
        return String::from_utf8(b).map_err(|_| "File harus berformat teks UTF-8".into());
    }
    let want = meta["sha256"].as_str().ok_or("Alat belum terpasang")?.to_string();
    let bytes = fs::read(ext_dir(&app, &id)?.join("index.html")).map_err(|_| "File alat hilang — pasang ulang dari Toko Alat".to_string())?;
    if sha256_hex(&bytes) != want {
        return Err("File alat berubah di disk — demi keamanan tidak dijalankan. Pasang ulang dari Toko Alat.".into());
    }
    String::from_utf8(bytes).map_err(|_| "File alat rusak".into())
}

/// Simpan laporan PDF dari alat. Mengembalikan path file.
#[tauri::command(async)]
pub fn ext_pdf(app: AppHandle, id: String, doc: Value) -> Result<String, String> {
    let meta = installed(&app)[&id].clone();
    let tool = meta["name"].as_str().ok_or("Alat belum terpasang")?.to_string();
    let bytes = report_pdf(&doc)?;
    let dir = app.path().document_dir().map_err(|e| e.to_string())?.join("Slide Bar").join(sanitize(&tool));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = doc["file"].as_str().or(doc["title"].as_str()).unwrap_or("Laporan");
    let out = unique_path(&dir, &sanitize(&name.chars().take(80).collect::<String>()), "pdf");
    fs::write(&out, bytes).map_err(|e| format!("Gagal menyimpan PDF: {e}"))?;
    Ok(out.to_string_lossy().to_string())
}

/* ---------------- Laporan PDF umum (A4) ---------------- */

fn norm(s: &str) -> String {
    s.replace(['—', '–'], "-").replace('…', "...").replace('≈', "~").replace(['‘', '’'], "'").replace(['“', '”'], "\"").replace('·', "\u{b7}").replace('≥', ">=").replace('≤', "<=").replace('Ø', "\u{d8}").replace('•', "\u{95}").replace('²', "2").replace('³', "3")
}

fn wrap(s: &str, size: f32, width: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in s.split('\n') {
        let mut cur = String::new();
        for w in para.split_whitespace() {
            let next = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
            if text_width(&next, size) > width && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
                cur = w.to_string();
            } else {
                cur = next;
            }
        }
        out.push(cur);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

struct Pages {
    list: Vec<String>,
    c: String,
    y: f32,
}

const PW: f32 = 595.28;
const PH: f32 = 841.89;
const M: f32 = 42.0;

impl Pages {
    fn txt(&mut self, font: &str, size: f32, x: f32, y: f32, s: &str) {
        self.c.push_str(&format!("BT /{font} {size} Tf {x:.1} {y:.1} Td ({}) Tj ET\n", pdf_text(&norm(s))));
    }
    fn color(&mut self, r: f32, g: f32, b: f32) {
        self.c.push_str(&format!("{r} {g} {b} rg\n"));
    }
    fn new_page(&mut self) {
        if !self.c.is_empty() {
            self.list.push(std::mem::take(&mut self.c));
        }
        self.y = PH - M;
    }
    fn need(&mut self, h: f32) -> bool {
        if self.y - h < M + 24.0 {
            self.new_page();
            true
        } else {
            false
        }
    }
}

/// Susun PDF dari struktur sederhana:
/// `{title, subtitle, meta:[[k,v]], sections:[{title, note, head:[..], rows:[[..]], align:["l","r"], widths:[..]}], notes:[..], footer}`
pub fn report_pdf(doc: &Value) -> Result<Vec<u8>, String> {
    let s = |v: &Value| v.as_str().map(String::from).unwrap_or_else(|| if v.is_null() { String::new() } else { v.to_string() });
    let mut p = Pages { list: vec![], c: String::new(), y: PH - M };
    let cw = PW - 2.0 * M;

    // Kop
    let title = s(&doc["title"]);
    p.color(0.11, 0.11, 0.12);
    p.txt("FB", 18.0, M, p.y - 14.0, &title);
    p.y -= 32.0;
    if let Some(sub) = doc["subtitle"].as_str().filter(|x| !x.is_empty()) {
        p.color(0.25, 0.25, 0.28);
        p.txt("F", 11.5, M, p.y, sub);
        p.y -= 18.0;
    }
    let meta: Vec<(String, String)> = doc["meta"].as_array().into_iter().flatten().filter_map(|r| Some((s(r.get(0)?), s(r.get(1)?)))).collect();
    for chunk in meta.chunks(2) {
        for (i, (k, v)) in chunk.iter().enumerate() {
            let x = M + i as f32 * cw / 2.0;
            p.color(0.45, 0.45, 0.5);
            p.txt("F", 8.5, x, p.y, k);
            p.color(0.11, 0.11, 0.12);
            p.txt("FB", 9.5, x + 80.0, p.y, v);
        }
        p.y -= 14.0;
    }
    p.y -= 4.0;
    p.c.push_str(&format!("0.85 0.85 0.88 RG 1 w {M} {:.1} m {:.1} {:.1} l S\n", p.y, PW - M, p.y));
    p.y -= 18.0;

    for sec in doc["sections"].as_array().into_iter().flatten() {
        let head: Vec<String> = sec["head"].as_array().into_iter().flatten().map(s).collect();
        let ncol = head.len().max(1);
        let rows: Vec<Vec<String>> = sec["rows"].as_array().into_iter().flatten().map(|r| r.as_array().into_iter().flatten().map(s).chain(std::iter::repeat(String::new())).take(ncol).collect()).collect();
        let mut widths: Vec<f32> = sec["widths"].as_array().into_iter().flatten().filter_map(|w| w.as_f64().map(|x| x as f32)).collect();
        if widths.len() != ncol {
            widths = vec![1.0; ncol];
        }
        let tw: f32 = widths.iter().sum();
        let widths: Vec<f32> = widths.iter().map(|w| w / tw * cw).collect();
        let align: Vec<String> = (0..ncol).map(|i| sec["align"][i].as_str().unwrap_or("l").to_string()).collect();
        let fs = 9.0;
        let lh = 11.5;

        let note_lines = sec["note"].as_str().map(|n| wrap(n, 8.5, cw)).unwrap_or_default();
        p.need(30.0 + note_lines.len() as f32 * 11.0 + 40.0);
        let st = s(&sec["title"]);
        if !st.is_empty() {
            p.color(0.04, 0.42, 0.85);
            p.txt("FB", 11.5, M, p.y, &st);
            p.y -= 15.0;
        }
        for l in &note_lines {
            p.color(0.4, 0.4, 0.45);
            p.txt("F", 8.5, M, p.y, l);
            p.y -= 11.0;
        }
        p.y -= 3.0;

        let draw_head = |p: &mut Pages| {
            let h = 18.0;
            p.c.push_str(&format!("0.93 0.94 0.96 rg {M} {:.1} {cw:.1} {h} re f\n", p.y - h + 4.0));
            let mut x = M;
            for (i, hd) in head.iter().enumerate() {
                p.color(0.3, 0.3, 0.35);
                let tx = if align[i] == "r" { x + widths[i] - 6.0 - text_width(&norm(hd), 8.5) } else { x + 6.0 };
                p.txt("FB", 8.5, tx, p.y - 8.5, hd);
                x += widths[i];
            }
            p.y -= h + 2.0;
        };
        if !head.is_empty() {
            draw_head(&mut p);
        }
        for (ri, row) in rows.iter().enumerate() {
            let cells: Vec<Vec<String>> = row.iter().enumerate().map(|(i, t)| wrap(&norm(t), fs, widths[i] - 12.0)).collect();
            let nl = cells.iter().map(|c| c.len()).max().unwrap_or(1) as f32;
            let h = nl * lh + 6.0;
            if p.need(h) && !head.is_empty() {
                draw_head(&mut p);
            }
            if ri % 2 == 1 {
                p.c.push_str(&format!("0.975 0.978 0.985 rg {M} {:.1} {cw:.1} {h:.1} re f\n", p.y - h + 4.0));
            }
            let bold = row.first().map(|x| x.starts_with("**")).unwrap_or(false);
            let mut x = M;
            for (i, lines) in cells.iter().enumerate() {
                for (k, l) in lines.iter().enumerate() {
                    let l = l.trim_start_matches("**");
                    p.color(0.11, 0.11, 0.12);
                    let font = if bold || (i == 1 && align[i] == "r") { "FB" } else { "F" };
                    let tx = if align[i] == "r" { x + widths[i] - 6.0 - text_width(l, fs) } else { x + 6.0 };
                    p.txt(font, fs, tx, p.y - 7.0 - k as f32 * lh, l);
                }
                x += widths[i];
            }
            p.y -= h;
            p.c.push_str(&format!("0.9 0.9 0.92 RG 0.4 w {M} {:.1} m {:.1} {:.1} l S\n", p.y + 4.0, PW - M, p.y + 4.0));
        }
        p.y -= 16.0;
    }

    let notes: Vec<String> = doc["notes"].as_array().into_iter().flatten().map(s).collect();
    if !notes.is_empty() {
        p.need(40.0);
        p.color(0.3, 0.3, 0.35);
        p.txt("FB", 9.5, M, p.y, "Catatan");
        p.y -= 13.0;
        for n in &notes {
            for (k, l) in wrap(&norm(n), 8.5, cw - 12.0).iter().enumerate() {
                p.need(11.0);
                p.color(0.4, 0.4, 0.45);
                p.txt("F", 8.5, M + if k == 0 { 0.0 } else { 10.0 }, p.y, &if k == 0 { format!("\u{95} {l}") } else { l.clone() });
                p.y -= 11.0;
            }
        }
    }
    p.new_page();

    // Rakit dokumen + kaki halaman
    let footer = norm(&s(&doc["footer"]));
    let total = p.list.len();
    let mut d = Document::with_version("1.5");
    let f = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let fb = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica-Bold", "Encoding" => "WinAnsiEncoding" });
    let pages_id = d.new_object_id();
    let mut kids = vec![];
    for (i, body) in p.list.into_iter().enumerate() {
        let mut c = body;
        let pg = format!("Halaman {} dari {}", i + 1, total);
        c.push_str(&format!("0.55 0.55 0.6 rg BT /F 7.5 Tf {M} 26 Td ({}) Tj ET\n", pdf_text(&footer)));
        c.push_str(&format!("BT /F 7.5 Tf {:.1} 26 Td ({}) Tj ET\n", PW - M - text_width(&pg, 7.5), pdf_text(&pg)));
        let content = d.add_object(Stream::new(dictionary! {}, c.into_bytes()));
        let page = d.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), Object::Real(PW as f64), Object::Real(PH as f64)],
            "Contents" => content,
            "Resources" => dictionary! { "Font" => dictionary! { "F" => f, "FB" => fb } },
        });
        kids.push(Object::Reference(page));
    }
    let count = kids.len() as i64;
    d.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }));
    let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    d.trailer.set("Root", catalog);
    d.compress();
    let mut out = Vec::new();
    d.save_to(&mut out).map_err(|e| format!("Gagal membuat PDF: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_signature() {
        let body = br#"{"tools":[]}"#;
        assert!(verify_catalog(body, "AAAA").is_err());
        // tanda tangan asli diuji oleh tools/make_catalog.py (SB_EXT_TEST_DIR)
        if let Ok(dir) = std::env::var("SB_EXT_TEST_DIR") {
            let b = fs::read(format!("{dir}/katalog.json")).unwrap();
            let sig = fs::read_to_string(format!("{dir}/katalog.json.sig")).unwrap();
            let v = verify_catalog(&b, &sig).expect("katalog sah");
            let mut tampered = b.clone();
            tampered[5] ^= 1;
            assert!(verify_catalog(&tampered, &sig).is_err(), "katalog diubah harus ditolak");
            for t in v["tools"].as_array().unwrap() {
                let f = fs::read(format!("{dir}/{}", t["file"].as_str().unwrap())).unwrap();
                assert_eq!(sha256_hex(&f), t["sha256"].as_str().unwrap());
            }
            println!("katalog OK: {} alat", v["tools"].as_array().unwrap().len());
        }
    }

    #[test]
    fn nama_simpan_aman() {
        assert_eq!(save_name("Data 2026.csv").unwrap(), ("Data 2026".into(), "csv".into()));
        for n in ["x.exe", "x.bat", "x.lnk", "x.html", "tanpa", "x.csv.js", ""] {
            assert!(save_name(n).is_err(), "{n}");
        }
        assert!(!save_name("..\\..\\a/b.txt").unwrap().0.contains(['/', '\\']));
    }

    #[test]
    fn dev_tool_meta() {
        let dir = std::env::temp_dir().join(format!("sbdev-{}", sha256_hex(b"x")[..6].to_string() + &format!("{:?}", std::thread::current().id()).replace(|c: char| !c.is_ascii_alphanumeric(), "")));
        let tool = dir.join("Kalkulator Zakat");
        fs::create_dir_all(&tool).unwrap();
        fs::write(tool.join("index.html"), "<!doctype html><p>hai</p>").unwrap();
        let m = dev_meta(&tool.join("index.html")).unwrap();
        assert_eq!(m["id"], "dev-kalkulator-zakat");
        assert_eq!(m["version"], "dev");
        fs::write(tool.join("manifest.json"), r#"{"id":"zakat","name":"Zakat","version":"0.2.0"}"#).unwrap();
        let m = dev_meta(&tool.join("index.html")).unwrap();
        assert_eq!(m["id"], "dev-zakat");
        assert_eq!(m["name"], "Zakat");
        fs::write(tool.join("bin.html"), [0xff, 0xfe, 0x00]).unwrap();
        assert!(dev_meta(&tool.join("bin.html")).is_err());
        assert!(dev_meta(&tool.join("tidak-ada.html")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pdf_report() {
        let rows: Vec<Value> = (0..70).map(|i| json!([format!("Semen Portland 50 kg — baris {i}"), "12", "sak", "cadangan 5% · ≈ 0,6 m³"])).collect();
        let doc = json!({
            "title": "Rekap Kebutuhan Material",
            "subtitle": "Rumah Pak Budi — Jl. Pulo Wonokromo",
            "meta": [["Tanggal", "16 Desember 2026"], ["Pekerjaan", "5"], ["Dibuat", "DeckCraft"]],
            "sections": [{ "title": "1. Dinding kamar", "note": "P 4 m × T 3 m, bukaan 1,6 m², bata merah 1:4", "head": ["Material", "Jumlah", "Satuan", "Keterangan"], "align": ["l", "r", "l", "l"], "widths": [4, 1.3, 1.3, 3], "rows": rows }],
            "notes": ["Angka sudah termasuk cadangan.", "Perkiraan; cek kondisi lapangan."],
            "footer": "Dihitung dengan DeckCraft · Hitung Material 1.0"
        });
        let b = report_pdf(&doc).unwrap();
        let d = Document::load_mem(&b).unwrap();
        assert!(d.get_pages().len() >= 2);
        if let Ok(p) = std::env::var("SB_EXT_PDF_OUT") {
            fs::write(p, &b).unwrap();
        }
        // dokumen asli dari alat (diekspor oleh uji tampilan)
        if let (Ok(src), Ok(out)) = (std::env::var("SB_EXT_PDF_DOC"), std::env::var("SB_EXT_PDF_DOC_OUT")) {
            let d: Value = serde_json::from_str(&fs::read_to_string(src).unwrap()).unwrap();
            fs::write(out, report_pdf(&d).unwrap()).unwrap();
        }
    }
}

/// Foto untuk alat (SBX.photo): pilih gambar → JPEG ≤1600 px sebagai data URL.
/// Sama dengan SBX.photo di DeckCraft Lite, jadi alat cukup ditulis sekali.
#[tauri::command]
pub async fn ext_photo(app: AppHandle) -> Result<String, String> {
    use tauri_plugin_dialog::DialogExt;
    let f = app.dialog().file().add_filter("Gambar", &["jpg", "jpeg", "png", "webp", "bmp"]).blocking_pick_file().ok_or("Batal")?;
    let path = f.into_path().map_err(|_| "Berkas tidak bisa dibaca".to_string())?;
    tauri::async_runtime::spawn_blocking(move || photo_data_url(&fs::read(&path).map_err(|e| e.to_string())?))
        .await
        .map_err(|e| e.to_string())?
}

pub fn photo_data_url(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > 60 << 20 {
        return Err("Gambar terlalu besar".into());
    }
    let img = image::load_from_memory(bytes).map_err(|_| "Bukan gambar yang didukung".to_string())?;
    let img = if img.width().max(img.height()) > 1600 { img.resize(1600, 1600, image::imageops::FilterType::Triangle) } else { img };
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85).encode_image(&img.to_rgb8()).map_err(|e| e.to_string())?;
    Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(out)))
}

#[cfg(test)]
mod photo_tests {
    #[test]
    fn foto_diperkecil() {
        let img = image::RgbImage::from_pixel(3200, 1000, image::Rgb([200, 100, 50]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let url = super::photo_data_url(&png).unwrap();
        assert!(url.starts_with("data:image/jpeg;base64,"));
        assert!(super::photo_data_url(b"bukan gambar").is_err());
    }
}
