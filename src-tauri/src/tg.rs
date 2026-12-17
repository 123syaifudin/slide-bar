//! TeCloud — galeri yang menyimpan foto, video & dokumen di grup Telegram milik
//! pengguna sendiri, lewat bot yang ia buat sendiri (token tidak pernah dibagikan).
//!
//! * Token bot disimpan di Windows Credential Manager, tidak pernah dikirim ke alat.
//! * Hanya `api.telegram.org` yang dihubungi.
//! * Daftar item + folder disimpan lokal, dan juga sebagai file indeks
//!   `tecloud-index.json` yang di-pin bot di grup, supaya laptop lain ikut rapi.
//! * Pesan baru diambil dengan getUpdates (Telegram menyimpannya ±24 jam),
//!   karena itu sinkron berjalan di latar selama Slide Bar menyala.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

const API: &str = "https://api.telegram.org";
const INDEX_NAME: &str = "tecloud-index.json";
const MAX_DOWN: u64 = 20 * 1024 * 1024; // batas unduh Bot API
const MAX_UP: u64 = 50 * 1024 * 1024; // batas unggah Bot API
const SYNC_EVERY: u64 = 30;

/* ---------------- Data ---------------- */

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Item {
    pub m: i64, // message_id
    pub k: String, // photo | video | doc
    pub n: String, // nama file
    #[serde(default)]
    pub s: u64, // ukuran
    pub d: i64, // waktu kirim (detik unix)
    #[serde(default)]
    pub from: String,
    pub f: String, // file_id berkas utuh
    pub u: String, // file_unique_id
    #[serde(default)]
    pub th: String, // file_id thumbnail
    #[serde(default)]
    pub w: u32,
    #[serde(default)]
    pub h: u32,
    #[serde(default)]
    pub dur: u32,
    #[serde(default)]
    pub mime: String,
    #[serde(default)]
    pub dir: String, // folder ("" = tanpa folder)
    #[serde(default)]
    pub fav: bool,
    #[serde(default)]
    pub hid: bool, // disembunyikan (tidak bisa dihapus di Telegram)
    #[serde(default)]
    pub gone: bool, // sudah dihapus
    #[serde(default)]
    pub t: i64, // terakhir diubah (ms) — untuk menggabungkan dengan laptop lain
    #[serde(default)]
    pub cap: String, // keterangan tanpa #tag dan persen
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pc: Option<f64>, // kemajuan fisik dari keterangan, mis. "45%"
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub g: String, // media_group_id: foto yang dikirim bersamaan (album)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ga: bool, // keterangan diwarisi dari foto lain di album yang sama
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub x: bool, // dikirim sebagai File (berkas asli, data EXIF masih ada)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ex: String, // tanggal ambil foto dari EXIF "YYYY-MM-DD HH:MM" ("-" = tidak ada)
}

