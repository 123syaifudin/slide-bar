//! Slide Bar Lite — inti aplikasi HP.
//!
//! Semua data lewat bot Telegram milik pengguna (bot & grup yang sama dengan TeCloud di PC):
//! - data sinkron (to-do, catatan, snippet, data alat) ada di berkas indeks yang di-pin bot,
//!   kolom "sb" — digabung per unit, yang paling baru menang (sama persis dengan versi PC);
//! - foto/berkas dikirim ke grup, lalu pesan hasil kirimnya "dititipkan" di kolom "inbox"
//!   indeks supaya TeCloud di PC memasukkannya ke galeri (bot tidak menerima pesannya sendiri).
//! HP TIDAK memanggil getUpdates, supaya tidak berebut pesan dengan PC.

mod report;
mod crypt;
mod indeks;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State};

const INDEX_NAME: &str = "tecloud-index.json";
const TOMB_MS: i64 = 30 * 86400 * 1000;
const MAX_FILE: usize = 48 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Pair {
    pub token: String,
    pub chat: i64,
    #[serde(default)]
    pub bot: String,
    #[serde(default)]
    pub bot_id: i64,
    #[serde(default)]
    pub title: String,
    /// Kata sandi enkripsi sinkron (opsional); tersimpan di folder privat aplikasi.
    #[serde(default)]
    pub enc: String,
}

#[derive(Default)]
pub struct Lite {
    pair: Mutex<Option<Pair>>,
    /// m → (file_id, file_id thumbnail, ukuran) dari galeri terakhir
    files: Mutex<std::collections::HashMap<i64, (String, String, u64)>>,
    /// satu tulis indeks pada satu waktu
    write: Mutex<()>,
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/* ---------------- Telegram ---------------- */

fn base() -> String {
    std::env::var("SB_TG_API").unwrap_or_else(|_| "https://api.telegram.org".into())
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).timeout(Duration::from_secs(120)).build()
}

/// Token tidak pernah ikut di pesan galat.
fn hide(s: String, token: &str) -> String {
    if token.is_empty() {
        s
    } else {
        s.replace(token, "•••")
    }
}

fn parse_reply(r: Result<ureq::Response, ureq::Error>, token: &str) -> Result<Value, String> {
    let v: Value = match r {
        Ok(resp) => resp.into_json().map_err(|e| hide(e.to_string(), token))?,
        Err(ureq::Error::Status(code, resp)) => {
            let v: Value = resp.into_json().unwrap_or(Value::Null);
            let d = v["description"].as_str().unwrap_or("").to_string();
            return Err(match code {
                401 | 404 => "Kode sambung tidak berlaku lagi. Scan ulang QR dari Slide Bar PC.".into(),
                413 => "Berkas terlalu besar untuk bot Telegram (maks. 50 MB)".into(),
                429 => "Telegram meminta jeda sebentar. Coba lagi beberapa detik lagi.".into(),
                _ => hide(format!("Telegram: {d}"), token),
            });
        }
        Err(e) => return Err(format!("OFFLINE: {}", hide(e.to_string(), token))),
    };
    if v["ok"].as_bool() == Some(true) {
        Ok(v["result"].clone())
    } else {
        Err(hide(format!("Telegram: {}", v["description"].as_str().unwrap_or("galat")), token))
    }
}

fn call(token: &str, method: &str, params: Value) -> Result<Value, String> {
    let url = format!("{}/bot{}/{}", base(), token, method);
    parse_reply(agent().post(&url).send_json(params), token)
}

fn boundary() -> String {
    format!("----slidebarlite{:x}", now_ms())
}

/// Badan multipart dengan beberapa berkas: (kolom, nama berkas, isi).
fn multipart(fields: &[(&str, String)], files: &[(String, String, Vec<u8>)]) -> (String, Vec<u8>) {
    let b = boundary();
    let mut body = Vec::new();
    for (k, v) in fields {
        body.extend_from_slice(format!("--{b}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
    }
    for (k, name, data) in files {
        let safe: String = name.chars().map(|c| if c == '"' || c == '\r' || c == '\n' { '_' } else { c }).collect();
        body.extend_from_slice(format!("--{b}\r\nContent-Disposition: form-data; name=\"{k}\"; filename=\"{safe}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
        body.extend_from_slice(data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{b}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={b}"), body)
}

fn upload(token: &str, method: &str, fields: &[(&str, String)], files: &[(String, String, Vec<u8>)]) -> Result<Value, String> {
    let (ct, body) = multipart(fields, files);
    let url = format!("{}/bot{}/{}", base(), token, method);
    parse_reply(agent().post(&url).set("Content-Type", &ct).send_bytes(&body), token)
}

fn download(token: &str, file_id: &str) -> Result<Vec<u8>, String> {
    let f = call(token, "getFile", json!({ "file_id": file_id }))?;
    let path = f["file_path"].as_str().ok_or("Berkas tidak tersedia")?;
    let url = format!("{}/file/bot{}/{}", base(), token, path);
    let resp = agent().get(&url).call().map_err(|e| format!("OFFLINE: {}", hide(e.to_string(), token)))?;
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut resp.into_reader().take(64 * 1024 * 1024), &mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

use std::io::Read as _;

/* ---------------- Gabung data (sama dengan sb_merge di PC) ---------------- */

pub fn sb_merge(dst: &mut Value, src: &Value, now: i64) -> bool {
    let Some(su) = src.get("u").and_then(|u| u.as_object()) else { return false };
    if !dst.is_object() {
        *dst = json!({});
    }
    if !dst["u"].is_object() {
        dst["u"] = json!({});
    }
    let du = dst["u"].as_object_mut().unwrap();
    let mut changed = false;
    for (k, r) in su {
        if k.is_empty() || k.len() > 300 || !r.is_object() {
            continue;
        }
        let rat = r["at"].as_i64().unwrap_or(0);
        if r["d"].as_bool() == Some(true) && now - rat > TOMB_MS {
            continue;
        }
        let win = match du.get(k) {
            None => true,
            Some(l) => {
                let lat = l["at"].as_i64().unwrap_or(0);
                rat > lat || (rat == lat && r["h"].as_str().unwrap_or("") > l["h"].as_str().unwrap_or(""))
            }
        };
        if win {
            du.insert(k.clone(), r.clone());
            changed = true;
        }
    }
    let before = du.len();
    du.retain(|_, v| !(v["d"].as_bool() == Some(true) && now - v["at"].as_i64().unwrap_or(0) > TOMB_MS));
    changed || du.len() != before
}

/* ---------------- Kode sambung dari QR ---------------- */

/// "slidebar://pair?v=1&t=<token>&c=<chat>" → (token, chat)
pub fn parse_pair(text: &str) -> Result<(String, i64), String> {
    let q = text.trim().strip_prefix("slidebar://pair?").ok_or("Ini bukan QR Slide Bar. Buka Pengaturan › Cadangan & sinkron › Sambung HP di PC.")?;
    let (mut t, mut c) = (String::new(), 0i64);
    for kv in q.split('&') {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        match k {
            "t" => t = v.to_string(),
            "c" => c = v.parse().unwrap_or(0),
            _ => {}
        }
    }
    let (id, secret) = t.split_once(':').ok_or("QR rusak")?;
    if id.is_empty() || !id.chars().all(|ch| ch.is_ascii_digit()) || secret.len() < 20 || !secret.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-') || c == 0 {
        return Err("QR rusak — buat ulang dari Slide Bar PC".into());
    }
    Ok((t, c))
}

/* ---------------- Kode sambung pendek (LAN) ---------------- */

const CODE_ALPHA: &[u8] = b"23456789ABCDEFGHJKMNPQRSTVWXYZ";

/// "HHHHP-SSSSSS" → (oktet3, oktet4, indeks port, rahasia)
pub fn parse_short(text: &str) -> Option<(u8, u8, u16, String)> {
    let t: String = text.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>().to_ascii_uppercase();
    if t.len() != 11 || !t.bytes().all(|c| CODE_ALPHA.contains(&c)) {
        return None;
    }
    let mut n: u32 = 0;
    for c in t.bytes().take(4) {
        n = n * 30 + CODE_ALPHA.iter().position(|x| *x == c)? as u32;
    }
    if n > 65535 {
        return None;
    }
    let port_ix = CODE_ALPHA.iter().position(|x| *x == t.as_bytes()[4])? as u16;
    if port_ix > 9 {
        return None;
    }
    Some(((n / 256) as u8, (n % 256) as u8, port_ix, t[5..].to_string()))
}

fn my_ipv4() -> Option<[u8; 4]> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?;
    match s.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(v) => Some(v.octets()),
        _ => None,
    }
}

/// Minta teks sambung ke PC di jaringan Wi-Fi yang sama memakai kode pendek.
fn resolve_short(code: &str) -> Result<String, String> {
    let (c, d, pix, secret) = parse_short(code).ok_or("Kode tidak valid. Contoh: 4K7M3-X9PQ2R")?;
    let me = my_ipv4().ok_or("HP belum terhubung ke Wi-Fi")?;
    let url = format!("http://{}.{}.{}.{}:{}/p?c={}", me[0], me[1], c, d, 47831 + pix, secret);
    let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(4)).build();
    match agent.get(&url).call() {
        Ok(r) => {
            let v: Value = r.into_json().map_err(|_| "Jawaban PC tidak dikenali".to_string())?;
            v["pair"].as_str().map(str::to_string).ok_or("Jawaban PC tidak dikenali".into())
        }
        Err(ureq::Error::Status(403, _)) => Err("Kode salah atau sudah kedaluwarsa. Buat kode baru di PC.".into()),
        Err(_) => Err("PC tidak ditemukan. Pastikan HP dan PC di Wi-Fi yang sama dan kode belum kedaluwarsa (10 menit).".into()),
    }
}

/* ---------------- Simpanan lokal ---------------- */

fn pair_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("pair.json"))
}

fn load_pair(app: &AppHandle, st: &Lite) -> Option<Pair> {
    let mut g = st.pair.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        *g = pair_path(app).ok().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok());
    }
    g.clone()
}

