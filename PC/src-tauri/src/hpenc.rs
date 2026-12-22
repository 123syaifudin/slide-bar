//! Pengaman halaman HP: semua isi (foto, teks, kendali) dienkripsi ChaCha20-Poly1305.
//!
//! Peramban menolak https tanpa sertifikat resmi, jadi halamannya tetap lewat http. Kuncinya ada di
//! belakang tanda `#` pada kode QR; bagian itu tidak pernah dikirim peramban ke jaringan. Orang di
//! WiFi yang sama hanya melihat data acak, dan tidak bisa mengirim perintah tanpa memindai QR.
//! Batasnya: penyerang yang mampu MENGGANTI lalu lintas (bukan hanya mengintip) bisa mengubah
//! halamannya sendiri. Untuk itu tetap pakai jaringan yang dipercaya.
//!
//! Pesan: nonce 12 byte + sandi. Isi: panjang JSON (u32 LE) + JSON + data biner.

use std::{
    collections::HashSet,
    sync::{Mutex, OnceLock},
};

use base64::Engine;
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    ChaCha20Poly1305, Nonce,
};
use serde_json::Value;

pub type Key = [u8; 32];

pub fn key_text(k: &Key) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(k)
}

pub fn key_parse(s: &str) -> Option<Key> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).ok()?.try_into().ok()
}

/// Buka pesan dari HP → (nonce, JSON, data biner). `None` = kunci salah atau pesan diubah.
pub fn open(k: &Key, msg: &[u8]) -> Option<([u8; 12], Value, Vec<u8>)> {
    let (n, ct) = msg.split_at_checked(12)?;
    let mut p = ChaCha20Poly1305::new(k.into()).decrypt(Nonce::from_slice(n), Payload { msg: ct, aad: b"hp>pc" }).ok()?;
    let len = u32::from_le_bytes(p.get(..4)?.try_into().ok()?) as usize;
    let v = serde_json::from_slice(p.get(4..4usize.checked_add(len)?)?).ok()?;
    p.drain(..4 + len);
    Some((n.try_into().ok()?, v, p))
}

/// Tutup jawaban; terikat pada nonce permintaannya, jadi jawaban lama tidak bisa diputar ulang.
pub fn seal(k: &Key, req: &[u8; 12], v: &Value, bin: &[u8]) -> Vec<u8> {
    let mut n = [0u8; 12];
    let _ = getrandom::getrandom(&mut n);
    let j = v.to_string();
    let mut p = Vec::with_capacity(4 + j.len() + bin.len());
    p.extend_from_slice(&(j.len() as u32).to_le_bytes());
    p.extend_from_slice(j.as_bytes());
    p.extend_from_slice(bin);
    let aad = [b"pc>hp".as_slice(), req].concat();
    let ct = ChaCha20Poly1305::new(k.into()).encrypt(Nonce::from_slice(&n), Payload { msg: &p, aad: &aad }).unwrap_or_default();
    [n.as_slice(), &ct].concat()
}

/// Tolak pesan yang direkam lalu dikirim ulang. Sesi berganti tiap aplikasi dinyalakan.
struct Seen {
    session: String,
    nonces: HashSet<[u8; 12]>,
}

fn seen() -> &'static Mutex<Seen> {
    static S: OnceLock<Mutex<Seen>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Seen { session: fresh(), nonces: HashSet::new() }))
}

fn fresh() -> String {
    let mut b = [0u8; 12];
    let _ = getrandom::getrandom(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

pub enum Gate {
    Ok,
    /// HP belum tahu sesi sekarang: kirim ulang dengan sesi ini.
    Session(String),
    Replay,
}

pub fn gate(session: &str, nonce: &[u8; 12]) -> Gate {
    let mut s = seen().lock().unwrap_or_else(|e| e.into_inner());
    if s.nonces.len() > 100_000 {
        *s = Seen { session: fresh(), nonces: HashSet::new() };
    }
    if s.session != session {
        return Gate::Session(s.session.clone());
    }
    if s.nonces.insert(*nonce) {
        Gate::Ok
    } else {
        Gate::Replay
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn from_phone(k: &Key, n: [u8; 12], v: Value, bin: &[u8]) -> Vec<u8> {
        let j = v.to_string();
        let p = [&(j.len() as u32).to_le_bytes()[..], j.as_bytes(), bin].concat();
        [&n[..], &ChaCha20Poly1305::new(k.into()).encrypt(Nonce::from_slice(&n), Payload { msg: &p, aad: b"hp>pc" }).unwrap()].concat()
    }

    #[test]
    fn hanya_kunci_yang_benar_dan_pesan_utuh() {
        let (k, n) = ([7u8; 32], [1u8; 12]);
        let m = from_phone(&k, n, json!({ "op": "text", "text": "rahasia" }), b"\x01\x02");
        assert!(!m.windows(7).any(|w| w == b"rahasia"));
        let (n2, v, b) = open(&k, &m).unwrap();
        assert_eq!((n2, v["text"].as_str(), b), (n, Some("rahasia"), vec![1, 2]));
        assert!(open(&[8u8; 32], &m).is_none());
        for i in [0, 12, m.len() - 1] {
            let mut x = m.clone();
            x[i] ^= 1;
            assert!(open(&k, &x).is_none(), "byte {i}");
        }
        for l in 0..30 {
            assert!(open(&k, &m[..l]).is_none());
        }
        // jawaban laptop tidak bisa dipantulkan kembali sebagai permintaan
        assert!(open(&k, &seal(&k, &n, &json!({}), b"")).is_none());
        // panjang JSON bohong tidak membuat aplikasi jatuh
        let bad = [&n[..], &ChaCha20Poly1305::new((&k).into()).encrypt(Nonce::from_slice(&n), Payload { msg: b"\xff\xff\xff\xff{}", aad: b"hp>pc" }).unwrap()].concat();
        assert!(open(&k, &bad).is_none());
    }

    #[test]
    fn pesan_rekaman_ditolak() {
        let Gate::Session(s) = gate("salah", &[1; 12]) else { panic!() };
        assert!(matches!(gate(&s, &[1; 12]), Gate::Ok));
        assert!(matches!(gate(&s, &[1; 12]), Gate::Replay));
        assert!(matches!(gate(&s, &[2; 12]), Gate::Ok));
    }

    #[test]
    fn kunci_bolak_balik() {
        let k = [255u8; 32];
        assert_eq!(key_parse(&key_text(&k)), Some(k));
        assert!(key_parse("pendek").is_none());
    }
}