/// Keterangan sebuah album Telegram (hanya foto pertama yang membawa keterangan).
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct AlbumCap {
    pub dir: String,
    pub cap: String,
    #[serde(default)]
    pub pc: Option<f64>,
    pub t: i64,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Folder {
    pub name: String,
    pub t: i64,
    #[serde(default)]
    pub del: bool,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Db {
    #[serde(default)]
    pub chat: i64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub bot: String,
    #[serde(default)]
    pub bot_id: i64,
    #[serde(default)]
    pub offset: i64,
    #[serde(default)]
    pub items: BTreeMap<i64, Item>,
    #[serde(default)]
    pub folders: Vec<Folder>,
    #[serde(default)]
    pub idx_msg: i64,
    #[serde(default)]
    pub idx_uid: String,
    #[serde(default)]
    pub dirty: bool,
    #[serde(default)]
    pub last: i64,
    #[serde(default)]
    pub err: String,
    #[serde(default)]
    pub albums: BTreeMap<String, AlbumCap>,
    /// Data sinkron Slide Bar (to-do, catatan, pin, alat…): {"u": {jalur: {at, h, d?, v}}}
    #[serde(default)]
    pub sb: Value,
    /// Slot cadangan (maks 5) — pesan dokumen yang diganti bergiliran
    #[serde(default)]
    pub sb_slots: Vec<Slot>,
    #[serde(default)]
    pub sb_rot: i64,
    #[serde(skip)]
    pub sb_ev: bool,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
pub struct Slot {
    pub m: i64,
    pub at: i64,
    #[serde(default)]
    pub f: String,
}

const SB_SLOTS: usize = 5;
const SB_ROTATE_MS: i64 = 6 * 3600 * 1000;
const SB_TOMB_MS: i64 = 30 * 86400 * 1000;
const SB_BACKUP_NAME: &str = "slidebar-cadangan.json";

/// Gabung data sinkron: per unit, yang paling baru diubah menang (seri → hash terbesar).
/// Sifatnya komutatif & idempoten, jadi urutan kirim antar-perangkat tidak penting.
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
        if r["d"].as_bool() == Some(true) && now - rat > SB_TOMB_MS {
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
    // tanda hapus kedaluwarsa dibuang
    let before = du.len();
    du.retain(|_, v| !(v["d"].as_bool() == Some(true) && now - v["at"].as_i64().unwrap_or(0) > SB_TOMB_MS));
    changed || du.len() != before
}

fn merge_slots(dst: &mut Vec<Slot>, src: &[Slot]) -> bool {
    let mut changed = false;
    for r in src {
        match dst.iter_mut().find(|s| s.m == r.m) {
            Some(l) if l.at >= r.at => {}
            Some(l) => {
                *l = r.clone();
                changed = true;
            }
            None => {
                dst.push(r.clone());
                changed = true;
            }
        }
    }
    dst.sort_by_key(|s| -s.at);
    dst.truncate(SB_SLOTS);
    changed
}

#[derive(Default)]
pub struct Tg {
    db: Mutex<Db>,
    token: Mutex<Option<String>>,
    loaded: AtomicBool,
    running: AtomicBool,
    busy: Mutex<()>,
    wake: AtomicBool,
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/* ---------------- Token (Windows Credential Manager) ---------------- */

#[cfg(windows)]
mod token_store {
    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new("SlideBar", "tecloud-bot-token").map_err(|e| e.to_string())
    }
    pub fn save(t: &str) -> Result<(), String> {
        entry()?.set_password(t).map_err(|e| e.to_string())
    }
    pub fn load() -> Option<String> {
        entry().ok()?.get_password().ok()
    }
    pub fn delete() {
        if let Ok(e) = entry() {
            let _ = e.delete_credential();
        }
    }
}

#[cfg(not(windows))]
mod token_store {
    fn path() -> std::path::PathBuf {
        std::env::var_os("SB_TG_TOKEN_FILE").map(Into::into).unwrap_or_else(|| std::env::temp_dir().join("slide-bar-tecloud-token"))
    }
    pub fn save(t: &str) -> Result<(), String> {
        std::fs::write(path(), t).map_err(|e| e.to_string())
    }
    pub fn load() -> Option<String> {
        std::fs::read_to_string(path()).ok()
    }
    pub fn delete() {
        let _ = std::fs::remove_file(path());
    }
}

/// Bentuk token bot: "<angka>:<35 karakter>"
pub fn valid_token(t: &str) -> bool {
    let Some((a, b)) = t.split_once(':') else { return false };
    !a.is_empty() && a.len() <= 15 && a.bytes().all(|c| c.is_ascii_digit()) && b.len() >= 30 && b.len() <= 60 && b.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

/* ---------------- HTTP ke Telegram ---------------- */

fn agent() -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).timeout_read(Duration::from_secs(90)).timeout_write(Duration::from_secs(300)).user_agent("SlideBar-TeCloud");
    if let Ok(tls) = native_tls::TlsConnector::new() {
        b = b.tls_connector(Arc::new(tls));
    }
    b.build()
}

/// Jangan pernah menampilkan token di pesan error.
fn hide(s: String, token: &str) -> String {
    if token.is_empty() {
        s
    } else {
        s.replace(token, "<token>")
    }
}

fn base() -> String {
    std::env::var("SB_TG_API").unwrap_or_else(|_| API.into())
}

fn parse_reply(r: Result<ureq::Response, ureq::Error>, token: &str) -> Result<Value, String> {
    let v: Value = match r {
        Ok(r) => r.into_json().map_err(|e| hide(e.to_string(), token))?,
        Err(ureq::Error::Status(code, r)) => match r.into_json::<Value>() {
            Ok(v) => v,
            Err(_) => return Err(format!("Telegram menjawab {code}")),
        },
        Err(e) => return Err(format!("OFFLINE: Tidak bisa menghubungi Telegram ({})", hide(e.kind().to_string(), token))),
    };
    if v["ok"].as_bool() == Some(true) {
        return Ok(v["result"].clone());
    }
    let code = v["error_code"].as_i64().unwrap_or(0);
    let desc = v["description"].as_str().unwrap_or("Gagal").to_string();
    Err(match code {
        401 | 404 => "Token bot salah atau bot sudah dihapus. Periksa token dari @BotFather.".into(),
        409 => format!("CONFLICT: {desc}"),
        429 => "Terlalu banyak permintaan ke Telegram, coba lagi sebentar.".into(),
        _ => hide(desc, token),
    })
}

fn call(token: &str, method: &str, params: Value) -> Result<Value, String> {
    let url = format!("{}/bot{}/{}", base(), token, method);
    parse_reply(agent().post(&url).send_json(params), token)
}

fn multipart(fields: &[(&str, String)], file: (&str, &str, &[u8])) -> (String, Vec<u8>) {
    let mut rnd = [0u8; 12];
    let _ = getrandom::getrandom(&mut rnd);
    let b = format!("----SlideBar{}", rnd.iter().map(|x| format!("{x:02x}")).collect::<String>());
    let mut out = Vec::with_capacity(file.2.len() + 1024);
    for (k, v) in fields {
        out.extend_from_slice(format!("--{b}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
    }
    let fname: String = file.1.chars().map(|c| if c == '"' || c == '\r' || c == '\n' { '_' } else { c }).collect();
    out.extend_from_slice(format!("--{b}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\nContent-Type: application/octet-stream\r\n\r\n", file.0, fname).as_bytes());
    out.extend_from_slice(file.2);
    out.extend_from_slice(format!("\r\n--{b}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={b}"), out)
}

fn upload(token: &str, method: &str, fields: &[(&str, String)], file: (&str, &str, &[u8])) -> Result<Value, String> {
    let (ct, body) = multipart(fields, file);
    let url = format!("{}/bot{}/{}", base(), token, method);
    parse_reply(agent().post(&url).set("Content-Type", &ct).send_bytes(&body), token)
}

fn download(token: &str, file_id: &str) -> Result<Vec<u8>, String> {
    let f = call(token, "getFile", json!({ "file_id": file_id })).map_err(|e| if e.contains("too big") { "BIG: File lebih dari 20 MB — buka langsung di Telegram.".into() } else { e })?;
    let path = f["file_path"].as_str().ok_or("File tidak tersedia di Telegram")?;
    let url = format!("{}/file/bot{}/{}", base(), token, path);
    let r = agent().get(&url).call().map_err(|e| hide(format!("Gagal mengunduh: {}", e.kind()), token))?;
    let mut buf = vec![];
    r.into_reader().take(MAX_DOWN + 1).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

/* ---------------- Membaca pesan Telegram ---------------- */

fn ymd(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // civil_from_days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d, (rem / 3600) as u32, (rem % 3600 / 60) as u32, (rem % 60) as u32)
}

fn stamp(secs: i64) -> String {
    // nama file foto mengikuti waktu WIB
    let (y, m, d, h, mi, s) = ymd(secs + 7 * 3600);
    format!("{y:04}{m:02}{d:02}_{h:02}{mi:02}{s:02}")
}

fn sender(msg: &Value) -> String {
    if let Some(u) = msg.get("from") {
        let n = [u["first_name"].as_str(), u["last_name"].as_str()].iter().flatten().cloned().collect::<Vec<_>>().join(" ");
        if !n.trim().is_empty() {
            return n;
        }
        if let Some(n) = u["username"].as_str() {
            return n.into();
        }
    }
    msg["sender_chat"]["title"].as_str().unwrap_or("").into()
}

/// Hasil membaca keterangan: `#Ruko_Sukun Pengecoran kolom 45%`
/// → folder "Ruko Sukun/45%", keterangan "Pengecoran kolom", persen 45.
#[derive(Debug, PartialEq, Default)]
pub struct Caption {
    pub dir: String,
    pub cap: String,
    pub pc: Option<f64>,
}

fn percent(w: &str) -> Option<f64> {
    let n = w.strip_suffix('%')?.replace(',', ".");
    let v: f64 = n.parse().ok()?;
    (0.0..=100.0).contains(&v).then_some(v)
}

pub fn pc_label(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{}%", v as i64)
    } else {
        format!("{}%", format!("{v:.1}").replace('.', ","))
    }
}

pub fn parse_caption(text: &str) -> Caption {
    let mut c = Caption::default();
    let mut rest = vec![];
    let mut tag = String::new();
    for w in text.split_whitespace() {
        if tag.is_empty() && w.starts_with('#') && w.len() > 1 {
            let name = w[1..].replace('_', " ").trim().to_string();
            if !name.eq_ignore_ascii_case("tecloud") {
                tag = name;
                continue;
            }
        }
        if c.pc.is_none() {
            if let Some(v) = percent(w) {
                c.pc = Some(v);
                continue;
            }
        }
        rest.push(w);
    }
    c.cap = rest.join(" ").trim_matches(|ch: char| ch == '-' || ch == ':' || ch.is_whitespace()).to_string();
    if !tag.is_empty() {
        // folder bersarang dari tag "#A/B" juga didukung
        let tag = tag.split('/').map(|x| x.trim()).filter(|x| !x.is_empty()).collect::<Vec<_>>().join("/");
        c.dir = match c.pc {
            Some(v) => format!("{tag}/{}", pc_label(v)),
            None => tag,
        };
    }
    c
}

/// Ubah satu pesan Telegram menjadi item galeri (None bila bukan foto/video/dokumen).
pub fn item_from(msg: &Value) -> Option<Item> {
    let m = msg["message_id"].as_i64()?;
    let date = msg["date"].as_i64().unwrap_or(0);
    // t = waktu pesan: perubahan (folder/favorit) dari indeks selalu lebih baru
    let mut it = Item { m, d: date, from: sender(msg), t: date * 1000, ..Default::default() };
    if let Some(sizes) = msg["photo"].as_array() {
        let big = sizes.iter().max_by_key(|p| p["width"].as_u64().unwrap_or(0) * p["height"].as_u64().unwrap_or(0))?;
        let small = sizes.iter().filter(|p| p["width"].as_u64().unwrap_or(0) <= 400).max_by_key(|p| p["width"].as_u64().unwrap_or(0)).or_else(|| sizes.first())?;
        it.k = "photo".into();
        it.f = big["file_id"].as_str()?.into();
        it.u = big["file_unique_id"].as_str()?.into();
        it.th = small["file_id"].as_str().unwrap_or("").into();
        it.w = big["width"].as_u64().unwrap_or(0) as u32;
        it.h = big["height"].as_u64().unwrap_or(0) as u32;
        it.s = big["file_size"].as_u64().unwrap_or(0);
        it.n = format!("IMG_{}.jpg", stamp(date));
        it.mime = "image/jpeg".into();
    } else if let Some(v) = msg.get("video").or(msg.get("animation")).or(msg.get("video_note")).filter(|v| v.is_object()) {
        it.k = "video".into();
        it.f = v["file_id"].as_str()?.into();
        it.u = v["file_unique_id"].as_str()?.into();
        it.th = v["thumbnail"]["file_id"].as_str().or(v["thumb"]["file_id"].as_str()).unwrap_or("").into();
        it.w = v["width"].as_u64().or(v["length"].as_u64()).unwrap_or(0) as u32;
        it.h = v["height"].as_u64().or(v["length"].as_u64()).unwrap_or(0) as u32;
        it.dur = v["duration"].as_u64().unwrap_or(0) as u32;
        it.s = v["file_size"].as_u64().unwrap_or(0);
        it.mime = v["mime_type"].as_str().unwrap_or("video/mp4").into();
        it.n = v["file_name"].as_str().map(String::from).unwrap_or_else(|| format!("VID_{}.mp4", stamp(date)));
    } else if let Some(v) = msg.get("document").or(msg.get("audio")).or(msg.get("voice")).filter(|v| v.is_object()) {
        it.x = msg.get("document").is_some();
        it.f = v["file_id"].as_str()?.into();
        it.u = v["file_unique_id"].as_str()?.into();
        it.th = v["thumbnail"]["file_id"].as_str().or(v["thumb"]["file_id"].as_str()).unwrap_or("").into();
        it.s = v["file_size"].as_u64().unwrap_or(0);
        it.mime = v["mime_type"].as_str().unwrap_or("").into();
        it.dur = v["duration"].as_u64().unwrap_or(0) as u32;
        it.n = v["file_name"].as_str().map(String::from).unwrap_or_else(|| format!("FILE_{}", stamp(date)));
        if it.n == INDEX_NAME {
            return None;
        }
        let lower = it.n.to_lowercase();
        it.k = if it.mime.starts_with("image/") || [".jpg", ".jpeg", ".png", ".webp", ".heic", ".gif", ".bmp"].iter().any(|e| lower.ends_with(e)) {
            "photo"
        } else if it.mime.starts_with("video/") || [".mp4", ".mov", ".mkv", ".webm", ".avi"].iter().any(|e| lower.ends_with(e)) {
            "video"
        } else {
            "doc"
        }
        .into();
    } else {
        return None;
    }
    it.g = msg["media_group_id"].as_str().unwrap_or("").to_string();
    let c = parse_caption(msg["caption"].as_str().unwrap_or(""));
    it.dir = c.dir;
    it.cap = c.cap;
    it.pc = c.pc;
    Some(it)
}

/* ---------------- Penggabungan (laptop lain) ---------------- */

pub fn merge(db: &mut Db, remote: &Value) -> bool {
    let mut changed = false;
    if let Ok(items) = serde_json::from_value::<Vec<Item>>(remote["items"].clone()) {
        for r in items {
            match db.items.get(&r.m) {
                Some(l) if l.t >= r.t => {}
                _ => {
                    db.items.insert(r.m, r);
                    changed = true;
                }
            }
        }
    }
    if let Ok(folders) = serde_json::from_value::<Vec<Folder>>(remote["folders"].clone()) {
        for r in folders {
            match db.folders.iter_mut().find(|f| f.name == r.name) {
                Some(l) if l.t >= r.t => {}
                Some(l) => {
                    *l = r;
                    changed = true;
                }
                None => {
                    db.folders.push(r);
                    changed = true;
                }
            }
        }
    }
    if sb_merge(&mut db.sb, &remote["sb"], now_ms()) {
        db.sb_ev = true;
    }
    // kiriman dari aplikasi HP: bot tidak menerima pesannya sendiri lewat getUpdates,
    // jadi HP menitipkan pesan hasil kirimnya di indeks. Diproses seperti pesan biasa,
    // lalu kotak titipan kosong lagi saat indeks dikirim ulang.
    for msg in remote["inbox"].as_array().cloned().unwrap_or_default().iter().take(500) {
        if msg["chat"]["id"].as_i64().is_some_and(|c| db.chat != 0 && c != db.chat) {
            continue;
        }
        if let Some(it) = item_from(msg) {
            if !db.items.contains_key(&it.m) && absorb(db, it, false) {
                db.dirty = true;
                changed = true;
            }
        }
    }
    if let Ok(slots) = serde_json::from_value::<Vec<Slot>>(remote["sbk"].clone()) {
        merge_slots(&mut db.sb_slots, &slots);
    }
    db.sb_rot = db.sb_rot.max(remote["sbr"].as_i64().unwrap_or(0));
    changed
}

fn index_json(db: &Db) -> Vec<u8> {
    let items: Vec<&Item> = db.items.values().collect();
    serde_json::to_vec(&json!({ "tecloud": 1, "chat": db.chat, "saved": now_ms(), "items": items, "folders": db.folders, "sb": db.sb, "sbk": db.sb_slots, "sbr": db.sb_rot })).unwrap_or_default()
}

/// Samakan huruf besar/kecil dengan folder yang sudah ada ("ruko sukun" → "Ruko Sukun").
fn canon(db: &Db, dir: &str) -> String {
    let mut out: Vec<String> = vec![];
    for seg in dir.split('/').filter(|x| !x.is_empty()) {
        let path = if out.is_empty() { seg.to_string() } else { format!("{}/{seg}", out.join("/")) };
        let found = db.folders.iter().find(|f| !f.del && f.name.eq_ignore_ascii_case(&path)).map(|f| f.name.rsplit('/').next().unwrap_or(seg).to_string());
        out.push(found.unwrap_or_else(|| seg.to_string()));
    }
    out.join("/")
}

/// Buat folder (beserta induknya untuk "A/B").
fn ensure_folder(db: &mut Db, name: &str) {
    if name.is_empty() {
        return;
    }
    let segs: Vec<&str> = name.split('/').collect();
    for i in 1..=segs.len() {
        let path = segs[..i].join("/");
        match db.folders.iter_mut().find(|f| f.name == path) {
            Some(f) if f.del => {
                f.del = false;
                f.t = now_ms();
            }
            Some(_) => {}
            None => db.folders.push(Folder { name: path, t: now_ms(), del: false }),
        }
    }
}

fn in_folder(dir: &str, folder: &str) -> bool {
    dir.eq_ignore_ascii_case(folder) || (dir.len() > folder.len() && dir.as_bytes()[folder.len()] == b'/' && dir[..folder.len()].eq_ignore_ascii_case(folder))
}

/// Masukkan pesan baru (atau keterangan yang diedit) ke daftar.
/// Album: keterangan foto pertama dipakai untuk semua foto yang dikirim bersamaan.
pub fn absorb(db: &mut Db, mut it: Item, edited: bool) -> bool {
    let own = !it.dir.is_empty() || !it.cap.is_empty() || it.pc.is_some();
    it.dir = canon(db, &it.dir);
    let g = it.g.clone();
    let mut changed = false;
    match db.items.get_mut(&it.m) {
        Some(old) if edited => {
            // keterangan diedit di Telegram → ikut berubah
            if (old.dir.clone(), old.cap.clone(), old.pc) != (it.dir.clone(), it.cap.clone(), it.pc) {
                old.dir = it.dir.clone();
                old.cap = it.cap.clone();
                old.pc = it.pc;
                old.ga = false;
                old.t = now_ms();
                changed = true;
            }
        }
        Some(_) => return false,
        None => {
            if !own && !g.is_empty() {
                if let Some(a) = db.albums.get(&g) {
                    it.dir = a.dir.clone();
                    it.cap = a.cap.clone();
                    it.pc = a.pc;
                    it.ga = true;
                }
            }
            db.items.insert(it.m, it.clone());
            changed = true;
        }
    }
    if own && !g.is_empty() {
        db.albums.insert(g.clone(), AlbumCap { dir: it.dir.clone(), cap: it.cap.clone(), pc: it.pc, t: now_ms() });
        // foto album yang datang lebih dulu tanpa keterangan
        for o in db.items.values_mut().filter(|o| o.g == g && o.m != it.m && (o.ga || (o.dir.is_empty() && o.cap.is_empty() && o.pc.is_none()))) {
            o.dir = it.dir.clone();
            o.cap = it.cap.clone();
            o.pc = it.pc;
            o.ga = true;
            o.t = now_ms();
        }
        // simpan secukupnya
        if db.albums.len() > 300 {
            let cut = now_ms() - 7 * 864e5 as i64;
            db.albums.retain(|_, a| a.t > cut);
        }
    }
    let dir = db.items.get(&it.m).map(|x| x.dir.clone()).unwrap_or_default();
    ensure_folder(db, &dir);
    changed
}

/* ---------------- Penyimpanan lokal ---------------- */

fn root<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    if let Some(d) = std::env::var_os("SB_TG_DIR") {
        return d.into();
    }
    app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir()).join("tecloud")
}

fn db_path<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    root(app).join("db.json")
}

fn save_db<R: Runtime>(app: &AppHandle<R>, db: &Db) {
    let p = db_path(app);
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    if let Ok(b) = serde_json::to_vec(db) {
        let tmp = p.with_extension("tmp");
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

fn ensure_loaded<R: Runtime>(app: &AppHandle<R>, st: &Tg) {
    if st.loaded.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Ok(b) = std::fs::read(db_path(app)) {
        if let Ok(db) = serde_json::from_slice::<Db>(&b) {
            *st.db.lock().unwrap() = db;
        }
    }
    *st.token.lock().unwrap() = token_store::load().filter(|t| valid_token(t.trim())).map(|t| t.trim().to_string());
}

fn token(st: &Tg) -> Result<String, String> {
    st.token.lock().unwrap().clone().ok_or_else(|| "SETUP: Bot belum disambungkan".into())
}

fn safe_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let t = t.trim().trim_end_matches('.').to_string();
    if t.is_empty() || t == ".." {
        "_".into()
    } else {
        t.chars().take(120).collect()
    }
}

fn mime_of(b: &[u8]) -> &'static str {
    if b.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if b.starts_with(b"\x89PNG") {
        "image/png"
    } else if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        "image/webp"
    } else if b.starts_with(b"GIF8") {
        "image/gif"
    } else {
        "application/octet-stream"
    }
}

