//! Asisten AI — memakai kunci atau model milik pengguna sendiri. DeckCraft tidak punya server perantara.
//!
//! - Kunci API disimpan di berkas tersendiri, terenkripsi DPAPI (hanya akun Windows ini yang bisa
//!   membukanya), tidak pernah dikirim ke tampilan, tidak ikut sinkron, cadangan, atau laporan diagnostik.
//! - Ollama dan LM Studio (`127.0.0.1`) berjalan sepenuhnya di laptop, tanpa internet dan tanpa kunci.
//! - Jawaban dialirkan per potong lewat `Channel`, jadi tidak ada penumpukan di memori.

use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use base64::Engine;
use serde_json::{json, Value};
use tauri::{ipc::Channel, AppHandle, Manager};

/// Nomor permintaan yang dibatalkan: permintaan dengan nomor ≤ ini berhenti membaca.
static CANCEL: AtomicU64 = AtomicU64::new(0);

/// (id, alamat dasar, butuh kunci)
const PROVIDERS: &[(&str, &str, bool)] = &[
    ("openai", "https://api.openai.com/v1", true),
    ("anthropic", "https://api.anthropic.com/v1", true),
    ("gemini", "https://generativelanguage.googleapis.com/v1beta/openai", true),
    ("groq", "https://api.groq.com/openai/v1", true),
    ("openrouter", "https://openrouter.ai/api/v1", true),
    ("ollama", "http://127.0.0.1:11434/v1", false),
    ("lmstudio", "http://127.0.0.1:1234/v1", false),
];

fn provider(id: &str) -> Result<(&'static str, bool), String> {
    PROVIDERS.iter().find(|p| p.0 == id).map(|p| (p.1, p.2)).ok_or_else(|| "Layanan AI tidak dikenal".into())
}

/* ---------------- Kunci ---------------- */

fn key_file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("ai-kunci.dat"))
}

fn keys(app: &AppHandle) -> BTreeMap<String, String> {
    key_file(app)
        .ok()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| crate::rahasia::dpapi(&b, false))
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Simpan (atau hapus bila kosong) kunci satu layanan. Kunci tidak pernah dikembalikan ke tampilan.
#[tauri::command(async)]
pub fn ai_key_set(app: AppHandle, provider_id: String, key: String) -> Result<(), String> {
    provider(&provider_id)?;
    let key = key.trim().to_string();
    if key.len() > 400 || key.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Bentuk kunci tidak benar".into());
    }
    let mut k = keys(&app);
    if key.is_empty() {
        k.remove(&provider_id);
    } else {
        k.insert(provider_id, key);
    }
    let p = key_file(&app)?;
    if k.is_empty() {
        let _ = std::fs::remove_file(p);
        return Ok(());
    }
    let enc = crate::rahasia::dpapi(&serde_json::to_vec(&k).map_err(|e| e.to_string())?, true).ok_or("Kunci tidak bisa diamankan")?;
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(p, enc).map_err(|e| format!("Gagal menyimpan: {e}"))
}

/// Layanan mana yang siap dipakai (tanpa isi kuncinya).
#[tauri::command(async)]
pub fn ai_status(app: AppHandle) -> Value {
    let k = keys(&app);
    Value::Object(PROVIDERS.iter().map(|(id, _, need)| (id.to_string(), json!({ "key": k.contains_key(*id), "local": !need }))).collect())
}

/* ---------------- Permintaan ---------------- */

fn agent(local: bool, wait: u64) -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(if local { 2 } else { 12 }))
        .timeout_read(Duration::from_secs(wait))
        .redirects(0);
    if !local {
        b = b.https_only(true);
        if let Ok(t) = native_tls::TlsConnector::new() {
            b = b.tls_connector(std::sync::Arc::new(t));
        }
    }
    b.build()
}