fn need(app: &AppHandle, st: &Lite) -> Result<Pair, String> {
    load_pair(app, st).ok_or_else(|| "SETUP: Sambungkan dulu dengan PC (scan QR)".to_string())
}

/* ---------------- Indeks TeCloud ---------------- */

/// Salinan indeks terakhir, dengan file_unique_id-nya.
static INDEX_CACHE: Mutex<Option<(String, Arc<Value>)>> = Mutex::new(None);
static PARTS: std::sync::LazyLock<indeks::Cache> = std::sync::LazyLock::new(indeks::Cache::default);
/// Perangkat lain menulis indeks di saat yang sama: baca ulang lalu terapkan lagi.
const CLASH: &str = "Perangkat lain sedang menyimpan. Coba lagi sebentar.";

/// (pesan yang di-pin, file_unique_id, file_id). Pesan 0 = belum ada indeks.
fn pinned(p: &Pair) -> Result<(i64, String, String), String> {
    let c = call(&p.token, "getChat", json!({ "chat_id": p.chat }))?;
    let pin = &c["pinned_message"];
    let doc = &pin["document"];
    let mine = p.bot_id == 0 || pin["from"]["id"].as_i64() == Some(p.bot_id);
    if doc["file_name"].as_str() != Some(INDEX_NAME) || !mine {
        return Ok((0, String::new(), String::new()));
    }
    Ok((pin["message_id"].as_i64().unwrap_or(0), doc["file_unique_id"].as_str().unwrap_or("").into(), doc["file_id"].as_str().unwrap_or("").into()))
}

fn read_full(p: &Pair) -> Result<(i64, String, Arc<Value>), String> {
    let (id, uniq, file) = pinned(p)?;
    if id == 0 {
        return Ok((0, uniq, Arc::new(json!({ "tecloud": 1, "chat": p.chat, "items": [], "folders": [] }))));
    }
    // Indeks yang sama (file_unique_id tidak berubah) tidak diunduh ulang → sinkron jauh lebih cepat dan hemat data.
    if !uniq.is_empty() {
        if let Some((u, v)) = INDEX_CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if *u == uniq {
                return Ok((id, uniq, v.clone()));
            }
        }
    }
    let head: Value = serde_json::from_slice(&download(&p.token, &file)?).map_err(|_| "Indeks TeCloud rusak — buka Slide Bar di PC sekali untuk memperbaikinya".to_string())?;
    let get = |_: &str, hash: &str, f: &str| match PARTS.get(hash) {
        Some(b) => Ok(b),
        None => download(&p.token, f).inspect(|b| PARTS.put(hash, b)),
    };
    let v = Arc::new(indeks::join(head, get, |d, s| sb_merge(d, s, now_ms()))?);
    PARTS.prune(&v["parts"]);
    if !uniq.is_empty() {
        *INDEX_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((uniq.clone(), v.clone()));
    }
    Ok((id, uniq, v))
}

/// Ambil indeks yang di-pin bot: (id pesan, isi). Bila belum ada → (0, kosong).
fn read_index(p: &Pair) -> Result<(i64, Arc<Value>), String> {
    read_full(p).map(|(id, _, v)| (id, v))
}

/// Ganti isi berkas di pesan `msg`; bila tidak bisa (terhapus) atau belum ada, kirim pesan baru.
fn put_doc(p: &Pair, msg: i64, name: &str, caption: &str, body: Vec<u8>) -> Result<Value, String> {
    if msg != 0 {
        let media = json!({ "type": "document", "media": "attach://idx", "caption": caption }).to_string();
        match upload(&p.token, "editMessageMedia", &[("chat_id", p.chat.to_string()), ("message_id", msg.to_string()), ("media", media)], &[("idx".into(), name.into(), body.clone())]) {
            Ok(m) => return Ok(m),
            Err(e) if e.starts_with("OFFLINE") => return Err(e),
            Err(_) => {}
        }
    }
    upload(&p.token, "sendDocument", &[("chat_id", p.chat.to_string()), ("disable_notification", "true".into()), ("caption", caption.into())], &[("document".into(), name.into(), body)])
}