fn data_url(b: &[u8]) -> String {
    use base64::Engine;
    format!("data:{};base64,{}", mime_of(b), base64::engine::general_purpose::STANDARD.encode(b))
}

/// Perkecil gambar besar supaya ringan ditampilkan.
fn shrink(b: &[u8], max: u32, q: u8) -> Option<Vec<u8>> {
    let img = image::load_from_memory(b).ok()?;
    let img = if img.width() > max || img.height() > max { img.thumbnail(max, max) } else { img };
    let mut out = std::io::Cursor::new(vec![]);
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q);
    img.to_rgb8().write_with_encoder(enc).ok()?;
    Some(out.into_inner())
}

/// Berkas utuh, disimpan di cache supaya tidak diunduh ulang.
fn full_file<R: Runtime>(app: &AppHandle<R>, tok: &str, it: &Item) -> Result<PathBuf, String> {
    if it.s > MAX_DOWN {
        return Err("BIG: File lebih dari 20 MB — buka langsung di Telegram.".into());
    }
    let dir = root(app).join("cache").join(safe_name(&it.u));
    let p = dir.join(safe_name(&it.n));
    if p.exists() {
        return Ok(p);
    }
    let b = download(tok, &it.f)?;
    if b.len() as u64 > MAX_DOWN {
        return Err("BIG: File lebih dari 20 MB — buka langsung di Telegram.".into());
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(&p, b).map_err(|e| e.to_string())?;
    Ok(p)
}

fn thumb<R: Runtime>(app: &AppHandle<R>, tok: &str, it: &Item) -> Option<String> {
    let p = root(app).join("thumbs").join(format!("{}.jpg", safe_name(&it.u)));
    if let Ok(b) = std::fs::read(&p) {
        return Some(data_url(&b));
    }
    let b = if !it.th.is_empty() {
        download(tok, &it.th).ok()?
    } else if it.k == "photo" && it.s <= 8 * 1024 * 1024 {
        let full = std::fs::read(full_file(app, tok, it).ok()?).ok()?;
        shrink(&full, 360, 78)?
    } else {
        return None;
    };
    let b = if b.len() > 60_000 { shrink(&b, 360, 78).unwrap_or(b) } else { b };
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    let _ = std::fs::write(&p, &b);
    Some(data_url(&b))
}

/* ---------------- Sinkron ---------------- */

/// Satu putaran sinkron. Mengembalikan true bila daftar berubah.
pub fn sync_once<R: Runtime>(app: &AppHandle<R>, st: &Tg) -> Result<bool, String> {
    let _g = st.busy.lock().unwrap();
    let tok = token(st)?;
    let (chat, offset, bot_id) = {
        let db = st.db.lock().unwrap();
        (db.chat, db.offset, db.bot_id)
    };
    if chat == 0 {
        return Err("SETUP: Grup belum dipilih".into());
    }
    let mut changed = false;

    // 1) pesan baru
    match call(&tok, "getUpdates", json!({ "offset": offset, "timeout": 0, "limit": 100, "allowed_updates": ["message", "edited_message", "channel_post"] })) {
        Ok(ups) => {
            let mut db = st.db.lock().unwrap();
            for u in ups.as_array().cloned().unwrap_or_default() {
                db.offset = db.offset.max(u["update_id"].as_i64().unwrap_or(0) + 1);
                let msg = u.get("message").or(u.get("channel_post")).or(u.get("edited_message")).cloned().unwrap_or(Value::Null);
                if msg["chat"]["id"].as_i64() != Some(chat) {
                    continue;
                }
                // grup biasa yang dinaikkan menjadi supergrup → ikut pindah
                if let Some(nid) = msg["migrate_to_chat_id"].as_i64() {
                    db.chat = nid;
                    changed = true;
                    continue;
                }
                if let Some(it) = item_from(&msg) {
                    let edited = u.get("edited_message").is_some();
                    if absorb(&mut db, it, edited) {
                        db.dirty = true;
                        changed = true;
                    }
                }
            }
        }
        Err(e) if e.starts_with("CONFLICT") => {
            // webhook terpasang → lepaskan; atau laptop lain sedang mengambil pesan
            if e.contains("webhook") {
                let _ = call(&tok, "deleteWebhook", json!({}));
            }
        }
        Err(e) => {
            st.db.lock().unwrap().err = e.clone();
            return Err(e);
        }
    }

    // 2) indeks dari laptop lain (pesan yang di-pin bot)
    if let Ok(c) = call(&tok, "getChat", json!({ "chat_id": chat })) {
        let mut db = st.db.lock().unwrap();
        if let Some(t) = c["title"].as_str() {
            db.title = t.into();
        }
        let pin = &c["pinned_message"];
        let doc = &pin["document"];
        let mine = bot_id == 0 || pin["from"]["id"].as_i64() == Some(bot_id);
        if doc["file_name"].as_str() == Some(INDEX_NAME) && mine {
            let uid = doc["file_unique_id"].as_str().unwrap_or("").to_string();
            db.idx_msg = pin["message_id"].as_i64().unwrap_or(db.idx_msg);
            if uid != db.idx_uid {
                let fid = doc["file_id"].as_str().unwrap_or("").to_string();
                drop(db);
                let remote = download(&tok, &fid).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
                let mut db = st.db.lock().unwrap();
                if let Some(r) = remote {
                    if merge(&mut db, &r) {
                        changed = true;
                    }
                    // gabungan kita bisa lebih baru → kirim balik
                    db.dirty = true;
                }
                db.idx_uid = uid;
            }
        }
    }

    // 3) tanggal asli foto (EXIF) — hanya ada bila foto dikirim sebagai "File"
    //    (foto biasa dikompres Telegram dan data tanggalnya dibuang)
    let todo: Vec<Item> = {
        let db = st.db.lock().unwrap();
        db.items.values().filter(|i| i.x && i.k == "photo" && i.ex.is_empty() && !i.gone && i.s <= MAX_DOWN).take(8).cloned().collect()
    };
    for it in todo {
        let ex = full_file(app, &tok, &it).ok().and_then(|p| std::fs::read(p).ok()).and_then(|b| crate::lapangan::exif_time(&b)).unwrap_or_else(|| "-".into());
        let mut db = st.db.lock().unwrap();
        if let Some(x) = db.items.get_mut(&it.m) {
            x.ex = ex.clone();
            if ex != "-" {
                changed = true;
            }
        }
    }

    // 4) kirim indeks bila ada perubahan
    let dirty = st.db.lock().unwrap().dirty;
    if dirty {
        push_index(st, &tok, chat)?;
    }

    let mut db = st.db.lock().unwrap();
    db.last = now_ms();
    db.err.clear();
    save_db(app, &db);
    Ok(changed)
}

fn push_index(st: &Tg, tok: &str, chat: i64) -> Result<(), String> {
    let (body, idx_msg) = {
        let db = st.db.lock().unwrap();
        (index_json(&db), db.idx_msg)
    };
    let mut res = Err(String::new());
    if idx_msg != 0 {
        res = upload(
            tok,
            "editMessageMedia",
            &[("chat_id", chat.to_string()), ("message_id", idx_msg.to_string()), ("media", json!({ "type": "document", "media": "attach://idx", "caption": "TeCloud — daftar folder (jangan dihapus)" }).to_string())],
            ("idx", INDEX_NAME, &body),
        );
    }
    if res.is_err() {
        let m = upload(tok, "sendDocument", &[("chat_id", chat.to_string()), ("disable_notification", "true".into()), ("caption", "TeCloud — daftar folder (jangan dihapus)".into())], ("document", INDEX_NAME, &body))?;
        let id = m["message_id"].as_i64().unwrap_or(0);
        let _ = call(tok, "pinChatMessage", json!({ "chat_id": chat, "message_id": id, "disable_notification": true }));
        res = Ok(m);
    }
    let m = res?;
    let rotate = {
        let mut db = st.db.lock().unwrap();
        db.idx_msg = m["message_id"].as_i64().unwrap_or(db.idx_msg);
        db.idx_uid = m["document"]["file_unique_id"].as_str().unwrap_or("").into();
        db.dirty = false;
        let has = db.sb["u"].as_object().map(|u| !u.is_empty()).unwrap_or(false);
        has && now_ms() - db.sb_rot > SB_ROTATE_MS
    };
    if rotate {
        // gagal membuat cadangan tidak boleh menggagalkan sinkron
        let _ = sb_rotate(st, tok, chat);
    }
    Ok(())
}

/// Simpan salinan cadangan bergiliran ke maks. 5 pesan (pesan lama diganti, chat tidak penuh).
fn sb_rotate(st: &Tg, tok: &str, chat: i64) -> Result<(), String> {
    let now = now_ms();
    let (body, target) = {
        let db = st.db.lock().unwrap();
        let body = serde_json::to_vec(&json!({ "slidebar_backup": 1, "at": now, "sb": db.sb })).unwrap_or_default();
        let target = if db.sb_slots.len() >= SB_SLOTS { db.sb_slots.iter().min_by_key(|s| s.at).map(|s| s.m) } else { None };
        (body, target)
    };
    let caption = format!("Cadangan Slide Bar — {} (jangan dihapus)", stamp(now / 1000));
    let mut res = Err(String::new());
    if let Some(m) = target {
        res = upload(
            tok,
            "editMessageMedia",
            &[("chat_id", chat.to_string()), ("message_id", m.to_string()), ("media", json!({ "type": "document", "media": "attach://bk", "caption": caption }).to_string())],
            ("bk", SB_BACKUP_NAME, &body),
        );
    }
    if res.is_err() {
        res = upload(tok, "sendDocument", &[("chat_id", chat.to_string()), ("disable_notification", "true".into()), ("caption", caption.clone())], ("document", SB_BACKUP_NAME, &body));
    }
    let m = res?;
    let slot = Slot { m: m["message_id"].as_i64().unwrap_or(0), at: now, f: m["document"]["file_id"].as_str().unwrap_or("").into() };
    let mut db = st.db.lock().unwrap();
    if let Some(t) = target {
        db.sb_slots.retain(|s| s.m != t);
    }
    db.sb_slots.retain(|s| s.m != slot.m);
    db.sb_slots.push(slot);
    db.sb_slots.sort_by_key(|s| -s.at);
    db.sb_slots.truncate(SB_SLOTS);
    db.sb_rot = now;
    db.dirty = true; // daftar slot ikut tersimpan di indeks pada putaran berikutnya
    Ok(())
}

/// Sinkron di latar selama Slide Bar menyala (Telegram hanya menyimpan pesan ±24 jam).
pub fn start<R: Runtime>(app: &AppHandle<R>, st: Arc<Tg>) {
    ensure_loaded(app, &st);
    if st.running.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || loop {
        let ready = st.token.lock().unwrap().is_some() && st.db.lock().unwrap().chat != 0;
        if ready {
            match sync_once(&app, &st) {
                Ok(true) => {
                    let _ = app.emit("tg-changed", json!({}));
                }
                Ok(false) => {}
                Err(_) => {}
            }
            let ev = std::mem::take(&mut st.db.lock().unwrap().sb_ev);
            if ev {
                let _ = app.emit("sb-changed", json!({}));
            }
        }
        for _ in 0..SYNC_EVERY * 2 {
            std::thread::sleep(Duration::from_millis(500));
            if st.wake.swap(false, Ordering::SeqCst) {
                break;
            }
        }
    });
}