fn auth(r: ureq::Request, id: &str, key: &str) -> ureq::Request {
    match id {
        "anthropic" => r.set("x-api-key", key).set("anthropic-version", "2023-06-01"),
        _ if key.is_empty() => r,
        _ => r.set("Authorization", &format!("Bearer {key}")),
    }
}

/// Pesan galat yang bisa ditindaklanjuti; isi kunci tidak pernah ikut.
fn explain(e: ureq::Error, id: &str, key: &str) -> String {
    match e {
        ureq::Error::Status(c, r) => {
            let mut t = String::new();
            let _ = r.into_reader().take(20_000).read_to_string(&mut t);
            let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
            let v = if v.is_array() { v[0].clone() } else { v };
            let d = v["error"]["message"].as_str().or(v["error"].as_str()).or(v["message"].as_str()).unwrap_or("").chars().take(300).collect::<String>();
            let d = if key.len() > 6 { d.replace(key, "•••") } else { d };
            match c {
                401 | 403 => "Kunci API ditolak. Periksa kunci di Pengaturan asisten.".into(),
                402 | 429 => format!("Kuota atau batas layanan AI tercapai. {d}").trim().to_string(),
                404 => format!("Model tidak ditemukan. {d}").trim().to_string(),
                _ => format!("Layanan AI menjawab {c}: {d}"),
            }
        }
        _ if !provider(id).map(|p| p.1).unwrap_or(true) => "Model lokal tidak menjawab. Pastikan Ollama atau LM Studio sedang berjalan.".into(),
        _ => "Tidak bisa menghubungi layanan AI. Periksa internet.".into(),
    }
}

/// Daftar model yang bisa dipakai akun ini, langsung dari layanannya (jadi tidak pernah usang).
#[tauri::command]
pub async fn ai_models(app: AppHandle, provider_id: String) -> Result<Vec<String>, String> {
    aside(move || models_now(app, provider_id)).await
}

/// Menunggu layanan AI bisa lama. Jalankan di thread tersendiri supaya pekerja runtime, yang juga
/// membuka panel dan Pengaturan, tidak pernah ikut tertahan.
async fn aside<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn models_now(app: AppHandle, provider_id: String) -> Result<Vec<String>, String> {
    let (base, need) = provider(&provider_id)?;
    let key = keys(&app).remove(&provider_id).unwrap_or_default();
    if need && key.is_empty() {
        return Err("Isi kunci API dulu".into());
    }
    let r = auth(agent(!need, 15).get(&format!("{base}/models{}", if provider_id == "anthropic" { "?limit=100" } else { "" })), &provider_id, &key);
    let v: Value = r.call().map_err(|e| explain(e, &provider_id, &key))?.into_json().map_err(|_| "Jawaban layanan AI tidak terbaca".to_string())?;
    Ok(model_ids(&v))
}

fn model_ids(v: &Value) -> Vec<String> {
    // yang jelas bukan model obrolan disembunyikan
    const NOT: &[&str] = &["embed", "whisper", "tts", "dall-e", "moderation", "image", "audio", "realtime", "transcribe", "rerank", "guard", "sora", "imagen", "veo", "aqa"];
    let mut l: Vec<String> = v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str())
        .map(|s| s.trim_start_matches("models/").to_string())
        .filter(|s| !s.is_empty() && s.len() < 160 && !NOT.iter().any(|n| s.to_lowercase().contains(n)))
        .collect();
    l.sort();
    l.dedup();
    l
}

