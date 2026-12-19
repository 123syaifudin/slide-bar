//! Profil developer & daftar top donatur.
//!
//! Data diambil dari `Donasi/donatur.json` di repo GitHub. File itu diperbarui otomatis
//! oleh GitHub Actions (`.github/workflows/donatur.yml`) dari API resmi Trakteer;
//! kunci API Trakteer hanya ada di GitHub Secrets, tidak pernah di aplikasi.
//!
//! Isi file diperlakukan sebagai data asing: setiap teks dipotong & dibersihkan,
//! tautan hanya `https://`, dan jumlah entri dibatasi. Salinan terakhir disimpan
//! di disk supaya tetap tampil saat tidak ada internet.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};
use tauri::{AppHandle, Manager};

const DONASI_URL: &str = "https://raw.githubusercontent.com/123syaifudin/slide-bar/HEAD/Donasi/donatur.json";
const MAX_BYTES: u64 = 512 * 1024;
const FRESH: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub struct Donasi {
    cache: Mutex<Option<(Instant, Value)>>,
}

fn url() -> String {
    std::env::var("SB_DONASI_URL").unwrap_or_else(|_| DONASI_URL.into())
}

fn cache_file(app: &AppHandle) -> PathBuf {
    app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir()).join("donatur-cache.json")
}

fn fetch(src: &str) -> Result<Vec<u8>, String> {
    if !src.starts_with("http") {
        return fs::read(src).map_err(|e| format!("Gagal membaca {src}: {e}"));
    }
    let resp = crate::update::agent().get(src).call().map_err(|e| match e {
        ureq::Error::Status(404, _) => "Daftar donatur belum tersedia".to_string(),
        ureq::Error::Status(c, _) => format!("GitHub menjawab {c}"),
        ureq::Error::Transport(_) => "Tidak ada koneksi internet".to_string(),
    })?;
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(resp.into_reader(), MAX_BYTES + 1), &mut buf).map_err(|_| "Unduhan terputus".to_string())?;
    if buf.len() as u64 > MAX_BYTES {
        return Err("Daftar donatur terlalu besar".into());
    }
    Ok(buf)
}

/// Teks satu baris, tanpa karakter kendali, maksimal `n` karakter.
fn txt(v: &Value, n: usize) -> String {
    let s: String = v.as_str().unwrap_or("").chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.chars().take(n).collect()
}

/// Hanya tautan https yang wajar; selain itu dibuang.
fn link(v: &Value) -> String {
    let s = txt(v, 300);
    let ok = s.starts_with("https://") && s.len() > 9 && !s.chars().any(|c| c.is_whitespace() || c == '"' || c == '<' || c == '>' || c == '\\');
    if ok {
        s
    } else {
        String::new()
    }
}

fn num(v: &Value) -> f64 {
    let n = v.as_f64().unwrap_or(0.0);
    if n.is_finite() && n > 0.0 {
        n.min(1e13).round()
    } else {
        0.0
    }
}

/// Bersihkan isi donatur.json menjadi bentuk yang aman ditampilkan.
pub fn clean(raw: &Value) -> Result<Value, String> {
    if !raw.is_object() || !raw["top"].is_array() {
        return Err("Daftar donatur rusak".into());
    }
    let p = &raw["profil"];
    let mut links = Vec::new();
    for l in p["tautan"].as_array().into_iter().flatten().take(8) {
        let u = link(&l["url"]);
        let label = txt(&l["label"], 30);
        if !u.is_empty() && !label.is_empty() {
            links.push(json!({ "label": label, "url": u }));
        }
    }
    let profil = json!({
        "nama": txt(&p["nama"], 40),
        "peran": txt(&p["peran"], 60),
        "bio": txt(&p["bio"], 400),
        "github": txt(&p["github"], 39).chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect::<String>(),
        "donasi": link(&p["donasi"]),
        "ajakan": txt(&p["ajakan"], 200),
        "tautan": links,
    });
    let row = |d: &Value| {
        let n = txt(&d["nama"], 40);
        let nama = if n.is_empty() { "Anonim".to_string() } else { n };
        json!({
            "nama": nama,
            "total": num(&d["total"]),
            "kali": num(&d["kali"]),
            "terakhir": txt(&d["terakhir"], 25),
        })
    };
    let top: Vec<Value> = raw["top"].as_array().into_iter().flatten().take(100).map(row).collect();
    let baru: Vec<Value> = raw["terbaru"]
        .as_array()
        .into_iter()
        .flatten()
        .take(20)
        .map(|d| {
            let mut r = row(d);
            r["tanggal"] = json!(txt(&d["tanggal"], 25));
            r
        })
        .collect();
    let mut m = Map::new();
    m.insert("profil".into(), profil);
    m.insert("top".into(), json!(top));
    m.insert("terbaru".into(), json!(baru));
    m.insert("total".into(), json!(num(&raw["ringkas"]["total"])));
    m.insert("donatur".into(), json!(num(&raw["ringkas"]["donatur"])));
    m.insert("diperbarui".into(), json!(txt(&raw["diperbarui"], 30)));
    Ok(Value::Object(m))
}