fn write_index(p: &Pair, msg: i64, uniq: &str, v: &mut Value) -> Result<(), String> {
    *INDEX_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let had = v["parts"].is_object();
    let mut body = if had { Vec::new() } else { serde_json::to_vec(v).map_err(|e| e.to_string())? };
    if indeks::wants_split(v, body.len()) {
        let (mut head, parts) = indeks::split(v)?;
        if !had {
            // sekali saja: indeks lama yang utuh ditinggal di grup sebagai cadangan
            let m = put_doc(p, 0, "tecloud-index-lama.json", "Cadangan indeks TeCloud sebelum dipecah (boleh dihapus nanti)", std::mem::take(&mut body))?;
            head["lama"] = json!({ "m": m["message_id"], "f": m["document"]["file_id"], "at": now_ms() });
        }
        for x in parts {
            let before = &v["parts"][&x.name];
            let m = put_doc(p, before["m"].as_i64().unwrap_or(0), &indeks::file_name(&x.name), "TeCloud — bagian daftar (jangan dihapus)", x.gz.clone())?;
            let f = m["document"]["file_id"].as_str().ok_or("Telegram tidak menerima bagian indeks")?;
            head["parts"][&x.name] = indeks::entry(m["message_id"].as_i64().unwrap_or(0), f, &x.hash, before);
            PARTS.put(&x.hash, &x.gz);
        }
        body = serde_json::to_vec(&head).map_err(|e| e.to_string())?;
        v["parts"] = head["parts"].take();
        v["lama"] = head["lama"].take();
        v["tecloud"] = json!(2);
    }
    if msg != 0 && pinned(p)?.1 != uniq {
        return Err(CLASH.into());
    }
    let m = put_doc(p, msg, INDEX_NAME, "TeCloud — daftar folder (jangan dihapus)", body)?;
    let id = m["message_id"].as_i64().unwrap_or(msg);
    if id != msg {
        let _ = call(&p.token, "pinChatMessage", json!({ "chat_id": p.chat, "message_id": id, "disable_notification": true }));
    }
    if let Some(u) = m["document"]["file_unique_id"].as_str().filter(|u| !u.is_empty()) {
        *INDEX_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((u.into(), Arc::new(v.clone())));
    }
    Ok(())
}

/// Ubah indeks (baca terbaru → ubah → tulis). Diulang bila perangkat lain menulis di saat yang sama.
fn edit_index(st: &Lite, p: &Pair, f: impl Fn(&mut Value)) -> Result<Value, String> {
    let _g = st.write.lock().unwrap_or_else(|e| e.into_inner());
    let mut last = Err(String::new());
    for n in 0..4u64 {
        if n > 0 {
            std::thread::sleep(Duration::from_millis(300 * n + now_ms() as u64 % 400));
        }
        let (msg, uniq, arc) = read_full(p)?;
        let mut v = Arc::unwrap_or_clone(arc);
        f(&mut v);
        match write_index(p, msg, &uniq, &mut v) {
            Ok(()) => return Ok(v),
            Err(e) if e.starts_with("OFFLINE") => return Err(e),
            Err(e) => last = Err(e),
        }
    }
    last
}

fn folders_of(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = v["folders"].as_array().map(|a| a.iter().filter(|f| f["del"].as_bool() != Some(true)).filter_map(|f| f["name"].as_str().map(String::from)).collect()).unwrap_or_default();
    out.sort();
    out
}

/* ---------------- PDF dari foto scan ---------------- */

/// Ukuran JPEG (lebar, tinggi, komponen warna) dari penanda SOF.
pub fn jpeg_size(b: &[u8]) -> Option<(u32, u32, u8)> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = b[i + 1];
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) || m == 0xFF {
            i += 1;
            continue;
        }
        let len = ((b[i + 2] as usize) << 8) | b[i + 3] as usize;
        if matches!(m, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            let h = ((b[i + 5] as u32) << 8) | b[i + 6] as u32;
            let w = ((b[i + 7] as u32) << 8) | b[i + 8] as u32;
            return Some((w, h, b[i + 9]));
        }
        i += 2 + len;
    }
    None
}

/// PDF A4: satu foto per halaman, diperkecil agar muat dengan tepi 24 pt.
pub fn pdf_from_jpegs(pages: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    if pages.is_empty() {
        return Err("Belum ada halaman".into());
    }
    let (pw, ph, margin) = (595.0f64, 842.0f64, 24.0f64);
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offs: Vec<usize> = vec![0];
    let n = pages.len();
    // objek: 1 katalog, 2 halaman-induk, lalu per halaman: halaman, isi, gambar
    let obj = |out: &mut Vec<u8>, offs: &mut Vec<usize>, body: &[u8]| {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", offs.len() - 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    obj(&mut out, &mut offs, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + i * 3)).collect();
    obj(&mut out, &mut offs, format!("<< /Type /Pages /Count {n} /Kids [{}] >>", kids.join(" ")).as_bytes());
    for (i, jpg) in pages.iter().enumerate() {
        let (w, h, comp) = jpeg_size(jpg).ok_or_else(|| format!("Halaman {} bukan JPEG", i + 1))?;
        let (pid, cid, iid) = (3 + i * 3, 4 + i * 3, 5 + i * 3);
        let scale = ((pw - 2.0 * margin) / w as f64).min((ph - 2.0 * margin) / h as f64);
        let (dw, dh) = (w as f64 * scale, h as f64 * scale);
        let (x, y) = ((pw - dw) / 2.0, (ph - dh) / 2.0);
        obj(&mut out, &mut offs, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw} {ph}] /Resources << /XObject << /Im{i} {iid} 0 R >> >> /Contents {cid} 0 R >>").as_bytes());
        let content = format!("q {dw:.2} 0 0 {dh:.2} {x:.2} {y:.2} cm /Im{i} Do Q");
        obj(&mut out, &mut offs, format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).as_bytes());
        let cs = match comp {
            1 => "/DeviceGray",
            4 => "/DeviceCMYK",
            _ => "/DeviceRGB",
        };
        let mut img = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace {cs} /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n", jpg.len()).into_bytes();
        img.extend_from_slice(jpg);
        img.extend_from_slice(b"\nendstream");
        obj(&mut out, &mut offs, &img);
        let _ = pid;
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offs.len()).as_bytes());
    for o in &offs[1..] {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offs.len()).as_bytes());
    Ok(out)
}

/* ---------------- Perintah ---------------- */

#[derive(Deserialize)]
pub struct FileIn {
    pub name: String,
    /// isi berkas dalam base64
    pub data: String,
}