/// Susun isi permintaan. `messages` = `[{role, text, image?}]` (`image` = data URL).
fn body(id: &str, model: &str, system: &str, messages: &[Value]) -> Value {
    let img = |m: &Value| m["image"].as_str().filter(|s| s.starts_with("data:image/")).map(str::to_string);
    let role = |m: &Value| if m["role"].as_str() == Some("assistant") { "assistant" } else { "user" };
    let text = |m: &Value| m["text"].as_str().unwrap_or("").to_string();
    if id == "anthropic" {
        let ms: Vec<Value> = messages
            .iter()
            .map(|m| {
                let mut c = vec![];
                if let Some((mime, data)) = img(m).as_deref().and_then(|s| s.strip_prefix("data:")).and_then(|s| s.split_once(";base64,")) {
                    c.push(json!({ "type": "image", "source": { "type": "base64", "media_type": mime, "data": data } }));
                }
                c.push(json!({ "type": "text", "text": text(m) }));
                json!({ "role": role(m), "content": c })
            })
            .collect();
        return json!({ "model": model, "max_tokens": 4096, "system": system, "messages": ms, "stream": true });
    }
    let mut ms = vec![json!({ "role": "system", "content": system })];
    ms.extend(messages.iter().map(|m| match img(m) {
        Some(u) => json!({ "role": role(m), "content": [{ "type": "text", "text": text(m) }, { "type": "image_url", "image_url": { "url": u } }] }),
        None => json!({ "role": role(m), "content": text(m) }),
    }));
    json!({ "model": model, "messages": ms, "stream": true })
}

/// Potongan teks dari satu baris SSE. `None` = baris lain; `Err` = galat dari layanan.
fn delta(line: &str) -> Result<Option<String>, String> {
    let Some(d) = line.strip_prefix("data:").map(str::trim) else { return Ok(None) };
    if d.is_empty() || d == "[DONE]" {
        return Ok(None);
    }
    let Ok(v) = serde_json::from_str::<Value>(d) else { return Ok(None) };
    if let Some(e) = v["error"]["message"].as_str().or(v["error"].as_str()) {
        return Err(e.chars().take(300).collect());
    }
    Ok(v["choices"][0]["delta"]["content"].as_str().or(v["delta"]["text"].as_str()).filter(|s| !s.is_empty()).map(str::to_string))
}

/// Kirim percakapan; potongan jawaban mengalir lewat `on`. Mengembalikan `true` bila selesai utuh.
#[tauri::command]
pub async fn ai_chat(app: AppHandle, req: u64, provider_id: String, model: String, system: String, messages: Vec<Value>, on: Channel<String>) -> Result<bool, String> {
    aside(move || chat_now(app, req, provider_id, model, system, messages, on)).await
}

fn chat_now(app: AppHandle, req: u64, provider_id: String, model: String, system: String, messages: Vec<Value>, on: Channel<String>) -> Result<bool, String> {
    let (base, need) = provider(&provider_id)?;
    let key = keys(&app).remove(&provider_id).unwrap_or_default();
    if need && key.is_empty() {
        return Err("Isi kunci API dulu".into());
    }
    if model.trim().is_empty() {
        return Err("Pilih model dulu".into());
    }
    let path = if provider_id == "anthropic" { "messages" } else { "chat/completions" };
    // model lokal bisa lama memuat sebelum kata pertama keluar
    let r = auth(agent(!need, if need { 90 } else { 300 }).post(&format!("{base}/{path}")), &provider_id, &key);
    let resp = r.send_json(body(&provider_id, &model, &system, &messages)).map_err(|e| explain(e, &provider_id, &key))?;
    let mut rd = BufReader::new(resp.into_reader().take(16 * 1024 * 1024));
    let mut line = Vec::new();
    loop {
        if CANCEL.load(Ordering::Relaxed) >= req {
            return Ok(false);
        }
        line.clear();
        match rd.read_until(b'\n', &mut line) {
            Ok(0) => return Ok(true),
            Ok(_) => {
                if let Some(t) = delta(String::from_utf8_lossy(&line).trim_end())? {
                    if on.send(t).is_err() {
                        return Ok(false); // jendelanya sudah ditutup
                    }
                }
            }
            Err(_) => return Err("Koneksi terputus".into()),
        }
    }
}

#[tauri::command]
pub fn ai_cancel(req: u64) {
    CANCEL.fetch_max(req, Ordering::Relaxed);
}