/// Ambil profil & donatur. `force` = abaikan cache 10 menit.
/// Jika tidak ada internet, kembalikan salinan terakhir dengan `offline: true`.
#[tauri::command(async)]
pub fn dev_info(app: AppHandle, force: Option<bool>) -> Result<Value, String> {
    let st = app.state::<std::sync::Arc<Donasi>>();
    if !force.unwrap_or(false) {
        if let Some((at, v)) = st.cache.lock().map_err(|_| "kunci")?.as_ref() {
            if at.elapsed() < FRESH {
                return Ok(v.clone());
            }
        }
    }
    let fresh = fetch(&url()).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|_| "Daftar donatur rusak".to_string())).and_then(|v| clean(&v));
    match fresh {
        Ok(v) => {
            let _ = fs::write(cache_file(&app), serde_json::to_vec(&v).unwrap_or_default());
            *st.cache.lock().map_err(|_| "kunci")? = Some((Instant::now(), v.clone()));
            Ok(v)
        }
        Err(e) => {
            let old = fs::read(cache_file(&app)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| clean(&v).ok());
            match old {
                Some(mut v) => {
                    v["offline"] = json!(true);
                    v["galat"] = json!(e);
                    Ok(v)
                }
                None => Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn membersihkan_data_asing() {
        let raw = json!({
            "profil": {
                "nama": "Misterx\u{0007}", "bio": "a".repeat(900), "github": "123syaifudin/../x",
                "donasi": "javascript:alert(1)",
                "tautan": [{"label": "Web", "url": "https://www.misterx.web.id"}, {"label": "Jahat", "url": "file:///C:/Windows/calc.exe"}, {"label": "Spasi", "url": "https://a b"}]
            },
            "top": [{"nama": "", "total": 5000, "kali": 1}, {"nama": "Budi", "total": -3, "kali": "x"}, {"nama": "<b>Ani</b>", "total": 1e30}],
            "terbaru": [{"nama": "Budi", "total": 5000, "tanggal": "2026-12-17"}],
            "ringkas": {"total": 10000, "donatur": 2},
            "diperbarui": "2026-12-17T10:00:00Z"
        });
        let v = clean(&raw).unwrap();
        assert_eq!(v["profil"]["nama"], "Misterx");
        assert_eq!(v["profil"]["bio"].as_str().unwrap().chars().count(), 400);
        assert_eq!(v["profil"]["github"], "123syaifudinx");
        assert_eq!(v["profil"]["donasi"], "");
        assert_eq!(v["profil"]["tautan"].as_array().unwrap().len(), 1);
        assert_eq!(v["top"][0]["nama"], "Anonim");
        assert_eq!(v["top"][1]["total"], 0.0);
        assert_eq!(v["top"][2]["total"], 1e13);
        assert_eq!(v["terbaru"][0]["tanggal"], "2026-12-17");
        assert!(clean(&json!({"top": 1})).is_err());
        assert!(clean(&json!([])).is_err());
    }

    #[test]
    fn file_contoh_di_repo_valid() {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Donasi/donatur.json");
        if let Ok(b) = fs::read(p) {
            let v = clean(&serde_json::from_slice(&b).unwrap()).unwrap();
            assert!(!v["profil"]["nama"].as_str().unwrap().is_empty());
        }
    }
}
