//! Terjemahan teks lewat layanan MyMemory (gratis, tanpa kunci). Teks panjang dipecah per kalimat.

use serde_json::{json, Value};

fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn chunks(text: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for piece in text.split_inclusive(['.', '!', '?', '\n']) {
        if !cur.is_empty() && cur.chars().count() + piece.chars().count() > max {
            out.push(std::mem::take(&mut cur));
        }
        if piece.chars().count() > max {
            let cs: Vec<char> = piece.chars().collect();
            for part in cs.chunks(max) {
                out.push(part.iter().collect());
            }
        } else {
            cur.push_str(piece);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

#[tauri::command(async)]
pub fn translate_text(text: String, from: String, to: String, email: Option<String>) -> Result<Value, String> {
    let text: String = text.chars().take(5000).collect();
    if text.trim().is_empty() {
        return Err("Tulis teks yang ingin diterjemahkan".into());
    }
    let ok_lang = |l: &str| l.len() <= 10 && l.chars().all(|c| c.is_ascii_alphabetic() || c == '-');
    if !ok_lang(&from) || !ok_lang(&to) {
        return Err("Kode bahasa tidak valid".into());
    }
    let src = if from == "auto" { "Autodetect".to_string() } else { from.clone() };
    let mut out = String::new();
    let mut detected: Option<String> = None;
    for part in chunks(&text, 450) {
        let mut url = format!("https://api.mymemory.translated.net/get?q={}&langpair={}%7C{}", enc(&part), enc(&src), enc(&to));
        if let Some(e) = email.as_deref().filter(|e| e.contains('@') && e.len() < 120) {
            url.push_str(&format!("&de={}", enc(e)));
        }
        let v: Value = crate::update::agent().get(&url).call().map_err(|e| format!("OFFLINE: {e}"))?.into_json().map_err(|e| e.to_string())?;
        let status = v["responseStatus"].as_i64().or(v["responseStatus"].as_str().and_then(|s| s.parse().ok())).unwrap_or(200);
        if status == 429 {
            return Err("Batas harian layanan terjemahan tercapai. Isi email di pengaturan alat untuk menambah kuota, atau coba lagi besok.".into());
        }
        if status != 200 {
            return Err(format!("Layanan terjemahan menolak: {}", v["responseDetails"].as_str().unwrap_or("galat")));
        }
        let t = v["responseData"]["translatedText"].as_str().unwrap_or("");
        out.push_str(t);
        if detected.is_none() {
            detected = v["responseData"]["detectedLanguage"].as_str().map(|s| s.split('-').next().unwrap_or(s).to_lowercase());
        }
    }
    Ok(json!({ "text": out.trim(), "detected": if from == "auto" { detected } else { None }, "chars": text.chars().count() }))
}