/// Gambar diperkecil sebelum dikirim ke layanan AI: hemat kuota dan memori.
#[tauri::command(async)]
pub fn ai_image(path: String) -> Result<String, String> {
    let b = std::fs::read(&path).map_err(|_| "Berkas tidak ditemukan".to_string())?;
    if b.len() > 40 * 1024 * 1024 {
        return Err("Gambar terlalu besar".into());
    }
    let img = image::load_from_memory(&b).map_err(|_| "Bukan gambar yang dikenali".to_string())?;
    let img = if img.width().max(img.height()) > 1400 { img.thumbnail(1400, 1400) } else { img };
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img.to_rgb8()).write_to(&mut out, image::ImageFormat::Jpeg).map_err(|e| e.to_string())?;
    Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(out.into_inner())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn potongan_sse() {
        assert_eq!(delta(r#"data: {"choices":[{"delta":{"content":"Halo"}}]}"#).unwrap().as_deref(), Some("Halo"));
        assert_eq!(delta(r#"data: {"type":"content_block_delta","delta":{"type":"text_delta","text":" dunia"}}"#).unwrap().as_deref(), Some(" dunia"));
        for l in ["data: [DONE]", "event: ping", "", ": komentar", r#"data: {"choices":[{"delta":{}}]}"#, r#"data: {"choices":[]}"#] {
            assert_eq!(delta(l).unwrap(), None, "{l}");
        }
        assert!(delta(r#"data: {"error":{"message":"penuh"}}"#).is_err());
    }

    #[test]
    fn bentuk_permintaan() {
        let m = [json!({"role":"user","text":"apa ini","image":"data:image/png;base64,QUJD"})];
        let a = body("anthropic", "m", "s", &m);
        assert_eq!(a["messages"][0]["content"][0]["source"]["media_type"], "image/png");
        assert_eq!(a["messages"][0]["content"][0]["source"]["data"], "QUJD");
        assert_eq!(a["system"], "s");
        let o = body("openai", "m", "s", &m);
        assert_eq!(o["messages"][0]["role"], "system");
        assert_eq!(o["messages"][1]["content"][1]["image_url"]["url"], "data:image/png;base64,QUJD");
        assert_eq!(model_ids(&json!({"data":[{"id":"models/gemini-x"},{"id":"text-embedding-3"},{"id":"a"}]})), ["a", "gemini-x"]);
    }

    /// Server tiruan di komputer sendiri: aliran jawaban dibaca utuh lewat HTTP sungguhan.
    #[test]
    fn aliran_http() {
        use std::io::Write;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            // baca permintaan sampai habis: menutup sambungan dengan sisa data membuat sistem
            // mengirim "connection reset", dan jawabannya bisa hilang di tengah jalan
            let (mut req, mut b) = (Vec::new(), [0u8; 1024]);
            loop {
                let n = s.read(&mut b).unwrap();
                req.extend_from_slice(&b[..n]);
                let t = String::from_utf8_lossy(&req).to_lowercase();
                let done = t.split_once("\r\n\r\n").is_some_and(|(h, isi)| {
                    let len = h.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                    isi.len() >= len
                });
                if n == 0 || done {
                    break;
                }
            }
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
            for w in ["Satu", " dua", " tiga"] {
                let _ = s.write_all(format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{w}\"}}}}]}}\n\n").as_bytes());
                let _ = s.flush();
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = s.write_all(b"data: [DONE]\n\n");
        });
        let r = agent(true, 5).post(&format!("http://127.0.0.1:{port}/v1/chat/completions")).send_json(body("ollama", "m", "s", &[json!({"role":"user","text":"x"})])).unwrap();
        let mut out = String::new();
        for l in BufReader::new(r.into_reader()).lines() {
            if let Some(t) = delta(&l.unwrap()).unwrap() {
                out += &t;
            }
        }
        assert_eq!(out, "Satu dua tiga");
    }
}