fn b64(s: &str) -> Result<Vec<u8>, String> {
    let s = s.split_once("base64,").map(|x| x.1).unwrap_or(s);
    base64::engine::general_purpose::STANDARD.decode(s.trim()).map_err(|_| "Isi berkas rusak".to_string())
}

#[tauri::command(async)]
fn lite_pair(app: AppHandle, st: State<'_, Lite>, text: String) -> Result<Value, String> {
    let text = if parse_short(&text).is_some() { resolve_short(&text)? } else { text };
    let (token, chat) = parse_pair(&text)?;
    let me = call(&token, "getMe", json!({}))?;
    let c = call(&token, "getChat", json!({ "chat_id": chat }))?;
    let p = Pair { token, chat, bot: me["username"].as_str().unwrap_or("").into(), bot_id: me["id"].as_i64().unwrap_or(0), title: c["title"].as_str().unwrap_or("Grup").into(), enc: String::new() };
    let path = pair_path(&app)?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(&p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    let out = json!({ "bot": p.bot, "title": p.title });
    *st.pair.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
    Ok(out)
}

#[tauri::command(async)]
fn lite_status(app: AppHandle, st: State<'_, Lite>) -> Value {
    match load_pair(&app, &st) {
        Some(p) => json!({ "paired": true, "bot": p.bot, "title": p.title, "chat": p.chat }),
        None => json!({ "paired": false }),
    }
}

#[tauri::command(async)]
fn lite_unpair(app: AppHandle, st: State<'_, Lite>) -> bool {
    *st.pair.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if let Ok(p) = pair_path(&app) {
        let _ = std::fs::remove_file(p);
    }
    true
}

/// Data sinkron + daftar folder + id pesan yang sudah masuk galeri PC.
#[tauri::command(async)]
fn lite_pull(app: AppHandle, st: State<'_, Lite>) -> Result<Value, String> {
    let p = need(&app, &st)?;
    let (_, v) = read_index(&p)?;
    let ids: Vec<i64> = v["items"].as_array().map(|a| a.iter().filter_map(|i| i["m"].as_i64()).collect()).unwrap_or_default();
    let inbox: Vec<i64> = v["inbox"].as_array().map(|a| a.iter().filter_map(|i| i["message_id"].as_i64()).collect()).unwrap_or_default();
    let mut u = json!({ "u": v["sb"]["u"].clone() });
    let key = enc_key(&p, &v);
    let locked = crypt::open_units(key.as_ref(), &mut u);
    Ok(json!({ "u": u["u"].clone(), "locked": locked, "enc": v["sb"]["enc"].is_object(), "folders": folders_of(&v), "ids": ids, "inbox": inbox, "at": now_ms() }))
}

#[tauri::command(async)]
fn lite_push(app: AppHandle, st: State<'_, Lite>, units: Value) -> Result<Value, String> {
    let p = need(&app, &st)?;
    if !units.as_object().map(|o| !o.is_empty()).unwrap_or(false) {
        return Ok(json!(true));
    }
    let src = json!({ "u": units });
    let blocked = std::cell::Cell::new(false);
    edit_index(&st, &p, |v| {
        if !v["sb"].is_object() {
            v["sb"] = json!({});
        }
        let mut src = src.clone();
        if v["sb"]["enc"].is_object() {
            match enc_key(&p, v) {
                Some(k) if crypt::seal_units(&k, &mut src).is_ok() => {}
                _ => return blocked.set(true), // terkunci: jangan menulis teks polos
            }
        }
        sb_merge(&mut v["sb"], &src, now_ms());
    })?;
    if blocked.get() {
        return Err("Data sinkron terenkripsi — masukkan kata sandi di Pengaturan".into());
    }
    Ok(json!(true))
}

fn enc_key(p: &Pair, v: &Value) -> Option<crypt::Key> {
    if p.enc.is_empty() {
        return None;
    }
    crypt::derive(&p.enc, v["sb"]["enc"]["salt"].as_str()?).ok()
}

/// Buka kunci data terenkripsi dengan kata sandi (diverifikasi ke penanda di indeks).
#[tauri::command(async)]
fn lite_enc_unlock(app: AppHandle, st: State<'_, Lite>, pass: String) -> Result<bool, String> {
    let mut p = need(&app, &st)?;
    let (_, v) = read_index(&p)?;
    let salt = v["sb"]["enc"]["salt"].as_str().ok_or("Enkripsi tidak aktif di PC")?;
    let k = crypt::derive(&pass, salt)?;
    if !crypt::verify_check(&k, &v["sb"]["enc"]["check"]) {
        return Err("Kata sandi salah".into());
    }
    p.enc = pass;
    let path = pair_path(&app)?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(&p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    *st.pair.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
    Ok(true)
}

/// Titipkan pesan hasil kirim di indeks (untuk PC). Juga dipakai ulang bila titipan hilang.
fn deposit(st: &Lite, p: &Pair, msgs: &[Value]) -> Result<(), String> {
    if msgs.is_empty() {
        return Ok(());
    }
    edit_index(st, p, |v| {
        let have: Vec<i64> = v["items"].as_array().map(|a| a.iter().filter_map(|i| i["m"].as_i64()).collect()).unwrap_or_default();
        let mut inbox = v["inbox"].as_array().cloned().unwrap_or_default();
        for m in msgs {
            let id = m["message_id"].as_i64().unwrap_or(0);
            if id != 0 && !have.contains(&id) && !inbox.iter().any(|x| x["message_id"].as_i64() == Some(id)) {
                inbox.push(m.clone());
            }
        }
        v["inbox"] = json!(inbox);
    })
    .map(|_| ())
}

/// Kirim foto/berkas ke grup TeCloud. Keterangan (mis. "#Proyek/Folder uraian 45%") ikut di
/// foto pertama; PC memberlakukannya untuk semua foto yang dikirim bersamaan.
#[tauri::command(async)]
fn lite_send(app: AppHandle, st: State<'_, Lite>, files: Vec<FileIn>, caption: String, as_file: bool) -> Result<Value, String> {
    let p = need(&app, &st)?;
    if files.is_empty() {
        return Err("Pilih foto atau berkas dulu".into());
    }
    let mut data = Vec::new();
    for f in &files {
        let b = b64(&f.data)?;
        if b.len() > MAX_FILE {
            return Err(format!("“{}” terlalu besar (maks. 48 MB)", f.name));
        }
        data.push((f.name.clone(), b));
    }
    send_impl(&st, &p, &data, caption, as_file)
}

fn send_impl(st: &Lite, p: &Pair, data: &[(String, Vec<u8>)], caption: String, as_file: bool) -> Result<Value, String> {
    let photo = |n: &str| {
        let l = n.to_lowercase();
        [".jpg", ".jpeg", ".png", ".webp"].iter().any(|e| l.ends_with(e))
    };
    let mut sent: Vec<Value> = Vec::new();
    let caption = caption.chars().take(1000).collect::<String>();
    for (ci, chunk) in data.chunks(10).enumerate() {
        let kind = if !as_file && chunk.iter().all(|(n, _)| photo(n)) { "photo" } else { "document" };
        let first_cap = if ci == 0 { caption.clone() } else { String::new() };
        if chunk.len() == 1 {
            let method = if kind == "photo" { "sendPhoto" } else { "sendDocument" };
            let m = upload(&p.token, method, &[("chat_id", p.chat.to_string()), ("caption", first_cap)], &[(kind.to_string(), chunk[0].0.clone(), chunk[0].1.clone())])?;
            sent.push(m);
            continue;
        }
        let media: Vec<Value> = chunk.iter().enumerate().map(|(i, _)| {
            let mut m = json!({ "type": kind, "media": format!("attach://f{i}") });
            if i == 0 && !first_cap.is_empty() {
                m["caption"] = json!(first_cap);
            }
            m
        }).collect();
        let parts: Vec<(String, String, Vec<u8>)> = chunk.iter().enumerate().map(|(i, (n, b))| (format!("f{i}"), n.clone(), b.clone())).collect();
        let r = upload(&p.token, "sendMediaGroup", &[("chat_id", p.chat.to_string()), ("media", json!(media).to_string())], &parts)?;
        sent.extend(r.as_array().cloned().unwrap_or_default());
    }
    // keterangan album hanya ada di pesan pertama — salin ke semua titipan supaya PC
    // memasukkan semuanya ke folder yang sama walau albumnya terpecah
    if !caption.is_empty() {
        for m in sent.iter_mut() {
            if m["caption"].as_str().unwrap_or("").is_empty() {
                m["caption"] = json!(caption);
            }
        }
    }
    deposit(st, p, &sent)?;
    let ids: Vec<i64> = sent.iter().filter_map(|m| m["message_id"].as_i64()).collect();
    Ok(json!({ "sent": sent.len(), "ids": ids, "msgs": sent }))
}

/// Titipkan ulang pesan yang belum terlihat di galeri PC (mis. tertimpa saat PC menulis indeks).
#[tauri::command(async)]
fn lite_redeposit(app: AppHandle, st: State<'_, Lite>, msgs: Vec<Value>) -> Result<bool, String> {
    let p = need(&app, &st)?;
    deposit(&st, &p, &msgs)?;
    Ok(true)
}

/// Nama folder TeCloud yang aman: "Proyek A/Struktur" (tanpa #, %, garis miring ganda).
pub fn clean_folder(name: &str) -> Result<String, String> {
    let parts: Vec<String> = name
        .split('/')
        .map(|p| p.chars().filter(|c| !matches!(c, '#' | '\\' | '\n' | '\r' | '\t')).collect::<String>().trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    let out = parts.join("/");
    if out.is_empty() || out.chars().count() > 120 || parts.iter().any(|p| p.ends_with('%')) {
        return Err("Nama folder 1–60 huruf, tanpa tanda # atau persen di akhir".into());
    }
    Ok(out)
}

/// Tambah folder (beserta induknya) ke indeks TeCloud; PC memakainya pada sinkron berikutnya.
fn add_folder(v: &mut Value, name: &str, now: i64) {
    let mut list = v["folders"].as_array().cloned().unwrap_or_default();
    let mut path = String::new();
    for part in name.split('/') {
        if !path.is_empty() {
            path.push('/');
        }
        path.push_str(part);
        match list.iter_mut().find(|f| f["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(&path))) {
            Some(f) => {
                if f["del"].as_bool() == Some(true) {
                    f["del"] = json!(false);
                    f["t"] = json!(now);
                }
            }
            None => list.push(json!({ "name": path, "t": now, "del": false })),
        }
    }
    v["folders"] = json!(list);
}

#[tauri::command(async)]
fn lite_folder_add(app: AppHandle, st: State<'_, Lite>, name: String) -> Result<Value, String> {
    let p = need(&app, &st)?;
    let name = clean_folder(&name)?;
    let v = edit_index(&st, &p, |v| add_folder(v, &name, now_ms()))?;
    Ok(json!({ "name": name, "folders": folders_of(&v) }))
}

/* ---------------- Galeri TeCloud ---------------- */

/// Daftar foto/berkas di galeri (dari indeks TeCloud), terbaru dulu.
fn gallery_of(v: &Value) -> Vec<Value> {
    let mut out: Vec<Value> = v["items"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|i| i["gone"].as_bool() != Some(true) && i["hid"].as_bool() != Some(true))
                .map(|i| {
                    json!({
                        "m": i["m"], "k": i["k"], "n": i["n"], "s": i["s"], "d": i["d"], "dir": i["dir"],
                        "cap": i["cap"], "pc": i["pc"], "w": i["w"], "h": i["h"], "from": i["from"], "ex": i["ex"],
                        "th": i["th"].as_str().is_some_and(|t| !t.is_empty()) || i["k"] == "photo",
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|i| -i["d"].as_i64().unwrap_or(0));
    out
}

#[tauri::command(async)]
fn lite_gallery(app: AppHandle, st: State<'_, Lite>) -> Result<Value, String> {
    let p = need(&app, &st)?;
    let (_, v) = read_index(&p)?;
    let items = gallery_of(&v);
    // file_id disimpan di memori saja (tidak dikirim ke tampilan)
    let mut ids = st.files.lock().unwrap_or_else(|e| e.into_inner());
    ids.clear();
    for i in v["items"].as_array().cloned().unwrap_or_default() {
        if let Some(m) = i["m"].as_i64() {
            ids.insert(m, (i["f"].as_str().unwrap_or("").to_string(), i["th"].as_str().unwrap_or("").to_string(), i["s"].as_u64().unwrap_or(0)));
        }
    }
    Ok(json!({ "items": items, "folders": folders_of(&v) }))
}

fn data_url(b: &[u8]) -> String {
    let mime = if b.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if b.starts_with(b"\x89PNG") {
        "image/png"
    } else if b.len() > 12 && &b[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "application/octet-stream"
    };
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(b))
}

/// Gambar kecil untuk beberapa item sekaligus (maks. 24 per panggilan).
#[tauri::command(async)]
fn lite_thumbs(app: AppHandle, st: State<'_, Lite>, ids: Vec<i64>) -> Result<Value, String> {
    let p = need(&app, &st)?;
    let want: Vec<(i64, String)> = {
        let files = st.files.lock().unwrap_or_else(|e| e.into_inner());
        ids.iter().take(24).filter_map(|m| files.get(m).map(|(f, th, s)| (*m, if !th.is_empty() { th.clone() } else if *s < 4_000_000 { f.clone() } else { String::new() }))).filter(|(_, f)| !f.is_empty()).collect()
    };
    let out = Mutex::new(serde_json::Map::new());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let Some((m, f)) = want.get(i) else { break };
                if let Ok(b) = download(&p.token, f) {
                    out.lock().unwrap_or_else(|e| e.into_inner()).insert(m.to_string(), json!(data_url(&b)));
                }
            });
        }
    });
    Ok(Value::Object(out.into_inner().unwrap()))
}

/// Foto ukuran penuh (maks. 20 MB — batas unduh bot Telegram).
#[tauri::command(async)]
fn lite_photo(app: AppHandle, st: State<'_, Lite>, m: i64) -> Result<String, String> {
    let p = need(&app, &st)?;
    let (f, _, s) = st.files.lock().unwrap_or_else(|e| e.into_inner()).get(&m).cloned().ok_or("Foto tidak ditemukan — muat ulang galeri")?;
    if s > 20 * 1024 * 1024 {
        return Err("Berkas lebih dari 20 MB — buka dari PC atau Telegram".into());
    }
    Ok(data_url(&download(&p.token, &f)?))
}

/// Halaman hasil scan → satu PDF → dikirim ke grup (masuk TeCloud di PC).
#[tauri::command(async)]
fn lite_scan_pdf(app: AppHandle, st: State<'_, Lite>, pages: Vec<String>, name: String, caption: String) -> Result<Value, String> {
    let p = need(&app, &st)?;
    let jpgs = pages.iter().map(|s| b64(s)).collect::<Result<Vec<_>, _>>()?;
    let pdf = pdf_from_jpegs(&jpgs)?;
    let name = if name.to_lowercase().ends_with(".pdf") { name } else { format!("{name}.pdf") };
    let m = upload(&p.token, "sendDocument", &[("chat_id", p.chat.to_string()), ("caption", caption.clone())], &[("document".into(), name, pdf.clone())])?;
    let mut m2 = m.clone();
    if m2["caption"].as_str().unwrap_or("").is_empty() {
        m2["caption"] = json!(caption);
    }
    deposit(&st, &p, &[m2.clone()])?;
    Ok(json!({ "bytes": pdf.len(), "msg": m2 }))
}

/// Laporan PDF dari alat (SBX.pdf) → dikirim ke grup, masuk TeCloud di PC (folder "Dari HP").
#[tauri::command(async)]
fn lite_tool_pdf(app: AppHandle, st: State<'_, Lite>, doc: Value, tool: String) -> Result<Value, String> {
    let p = need(&app, &st)?;
    let pdf = report::report_pdf(&doc)?;
    if pdf.len() > 45 << 20 {
        return Err("PDF terlalu besar untuk dikirim".into());
    }
    let clean = |x: &str| x.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) || c.is_control() { '-' } else { c }).collect::<String>().trim().chars().take(80).collect::<String>();
    let base = clean(doc["file"].as_str().or(doc["title"].as_str()).unwrap_or("Laporan"));
    let name = format!("{}.pdf", if base.is_empty() { "Laporan".to_string() } else { base });
    let tool = clean(&tool);
    let caption = format!("#Dari_HP {}", if tool.is_empty() { "Laporan alat".to_string() } else { format!("Laporan {tool}") });
    let m = upload(&p.token, "sendDocument", &[("chat_id", p.chat.to_string()), ("caption", caption.clone())], &[("document".into(), name.clone(), pdf.clone())])?;
    let mut m2 = m.clone();
    if m2["caption"].as_str().unwrap_or("").is_empty() {
        m2["caption"] = json!(caption);
    }
    deposit(&st, &p, &[m2.clone()])?;
    Ok(json!({ "bytes": pdf.len(), "name": name }))
}