/* ---------------- Untuk Catatan Lapangan ---------------- */

/// Foto di folder (dan subfolder) TeCloud — dipakai Catatan Lapangan.
pub fn photos_in<R: Runtime>(app: &AppHandle<R>, st: &Tg, folder: &str) -> Vec<Item> {
    ensure_loaded(app, st);
    let db = st.db.lock().unwrap();
    db.items.values().filter(|i| !i.gone && !i.hid && i.k == "photo" && in_folder(&i.dir, folder)).cloned().collect()
}

/// Daftar folder utama TeCloud beserta jumlah foto & subfolder — untuk membuat
/// proyek Catatan Lapangan langsung dari folder yang sudah ada.
pub fn folder_summary<R: Runtime>(app: &AppHandle<R>, st: &Tg) -> Vec<Value> {
    ensure_loaded(app, st);
    let db = st.db.lock().unwrap();
    let mut tops: Vec<String> = vec![];
    let mut add = |n: &str| {
        let top = n.split('/').next().unwrap_or("").trim().to_string();
        if !top.is_empty() && !tops.iter().any(|t| t.eq_ignore_ascii_case(&top)) {
            tops.push(top);
        }
    };
    db.folders.iter().filter(|f| !f.del).for_each(|f| add(&f.name));
    db.items.values().filter(|i| !i.gone && !i.hid).for_each(|i| add(&i.dir));
    let mut out: Vec<Value> = tops
        .into_iter()
        .map(|top| {
            let photos: Vec<&Item> = db.items.values().filter(|i| !i.gone && !i.hid && i.k == "photo" && in_folder(&i.dir, &top)).collect();
            let mut subs: Vec<String> = vec![];
            let names = db.folders.iter().filter(|f| !f.del).map(|f| f.name.clone()).chain(photos.iter().map(|i| i.dir.clone()));
            for n in names {
                if in_folder(&n, &top) && n.len() > top.len() + 1 {
                    let sub = n[top.len() + 1..].split('/').next().unwrap_or("").to_string();
                    if !sub.is_empty() && !subs.contains(&sub) {
                        subs.push(sub);
                    }
                }
            }
            let first = photos.iter().map(|i| i.d).min().unwrap_or(0);
            let last = photos.iter().map(|i| i.d).max().unwrap_or(0);
            json!({ "name": top, "count": photos.len(), "first": first * 1000, "last": last * 1000, "subs": subs })
        })
        .collect();
    out.sort_by_key(|v| -v["last"].as_i64().unwrap_or(0));
    out
}

pub fn item<R: Runtime>(app: &AppHandle<R>, st: &Tg, m: i64) -> Option<Item> {
    ensure_loaded(app, st);
    st.db.lock().unwrap().items.get(&m).cloned()
}

pub fn thumb_of<R: Runtime>(app: &AppHandle<R>, st: &Tg, it: &Item) -> Option<String> {
    let tok = token(st).ok()?;
    thumb(app, &tok, it)
}

/// Berkas foto utuh dari Telegram (maks 20 MB), lewat cache.
pub fn photo_bytes<R: Runtime>(app: &AppHandle<R>, st: &Tg, it: &Item) -> Result<Vec<u8>, String> {
    let tok = token(st)?;
    let p = full_file(app, &tok, it)?;
    std::fs::read(p).map_err(|e| e.to_string())
}

