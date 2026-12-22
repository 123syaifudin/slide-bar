//! Internet untuk alat Shop — tertutup secara bawaan, dibuka per alat dan per alamat.
//!
//! Alat menulis alamat yang dibutuhkannya di manifest (`"net": ["api.contoh.com"]`). Saat pertama
//! dipakai, pengguna ditanya; izinnya dicatat di `netGrants` dan bisa dicabut di Shop. Permintaan
//! dikerjakan di sini (bukan di halaman alat), jadi alat tetap tidak bisa menghubungi alamat lain:
//! daftar putih diperiksa lagi di sini, hanya HTTPS, tanpa kuki, pengalihan ke alamat lain ditolak,
//! dan alamat jaringan lokal tidak pernah boleh.

use std::{io::Read, sync::Arc, time::Duration};

use base64::Engine;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::store::Store;

const MAX: u64 = 8 * 1024 * 1024;

/// Nama host dari alamat https yang sah (huruf kecil), atau galat.
pub fn host_of(url: &str) -> Result<String, String> {
    let bad = || "Alamat harus https:// yang sah".to_string();
    if url.len() > 4000 || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(bad());
    }
    let rest = url.strip_prefix("https://").ok_or_else(bad)?;
    let auth = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    // tanpa "user@host" (penyamaran alamat) dan tanpa port khusus
    if auth.is_empty() || auth.contains('@') || auth.contains(':') {
        return Err(bad());
    }
    let h = auth.trim_end_matches('.').to_lowercase();
    let ok = h.contains('.') && h.len() <= 253 && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    let ip = h.chars().all(|c| c.is_ascii_digit() || c == '.');
    if !ok || ip || h.ends_with(".local") || h.ends_with(".internal") || h.ends_with(".localhost") {
        return Err(bad());
    }
    Ok(h)
}

/// `*.contoh.com` cocok dengan subdomain mana pun; selain itu harus sama persis.
pub fn host_allowed(host: &str, list: &Value) -> bool {
    list.as_array().into_iter().flatten().filter_map(|x| x.as_str()).any(|p| match p.strip_prefix("*.") {
        Some(base) if base.contains('.') => host.ends_with(&format!(".{}", base.to_lowercase())),
        _ => host == p.to_lowercase(),
    })
}

fn check(app: &AppHandle, id: &str, url: &str) -> Result<String, String> {
    let host = host_of(url)?;
    let st = app.state::<Arc<Store>>();
    if !st.with("exts", |v| host_allowed(&host, &v[id]["net"])) {
        return Err(format!("Alat ini tidak mendaftarkan alamat {host}"));
    }
    // izin berlaku untuk versi daftar alamat yang disetujui: alamat baru = ditanya lagi
    if !st.with("netGrants", |v| host_allowed(&host, &v[id])) {
        return Err(format!("IZIN:{host}"));
    }
    Ok(host)
}

/// Ambil data dari internet untuk alat `id`. Hasil: `{status, type, text}` atau `{status, type, data}`.
#[tauri::command(async)]
pub fn ext_fetch(app: AppHandle, id: String, url: String, method: Option<String>, body: Option<String>, binary: Option<bool>) -> Result<Value, String> {
    let host = check(&app, &id, &url)?;
    let method = method.unwrap_or_else(|| "GET".into()).to_uppercase();
    if !matches!(method.as_str(), "GET" | "POST") {
        return Err("Hanya GET dan POST".into());
    }
    let mut b = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout(Duration::from_secs(30)).redirects(0).https_only(true);
    if let Ok(tls) = native_tls::TlsConnector::new() {
        b = b.tls_connector(Arc::new(tls));
    }
    let agent = b.build();
    let mut at = url;
    let mut resp = None;
    for _ in 0..4 {
        let r = agent.request(&method, &at).set("User-Agent", "DeckCraft").set("Accept", "*/*");
        let r = match &body {
            Some(t) if method == "POST" => r.set("Content-Type", "application/json").send_string(t),
            _ => r.call(),
        };
        let r = match r {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(_) => return Err(format!("Tidak bisa menghubungi {host}")),
        };
        if (300..400).contains(&r.status()) {
            let to = r.header("Location").unwrap_or("");
            at = if to.starts_with('/') { format!("https://{}{to}", host_of(&at)?) } else { to.to_string() };
            check(&app, &id, &at)?; // pengalihan pun harus ke alamat yang diizinkan
            continue;
        }
        resp = Some(r);
        break;
    }
    let r = resp.ok_or("Terlalu banyak pengalihan")?;
    let (status, ctype) = (r.status(), r.content_type().to_string());
    let mut buf = Vec::new();
    r.into_reader().take(MAX + 1).read_to_end(&mut buf).map_err(|_| "Koneksi terputus".to_string())?;
    if buf.len() as u64 > MAX {
        return Err("Jawaban lebih dari 8 MB".into());
    }
    if binary.unwrap_or(false) || ctype.starts_with("image/") {
        return Ok(json!({ "status": status, "type": ctype, "data": format!("data:{ctype};base64,{}", base64::engine::general_purpose::STANDARD.encode(&buf)) }));
    }
    Ok(json!({ "status": status, "type": ctype, "text": String::from_utf8_lossy(&buf) }))
}

/// Buka tautan https di peramban bawaan pengguna.
#[tauri::command(async)]
pub fn open_url(app: AppHandle, url: String) -> Result<(), String> {
    host_of(&url)?;
    crate::open_item(app, url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_sah() {
        assert_eq!(host_of("https://API.Contoh.com/x?y").unwrap(), "api.contoh.com");
        for u in ["http://a.com", "https://user@evil.com/", "https://a.com:8080/", "https://192.168.1.1/", "https://localhost/", "https://pc.local/", "https://a.com\\@evil.com", "https:///x", "https://a b.com", "javascript:alert(1)", "file:///C:/x"] {
            let r = host_of(u);
            assert!(r.is_err() || r.as_deref() == Ok("a.com"), "{u} → {r:?}");
        }
        assert!(host_of("https://a.com\\@evil.com").is_ok_and(|h| h == "a.com"));
    }

    #[test]
    fn daftar_putih() {
        let l = json!(["api.github.com", "*.coingecko.com"]);
        assert!(host_allowed("api.github.com", &l) && host_allowed("api.coingecko.com", &l));
        assert!(!host_allowed("coingecko.com", &l) && !host_allowed("evilcoingecko.com", &l) && !host_allowed("github.com", &l));
        assert!(!host_allowed("a.com", &json!(["*.com"])) && !host_allowed("a.com", &Value::Null));
    }
}