/// Berkas buatan alat (SBX.save) → grup, masuk TeCloud di PC (folder "Dari HP").
#[tauri::command(async)]
fn lite_tool_file(app: AppHandle, st: State<'_, Lite>, name: String, data: String, tool: String) -> Result<Value, String> {
    let p = need(&app, &st)?;
    let b = b64(&data)?;
    if b.len() > MAX_FILE {
        return Err(format!("“{name}” terlalu besar (maks. 48 MB)"));
    }
    let clean = |x: &str| x.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) || c.is_control() { '-' } else { c }).collect::<String>().trim().chars().take(100).collect::<String>();
    let name = clean(&name);
    if !name.contains('.') {
        return Err("Nama berkas harus berakhiran, mis. laporan.csv".into());
    }
    let caption = format!("#Dari_HP {}", clean(&tool));
    let mut m = upload(&p.token, "sendDocument", &[("chat_id", p.chat.to_string()), ("caption", caption.clone())], &[("document".into(), name.clone(), b)])?;
    if m["caption"].as_str().unwrap_or("").is_empty() {
        m["caption"] = json!(caption);
    }
    deposit(&st, &p, &[m])?;
    Ok(json!({ "name": name }))
}

/* ---------------- Berkas dari aplikasi lain (WhatsApp, Files, …) ---------------- */