pub fn ready<R: Runtime>(app: &AppHandle<R>, st: &Arc<Tg>) -> Value {
    ensure_loaded(app, st);
    status(st)
}

/// Saat Slide Bar menyala: lanjutkan sinkron bila TeCloud pernah disiapkan.
pub fn autostart<R: Runtime>(app: &AppHandle<R>, st: Arc<Tg>) {
    if db_path(app).exists() {
        start(app, st);
    }
}

/* ---------------- Untuk alat ---------------- */

fn public(it: &Item) -> Value {
    json!({ "id": it.m.to_string(), "type": it.k, "name": it.n, "size": it.s, "date": it.d * 1000, "from": it.from, "folder": it.dir, "fav": it.fav, "dur": it.dur, "w": it.w, "h": it.h, "thumb": !it.th.is_empty() || it.k == "photo", "cap": it.cap, "pc": it.pc, "ex": if it.ex == "-" { "" } else { it.ex.as_str() } })
}

fn status(st: &Tg) -> Value {
    let db = st.db.lock().unwrap();
    let has_token = st.token.lock().unwrap().is_some();
    json!({ "token": has_token, "ok": has_token && db.chat != 0, "bot": db.bot, "group": db.title, "chat": db.chat, "lastSync": db.last, "error": db.err, "count": db.items.values().filter(|i| !i.gone && !i.hid).count() })
}

fn ids(a: &Value) -> Vec<i64> {
    a["ids"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().and_then(|s| s.parse().ok()).or(x.as_i64())).collect()).unwrap_or_default()
}

fn get_item(st: &Tg, a: &Value) -> Result<Item, String> {
    let id: i64 = a["id"].as_str().and_then(|s| s.parse().ok()).or(a["id"].as_i64()).ok_or("Item tidak dikenal")?;
    st.db.lock().unwrap().items.get(&id).cloned().ok_or_else(|| "Item tidak ditemukan".into())
}

fn changed<R: Runtime>(app: &AppHandle<R>, st: &Tg) {
    {
        let mut db = st.db.lock().unwrap();
        db.dirty = true;
        save_db(app, &db);
    }
    st.wake.store(true, Ordering::SeqCst);
}

fn downloads<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    app.path().download_dir().unwrap_or_else(|_| std::env::temp_dir()).join("Slide Bar").join("TeCloud")
}

fn unique(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.to_string(), String::new()),
    };
    (2..).map(|i| dir.join(format!("{stem} ({i}){ext}"))).find(|p| !p.exists()).unwrap()
}

/// Sinkron data Slide Bar lewat bot yang sama dengan TeCloud. Pintu terpisah dari `tg`
/// supaya alat (sandbox) tidak pernah bisa membaca seluruh data atau kode sambung HP.
#[tauri::command(async)]
pub fn tg_sync(app: AppHandle, st: State<'_, Arc<Tg>>, cmd: String, args: Option<Value>) -> Result<Value, String> {
    sync_cmd(&app, st.inner().clone(), &cmd, args.unwrap_or(Value::Null))
}

pub fn sync_cmd<R: Runtime>(app: &AppHandle<R>, st: Arc<Tg>, cmd: &str, a: Value) -> Result<Value, String> {
    ensure_loaded(app, &st);
    let ready = st.token.lock().unwrap().is_some() && st.db.lock().unwrap().chat != 0;
    match cmd {
        "get" => {
            if ready {
                start(app, st.clone());
            }
            let db = st.db.lock().unwrap();
            Ok(json!({ "ready": ready, "doc": db.sb, "last": db.last, "err": db.err, "title": db.title, "bot": db.bot }))
        }
        "put" => {
            if !ready {
                return Err("SETUP: Bot Telegram belum disambungkan".into());
            }
            let mut db = st.db.lock().unwrap();
            if sb_merge(&mut db.sb, &a, now_ms()) {
                db.dirty = true;
                save_db(app, &db);
                st.wake.store(true, Ordering::SeqCst);
            }
            Ok(json!({ "doc": db.sb }))
        }
        "now" => {
            if !ready {
                return Err("SETUP: Bot Telegram belum disambungkan".into());
            }
            start(app, st.clone());
            sync_once(app, &st)?;
            let mut db = st.db.lock().unwrap();
            db.sb_ev = false;
            Ok(json!({ "doc": db.sb, "last": db.last }))
        }
        "backups" => {
            let db = st.db.lock().unwrap();
            Ok(json!(db.sb_slots.iter().map(|s| json!({ "m": s.m, "at": s.at })).collect::<Vec<_>>()))
        }
        "backup_now" => {
            let tok = token(&st)?;
            let chat = st.db.lock().unwrap().chat;
            sb_rotate(&st, &tok, chat)?;
            st.wake.store(true, Ordering::SeqCst);
            Ok(json!(true))
        }
        "backup" => {
            let tok = token(&st)?;
            let m = a["m"].as_i64().unwrap_or(0);
            let f = st.db.lock().unwrap().sb_slots.iter().find(|s| s.m == m).map(|s| s.f.clone()).filter(|f| !f.is_empty()).ok_or("Cadangan tidak ditemukan")?;
            let b = download(&tok, &f)?;
            let v: Value = serde_json::from_slice(&b).map_err(|_| "File cadangan rusak".to_string())?;
            Ok(v["sb"].clone())
        }
        "pair" => {
            // isi QR sambung HP: token + grup. Hanya ditampilkan di layar Pengaturan.
            let tok = token(&st)?;
            let db = st.db.lock().unwrap();
            if db.chat == 0 {
                return Err("SETUP: Grup belum dipilih".into());
            }
            Ok(json!(format!("slidebar://pair?v=1&t={}&c={}", tok, db.chat)))
        }
        _ => Err("Perintah tidak dikenal".into()),
    }
}

/// Semua fungsi TeCloud lewat satu pintu (dipanggil host hanya untuk alat berizin "telegram").
#[tauri::command(async)]
pub fn tg(app: AppHandle, st: State<'_, Arc<Tg>>, cmd: String, args: Option<Value>) -> Result<Value, String> {
    run(&app, st.inner().clone(), &cmd, args.unwrap_or(Value::Null))
}

