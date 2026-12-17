//! Terjemahan lewat layanan gratis MyMemory (tanpa daftar).
//! Hanya alat yang punya izin "translate" yang bisa memakainya, dan yang dikirim
//! hanya teks yang diminta pengguna. Teks panjang dipecah (maks ±450 byte per
//! permintaan, batas layanan 500 byte).

use serde_json::{json, Value};

use std::sync::atomic::{AtomicU8, Ordering};

/// 0 = belum tahu, 2 = layanan menolak "Autodetect" (pakai tebakan)
static AUTO: AtomicU8 = AtomicU8::new(0);

fn guess(to: &str) -> String {
    if to.starts_with("id") { "en".into() } else { "id".into() }
}

const API: &str = "https://api.mymemory.translated.net/get";
const CHUNK: usize = 450;
const MAX_TEXT: usize = 20_000;

fn enc(s: &str) -> String {
    s.bytes().map(|c| if c.is_ascii_alphanumeric() || b"-_.~".contains(&c) { (c as char).to_string() } else { format!("%{c:02X}") }).collect()
}

/// Pecah teks jadi potongan ≤ CHUNK byte, sebisanya di akhir kalimat/baris/kata.
pub fn split(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    // unit: kalimat (diakhiri . ! ? atau baris baru) beserta pemisahnya
    let mut units = vec![];
    let mut u = String::new();
    for ch in text.chars() {
        u.push(ch);
        if matches!(ch, '.' | '!' | '?' | '\n' | '。' | '؟') {
            units.push(std::mem::take(&mut u));
        }
    }
    if !u.is_empty() {
        units.push(u);
    }
    let push_long = |out: &mut Vec<String>, s: &str| {
        // kalimat terlalu panjang: pecah per kata, lalu per karakter bila perlu
        let mut part = String::new();
        for w in s.split_inclusive(' ') {
            if part.len() + w.len() > CHUNK && !part.is_empty() {
                out.push(std::mem::take(&mut part));
            }
            if w.len() > CHUNK {
                for c in w.chars() {
                    if part.len() + c.len_utf8() > CHUNK {
                        out.push(std::mem::take(&mut part));
                    }
                    part.push(c);
                }
            } else {
                part.push_str(w);
            }
        }
        if !part.is_empty() {
            out.push(part);
        }
    };
    for un in units {
        if cur.len() + un.len() <= CHUNK {
            cur.push_str(&un);
            continue;
        }
        if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if un.len() > CHUNK {
            push_long(&mut out, &un);
        } else {
            cur = un;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn call(q: &str, from: &str, to: &str, email: &str) -> Result<Value, String> {
    let src = if from == "auto" { "Autodetect" } else { from };
    let mut url = format!("{API}?q={}&langpair={}%7C{}", enc(q), enc(src), enc(to));
    if email.contains('@') && email.len() < 100 {
        url.push_str(&format!("&de={}", enc(email.trim())));
    }
    let resp = crate::update::agent().get(&url).call().map_err(|e| match e {
        ureq::Error::Status(429, _) => "Kuota terjemahan gratis hari ini sudah habis — coba lagi besok".to_string(),
        ureq::Error::Status(c, _) => format!("Layanan terjemahan menjawab {c}"),
        ureq::Error::Transport(_) => "Tidak ada koneksi internet".to_string(),
    })?;
    resp.into_json::<Value>().map_err(|_| "Jawaban layanan terjemahan tidak terbaca".to_string())
}

/// Terjemahkan satu potongan; mengembalikan (hasil, bahasa terdeteksi).
fn one(q: &str, from: &str, to: &str, email: &str) -> Result<(String, Option<String>), String> {
    let v = call(q, from, to, email)?;
    let status = v["responseStatus"].as_i64().or_else(|| v["responseStatus"].as_str().and_then(|s| s.parse().ok())).unwrap_or(200);
    let out = v["responseData"]["translatedText"].as_str().unwrap_or("").to_string();
    if v["quotaFinished"].as_bool() == Some(true) || out.contains("MYMEMORY WARNING") {
        return Err("Kuota terjemahan gratis hari ini sudah habis — coba lagi besok, atau isi email di pengaturan alat untuk kuota 10× lebih besar".into());
    }
    if status != 200 {
        let d = v["responseDetails"].as_str().unwrap_or("");
        return Err(if d.to_uppercase().contains("INVALID LANGUAGE") { "Pasangan bahasa ini tidak didukung".into() } else if d.is_empty() { format!("Gagal menerjemahkan (kode {status})") } else { format!("Gagal menerjemahkan: {d}") });
    }
    let det = v["responseData"]["detectedLanguage"].as_str().map(String::from).or_else(|| v["matches"][0]["source"].as_str().map(String::from));
    Ok((out, det))
}

#[tauri::command(async)]
pub fn translate_text(text: String, from: String, to: String, email: Option<String>) -> Result<Value, String> {
    let ok_lang = |l: &str| !l.is_empty() && l.len() <= 10 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !ok_lang(&from) || !ok_lang(&to) {
        return Err("Kode bahasa tidak valid".into());
    }
    if text.trim().is_empty() {
        return Ok(json!({ "text": "", "detected": null, "chars": 0 }));
    }
    if text.chars().count() > MAX_TEXT {
        return Err(format!("Teks terlalu panjang (maks {} karakter sekali terjemah)", MAX_TEXT));
    }
    let email = email.unwrap_or_default();
    // "Deteksi otomatis": bila layanan menolak Autodetect, tebak sederhana
    // (bahasa Indonesia bila tujuannya bukan Indonesia, selain itu Inggris).
    let mut from = from;
    if from == "auto" && AUTO.load(Ordering::Relaxed) == 2 {
        from = guess(&to);
    }
    let mut out = String::new();
    let mut detected = None;
    for part in split(&text) {
        // spasi/baris kosong di awal & akhir potongan dipertahankan apa adanya
        let lead: String = part.chars().take_while(|c| c.is_whitespace()).collect();
        let trail: String = part.chars().rev().take_while(|c| c.is_whitespace()).collect::<String>().chars().rev().collect();
        let core = part.trim();
        if core.is_empty() {
            out.push_str(&part);
            continue;
        }
        let (t, det) = match one(core, &from, &to, &email) {
            Err(e) if from == "auto" && !e.contains("Kuota") && !e.contains("koneksi") => {
                AUTO.store(2, Ordering::Relaxed);
                from = guess(&to);
                one(core, &from, &to, &email)?
            }
            r => r?,
        };
        if detected.is_none() {
            detected = det;
        }
        out.push_str(&lead);
        out.push_str(&t);
        out.push_str(&trail);
    }
    Ok(json!({ "text": out, "detected": detected, "chars": text.chars().count() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitting() {
        let short = "Halo dunia. Apa kabar?";
        assert_eq!(split(short), vec![short.to_string()]);
        let long = "Ini kalimat yang cukup panjang untuk diuji. ".repeat(40);
        let parts = split(&long);
        assert!(parts.len() > 1);
        assert!(parts.iter().all(|p| p.len() <= CHUNK), "{:?}", parts.iter().map(|p| p.len()).collect::<Vec<_>>());
        assert_eq!(parts.concat(), long, "tidak ada teks yang hilang");
        let word = "a".repeat(1200);
        let p2 = split(&word);
        assert!(p2.iter().all(|p| p.len() <= CHUNK) && p2.concat() == word);
        let uni = "日本語のテキスト。".repeat(80);
        let p3 = split(&uni);
        assert!(p3.iter().all(|p| p.len() <= CHUNK) && p3.concat() == uni);
        assert_eq!(enc("id|en"), "id%7Cen");
    }
}