/// Folder tempat `MainActivity.kt` menaruh berkas yang dibuka atau dibagikan ke DeckCraft.
fn shared_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("masuk"))
}

/// Isi folder masuk, terlama dulu. Berkas yang masih ditulis (`.part`) dilewati.
fn shared_list(dir: &std::path::Path) -> Vec<(String, u64)> {
    let mut l: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok().filter(|m| m.is_file())?;
            let n = e.file_name().into_string().ok().filter(|n| !n.ends_with(".part"))?;
            Some((n, m.len()))
        })
        .collect();
    l.sort(); // namanya diawali waktu
    l
}

/// Hanya nama berkas di folder itu sendiri, tidak pernah alamat lain.
fn shared_path(dir: &std::path::Path, name: &str) -> Result<PathBuf, String> {
    if !shared_list(dir).iter().any(|(n, _)| n == name) {
        return Err("Berkas sudah tidak ada".into());
    }
    Ok(dir.join(name))
}

#[tauri::command(async)]
fn lite_shared(app: AppHandle) -> Result<Value, String> {
    Ok(json!(shared_list(&shared_dir(&app)?).iter().map(|(n, s)| json!({ "file": n, "name": n.split_once('~').map_or(n.as_str(), |x| x.1), "size": s })).collect::<Vec<_>>()))
}

#[tauri::command(async)]
fn lite_shared_read(app: AppHandle, file: String) -> Result<tauri::ipc::Response, String> {
    let p = shared_path(&shared_dir(&app)?, &file)?;
    std::fs::read(p).map(tauri::ipc::Response::new).map_err(|_| "Berkas tidak bisa dibaca".into())
}

#[tauri::command(async)]
fn lite_shared_done(app: AppHandle, file: String) -> Result<bool, String> {
    let p = shared_path(&shared_dir(&app)?, &file)?;
    Ok(std::fs::remove_file(p).is_ok())
}