pub fn run<R: Runtime>(app: &AppHandle<R>, st: Arc<Tg>, cmd: &str, a: Value) -> Result<Value, String> {
    let app = app.clone();
    ensure_loaded(&app, &st);
    match cmd {
        "status" => {
            start(&app, st.clone());
            Ok(status(&st))
        }
        "set_token" => {
            let t = a["token"].as_str().unwrap_or("").trim().to_string();
            if !valid_token(&t) {
                return Err("Bentuk token tidak benar. Contoh: 123456789:AAH… (salin utuh dari @BotFather)".into());
            }
            let me = call(&t, "getMe", json!({}))?;
            // getUpdates tidak bisa jalan bila bot memakai webhook
            let _ = call(&t, "deleteWebhook", json!({}));
            token_store::save(&t).map_err(|e| format!("Token tidak bisa disimpan: {e}"))?;
            *st.token.lock().unwrap() = Some(t);
            let mut db = st.db.lock().unwrap();
            if db.bot_id != 0 && db.bot_id != me["id"].as_i64().unwrap_or(0) {
                // bot lain → mulai dari awal
                *db = Db::default();
            }
            db.bot = me["username"].as_str().unwrap_or("").into();
            db.bot_id = me["id"].as_i64().unwrap_or(0);
            save_db(&app, &db);
            Ok(json!({ "bot": db.bot }))
        }
        "find_group" => {
            // hanya membaca, tidak mengonfirmasi pesan (pesan foto tetap bisa diambil nanti)
            let tok = token(&st)?;
            let offset = st.db.lock().unwrap().offset;
            let ups = call(&tok, "getUpdates", json!({ "offset": offset, "timeout": 0, "limit": 100, "allowed_updates": ["message", "my_chat_member"] }))?;
            let mut found: Vec<Value> = vec![];
            for u in ups.as_array().cloned().unwrap_or_default() {
                let chat = u["message"]["chat"].clone().as_object().map(|_| u["message"]["chat"].clone()).unwrap_or(u["my_chat_member"]["chat"].clone());
                let kind = chat["type"].as_str().unwrap_or("");
                if !(kind == "group" || kind == "supergroup") {
                    continue;
                }
                let id = chat["id"].as_i64().unwrap_or(0);
                let cmdmsg = u["message"]["text"].as_str().map(|t| t.starts_with("/tecloud")).unwrap_or(false);
                if let Some(f) = found.iter_mut().find(|f| f["id"] == id) {
                    if cmdmsg {
                        f["cmd"] = json!(true);
                    }
                } else {
                    found.push(json!({ "id": id, "title": chat["title"], "cmd": cmdmsg }));
                }
            }
            found.sort_by_key(|f| !f["cmd"].as_bool().unwrap_or(false));
            Ok(json!(found))
        }
        "set_group" => {
            let tok = token(&st)?;
            let id = a["id"].as_i64().ok_or("Grup tidak dikenal")?;
            let c = call(&tok, "getChat", json!({ "chat_id": id }))?;
            let bot_id = st.db.lock().unwrap().bot_id;
            let mem = call(&tok, "getChatMember", json!({ "chat_id": id, "user_id": bot_id })).unwrap_or(Value::Null);
            let admin = matches!(mem["status"].as_str(), Some("administrator") | Some("creator"));
            {
                let mut db = st.db.lock().unwrap();
                if db.chat != id {
                    db.items.clear();
                    db.folders.clear();
                    db.idx_msg = 0;
                    db.idx_uid.clear();
                }
                db.chat = id;
                db.title = c["title"].as_str().unwrap_or("Grup").into();
                save_db(&app, &db);
            }
            start(&app, st.clone());
            let r = sync_once(&app, &st);
            Ok(json!({ "admin": admin, "status": status(&st), "warn": r.err() }))
        }
        "disconnect" => {
            token_store::delete();
            *st.token.lock().unwrap() = None;
            *st.db.lock().unwrap() = Db::default();
            let _ = std::fs::remove_dir_all(root(&app));
            Ok(json!(true))
        }
        "sync" => {
            let ch = sync_once(&app, &st)?;
            Ok(json!({ "changed": ch, "status": status(&st) }))
        }
        "list" => {
            start(&app, st.clone());
            let db = st.db.lock().unwrap();
            let mut items: Vec<Value> = db.items.values().filter(|i| !i.gone && !i.hid).map(public).collect();
            items.reverse();
            let folders: Vec<String> = db.folders.iter().filter(|f| !f.del).map(|f| f.name.clone()).collect();
            drop(db);
            Ok(json!({ "items": items, "folders": folders, "status": status(&st) }))
        }
        "thumbs" => {
            let tok = token(&st)?;
            let want: Vec<Item> = {
                let db = st.db.lock().unwrap();
                ids(&a).iter().take(40).filter_map(|i| db.items.get(i).cloned()).collect()
            };
            let out = Mutex::new(serde_json::Map::new());
            let next = std::sync::atomic::AtomicUsize::new(0);
            std::thread::scope(|s| {
                for _ in 0..4 {
                    s.spawn(|| loop {
                        let i = next.fetch_add(1, Ordering::SeqCst);
                        let Some(it) = want.get(i) else { break };
                        if let Some(u) = thumb(&app, &tok, it) {
                            out.lock().unwrap().insert(it.m.to_string(), json!(u));
                        }
                    });
                }
            });
            Ok(Value::Object(out.into_inner().unwrap()))
        }
        "view" => {
            let tok = token(&st)?;
            let it = get_item(&st, &a)?;
            if it.k != "photo" {
                return Err("Hanya foto yang bisa ditampilkan di sini".into());
            }
            let p = full_file(&app, &tok, &it)?;
            let b = std::fs::read(&p).map_err(|e| e.to_string())?;
            let b = if b.len() > 2_500_000 || !matches!(mime_of(&b), "image/jpeg" | "image/png" | "image/webp" | "image/gif") { shrink(&b, 2400, 86).unwrap_or(b) } else { b };
            Ok(json!(data_url(&b)))
        }
        "open" => {
            // video/dokumen: unduh ke cache lalu buka dengan aplikasi bawaan Windows.
            let tok = token(&st)?;
            let it = get_item(&st, &a)?;
            let p = full_file(&app, &tok, &it)?;
            Ok(json!({ "path": p.to_string_lossy(), "risky": crate::aset::is_risky(&it.n) }))
        }
        "link" => {
            let it = get_item(&st, &a)?;
            let chat = st.db.lock().unwrap().chat;
            let s = chat.to_string();
            let url = match s.strip_prefix("-100") {
                Some(c) => format!("https://t.me/c/{c}/{}", it.m),
                None => "https://web.telegram.org/".into(),
            };
            Ok(json!(url))
        }
        "save" => {
            let tok = token(&st)?;
            let want: Vec<Item> = {
                let db = st.db.lock().unwrap();
                ids(&a).iter().filter_map(|i| db.items.get(i).cloned()).collect()
            };
            let base = downloads(&app);
            let (mut ok, mut fail, mut last) = (0, vec![], String::new());
            for (i, it) in want.iter().enumerate() {
                let _ = app.emit("tg-progress", json!({ "kind": "save", "done": i, "total": want.len(), "name": it.n }));
                let dir = base.join(if it.dir.is_empty() { "Pustaka".into() } else { safe_name(&it.dir) });
                let r = full_file(&app, &tok, it).and_then(|src| {
                    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                    let dst = unique(&dir, &safe_name(&it.n));
                    std::fs::copy(&src, &dst).map_err(|e| e.to_string())?;
                    Ok(dst)
                });
                match r {
                    Ok(p) => {
                        ok += 1;
                        last = p.to_string_lossy().into();
                    }
                    Err(e) => fail.push(json!({ "name": it.n, "error": e })),
                }
            }
            let _ = app.emit("tg-progress", json!({ "kind": "save", "done": want.len(), "total": want.len(), "end": true }));
            Ok(json!({ "saved": ok, "failed": fail, "last": last, "folder": base.to_string_lossy() }))
        }
        "set" => {
            let list = ids(&a);
            let t = now_ms();
            {
                let mut db = st.db.lock().unwrap();
                if let Some(f) = a["folder"].as_str() {
                    ensure_folder(&mut db, f);
                }
                for id in &list {
                    if let Some(it) = db.items.get_mut(id) {
                        if let Some(f) = a["folder"].as_str() {
                            it.dir = f.into();
                            // folder "Proyek/45%" → kemajuan 45%
                            it.pc = f.rsplit('/').next().and_then(percent).filter(|_| f.contains('/'));
                            it.ga = false;
                        }
                        if let Some(c) = a["cap"].as_str() {
                            it.cap = c.trim().chars().take(500).collect();
                            it.ga = false;
                        }
                        if let Some(v) = a["fav"].as_bool() {
                            it.fav = v;
                        }
                        it.t = t;
                    }
                }
            }
            changed(&app, &st);
            Ok(json!(list.len()))
        }
        "folder_add" | "folder_rename" | "folder_del" => {
            let name = a["name"].as_str().unwrap_or("").trim().to_string();
            if name.is_empty() || name.chars().count() > 120 {
                return Err("Nama folder 1–60 huruf".into());
            }
            let t = now_ms();
            {
                let mut db = st.db.lock().unwrap();
                match cmd {
                    "folder_add" => {
                        if db.folders.iter().any(|f| f.name.eq_ignore_ascii_case(&name) && !f.del) {
                            return Err("Folder itu sudah ada".into());
                        }
                        ensure_folder(&mut db, &name);
                    }
                    "folder_rename" => {
                        let to = a["to"].as_str().unwrap_or("").trim().to_string();
                        if to.is_empty() || to.chars().count() > 120 {
                            return Err("Nama folder 1–60 huruf".into());
                        }
                        if db.folders.iter().any(|f| f.name.eq_ignore_ascii_case(&to) && !f.del && !f.name.eq(&name)) {
                            return Err("Folder itu sudah ada".into());
                        }
                        // ikut pindahkan subfolder: "A/45%" → "B/45%"
                        let moved = |d: &str| -> Option<String> { if d == name { Some(to.clone()) } else { d.strip_prefix(&format!("{name}/")).map(|r| format!("{to}/{r}")) } };
                        let olds: Vec<String> = db.folders.iter().filter(|f| !f.del && moved(&f.name).is_some()).map(|f| f.name.clone()).collect();
                        for o in &olds {
                            let n = moved(o).unwrap();
                            ensure_folder(&mut db, &n);
                        }
                        for f in db.folders.iter_mut().filter(|f| olds.contains(&f.name)) {
                            f.del = true;
                            f.t = t;
                        }
                        for it in db.items.values_mut() {
                            if let Some(n) = moved(&it.dir) {
                                it.dir = n;
                                it.t = t;
                            }
                        }
                    }
                    _ => {
                        for f in db.folders.iter_mut().filter(|f| in_folder(&f.name, &name)) {
                            f.del = true;
                            f.t = t;
                        }
                        // isi folder kembali ke Pustaka, tidak ikut terhapus
                        for it in db.items.values_mut().filter(|i| in_folder(&i.dir, &name)) {
                            it.dir.clear();
                            it.t = t;
                        }
                    }
                }
            }
            changed(&app, &st);
            Ok(json!(true))
        }
        "delete" => {
            let tok = token(&st)?;
            let chat = st.db.lock().unwrap().chat;
            let (mut del, mut hid) = (0, 0);
            for id in ids(&a) {
                let ok = call(&tok, "deleteMessage", json!({ "chat_id": chat, "message_id": id })).is_ok();
                let mut db = st.db.lock().unwrap();
                if let Some(it) = db.items.get_mut(&id) {
                    if ok {
                        it.gone = true;
                        del += 1;
                    } else {
                        it.hid = true;
                        hid += 1;
                    }
                    it.t = now_ms();
                }
            }
            changed(&app, &st);
            Ok(json!({ "deleted": del, "hidden": hid }))
        }
        "upload" => {
            let tok = token(&st)?;
            let chat = st.db.lock().unwrap().chat;
            if chat == 0 {
                return Err("SETUP: Grup belum dipilih".into());
            }
            let folder = a["folder"].as_str().unwrap_or("").to_string();
            let paths: Vec<String> = a["paths"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            let total = paths.len();
            let (mut ok, mut fail) = (0, vec![]);
            for (i, p) in paths.iter().enumerate() {
                let path = Path::new(p);
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
                let _ = app.emit("tg-progress", json!({ "kind": "upload", "done": i, "total": total, "name": name, "folder": folder }));
                let r = (|| -> Result<Item, String> {
                    let meta = std::fs::metadata(path).map_err(|_| "File tidak ditemukan".to_string())?;
                    if meta.is_dir() {
                        return Err("Folder tidak bisa diunggah, pilih file-nya".into());
                    }
                    if meta.len() > MAX_UP {
                        return Err("Lebih dari 50 MB (batas bot Telegram)".into());
                    }
                    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                    let mut fields = vec![("chat_id", chat.to_string()), ("disable_notification", "true".to_string())];
                    if !folder.is_empty() {
                        // "Ruko Sukun/45%" → "#Ruko_Sukun 45%" (dibaca balik oleh parse_caption)
                        let mut segs = folder.split('/');
                        let head = segs.next().unwrap_or("").replace(' ', "_");
                        let tail: Vec<&str> = segs.collect();
                        fields.push(("caption", if tail.is_empty() { format!("#{head}") } else { format!("#{head} {}", tail.join(" ")) }));
                    }
                    let msg = upload(&tok, "sendDocument", &fields, ("document", &name, &bytes))?;
                    let mut it = item_from(&msg).ok_or("Telegram tidak mengembalikan file")?;
                    it.dir = folder.clone();
                    it.t = now_ms();
                    if it.n.is_empty() {
                        it.n = name.clone();
                    }
                    // simpan salinan lokal supaya pratinjau langsung tersedia
                    let dir = root(&app).join("cache").join(safe_name(&it.u));
                    if std::fs::create_dir_all(&dir).is_ok() {
                        let _ = std::fs::write(dir.join(safe_name(&it.n)), &bytes);
                    }
                    Ok(it)
                })();
                match r {
                    Ok(it) => {
                        ok += 1;
                        let mut db = st.db.lock().unwrap();
                        ensure_folder(&mut db, &folder);
                        db.items.insert(it.m, it);
                    }
                    Err(e) => fail.push(json!({ "name": name, "error": e })),
                }
            }
            let _ = app.emit("tg-progress", json!({ "kind": "upload", "done": total, "total": total, "end": true }));
            changed(&app, &st);
            Ok(json!({ "uploaded": ok, "failed": fail }))
        }
        _ => Err("Perintah TeCloud tidak dikenal".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sb_merging() {
        let now = 10_000_000_000i64;
        let mut a = json!({ "u": { "todos#1": { "at": 5, "h": "a", "v": { "text": "lama" } }, "note": { "at": 9, "h": "n", "v": "x" } } });
        let b = json!({ "u": { "todos#1": { "at": 7, "h": "b", "v": { "text": "baru" } }, "items#2": { "at": 3, "h": "c", "v": {} }, "note": { "at": 2, "h": "z", "v": "y" } } });
        assert!(sb_merge(&mut a, &b, now));
        assert_eq!(a["u"]["todos#1"]["v"]["text"], "baru");
        assert_eq!(a["u"]["note"]["v"], "x"); // lokal lebih baru tetap
        assert!(a["u"]["items#2"].is_object());
        // idempoten
        assert!(!sb_merge(&mut a, &b, now));
        // seri → hash terbesar menang, di kedua arah hasilnya sama
        let mut x = json!({ "u": { "k": { "at": 5, "h": "aa", "v": 1 } } });
        let mut y = json!({ "u": { "k": { "at": 5, "h": "bb", "v": 2 } } });
        let (x0, y0) = (x.clone(), y.clone());
        sb_merge(&mut x, &y0, now);
        sb_merge(&mut y, &x0, now);
        assert_eq!(x, y);
        // tanda hapus kedaluwarsa dibuang
        let mut t = json!({ "u": { "old": { "at": 1, "h": "", "d": true } } });
        assert!(sb_merge(&mut t, &json!({ "u": {} }), now));
        assert!(t["u"]["old"].is_null());
        let mut s1 = vec![Slot { m: 1, at: 1, f: "".into() }];
        let more: Vec<Slot> = (2..9).map(|i| Slot { m: i, at: i, f: "".into() }).collect();
        assert!(merge_slots(&mut s1, &more));
        assert_eq!(s1.len(), SB_SLOTS);
        assert_eq!(s1[0].m, 8);
    }

    #[test]
    fn token_shape() {
        assert!(valid_token("8012345678:AAHfiqksKZ8WmR2zSjiQ7_v4TMAKdiHm9T0"));
        assert!(!valid_token("8012345678"));
        assert!(!valid_token("abc:AAHfiqksKZ8WmR2zSjiQ7_v4TMAKdiHm9T0"));
        assert!(!valid_token("8012345678:pendek"));
        assert_eq!(hide("https://api.telegram.org/bot1:SECRET/getMe".into(), "1:SECRET"), "https://api.telegram.org/bot<token>/getMe");
    }

    #[test]
    fn dates() {
        // 2026-12-16 15:50:58 UTC → 22:50:58 WIB
        assert_eq!(stamp(1797436258), "20261216_225058");
        assert_eq!(ymd(0), (1970, 1, 1, 0, 0, 0));
    }

    #[test]
    fn parse_messages() {
        let photo = json!({ "message_id": 10, "date": 1797436258, "from": { "first_name": "Ahmad" }, "caption": "survei #Survei_Lokasi",
            "photo": [ { "file_id": "s", "file_unique_id": "us", "width": 90, "height": 120 }, { "file_id": "m", "file_unique_id": "um", "width": 320, "height": 427 }, { "file_id": "b", "file_unique_id": "ub", "width": 1280, "height": 1707, "file_size": 200000 } ] });
        let it = item_from(&photo).unwrap();
        assert_eq!((it.k.as_str(), it.f.as_str(), it.th.as_str(), it.dir.as_str(), it.from.as_str()), ("photo", "b", "m", "Survei Lokasi", "Ahmad"));
        let doc = json!({ "message_id": 11, "date": 1, "document": { "file_id": "d", "file_unique_id": "ud", "file_name": "RAB.xlsx", "mime_type": "application/vnd.ms-excel", "file_size": 5000 } });
        assert_eq!(item_from(&doc).unwrap().k, "doc");
        let img = json!({ "message_id": 12, "date": 1, "document": { "file_id": "d", "file_unique_id": "ud2", "file_name": "foto asli.JPG", "file_size": 5000 } });
        assert_eq!(item_from(&img).unwrap().k, "photo");
        let vid = json!({ "message_id": 13, "date": 1, "video": { "file_id": "v", "file_unique_id": "uv", "duration": 42, "width": 1920, "height": 1080, "thumbnail": { "file_id": "vt", "file_unique_id": "x" } } });
        let v = item_from(&vid).unwrap();
        assert_eq!((v.k.as_str(), v.dur, v.th.as_str()), ("video", 42, "vt"));
        let idx = json!({ "message_id": 14, "date": 1, "document": { "file_id": "i", "file_unique_id": "ui", "file_name": INDEX_NAME } });
        assert!(item_from(&idx).is_none());
        assert!(item_from(&json!({ "message_id": 15, "date": 1, "text": "halo" })).is_none());
    }

    #[test]
    fn captions() {
        let c = parse_caption("#Ruko_Sukun Pengecoran kolom lantai 2 as B-3 45%");
        assert_eq!(c, Caption { dir: "Ruko Sukun/45%".into(), cap: "Pengecoran kolom lantai 2 as B-3".into(), pc: Some(45.0) });
        let c = parse_caption("Bekisting balok #Ruko_Sukun 47,5%");
        assert_eq!((c.dir.as_str(), c.cap.as_str(), c.pc), ("Ruko Sukun/47,5%", "Bekisting balok", Some(47.5)));
        let c = parse_caption("#Ruko_Sukun - cek dimensi");
        assert_eq!((c.dir.as_str(), c.cap.as_str(), c.pc), ("Ruko Sukun", "cek dimensi", None));
        let c = parse_caption("diskon 150% bukan persen #tecloud");
        assert_eq!((c.dir.as_str(), c.pc), ("", None));
        let mut db = Db::default();
        ensure_folder(&mut db, "Ruko Sukun/45%");
        assert_eq!(db.folders.len(), 2);
        assert_eq!(canon(&db, "ruko sukun/45%"), "Ruko Sukun/45%");
        assert_eq!(canon(&db, "RUKO SUKUN/50%"), "Ruko Sukun/50%");
        assert!(in_folder("Ruko Sukun/45%", "ruko sukun") && in_folder("Ruko Sukun", "Ruko Sukun") && !in_folder("Ruko Sukunan", "Ruko Sukun"));
    }

    #[test]
    fn albums() {
        let ph = |m: i64, g: &str, cap: Option<&str>| {
            let mut v = json!({ "message_id": m, "date": 1797436258, "media_group_id": g, "photo": [ { "file_id": format!("f{m}"), "file_unique_id": format!("u{m}"), "width": 800, "height": 600 } ] });
            if let Some(c) = cap { v["caption"] = json!(c); }
            item_from(&v).unwrap()
        };
        let mut db = Db::default();
        // foto 2 datang sebelum foto berketerangan
        assert!(absorb(&mut db, ph(2, "A", None), false));
        assert!(absorb(&mut db, ph(1, "A", Some("#Pak_2026 Pengaspalan 45%")), false));
        for m in [3, 4, 5] {
            absorb(&mut db, ph(m, "A", None), false);
        }
        for m in 1..=5 {
            let it = &db.items[&m];
            assert_eq!((it.dir.as_str(), it.cap.as_str(), it.pc), ("Pak 2026/45%", "Pengaspalan", Some(45.0)), "foto {m}");
        }
        // foto dengan keterangan sendiri di album tetap memakai keterangannya
        absorb(&mut db, ph(6, "A", Some("#Pak_2026 Marka jalan 50%")), false);
        assert_eq!(db.items[&6].dir, "Pak 2026/50%");
        // keterangan diedit di Telegram → seluruh album ikut
        assert!(absorb(&mut db, ph(1, "A", Some("#Pak_2026 Pengaspalan lapis 2 47%")), true));
        assert_eq!(db.items[&3].cap, "Pengaspalan lapis 2");
        assert_eq!(db.items[&3].dir, "Pak 2026/47%");
        assert!(!absorb(&mut db, ph(3, "A", None), false), "pesan lama tidak dobel");
        // album lain tanpa keterangan tetap di Pustaka
        absorb(&mut db, ph(9, "B", None), false);
        assert_eq!(db.items[&9].dir, "");
    }

    #[test]
    fn merging() {
        let mut db = Db::default();
        db.items.insert(1, Item { m: 1, dir: "A".into(), t: 100, ..Default::default() });
        db.folders.push(Folder { name: "A".into(), t: 100, del: false });
        let remote = json!({ "items": [
            { "m": 1, "k": "photo", "n": "x", "d": 1, "f": "f", "u": "u", "dir": "B", "t": 200 },
            { "m": 2, "k": "photo", "n": "y", "d": 1, "f": "f", "u": "u2", "t": 50 }
        ], "folders": [ { "name": "A", "t": 50, "del": true }, { "name": "B", "t": 200 } ] });
        assert!(merge(&mut db, &remote));
        assert_eq!(db.items[&1].dir, "B");
        assert_eq!(db.items.len(), 2);
        assert!(!db.folders.iter().find(|f| f.name == "A").unwrap().del, "folder lokal lebih baru menang");
        assert!(!merge(&mut db, &remote), "kedua kali tidak ada perubahan");
    }

    #[test]
    fn multipart_body() {
        let (ct, body) = multipart(&[("chat_id", "-100".into())], ("document", "a\"b.txt", b"ISI"));
        let b = ct.split("boundary=").nth(1).unwrap();
        let s = String::from_utf8(body).unwrap();
        assert!(s.starts_with(&format!("--{b}\r\n")));
        assert!(s.contains("name=\"chat_id\"\r\n\r\n-100\r\n"));
        assert!(s.contains("filename=\"a_b.txt\""));
        assert!(s.ends_with(&format!("ISI\r\n--{b}--\r\n")));
    }

    /// Alur lengkap terhadap Bot API palsu (/tmp/tgfake/server.py).
    /// Jalankan: SB_TG_API=http://127.0.0.1:8799 cargo test tg::tests::fake_flow
    #[test]
    fn fake_flow() {
        if std::env::var("SB_TG_API").is_err() {
            return;
        }
        let tmp = std::env::temp_dir().join("sb-tg-test");
        let _ = std::fs::remove_dir_all(&tmp);
        std::env::set_var("SB_TG_DIR", tmp.join("laptop1"));
        std::env::set_var("SB_TG_TOKEN_FILE", tmp.join("token1"));
        std::fs::create_dir_all(&tmp).unwrap();
        let app = tauri::test::mock_app();
        let h = app.handle().clone();
        let st = Arc::new(Tg::default());
        let r = |cmd: &str, a: Value| run(&h, st.clone(), cmd, a);
        assert!(r("set_token", json!({ "token": "salah" })).is_err());
        assert!(r("set_token", json!({ "token": "8012345678:AAHfiqksKZ8WmR2zSjiQ7_v4TMAKdiHmXXX" })).unwrap_err().contains("Token bot salah"));
        assert_eq!(r("set_token", json!({ "token": "8012345678:AAHfiqksKZ8WmR2zSjiQ7_v4TMAKdiHm9T0" })).unwrap()["bot"], "TeCloudAhmadBot");
        let groups = r("find_group", json!({})).unwrap();
        assert_eq!(groups[0]["id"], -1001234567890i64);
        assert_eq!(groups[0]["cmd"], true);
        let sg = r("set_group", json!({ "id": -1001234567890i64 })).unwrap();
        assert_eq!(sg["admin"], true);
        assert!(sg["warn"].is_null(), "{sg}");
        let l = r("list", json!({})).unwrap();
        let items = l["items"].as_array().unwrap();
        assert_eq!(items.len(), 5, "3 foto + video + dokumen, grup lain diabaikan");
        assert_eq!(items[0]["name"], "RAB.xlsx");
        assert_eq!(l["folders"], json!(["Survei Lokasi"]));
        assert!(items.iter().any(|i| i["folder"] == "Survei Lokasi"));
        // indeks dibuat & di-pin
        assert_ne!(st.db.lock().unwrap().idx_msg, 0);
        // thumbnail
        let th = r("thumbs", json!({ "ids": ["10", "11", "20", "21"] })).unwrap();
        assert!(th["10"].as_str().unwrap().starts_with("data:image/jpeg;base64,"));
        assert!(th["20"].as_str().is_some(), "thumbnail video");
        assert!(th.get("21").is_none(), "dokumen tanpa thumbnail");
        assert!(r("view", json!({ "id": "10" })).unwrap().as_str().unwrap().starts_with("data:image/jpeg"));
        assert!(r("open", json!({ "id": "20" })).unwrap_err().starts_with("BIG:"), "video > 20 MB");
        assert_eq!(r("link", json!({ "id": "20" })).unwrap(), "https://t.me/c/1234567890/20");
        // unggah
        let f = tmp.join("Denah Lt1.jpg");
        image::RgbImage::new(64, 48).save(&f).unwrap();
        let up = r("upload", json!({ "paths": [f.to_string_lossy(), tmp.join("tidak-ada.png").to_string_lossy()], "folder": "Proyek Ruko" })).unwrap();
        assert_eq!(up["uploaded"], 1);
        assert_eq!(up["failed"].as_array().unwrap().len(), 1);
        let l = r("list", json!({})).unwrap();
        assert_eq!(l["items"][0]["name"], "Denah Lt1.jpg");
        assert_eq!(l["items"][0]["folder"], "Proyek Ruko");
        let up_id = l["items"][0]["id"].as_str().unwrap().to_string();
        // rapikan
        r("set", json!({ "ids": ["10", "12"], "folder": "Proyek Ruko", "fav": true })).unwrap();
        r("folder_add", json!({ "name": "Interior" })).unwrap();
        assert!(r("folder_add", json!({ "name": "interior" })).is_err());
        r("folder_rename", json!({ "name": "Survei Lokasi", "to": "Survei" })).unwrap();
        // keterangan manual & persen dari subfolder
        r("set", json!({ "ids": ["11"], "folder": "Proyek Ruko/45%", "cap": "Pengecoran kolom lt 2" })).unwrap();
        let it = st.db.lock().unwrap().items[&11].clone();
        assert_eq!((it.dir.as_str(), it.cap.as_str(), it.pc), ("Proyek Ruko/45%", "Pengecoran kolom lt 2", Some(45.0)));
        r("set", json!({ "ids": ["11"], "folder": "Proyek Ruko" })).unwrap();
        assert_eq!(st.db.lock().unwrap().items[&11].pc, None);
        let fs = folder_summary(&h, &st);
        let ruko = fs.iter().find(|f| f["name"] == "Proyek Ruko").expect("folder Proyek Ruko");
        assert_eq!(ruko["subs"], json!(["45%"]));
        assert!(ruko["count"].as_u64().unwrap() >= 1);
        // foto yang dikirim sebagai File → EXIF diperiksa saat sinkron
        assert!(st.db.lock().unwrap().items.values().any(|i| i.x && i.k == "photo"));
        let s = r("sync", json!({})).unwrap();
        assert!(s["status"]["ok"].as_bool().unwrap());
        assert!(st.db.lock().unwrap().items.values().filter(|i| i.x && i.k == "photo").all(|i| !i.ex.is_empty()), "EXIF sudah dicek");
        // hapus: pesan lama → disembunyikan, pesan baru → terhapus
        let d = r("delete", json!({ "ids": ["12", up_id] })).unwrap();
        assert_eq!((d["deleted"].as_i64(), d["hidden"].as_i64()), (Some(1), Some(1)));
        r("sync", json!({})).unwrap();
        let l1 = r("list", json!({})).unwrap();
        // simpan ke PC
        let sv = r("save", json!({ "ids": ["10", "21"] })).unwrap();
        assert_eq!(sv["saved"], 2, "{sv}");

        // laptop kedua: bot & grup sama, pesan sudah diambil laptop 1 → isi dari indeks
        std::env::set_var("SB_TG_DIR", tmp.join("laptop2"));
        let st2 = Arc::new(Tg::default());
        let r2 = |cmd: &str, a: Value| run(&h, st2.clone(), cmd, a);
        r2("set_token", json!({ "token": "8012345678:AAHfiqksKZ8WmR2zSjiQ7_v4TMAKdiHm9T0" })).unwrap();
        r2("set_group", json!({ "id": -1001234567890i64 })).unwrap();
        let l2 = r2("list", json!({})).unwrap();
        assert_eq!(l2["items"], l1["items"], "laptop 2 sama dengan laptop 1");
        let mut f2: Vec<String> = serde_json::from_value(l2["folders"].clone()).unwrap();
        f2.sort();
        assert_eq!(f2, vec!["Interior", "Proyek Ruko", "Proyek Ruko/45%", "Survei"]);
        // sinkron data Slide Bar: laptop 1 menyimpan, laptop 2 menerima, lalu sebaliknya
        let s1 = |cmd: &str, a: Value| sync_cmd(&h, st.clone(), cmd, a);
        let s2 = |cmd: &str, a: Value| sync_cmd(&h, st2.clone(), cmd, a);
        assert_eq!(s1("get", json!({})).unwrap()["ready"], true);
        s1("put", json!({ "u": { "todos#a": { "at": 100, "h": "x", "v": { "id": "a", "text": "Beli semen" } } } })).unwrap();
        s1("now", json!({})).unwrap();
        let d2 = s2("now", json!({})).unwrap();
        assert_eq!(d2["doc"]["u"]["todos#a"]["v"]["text"], "Beli semen");
        s2("put", json!({ "u": { "todos#a": { "at": 200, "h": "y", "v": { "id": "a", "text": "Beli semen 40 sak" } }, "items#p": { "at": 150, "h": "z", "v": { "id": "p" } } } })).unwrap();
        s2("now", json!({})).unwrap();
        let d1 = s1("now", json!({})).unwrap();
        assert_eq!(d1["doc"]["u"]["todos#a"]["v"]["text"], "Beli semen 40 sak");
        assert!(d1["doc"]["u"]["items#p"].is_object());
        // cadangan bergiliran
        s1("backup_now", json!({})).unwrap();
        let bk = s1("backups", json!({})).unwrap();
        assert!(bk.as_array().unwrap().len() >= 2, "otomatis + manual: {bk}");
        let m = bk[0]["m"].as_i64().unwrap();
        let back = s1("backup", json!({ "m": m })).unwrap();
        assert_eq!(back["u"]["todos#a"]["v"]["text"], "Beli semen 40 sak");
        assert!(s1("pair", json!({})).unwrap().as_str().unwrap().starts_with("slidebar://pair?v=1&t=8012345678:"));
        // titipan dari HP di indeks → masuk galeri dengan folder dari keterangan
        let mut db = Db { chat: -1001234567890, ..Default::default() };
        let remote = json!({ "inbox": [ { "message_id": 9001, "date": 1765000000, "chat": { "id": -1001234567890i64 }, "photo": [ { "file_id": "a", "file_unique_id": "ua", "width": 1280, "height": 960 } ], "caption": "#Gedung_Serbaguna/Struktur Pengecoran kolom 45%" } ] });
        assert!(merge(&mut db, &remote));
        let it = &db.items[&9001];
        assert_eq!(it.dir, "Gedung Serbaguna/Struktur/45%");
        assert_eq!(it.cap, "Pengecoran kolom");
        assert!(!merge(&mut db, &remote), "titipan yang sama tidak diproses dua kali");
        // putus
        r2("disconnect", json!({})).unwrap();
        assert_eq!(r2("status", json!({})).unwrap()["token"], false);
    }
}
