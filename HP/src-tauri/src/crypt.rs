//! Enkripsi opsional untuk data sinkron di JSON Telegram (kata sandi dipegang pengguna).
//!
//! Isi (`v`) tiap unit sinkron dienkripsi AES-256-GCM; kuncinya diturunkan dari kata sandi
//! dengan PBKDF2-HMAC-SHA256 (garam acak per dokumen, disimpan di `sb.enc.salt`).
//! `at`/`h`/`d` tetap terbaca supaya penggabungan "yang terbaru menang" tidak berubah.
//! Berkas ini SAMA PERSIS di PC dan HP. Kata sandi hilang = data terenkripsi tidak bisa dibuka.
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use serde_json::{json, Value};

const ITER: u32 = 100_000;
const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

pub type Key = [u8; 32];

pub fn new_salt() -> String {
    let mut s = [0u8; 16];
    let _ = getrandom::getrandom(&mut s);
    B64.encode(s)
}

pub fn derive(pass: &str, salt_b64: &str) -> Result<Key, String> {
    let salt = B64.decode(salt_b64).map_err(|_| "Garam enkripsi rusak".to_string())?;
    let mut k = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(pass.as_bytes(), &salt, ITER, &mut k);
    Ok(k)
}

fn seal_val(key: &Key, v: &Value) -> Result<Value, String> {
    let c = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
    let mut n = [0u8; 12];
    let _ = getrandom::getrandom(&mut n);
    let pt = serde_json::to_vec(v).map_err(|e| e.to_string())?;
    let ct = c.encrypt(Nonce::from_slice(&n), pt.as_ref()).map_err(|_| "Gagal mengenkripsi".to_string())?;
    Ok(json!({ "$enc": 1, "n": B64.encode(n), "c": B64.encode(ct) }))
}

fn open_val(key: &Key, v: &Value) -> Result<Value, String> {
    let c = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
    let n = B64.decode(v["n"].as_str().unwrap_or("")).map_err(|_| "Data terenkripsi rusak".to_string())?;
    let ct = B64.decode(v["c"].as_str().unwrap_or("")).map_err(|_| "Data terenkripsi rusak".to_string())?;
    if n.len() != 12 {
        return Err("Data terenkripsi rusak".into());
    }
    let pt = c.decrypt(Nonce::from_slice(&n), ct.as_ref()).map_err(|_| "Kata sandi salah".to_string())?;
    serde_json::from_slice(&pt).map_err(|_| "Data terenkripsi rusak".to_string())
}

pub fn is_enc(v: &Value) -> bool {
    v.get("$enc").is_some()
}

/// Enkripsi semua `v` di `units["u"]` yang belum terenkripsi.
pub fn seal_units(key: &Key, units: &mut Value) -> Result<(), String> {
    if let Some(m) = units.get_mut("u").and_then(|u| u.as_object_mut()) {
        for (_, r) in m.iter_mut() {
            if let Some(v) = r.get("v").cloned() {
                if !is_enc(&v) && !v.is_null() {
                    r["v"] = seal_val(key, &v)?;
                }
            }
        }
    }
    Ok(())
}

/// Buka semua `v` terenkripsi. Mengembalikan jumlah unit yang tidak bisa dibuka (kunci kosong/salah);
/// unit itu diberi `"locked": true` dan `v` dihapus supaya tidak merusak tampilan.
pub fn open_units(key: Option<&Key>, units: &mut Value) -> usize {
    let mut locked = 0;
    if let Some(m) = units.get_mut("u").and_then(|u| u.as_object_mut()) {
        for (_, r) in m.iter_mut() {
            let Some(v) = r.get("v").cloned() else { continue };
            if !is_enc(&v) {
                continue;
            }
            match key.and_then(|k| open_val(k, &v).ok()) {
                Some(p) => r["v"] = p,
                None => {
                    locked += 1;
                    r["locked"] = json!(true);
                    r.as_object_mut().map(|o| o.remove("v"));
                }
            }
        }
    }
    locked
}

/// Penanda untuk memeriksa kata sandi tanpa membuka data.
pub fn make_check(key: &Key) -> Result<Value, String> {
    seal_val(key, &json!("deckcraft"))
}
pub fn verify_check(key: &Key, check: &Value) -> bool {
    open_val(key, check).map(|v| v == json!("deckcraft")).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_and_wrong_pass() {
        let salt = new_salt();
        let k = derive("rahasia", &salt).unwrap();
        let mut u = json!({ "u": { "todos#1": { "at": 5, "h": "x", "v": { "text": "Beli semen" } }, "gone": { "at": 6, "d": true } } });
        seal_units(&k, &mut u).unwrap();
        assert!(is_enc(&u["u"]["todos#1"]["v"]));
        assert_eq!(u["u"]["todos#1"]["at"], 5, "at tetap terbaca untuk merge");
        assert!(!u.to_string().contains("Beli semen"));
        seal_units(&k, &mut u).unwrap(); // idempoten
        let bad = derive("salah", &salt).unwrap();
        let mut u2 = u.clone();
        assert_eq!(open_units(Some(&bad), &mut u2), 1);
        assert_eq!(u2["u"]["todos#1"]["locked"], true);
        assert_eq!(open_units(None, &mut u.clone()), 1);
        assert_eq!(open_units(Some(&k), &mut u), 0);
        assert_eq!(u["u"]["todos#1"]["v"]["text"], "Beli semen");
        let chk = make_check(&k).unwrap();
        assert!(verify_check(&k, &chk) && !verify_check(&bad, &chk));
    }
}