/// Nama host dari alamat https yang sah (sama dengan `net.rs` di PC): tanpa port, tanpa "user@", bukan IP.
fn host_of(url: &str) -> Option<String> {
    if url.len() > 4000 || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let auth = url.strip_prefix("https://")?.split(['/', '?', '#', '\\']).next()?;
    if auth.is_empty() || auth.contains(['@', ':']) {
        return None;
    }
    let h = auth.trim_end_matches('.').to_lowercase();
    let ok = h.contains('.') && h.len() <= 253 && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    let ip = h.chars().all(|c| c.is_ascii_digit() || c == '.');
    (ok && !ip && !h.ends_with(".local") && !h.ends_with(".internal") && !h.ends_with(".localhost")).then_some(h)
}

fn host_ok(url: &str, allow: &[String]) -> bool {
    let Some(h) = host_of(url) else { return false };
    allow.iter().any(|p| match p.strip_prefix("*.") {
        Some(b) if b.contains('.') => h.ends_with(&format!(".{}", b.to_lowercase())),
        _ => h == p.to_lowercase(),
    })
}

/// Internet untuk alat Shop: hanya ke alamat yang didaftarkan alat dan sudah diizinkan pengguna.
#[tauri::command(async)]
fn lite_fetch(url: String, allow: Vec<String>, method: Option<String>, body: Option<String>, binary: Option<bool>) -> Result<Value, String> {
    let method = method.unwrap_or_else(|| "GET".into()).to_uppercase();
    if !matches!(method.as_str(), "GET" | "POST") {
        return Err("Hanya GET dan POST".into());
    }
    let ag = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout(Duration::from_secs(30)).redirects(0).https_only(true).build();
    let mut at = url;
    for _ in 0..4 {
        if !host_ok(&at, &allow) {
            return Err("Alat ini tidak mendaftarkan alamat itu".into());
        }
        let r = ag.request(&method, &at).set("User-Agent", "DeckCraft-Lite");
        let r = match &body {
            Some(t) if method == "POST" => r.set("Content-Type", "application/json").send_string(t),
            _ => r.call(),
        };
        let r = match r {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(_) => return Err("OFFLINE: Tidak bisa menghubungi internet".into()),
        };
        if (300..400).contains(&r.status()) {
            let to = r.header("Location").unwrap_or("").to_string();
            at = if to.starts_with('/') && !to.starts_with("//") { format!("https://{}{to}", host_of(&at).unwrap_or_default()) } else { to };
            continue;
        }
        let (status, ct) = (r.status(), r.content_type().to_string());
        let mut buf = Vec::new();
        r.into_reader().take(8 * 1024 * 1024 + 1).read_to_end(&mut buf).map_err(|_| "Koneksi terputus".to_string())?;
        if buf.len() > 8 * 1024 * 1024 {
            return Err("Jawaban lebih dari 8 MB".into());
        }
        if binary.unwrap_or(false) || ct.starts_with("image/") {
            return Ok(json!({ "status": status, "type": ct, "data": format!("data:{ct};base64,{}", base64::engine::general_purpose::STANDARD.encode(&buf)) }));
        }
        return Ok(json!({ "status": status, "type": ct, "text": String::from_utf8_lossy(&buf) }));
    }
    Err("Terlalu banyak pengalihan".into())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let b = tauri::Builder::default().manage(Lite::default()).plugin(tauri_plugin_opener::init()).plugin(tauri_plugin_notification::init());
    #[cfg(mobile)]
    let b = b.plugin(tauri_plugin_barcode_scanner::init()).plugin(tauri_plugin_biometric::init());
    b.setup(|app| {
        if let Ok(d) = app.path().app_cache_dir() {
            PARTS.at(d.join("indeks"));
        }
        Ok(())
    })
    .invoke_handler(tauri::generate_handler![lite_pair, lite_enc_unlock, lite_status, lite_unpair, lite_pull, lite_push, lite_send, lite_redeposit, lite_scan_pdf, lite_tool_pdf, lite_folder_add, lite_gallery, lite_thumbs, lite_photo, lite_tool_file, lite_fetch, lite_shared, lite_shared_read, lite_shared_done])
        .run(tauri::generate_context!())
        .expect("Slide Bar Lite gagal dijalankan");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laporan_pdf_alat() {
        let doc = json!({"title": "Kebutuhan Material — Rumah Pak Budi", "subtitle": "Dinding bata", "meta": [["Proyek", "Rumah"], ["Tanggal", "17 Des 2026"]],
            "sections": [{"title": "Dinding", "head": ["Bahan", "Jumlah", "Satuan"], "align": ["l", "r", "l"], "rows": (0..80).map(|i| json!([format!("Bata merah {i}"), "1.250", "buah"])).collect::<Vec<_>>()}],
            "notes": ["Sudah termasuk susut 5%"], "footer": "Hitung Material · Slide Bar"});
        let pdf = report::report_pdf(&doc).unwrap();
        if let Ok(p) = std::env::var("SB_PDF_OUT") {
            std::fs::write(p, &pdf).unwrap();
        }
        let t = String::from_utf8_lossy(&pdf);
        assert!(t.starts_with("%PDF-1.4") && t.trim_end().ends_with("%%EOF"));
        assert!(t.contains("/Count 3") || t.contains("/Count 2"));
        assert!(t.contains("Halaman 1 dari"));
    }

    #[test]
    fn alamat_alat() {
        let a = vec!["api.github.com".to_string(), "*.coingecko.com".to_string()];
        assert!(host_ok("https://API.github.com/x", &a) && host_ok("https://api.coingecko.com/", &a));
        for u in ["http://api.github.com/", "https://api.github.com@evil.com/", "https://api.github.com:81/", "https://evil.com/api.github.com", "https://coingecko.com/", "https://192.168.1.1/", "https://evil.com\\@api.github.com"] {
            assert!(!host_ok(u, &a), "{u}");
        }
    }

    #[test]
    fn berkas_dari_aplikasi_lain() {
        let d = std::env::temp_dir().join("dc-masuk-uji");
        let _ = std::fs::remove_dir_all(&d);
        assert!(shared_list(&d).is_empty(), "folder belum ada");
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("1~Laporan ~ akhir.pdf"), b"%PDF").unwrap();
        std::fs::write(d.join("2~x.pdf.part"), b"x").unwrap();
        assert_eq!(shared_list(&d), [("1~Laporan ~ akhir.pdf".to_string(), 4)]);
        assert!(shared_path(&d, "1~Laporan ~ akhir.pdf").is_ok());
        for n in ["../pair.json", "sub", "2~x.pdf.part", "", "/etc/passwd"] {
            assert!(shared_path(&d, n).is_err(), "{n}");
        }
    }

    #[test]
    fn short_code() {
        let a = CODE_ALPHA;
        let n: u32 = 12 * 256 + 34;
        let host: String = [n / 27000 % 30, n / 900 % 30, n / 30 % 30, n % 30].iter().map(|i| a[*i as usize] as char).collect();
        let code = format!("{}{}-ABCDEF", host, a[3] as char);
        let (c, d, p, sec) = parse_short(&code.to_lowercase()).unwrap();
        assert_eq!((c, d, p, sec.as_str()), (12, 34, 3, "ABCDEF"));
        assert!(parse_short("short").is_none());
        assert!(parse_short("OOOOO-OOOOOO").is_none());
    }

    #[test]
    fn pair_text() {
        let (t, c) = parse_pair("slidebar://pair?v=1&t=8012345678:AAHfiqksKZ8WmR2zSjiQ7_v4TMAKdiHm9T0&c=-1001234567890").unwrap();
        assert_eq!(c, -1001234567890);
        assert!(t.starts_with("8012345678:"));
        assert!(parse_pair("https://contoh.com").is_err());
        assert!(parse_pair("slidebar://pair?v=1&t=abc&c=1").is_err());
    }

    #[test]
    fn merging_same_as_pc() {
        let mut a = json!({ "u": { "k": { "at": 5, "h": "a", "v": 1 } } });
        assert!(sb_merge(&mut a, &json!({ "u": { "k": { "at": 6, "h": "b", "v": 2 } } }), 10_000));
        assert_eq!(a["u"]["k"]["v"], 2);
        assert!(!sb_merge(&mut a, &json!({ "u": { "k": { "at": 4, "h": "z", "v": 3 } } }), 10_000));
    }

    fn tiny_jpeg() -> Vec<u8> {
        // JPEG 2×1 piksel minimal (SOI, SOF0, EOI) — cukup untuk membaca ukuran
        vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x01, 0x00, 0x02, 0x03, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xFF, 0xD9]
    }

    #[test]
    fn fake_flow() {
        if std::env::var("SB_TG_API").is_err() {
            return;
        }
        let p = Pair { token: "8012345678:AAHfiqksKZ8WmR2zSjiQ7_v4TMAKdiHm9T0".into(), chat: -1001234567890, ..Default::default() };
        let st = Lite::default();
        // data sinkron dari HP masuk ke indeks
        edit_index(&st, &p, |v| {
            if !v["sb"].is_object() {
                v["sb"] = json!({});
            }
            sb_merge(&mut v["sb"], &json!({ "u": { "todos#hp": { "at": 9, "h": "q", "v": { "id": "hp", "text": "Dari HP" } } } }), now_ms());
        })
        .unwrap();
        let (_, v) = read_index(&p).unwrap();
        assert_eq!(v["sb"]["u"]["todos#hp"]["v"]["text"], "Dari HP");
        // kirim 3 foto sebagai album, keterangan disalin ke semua titipan
        let j = tiny_jpeg();
        let files: Vec<(String, Vec<u8>)> = (0..3).map(|i| (format!("IMG_{i}.jpg"), j.clone())).collect();
        let r = send_impl(&st, &p, &files, "#Gedung_Serbaguna Pengecoran 45%".into(), false).unwrap();
        assert_eq!(r["sent"], 3);
        let (_, v) = read_index(&p).unwrap();
        let inbox = v["inbox"].as_array().unwrap();
        assert_eq!(inbox.len(), 3);
        assert!(inbox.iter().all(|m| m["caption"] == "#Gedung_Serbaguna Pengecoran 45%"));
        assert_eq!(v["sb"]["u"]["todos#hp"]["v"]["text"], "Dari HP", "data sinkron tetap utuh");
        // titip ulang tidak menggandakan
        deposit(&st, &p, inbox).unwrap();
        assert_eq!(read_index(&p).unwrap().1["inbox"].as_array().unwrap().len(), 3);
    }

    /// Pasangan tes `awan_tiruan` di PC: menulis bersamaan ke indeks yang sudah dipecah.
    #[test]
    fn bersamaan_dengan_pc() {
        if std::env::var("SB_PERAN").as_deref() != Ok("hp") {
            return;
        }
        let p = Pair { token: "8012345678:AAHfiqksKZ8WmR2zSjiQ7_v4TMAKdiHm9T0".into(), chat: -1001234567890, ..Default::default() };
        for i in 0..15 {
            edit_index(&Lite::default(), &p, |v| {
                sb_merge(&mut v["sb"], &json!({ "u": { format!("hp#{i}"): { "at": i, "h": "y", "v": 1 } } }), 20);
            })
            .unwrap();
        }
        let (_, v) = read_index(&p).unwrap();
        assert_eq!(v["items"].as_array().unwrap().len(), 6000);
    }

    #[test]
    fn gallery_list() {
        let v = json!({ "items": [
            { "m": 1, "k": "photo", "n": "a.jpg", "d": 10, "dir": "A", "f": "x", "th": "t" },
            { "m": 2, "k": "doc", "n": "b.pdf", "d": 20, "dir": "", "f": "y", "gone": true },
            { "m": 3, "k": "photo", "n": "c.jpg", "d": 30, "dir": "A/45%", "f": "z", "th": "" }
        ] });
        let g = gallery_of(&v);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0]["m"], 3, "terbaru dulu");
        assert!(g[0].get("f").is_none(), "file_id tidak dikirim ke tampilan");
        assert_eq!(data_url(&[0xFF, 0xD8, 1]).split(',').next().unwrap(), "data:image/jpeg;base64");
    }

    #[test]
    fn folders() {
        assert_eq!(clean_folder(" Ruko #Sukun / Struktur ").unwrap(), "Ruko Sukun/Struktur");
        assert!(clean_folder("Ruko/45%").is_err());
        assert!(clean_folder("  / ").is_err());
        let mut v = json!({ "folders": [ { "name": "ruko sukun", "t": 1, "del": true } ] });
        add_folder(&mut v, "Ruko Sukun/Struktur", 9);
        let f = v["folders"].as_array().unwrap();
        assert_eq!(f.len(), 2);
        assert_eq!(f[0]["del"], false, "folder induk yang terhapus dihidupkan lagi");
        assert_eq!(f[1]["name"], "Ruko Sukun/Struktur");
    }

    #[test]
    fn pdf_pages() {
        let j = tiny_jpeg();
        assert_eq!(jpeg_size(&j), Some((2, 1, 3)));
        let pdf = pdf_from_jpegs(&[j.clone(), j]).unwrap();
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.starts_with("%PDF-1.4"));
        assert!(s.contains("/Count 2"));
        assert!(s.trim_end().ends_with("%%EOF"));
        assert!(pdf_from_jpegs(&[]).is_err());
        assert!(pdf_from_jpegs(&[b"bukan jpeg".to_vec()]).is_err());
    }

    #[test]
    fn multipart_files() {
        let (ct, body) = multipart(&[("chat_id", "1".into())], &[("f0".into(), "a\"b.jpg".into(), vec![1, 2]), ("f1".into(), "c.jpg".into(), vec![3])]);
        assert!(ct.starts_with("multipart/form-data; boundary="));
        let s = String::from_utf8_lossy(&body);
        assert!(s.contains("filename=\"a_b.jpg\""));
        assert!(s.contains("name=\"f1\""));
    }
}
