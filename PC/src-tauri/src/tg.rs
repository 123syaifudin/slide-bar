//! TeCloud + sinkron data lewat bot Telegram milik pengguna sendiri.
//!
//! Satu bot + satu grup. Isinya: foto/berkas proyek (galeri TeCloud) dan data sinkron
//! (to-do, catatan, progres alat, dll.). Semuanya dicatat di berkas indeks `tecloud-index.json`
//! yang di-pin bot di grup; format sama persis dengan DeckCraft Lite (HP), jadi HP bisa sinkron
//! langsung dari JSON ini tanpa menunggu PC. Token bot disimpan di `secrets.dat` (terenkripsi), tidak pernah
//! dikirim ke tampilan, dan tidak ikut di pesan galat.
//!
//! Indeks yang besar dipecah menjadi berkas-berkas kecil (lihat `indeks.rs`).
//! Beban JSON: indeks hanya diunduh ulang bila `file_unique_id`-nya berubah, data sinkron digabung
//! per unit (hanya unit yang berubah dikirim), dan unit yang dihapus dipangkas setelah 30 hari.

use std::{
    io::Read,
    path::PathBuf,
    sync::{
        atomic::{AtomicI64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::Engine;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::store::Store;

const INDEX_NAME: &str = "tecloud-index.json";
const TOMB_MS: i64 = 30 * 86400 * 1000;
const MAX_UP: usize = 48 * 1024 * 1024;
const BACKUP_EVERY_MS: i64 = 6 * 3600 * 1000;
const MAX_BACKUPS: usize = 5;

#[derive(Default)]
pub struct Tg {
    write: Mutex<()>,
    /// Indeks galeri terakhir (dipakai bersama tanpa disalin).
    cache: Mutex<Option<(String, i64, Arc<Value>)>>,
    index_at: AtomicI64,
    last_sync: AtomicI64,
    err: Mutex<String>,
    thumbs: Thumbs,
    parts: crate::indeks::Cache,
}

/// Thumbnail di RAM paling banyak 12 MB; sisanya di cache disk.
struct Thumbs(crate::cache::Lru);
impl Default for Thumbs {
    fn default() -> Self {
        Thumbs(crate::cache::Lru::new(12 << 20))
    }
}

impl Tg {
    pub fn thumb_bytes(&self) -> usize {
        self.thumbs.0.bytes()
    }
    pub fn thumb_clear(&self) {
        self.thumbs.0.clear();
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

// ------------------------------------------------------------------ Telegram

fn base() -> String {
    std::env::var("SB_TG_API").unwrap_or_else(|_| "https://api.telegram.org".into())
}

/// Satu penghubung untuk semua permintaan: koneksi TLS dipakai ulang, tidak dibuat baru tiap foto.
fn agent() -> &'static ureq::Agent {
    static A: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    A.get_or_init(|| {
        let mut b = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).timeout(Duration::from_secs(120)).max_idle_connections_per_host(6);
        // ureq memakai native-tls: konektor TLS harus dipasang sendiri, kalau tidak https ditolak
        // ("Unknown Scheme: cannot make HTTPS request because no TLS backend is configured").
        if let Ok(tls) = native_tls::TlsConnector::new() {
            b = b.tls_connector(std::sync::Arc::new(tls));
        }
        b.build()
    })
}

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
                401 | 404 => "Token bot tidak berlaku. Periksa token dari @BotFather.".into(),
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
    parse_reply(agent().post(&format!("{}/bot{}/{}", base(), token, method)).send_json(params), token)
}

fn multipart(fields: &[(&str, String)], files: &[(String, String, Vec<u8>)]) -> (String, Vec<u8>) {
    let b = format!("----slidebar{:x}", now_ms());
    let mut body = Vec::new();
    for (k, v) in fields {
        body.extend_from_slice(format!("--{b}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
    }
    for (k, name, data) in files {
        let safe: String = name.chars().map(|c| if matches!(c, '"' | '\r' | '\n') { '_' } else { c }).collect();
        body.extend_from_slice(format!("--{b}\r\nContent-Disposition: form-data; name=\"{k}\"; filename=\"{safe}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
        body.extend_from_slice(data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{b}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={b}"), body)
}

fn upload(token: &str, method: &str, fields: &[(&str, String)], files: &[(String, String, Vec<u8>)]) -> Result<Value, String> {
    let (ct, body) = multipart(fields, files);
    parse_reply(agent().post(&format!("{}/bot{}/{}", base(), token, method)).set("Content-Type", &ct).send_bytes(&body), token)
}

fn download(token: &str, file_id: &str) -> Result<Vec<u8>, String> {
    let f = call(token, "getFile", json!({ "file_id": file_id }))?;
    let path = f["file_path"].as_str().ok_or("Berkas tidak tersedia di Telegram")?;
    let resp = agent().get(&format!("{}/file/bot{}/{}", base(), token, path)).call().map_err(|e| format!("OFFLINE: {}", hide(e.to_string(), token)))?;
    let mut buf = Vec::new();
    resp.into_reader().take(64 * 1024 * 1024).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

// ------------------------------------------------------------------ penggabungan data sinkron

/// Gabung unit per kunci; yang `at`-nya lebih baru menang (seri: hash `h` terbesar). Sama dengan HP.
pub fn sb_merge(dst: &mut Value, src: &Value, now: i64) -> bool {
    let Some(su) = src.get("u").and_then(|u| u.as_object()) else { return false };
    if !dst.is_object() {
        *dst = json!({});
    }
    if !dst["u"].is_object() {
        dst["u"] = json!({});
    }
    let Some(du) = dst["u"].as_object_mut() else { return false };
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

// ------------------------------------------------------------------ konfigurasi

struct Cfg {
    token: String,
    chat: i64,
    bot: String,
    bot_id: i64,
    title: String,
}

fn store(app: &AppHandle) -> Arc<Store> {
    app.state::<Arc<Store>>().inner().clone()
}

fn cfg_json(app: &AppHandle) -> Value {
    let v = store(app).get("tgcfg");
    if v.is_object() {
        v
    } else {
        json!({})
    }
}

fn load(app: &AppHandle) -> Option<Cfg> {
    let s = store(app);
    let token = s.secret("tg_token")?;
    let c = cfg_json(app);
    Some(Cfg { token, chat: c["chat"].as_i64().unwrap_or(0), bot: c["bot"].as_str().unwrap_or("").into(), bot_id: c["bot_id"].as_i64().unwrap_or(0), title: c["title"].as_str().unwrap_or("").into() })
}

/// Teks sambung penuh untuk HP (dipakai QR dan kode pendek). Jangan ditampilkan ke UI selain pasangan itu.
pub fn pair_string(app: &AppHandle) -> Result<String, String> {
    let c = ready(app)?;
    Ok(format!("slidebar://pair?v=1&t={}&c={}", c.token, c.chat))
}

fn ready(app: &AppHandle) -> Result<Cfg, String> {
    match load(app) {
        Some(c) if c.chat != 0 => Ok(c),
        Some(_) => Err("SETUP: Pilih grup Telegram dulu (Pengaturan › Cadangan & sinkron)".into()),
        None => Err("SETUP: Sambungkan bot Telegram dulu (Pengaturan › Cadangan & sinkron)".into()),
    }
}

fn cfg_set(app: &AppHandle, f: impl FnOnce(&mut Value)) {
    let mut v = cfg_json(app);
    f(&mut v);
    store(app).set("tgcfg", v);
}

// ------------------------------------------------------------------ indeks

fn empty_index(chat: i64) -> Value {
    json!({ "tecloud": 1, "chat": chat, "items": [], "folders": [], "inbox": [], "sb": { "u": {} } })
}

fn read_index(t: &Tg, c: &Cfg, force: bool) -> Result<(i64, Arc<Value>), String> {
    read_full(t, c, force).map(|(id, _, v)| (id, v))
}

/// (pesan yang di-pin, file_unique_id-nya, isi utuh). Pesan 0 = belum ada indeks.
fn pinned(c: &Cfg) -> Result<(i64, String, String), String> {
    let ch = call(&c.token, "getChat", json!({ "chat_id": c.chat }))?;
    let pin = &ch["pinned_message"];
    let doc = &pin["document"];
    let mine = c.bot_id == 0 || pin["from"]["id"].as_i64() == Some(c.bot_id);
    if doc["file_name"].as_str() != Some(INDEX_NAME) || !mine {
        return Ok((0, String::new(), String::new()));
    }
    Ok((pin["message_id"].as_i64().unwrap_or(0), doc["file_unique_id"].as_str().unwrap_or("").into(), doc["file_id"].as_str().unwrap_or("").into()))
}

fn read_full(t: &Tg, c: &Cfg, force: bool) -> Result<(i64, String, Arc<Value>), String> {
    let (id, uniq, file) = pinned(c)?;
    if id == 0 {
        return Ok((0, uniq, Arc::new(empty_index(c.chat))));
    }
    if !force && !uniq.is_empty() {
        if let Some((u, _, v)) = t.cache.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if *u == uniq {
                return Ok((id, uniq, v.clone()));
            }
        }
    }
    let head: Value = serde_json::from_slice(&download(&c.token, &file)?).map_err(|_| "Indeks TeCloud rusak — tidak dapat dibaca".to_string())?;
    let get = |_: &str, hash: &str, f: &str| match t.parts.get(hash) {
        Some(b) => Ok(b),
        None => download(&c.token, f).inspect(|b| t.parts.put(hash, b)),
    };
    let v = Arc::new(crate::indeks::join(head, get, |d, s| sb_merge(d, s, now_ms()))?);
    t.parts.prune(&v["parts"]);
    if !uniq.is_empty() {
        *t.cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((uniq.clone(), id, v.clone()));
    }
    t.index_at.store(now_ms(), Ordering::SeqCst);
    Ok((id, uniq, v))
}

/// Indeks yang sudah ada di RAM (tanpa bertanya ke Telegram); bila belum ada, dibaca biasa.
/// Untuk melihat foto: satu putaran jaringan per kelompok gambar tidak perlu.
fn quick_index(t: &Tg, c: &Cfg) -> Result<Arc<Value>, String> {
    if let Some((_, _, v)) = t.cache.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return Ok(v.clone());
    }
    read_index(t, c, false).map(|x| x.1)
}

const CAPTION: &str = "TeCloud — daftar folder (jangan dihapus)";
/// Perangkat lain menulis indeks di saat yang sama: baca ulang lalu terapkan lagi.
const CLASH: &str = "Perangkat lain sedang menyimpan. Coba lagi sebentar.";

/// Ganti isi berkas di pesan `msg`; bila tidak bisa (terhapus) atau belum ada, kirim pesan baru.
fn put_doc(c: &Cfg, msg: i64, name: &str, caption: &str, body: Vec<u8>) -> Result<Value, String> {
    if msg != 0 {
        let media = json!({ "type": "document", "media": "attach://idx", "caption": caption }).to_string();
        match upload(&c.token, "editMessageMedia", &[("chat_id", c.chat.to_string()), ("message_id", msg.to_string()), ("media", media)], &[("idx".into(), name.into(), body.clone())]) {
            Ok(m) => return Ok(m),
            Err(e) if e.starts_with("OFFLINE") => return Err(e),
            Err(_) => {}
        }
    }
    upload(&c.token, "sendDocument", &[("chat_id", c.chat.to_string()), ("disable_notification", "true".into()), ("caption", caption.into())], &[("document".into(), name.into(), body)])
}

/// Tulis indeks. `uniq` = file_unique_id yang dibaca sebelumnya (untuk mengenali tulisan perangkat lain).
fn write_index(t: &Tg, c: &Cfg, msg: i64, uniq: &str, mut v: Value) -> Result<(), String> {
    use crate::indeks;
    *t.cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let had = v["parts"].is_object();
    let mut body = if had { Vec::new() } else { serde_json::to_vec(&v).map_err(|e| e.to_string())? };
    if indeks::wants_split(&v, body.len()) {
        let (mut head, parts) = indeks::split(&v)?;
        if !had {
            // sekali saja: indeks lama yang utuh ditinggal di grup sebagai cadangan
            let m = put_doc(c, 0, "tecloud-index-lama.json", "Cadangan indeks TeCloud sebelum dipecah (boleh dihapus nanti)", std::mem::take(&mut body))?;
            head["lama"] = json!({ "m": m["message_id"], "f": m["document"]["file_id"], "at": now_ms() });
        }
        for p in parts {
            let before = &v["parts"][&p.name];
            let m = put_doc(c, before["m"].as_i64().unwrap_or(0), &indeks::file_name(&p.name), "TeCloud — bagian daftar (jangan dihapus)", p.gz.clone())?;
            let f = m["document"]["file_id"].as_str().ok_or("Telegram tidak menerima bagian indeks")?;
            head["parts"][&p.name] = indeks::entry(m["message_id"].as_i64().unwrap_or(0), f, &p.hash, before);
            t.parts.put(&p.hash, &p.gz);
        }
        body = serde_json::to_vec(&head).map_err(|e| e.to_string())?;
        v["parts"] = head["parts"].take();
        v["lama"] = head["lama"].take();
        v["tecloud"] = json!(2);
    }
    if msg != 0 && pinned(c)?.1 != uniq {
        return Err(CLASH.into());
    }
    let m = put_doc(c, msg, INDEX_NAME, CAPTION, body)?;
    let id = m["message_id"].as_i64().unwrap_or(msg);
    if id != msg {
        let _ = call(&c.token, "pinChatMessage", json!({ "chat_id": c.chat, "message_id": id, "disable_notification": true }));
    }
    // jawaban Telegram memuat tanda berkas yang baru: tidak perlu diunduh ulang
    if let Some(u) = m["document"]["file_unique_id"].as_str().filter(|u| !u.is_empty()) {
        *t.cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((u.into(), id, Arc::new(v)));
        t.index_at.store(now_ms(), Ordering::SeqCst);
    }
    Ok(())
}

/// Baca terbaru → ubah → tulis; diulang bila perangkat lain menulis di saat yang sama.
fn edit_index(t: &Tg, c: &Cfg, mut f: impl FnMut(&mut Value) -> bool) -> Result<(), String> {
    let _g = t.write.lock().unwrap_or_else(|e| e.into_inner());
    let mut last = Err("Gagal menulis indeks".to_string());
    for n in 0..4 {
        if n > 0 {
            std::thread::sleep(Duration::from_millis(300 * n + now_ms() as u64 % 400));
        }
        let (msg, uniq, arc) = read_full(t, c, false)?;
        // ambil dari cache supaya diubah di tempat (tanpa salinan kedua di RAM)
        let held = t.cache.lock().unwrap_or_else(|e| e.into_inner()).take();
        let key = held.map(|(u, i, _)| (u, i));
        let mut v = Arc::unwrap_or_clone(arc);
        if !f(&mut v) {
            if let Some((u, i)) = key {
                *t.cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((u, i, Arc::new(v)));
            }
            return Ok(());
        }
        match write_index(t, c, msg, &uniq, v) {
            Ok(()) => return Ok(()),
            Err(e) if e.starts_with("OFFLINE") => return Err(e),
            Err(e) => last = Err(e),
        }
    }
    last
}

// ------------------------------------------------------------------ item galeri

fn sender(m: &Value) -> String {
    let f = &m["from"];
    let name = [f["first_name"].as_str(), f["username"].as_str()].into_iter().flatten().next().unwrap_or("");
    if !name.is_empty() && f["is_bot"].as_bool() != Some(true) {
        name.to_string()
    } else {
        m["sender_chat"]["title"].as_str().or(f["first_name"].as_str()).unwrap_or("Bot").to_string()
    }
}

/// Pecah keterangan "#Proyek/Folder uraian 45%" → (folder, uraian, persen).
pub fn parse_caption(cap: &str) -> (String, String, Option<f64>) {
    let c = cap.trim();
    let (mut dir, mut rest) = (String::new(), c.to_string());
    if let Some(r) = c.strip_prefix('#') {
        let (tag, tail) = r.split_once(char::is_whitespace).unwrap_or((r, ""));
        dir = tag.split('/').map(|p| p.replace('_', " ").trim().to_string()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/");
        rest = tail.trim().to_string();
    }
    let mut pc = None;
    if let Some(last) = rest.split_whitespace().last().filter(|w| w.ends_with('%')) {
        if let Ok(n) = last.trim_end_matches('%').replace(',', ".").parse::<f64>() {
            if (0.0..=100.0).contains(&n) {
                pc = Some(n);
                rest = rest[..rest.rfind(last).unwrap_or(rest.len())].trim().to_string();
            }
        }
    }
    if let (Some(n), false) = (pc, dir.is_empty()) {
        let s = if n.fract() == 0.0 { format!("{}", n as i64) } else { format!("{n}") };
        dir = format!("{dir}/{s}%");
    }
    (dir, rest, pc)
}

fn msg_to_item(m: &Value) -> Option<Value> {
    let id = m["message_id"].as_i64()?;
    let d = m["date"].as_i64().unwrap_or(0) * 1000;
    let (dir, cap, pc) = parse_caption(m["caption"].as_str().unwrap_or(""));
    let mut it = json!({ "m": id, "d": d, "from": sender(m), "cap": cap, "dir": dir, "pc": pc, "fav": false });
    if let Some(ph) = m["photo"].as_array().filter(|a| !a.is_empty()) {
        let big = ph.last()?;
        it["k"] = json!("photo");
        it["n"] = json!(format!("Foto {}.jpg", chrono_name(d)));
        it["f"] = ph.last()?["file_id"].clone();
        it["th"] = ph.first()?["file_id"].clone();
        it["s"] = big["file_size"].clone();
        it["w"] = big["width"].clone();
        it["h"] = big["height"].clone();
        it["ex"] = json!("jpg");
    } else if m["video"].is_object() {
        let v = &m["video"];
        it["k"] = json!("video");
        it["n"] = json!(v["file_name"].as_str().map(String::from).unwrap_or_else(|| format!("Video {}.mp4", chrono_name(d))));
        it["f"] = v["file_id"].clone();
        it["th"] = v["thumbnail"]["file_id"].clone();
        it["s"] = v["file_size"].clone();
        it["w"] = v["width"].clone();
        it["h"] = v["height"].clone();
        it["du"] = v["duration"].clone();
        it["ex"] = json!("mp4");
    } else if m["document"].is_object() {
        let dc = &m["document"];
        let name = dc["file_name"].as_str().unwrap_or("berkas").to_string();
        if name == INDEX_NAME || crate::indeks::is_part_file(&name) {
            return None;
        }
        let ex = name.rsplit_once('.').map(|x| x.1.to_lowercase()).unwrap_or_default();
        let img = dc["mime_type"].as_str().map(|t| t.starts_with("image/")).unwrap_or(false);
        it["k"] = json!(if img { "photo" } else { "doc" });
        it["n"] = json!(name);
        it["f"] = dc["file_id"].clone();
        it["th"] = dc["thumbnail"]["file_id"].clone();
        it["s"] = dc["file_size"].clone();
        it["ex"] = json!(ex);
    } else {
        return None;
    }
    Some(it)
}

fn chrono_name(ms: i64) -> String {
    // yyyymmdd-hhmmss tanpa dependensi tanggal (UTC)
    let s = ms / 1000;
    let (days, rem) = (s.div_euclid(86400), s.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let mon = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if mon <= 2 { 1 } else { 0 };
    format!("{year:04}{mon:02}{day:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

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

fn folder_names(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = v["folders"].as_array().map(|a| a.iter().filter(|f| f["del"].as_bool() != Some(true)).filter_map(|f| f["name"].as_str().map(String::from)).collect()).unwrap_or_default();
    out.sort();
    out
}

/// Tambahkan item baru ke indeks (jika belum ada) dan pastikan foldernya tercatat.
fn put_items(v: &mut Value, items: &[Value]) -> bool {
    let mut changed = false;
    let mut list = v["items"].as_array().cloned().unwrap_or_default();
    for it in items {
        let m = it["m"].as_i64().unwrap_or(0);
        if m != 0 && !list.iter().any(|x| x["m"].as_i64() == Some(m)) {
            if let Some(d) = it["dir"].as_str().filter(|d| !d.is_empty()) {
                add_folder(v, d, now_ms());
            }
            list.push(it.clone());
            changed = true;
        }
    }
    if changed {
        v["items"] = json!(list);
    }
    changed
}

// ------------------------------------------------------------------ sinkron (getUpdates + titipan HP)

fn do_sync(app: &AppHandle, t: &Tg) -> Result<bool, String> {
    let c = ready(app)?;
    let offset = cfg_json(app)["offset"].as_i64().unwrap_or(0);
    let ups = call(&c.token, "getUpdates", json!({ "offset": offset, "timeout": 0, "limit": 100, "allowed_updates": ["message", "channel_post"] }))?;
    let mut new_items = Vec::new();
    let mut max = offset;
    for u in ups.as_array().cloned().unwrap_or_default() {
        max = max.max(u["update_id"].as_i64().unwrap_or(0) + 1);
        let m = if u["message"].is_object() { &u["message"] } else { &u["channel_post"] };
        if m["chat"]["id"].as_i64() != Some(c.chat) {
            continue;
        }
        if let Some(it) = msg_to_item(m) {
            new_items.push(it);
        }
    }
    let mut changed = false;
    edit_index(t, &c, |v| {
        let mut ch = put_items(v, &new_items);
        // titipan dari HP: pesan yang dikirim bot sendiri tidak muncul di getUpdates
        let inbox = v["inbox"].as_array().cloned().unwrap_or_default();
        if !inbox.is_empty() {
            let conv: Vec<Value> = inbox.iter().filter_map(msg_to_item).collect();
            put_items(v, &conv);
            v["inbox"] = json!([]);
            ch = true;
        }
        changed = ch;
        ch
    })?;
    if max != offset {
        cfg_set(app, |c| c["offset"] = json!(max));
    }
    t.last_sync.store(now_ms(), Ordering::SeqCst);
    *t.err.lock().unwrap_or_else(|e| e.into_inner()) = String::new();
    Ok(changed)
}

fn status(app: &AppHandle, t: &Tg, items: Option<usize>) -> Value {
    let c = load(app);
    let (token, chat, bot, title) = c.as_ref().map(|c| (true, c.chat, c.bot.clone(), c.title.clone())).unwrap_or((false, 0, String::new(), String::new()));
    let count = items.or_else(|| t.cache.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(_, _, v)| v["items"].as_array().map(|a| a.iter().filter(|i| i["gone"].as_bool() != Some(true) && i["hid"].as_bool() != Some(true)).count()).unwrap_or(0))).unwrap_or(0);
    json!({ "token": token, "ok": token && chat != 0, "bot": bot, "group": title, "chat": chat, "lastSync": t.last_sync.load(Ordering::SeqCst), "error": t.err.lock().unwrap_or_else(|e| e.into_inner()).clone(), "count": count })
}

fn ui_item(i: &Value) -> Value {
    json!({
        "id": i["m"].as_i64().unwrap_or(0).to_string(), "type": i["k"], "name": i["n"], "size": i["s"], "date": i["d"], "from": i["from"],
        "folder": i["dir"].as_str().unwrap_or(""), "fav": i["fav"].as_bool().unwrap_or(false), "dur": i["du"].as_i64().unwrap_or(0),
        "w": i["w"], "h": i["h"], "cap": i["cap"].as_str().unwrap_or(""), "pc": i["pc"],
        "thumb": i["th"].as_str().is_some_and(|x| !x.is_empty()) || i["k"] == "photo",
    })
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

fn find_item<'a>(v: &'a Value, id: &str) -> Option<&'a Value> {
    let m: i64 = id.parse().ok()?;
    v["items"].as_array()?.iter().find(|i| i["m"].as_i64() == Some(m))
}

fn ids_of(a: &Value) -> Vec<i64> {
    a["ids"].as_array().map(|l| l.iter().filter_map(|x| x.as_str().and_then(|s| s.parse().ok()).or(x.as_i64())).collect()).unwrap_or_default()
}

fn clean_folder(name: &str) -> Result<String, String> {
    let parts: Vec<String> = name.split('/').map(|p| p.chars().filter(|c| !matches!(c, '#' | '\\' | '\n' | '\r' | '\t')).collect::<String>().trim().to_string()).filter(|p| !p.is_empty()).collect();
    let out = parts.join("/");
    if out.is_empty() || out.chars().count() > 120 {
        return Err("Nama folder 1–60 huruf, tanpa tanda #".into());
    }
    Ok(out)
}

fn pc_of(dir: &str) -> Option<f64> {
    dir.rsplit('/').next().and_then(|l| l.strip_suffix('%')).and_then(|n| n.replace(',', ".").parse().ok())
}

fn safe_name(n: &str) -> String {
    let s: String = n.chars().map(|c| if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '_' } else { c }).collect();
    let s = s.trim().trim_matches('.').to_string();
    if s.is_empty() {
        "berkas".into()
    } else {
        s
    }
}

fn risky_ext(n: &str) -> bool {
    matches!(n.rsplit('.').next().unwrap_or("").to_lowercase().as_str(), "exe" | "msi" | "bat" | "cmd" | "ps1" | "vbs" | "js" | "jar" | "scr" | "lnk" | "reg" | "com")
}

// ------------------------------------------------------------------ perintah TeCloud

#[tauri::command(async)]
pub fn tg(app: AppHandle, state: State<Arc<Tg>>, cmd: String, args: Value) -> Result<Value, String> {
    let t: &Tg = &state;
    let r = tg_inner(&app, t, &cmd, &args);
    if let Err(e) = &r {
        if !e.starts_with("SETUP:") && cmd != "status" {
            *t.err.lock().unwrap_or_else(|e| e.into_inner()) = e.clone();
        }
    }
    r
}

fn tg_inner(app: &AppHandle, t: &Tg, cmd: &str, a: &Value) -> Result<Value, String> {
    match cmd {
        "status" => Ok(status(app, t, None)),
        "set_token" => {
            let token = a["token"].as_str().unwrap_or("").trim().to_string();
            let ok = token.split_once(':').is_some_and(|(id, s)| (5..=15).contains(&id.len()) && id.chars().all(|c| c.is_ascii_digit()) && (30..=60).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
            if !ok {
                return Err("Bentuk token tidak benar. Contoh: 123456789:AAH… (salin utuh dari @BotFather)".into());
            }
            let me = call(&token, "getMe", json!({}))?;
            let _ = call(&token, "deleteWebhook", json!({ "drop_pending_updates": false }));
            store(app).set_secret("tg_token", Some(&token));
            let bot = me["username"].as_str().unwrap_or("").to_string();
            cfg_set(app, |c| *c = json!({ "bot": bot, "bot_id": me["id"], "chat": 0, "title": "", "offset": 0 }));
            *t.cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
            Ok(json!({ "bot": bot }))
        }
        "find_group" => {
            let c = load(app).ok_or("SETUP: Sambungkan bot dulu")?;
            let ups = call(&c.token, "getUpdates", json!({ "timeout": 0, "limit": 100, "allowed_updates": ["message", "my_chat_member", "channel_post"] }))?;
            let mut out: Vec<Value> = Vec::new();
            for u in ups.as_array().cloned().unwrap_or_default() {
                let m = [&u["message"], &u["my_chat_member"], &u["channel_post"]].into_iter().find(|m| m["chat"].is_object()).cloned().unwrap_or(Value::Null);
                let ch = &m["chat"];
                if !matches!(ch["type"].as_str(), Some("group" | "supergroup")) {
                    continue;
                }
                let id = ch["id"].as_i64().unwrap_or(0);
                let cmd = m["text"].as_str().is_some_and(|x| x.starts_with("/tecloud"));
                match out.iter_mut().find(|g| g["id"].as_i64() == Some(id)) {
                    Some(g) => {
                        if cmd {
                            g["cmd"] = json!(true);
                        }
                    }
                    None => out.push(json!({ "id": id, "title": ch["title"].as_str().unwrap_or("Grup"), "cmd": cmd })),
                }
            }
            out.sort_by_key(|g| !g["cmd"].as_bool().unwrap_or(false));
            Ok(json!(out))
        }
        "set_group" => {
            let c = load(app).ok_or("SETUP: Sambungkan bot dulu")?;
            let id = a["id"].as_i64().ok_or("Grup tidak valid")?;
            let ch = call(&c.token, "getChat", json!({ "chat_id": id }))?;
            let admin = call(&c.token, "getChatMember", json!({ "chat_id": id, "user_id": c.bot_id })).map(|m| matches!(m["status"].as_str(), Some("administrator" | "creator"))).unwrap_or(false);
            cfg_set(app, |x| {
                x["chat"] = json!(id);
                x["title"] = ch["title"].clone();
                x["offset"] = json!(0);
            });
            *t.cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
            let c = ready(app)?;
            let g = t.write.lock().unwrap_or_else(|e| e.into_inner());
            let (msg, _) = read_index(t, &c, true)?;
            if msg == 0 {
                write_index(t, &c, 0, "", empty_index(id))?;
            }
            drop(g);
            let _ = do_sync(app, t);
            Ok(json!({ "admin": admin, "status": status(app, t, None), "warn": if admin { Value::Null } else { json!("Jadikan bot admin grup supaya bisa menyematkan indeks") } }))
        }
        "disconnect" => {
            store(app).set_secret("tg_token", None);
            store(app).set("tgcfg", json!({}));
            *t.cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
            t.thumb_clear();
            Ok(json!(true))
        }
        "sync" => {
            let changed = do_sync(app, t)?;
            let c = ready(app)?;
            let (_, v) = read_index(t, &c, false)?;
            if changed {
                let _ = app.emit("tg-changed", json!({}));
            }
            Ok(json!({ "changed": changed, "status": status(app, t, v["items"].as_array().map(|x| x.len())) }))
        }
        "list" => {
            let c = ready(app)?;
            let (_, v) = read_index(t, &c, false)?;
            let items: Vec<Value> = v["items"].as_array().map(|a| a.iter().filter(|i| i["gone"].as_bool() != Some(true) && i["hid"].as_bool() != Some(true)).map(ui_item).collect()).unwrap_or_default();
            let n = items.len();
            Ok(json!({ "items": items, "folders": folder_names(&v), "status": status(app, t, Some(n)) }))
        }
        "thumbs" => {
            let c = ready(app)?;
            let v = quick_index(t, &c)?;
            let mut out = serde_json::Map::new();
            let mut todo: Vec<(String, String)> = Vec::new();
            for id in ids_of(a).into_iter().take(40) {
                let key = id.to_string();
                if let Some(u) = t.thumbs.0.get(&key) {
                    out.insert(key, json!(u));
                    continue;
                }
                if let Some(b) = crate::cache::disk_get(app, "galeri", &format!("{}:{key}", c.chat)) {
                    let u = data_url(&b);
                    t.thumbs.0.put(&key, u.clone());
                    out.insert(key, json!(u));
                    continue;
                }
                if let Some(i) = find_item(&v, &key) {
                    let th = i["th"].as_str().unwrap_or("");
                    let f = if !th.is_empty() { th } else if i["s"].as_u64().unwrap_or(0) < 4_000_000 && i["k"] == "photo" { i["f"].as_str().unwrap_or("") } else { "" };
                    if !f.is_empty() {
                        todo.push((key, f.to_string()));
                    }
                }
            }
            let got = crate::lapangan::parallel(&todo, |(k, f)| {
                let b = download(&c.token, f).ok()?;
                // foto asli (bukan thumbnail Telegram) diperkecil dulu supaya hemat RAM dan disk
                let b = if b.len() > 60_000 { crate::lapangan::decode(&b).ok().and_then(|i| crate::docs::encode_jpeg(&i.thumbnail(320, 320), 74).ok()).unwrap_or(b) } else { b };
                crate::cache::disk_put(app, "galeri", &format!("{}:{k}", c.chat), &b);
                Some((k.clone(), data_url(&b)))
            });
            for (k, u) in got.into_iter().flatten() {
                t.thumbs.0.put(&k, u.clone());
                out.insert(k, json!(u));
            }
            Ok(Value::Object(out))
        }
        "view" => {
            let c = ready(app)?;
            let v = quick_index(t, &c)?;
            let id = a["id"].as_str().unwrap_or("");
            let i = find_item(&v, id).ok_or("Foto tidak ditemukan — muat ulang")?;
            if i["s"].as_u64().unwrap_or(0) > 20 * 1024 * 1024 {
                return Err("Berkas lebih dari 20 MB — buka lewat Telegram".into());
            }
            // foto yang pernah dibuka diambil dari disk (dibatasi 2560 px, cukup untuk layar penuh)
            let key = format!("{}:{id}", c.chat);
            if let Some(b) = crate::cache::disk_get(app, "lihat", &key) {
                return Ok(json!(data_url(&b)));
            }
            let mut b = download(&c.token, i["f"].as_str().unwrap_or(""))?;
            if b.len() > 900_000 {
                if let Some(j) = crate::lapangan::decode(&b).ok().and_then(|m| crate::docs::encode_jpeg(&if m.width().max(m.height()) > 2560 { m.resize(2560, 2560, image::imageops::FilterType::Triangle) } else { m }, 86).ok()) {
                    b = j;
                }
            }
            crate::cache::disk_put(app, "lihat", &key, &b);
            Ok(json!(data_url(&b)))
        }
        "set" => {
            let c = ready(app)?;
            let ids = ids_of(a);
            let folder = a["folder"].as_str().map(clean_folder_allow_empty).transpose()?;
            let mut n = 0;
            edit_index(t, &c, |v| {
                n = 0;
                if let Some(f) = &folder {
                    if !f.is_empty() {
                        add_folder(v, f, now_ms());
                    }
                }
                if let Some(list) = v["items"].as_array_mut() {
                    for i in list.iter_mut().filter(|i| i["m"].as_i64().is_some_and(|m| ids.contains(&m))) {
                        n += 1;
                        if let Some(cap) = a["cap"].as_str() {
                            i["cap"] = json!(cap.chars().take(1000).collect::<String>());
                        }
                        if let Some(f) = &folder {
                            i["dir"] = json!(f);
                            i["pc"] = pc_of(f).map(|x| json!(x)).unwrap_or(Value::Null);
                        }
                        if let Some(b) = a["fav"].as_bool() {
                            i["fav"] = json!(b);
                        }
                    }
                }
                n > 0
            })?;
            Ok(json!(n))
        }
        "folder_add" => {
            let c = ready(app)?;
            let name = clean_folder(a["name"].as_str().unwrap_or(""))?;
            let mut dup = false;
            edit_index(t, &c, |v| {
                dup = folder_names(v).iter().any(|f| f.eq_ignore_ascii_case(&name));
                if !dup {
                    add_folder(v, &name, now_ms());
                }
                !dup
            })?;
            if dup {
                return Err("Folder itu sudah ada".into());
            }
            Ok(json!(true))
        }
        "folder_rename" => {
            let c = ready(app)?;
            let (from, to) = (a["name"].as_str().unwrap_or("").to_string(), clean_folder(a["to"].as_str().unwrap_or(""))?);
            edit_index(t, &c, |v| {
                add_folder(v, &to, now_ms());
                let re = |d: &str| -> Option<String> {
                    if d == from {
                        Some(to.clone())
                    } else {
                        d.strip_prefix(&format!("{from}/")).map(|r| format!("{to}/{r}"))
                    }
                };
                if let Some(fl) = v["folders"].as_array_mut() {
                    for f in fl.iter_mut() {
                        let n = f["name"].as_str().unwrap_or("").to_string();
                        if re(&n).is_some() {
                            f["del"] = json!(true);
                            f["t"] = json!(now_ms());
                        }
                    }
                }
                let moved: Vec<String> = v["items"].as_array().map(|l| l.iter().filter_map(|i| i["dir"].as_str().and_then(re)).collect()).unwrap_or_default();
                for m in moved {
                    add_folder(v, &m, now_ms());
                }
                if let Some(l) = v["items"].as_array_mut() {
                    for i in l.iter_mut() {
                        if let Some(n) = i["dir"].as_str().and_then(re) {
                            i["dir"] = json!(n);
                        }
                    }
                }
                true
            })?;
            Ok(json!(true))
        }
        "folder_del" => {
            let c = ready(app)?;
            let name = a["name"].as_str().unwrap_or("").to_string();
            edit_index(t, &c, |v| {
                let inside = |d: &str| d == name || d.starts_with(&format!("{name}/"));
                if let Some(fl) = v["folders"].as_array_mut() {
                    for f in fl.iter_mut().filter(|f| f["name"].as_str().is_some_and(inside)) {
                        f["del"] = json!(true);
                        f["t"] = json!(now_ms());
                    }
                }
                if let Some(l) = v["items"].as_array_mut() {
                    for i in l.iter_mut().filter(|i| i["dir"].as_str().is_some_and(inside)) {
                        i["dir"] = json!("");
                        i["pc"] = Value::Null;
                    }
                }
                true
            })?;
            Ok(json!(true))
        }
        "delete" => {
            let c = ready(app)?;
            let ids = ids_of(a);
            let (mut del, mut hid) = (0, 0);
            let mut to_delete = Vec::new();
            edit_index(t, &c, |v| {
                (del, hid) = (0, 0);
                to_delete.clear();
                if let Some(l) = v["items"].as_array_mut() {
                    for i in l.iter_mut().filter(|i| i["m"].as_i64().is_some_and(|m| ids.contains(&m))) {
                        // Telegram hanya mengizinkan bot menghapus pesan < 48 jam; sisanya disembunyikan dari galeri
                        if now_ms() - i["d"].as_i64().unwrap_or(0) < 47 * 3600 * 1000 {
                            to_delete.push(i["m"].as_i64().unwrap_or(0));
                            i["gone"] = json!(true);
                            del += 1;
                        } else {
                            i["hid"] = json!(true);
                            hid += 1;
                        }
                    }
                }
                del + hid > 0
            })?;
            for m in to_delete {
                let _ = call(&c.token, "deleteMessage", json!({ "chat_id": c.chat, "message_id": m }));
            }
            Ok(json!({ "deleted": del, "hidden": hid }))
        }
        "upload" => {
            let c = ready(app)?;
            let folder = clean_folder_allow_empty(a["folder"].as_str().unwrap_or(""))?;
            let paths: Vec<String> = a["paths"].as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            let total = paths.len();
            let (mut ok, mut failed, mut items) = (0, Vec::new(), Vec::new());
            for (n, p) in paths.iter().enumerate() {
                let name = std::path::Path::new(p).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let _ = app.emit("tg-progress", json!({ "kind": "upload", "done": n, "total": total, "name": name, "folder": folder }));
                let r: Result<Value, String> = (|| {
                    let meta = std::fs::metadata(p).map_err(|_| "File tidak bisa dibaca".to_string())?;
                    if meta.len() as usize > MAX_UP {
                        return Err("Lebih dari 48 MB".into());
                    }
                    let data = std::fs::read(p).map_err(|e| e.to_string())?;
                    let low = name.to_lowercase();
                    let photo = [".jpg", ".jpeg", ".png"].iter().any(|e| low.ends_with(e)) && data.len() < 9_000_000;
                    let cap = if folder.is_empty() { String::new() } else { format!("#{}", folder.replace(' ', "_")) };
                    let (method, field) = if photo { ("sendPhoto", "photo") } else { ("sendDocument", "document") };
                    upload(&c.token, method, &[("chat_id", c.chat.to_string()), ("disable_notification", "true".into())], &[(field.into(), name.clone(), data)])
                        .map(|mut m| {
                            m["caption"] = json!(cap);
                            m
                        })
                })();
                match r {
                    Ok(m) => {
                        if let Some(mut it) = msg_to_item(&m) {
                            it["dir"] = json!(folder);
                            it["pc"] = pc_of(&folder).map(|x| json!(x)).unwrap_or(Value::Null);
                            if it["k"] == "doc" || it["n"].as_str().is_some_and(|x| x.starts_with("Foto ")) {
                                it["n"] = json!(name);
                            }
                            items.push(it);
                        }
                        ok += 1;
                    }
                    Err(e) => failed.push(json!({ "name": name, "error": e })),
                }
            }
            if !items.is_empty() {
                edit_index(t, &c, |v| put_items(v, &items))?;
            }
            let _ = app.emit("tg-progress", json!({ "kind": "upload", "done": total, "total": total, "end": true }));
            Ok(json!({ "uploaded": ok, "failed": failed }))
        }
        "open" => {
            let c = ready(app)?;
            let (_, v) = read_index(t, &c, false)?;
            let i = find_item(&v, a["id"].as_str().unwrap_or("")).ok_or("Berkas tidak ditemukan")?.clone();
            let name = safe_name(i["n"].as_str().unwrap_or("berkas"));
            let dir: PathBuf = std::env::temp_dir().join("SlideBar-TeCloud");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let path = dir.join(format!("{}-{name}", i["m"].as_i64().unwrap_or(0)));
            if !path.exists() {
                std::fs::write(&path, download(&c.token, i["f"].as_str().unwrap_or(""))?).map_err(|e| e.to_string())?;
            }
            let risky = risky_ext(&name);
            Ok(json!({ "path": path.to_string_lossy(), "risky": risky }))
        }
        "link" => {
            let c = ready(app)?;
            let s = c.chat.to_string();
            let short = s.strip_prefix("-100").unwrap_or(s.trim_start_matches('-'));
            Ok(json!(format!("https://t.me/c/{short}/{}", a["id"].as_str().unwrap_or(""))))
        }
        "save" => {
            let c = ready(app)?;
            let (_, v) = read_index(t, &c, false)?;
            let root = app.path().download_dir().unwrap_or_else(|_| std::env::temp_dir()).join("Slide Bar").join("TeCloud").join("Pustaka");
            std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
            let (mut saved, mut failed, mut last) = (0, Vec::new(), String::new());
            for id in ids_of(a) {
                let Some(i) = find_item(&v, &id.to_string()) else { continue };
                let name = safe_name(i["n"].as_str().unwrap_or("berkas"));
                let mut path = root.join(&name);
                let mut n = 1;
                while path.exists() {
                    path = root.join(format!("{n}-{name}"));
                    n += 1;
                }
                match download(&c.token, i["f"].as_str().unwrap_or("")).and_then(|b| std::fs::write(&path, b).map_err(|e| e.to_string())) {
                    Ok(()) => {
                        saved += 1;
                        last = path.to_string_lossy().into_owned();
                    }
                    Err(e) => failed.push(json!({ "name": name, "error": e })),
                }
            }
            Ok(json!({ "saved": saved, "failed": failed, "last": last }))
        }
        _ => Err("Perintah TeCloud tidak dikenal".into()),
    }
}

fn clean_folder_allow_empty(s: &str) -> Result<String, String> {
    if s.trim().is_empty() {
        Ok(String::new())
    } else {
        clean_folder(s)
    }
}

// ------------------------------------------------------------------ sinkron data (tg_sync)

/// Kunci enkripsi bila pengguna mengaktifkannya (kata sandi di secrets.dat, garam di indeks).
fn enc_key(app: &AppHandle, v: &Value) -> Option<crate::crypt::Key> {
    let pass = store(app).secret("tg_enc")?;
    let salt = v["sb"]["enc"]["salt"].as_str()?;
    crate::crypt::derive(&pass, salt).ok()
}

/// Buka data terenkripsi untuk UI; unit yang tak bisa dibuka ditandai `locked`.
fn open_for_ui(app: &AppHandle, v: &Value) -> (Value, usize) {
    let mut u = json!({ "u": v["sb"]["u"].clone() });
    let key = enc_key(app, v);
    let n = crate::crypt::open_units(key.as_ref(), &mut u);
    (u, n)
}

fn backups_of(v: &Value) -> Vec<Value> {
    v["backups"].as_array().cloned().unwrap_or_default()
}

/// Cadangan bergulir: 5 terbaru selalu disimpan, ditambah yang terbaru dari tiap hari untuk 7 hari ke belakang.
/// Mengembalikan (disimpan, dibuang), urutan lama → baru.
pub fn rolling_keep(l: &[Value], now: i64) -> (Vec<Value>, Vec<Value>) {
    const DAY: i64 = 86_400_000;
    let n = l.len();
    let mut keep = vec![false; n];
    for i in n.saturating_sub(MAX_BACKUPS)..n {
        keep[i] = true;
    }
    let mut seen = std::collections::HashSet::new();
    for i in (0..n).rev() {
        let at = l[i]["at"].as_i64().unwrap_or(0);
        if now - at <= 7 * DAY && seen.insert(at.div_euclid(DAY)) {
            keep[i] = true;
        }
    }
    let (mut k, mut d) = (Vec::new(), Vec::new());
    for (i, b) in l.iter().enumerate() {
        if keep[i] { k.push(b.clone()) } else { d.push(b.clone()) }
    }
    (k, d)
}

fn make_backup(t: &Tg, c: &Cfg) -> Result<Value, String> {
    let (_, v) = read_index(t, c, true)?;
    let doc = json!({ "app": "slidebar", "v": 2, "at": now_ms(), "u": v["sb"]["u"].clone() });
    let body = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
    let name = format!("slidebar-cadangan-{}.json", chrono_name(now_ms()));
    let m = upload(&c.token, "sendDocument", &[("chat_id", c.chat.to_string()), ("disable_notification", "true".into()), ("caption", "Cadangan data DeckCraft".into())], &[("document".into(), name, body)])?;
    let entry = json!({ "m": m["message_id"], "at": now_ms(), "f": m["document"]["file_id"] });
    let mut old = Vec::new();
    edit_index(t, c, |v| {
        let mut l = backups_of(v);
        l.push(entry.clone());
        let (keep, drop) = rolling_keep(&l, now_ms());
        old.extend(drop);
        l = keep;
        v["backups"] = json!(l);
        true
    })?;
    for o in old {
        let _ = call(&c.token, "deleteMessage", json!({ "chat_id": c.chat, "message_id": o["m"] }));
    }
    Ok(entry)
}

#[tauri::command(async)]
pub fn tg_sync(app: AppHandle, state: State<Arc<Tg>>, cmd: String, args: Value) -> Result<Value, String> {
    let t: &Tg = &state;
    let cfgd = load(&app);
    let is_ready = cfgd.as_ref().is_some_and(|c| c.chat != 0);
    match cmd.as_str() {
        "get" | "now" => {
            if !is_ready {
                return Ok(json!({ "ready": false, "bot": cfgd.map(|c| c.bot).unwrap_or_default() }));
            }
            let c = cfgd.unwrap();
            let fresh = now_ms() - t.index_at.load(Ordering::SeqCst) < 20_000;
            let force = cmd == "now" || !fresh;
            match read_index(t, &c, false) {
                Ok((_, v)) => {
                    if force {
                        t.last_sync.store(now_ms(), Ordering::SeqCst);
                    }
                    *t.err.lock().unwrap_or_else(|e| e.into_inner()) = String::new();
                    let (doc, locked) = open_for_ui(&app, &v);
                    Ok(json!({ "ready": true, "doc": doc, "locked": locked, "enc": v["sb"]["enc"].is_object(), "last": t.last_sync.load(Ordering::SeqCst), "err": "", "title": c.title, "bot": c.bot }))
                }
                Err(e) => {
                    *t.err.lock().unwrap_or_else(|e| e.into_inner()) = e.clone();
                    Err(e)
                }
            }
        }
        "put" => {
            let c = ready(&app)?;
            let src = json!({ "u": args["u"].clone() });
            if !src["u"].as_object().is_some_and(|o| !o.is_empty()) {
                return Ok(json!(true));
            }
            let app2 = app.clone();
            edit_index(t, &c, |v| {
                if !v["sb"].is_object() {
                    v["sb"] = json!({});
                }
                let mut src = src.clone();
                if v["sb"]["enc"].is_object() {
                    match enc_key(&app2, v) {
                        Some(k) => {
                            if crate::crypt::seal_units(&k, &mut src).is_err() {
                                return false;
                            }
                        }
                        None => return false, // garam belum ada: jangan menulis teks polos
                    }
                }
                sb_merge(&mut v["sb"], &src, now_ms())
            })?;
            t.last_sync.store(now_ms(), Ordering::SeqCst);
            Ok(json!(true))
        }
        "pair" => {
            let c = ready(&app)?;
            Ok(json!(format!("slidebar://pair?v=1&t={}&c={}", c.token, c.chat)))
        }
        "backups" => {
            let c = ready(&app)?;
            let (_, v) = read_index(t, &c, false)?;
            let mut l: Vec<Value> = backups_of(&v).iter().map(|b| json!({ "m": b["m"], "at": b["at"] })).collect();
            l.reverse();
            Ok(json!(l))
        }
        "backup" => {
            let c = ready(&app)?;
            let (_, v) = read_index(t, &c, false)?;
            let m = args["m"].as_i64().ok_or("Cadangan tidak valid")?;
            let b = backups_of(&v).into_iter().find(|b| b["m"].as_i64() == Some(m)).ok_or("Cadangan tidak ditemukan")?;
            let bytes = download(&c.token, b["f"].as_str().unwrap_or(""))?;
            let doc: Value = serde_json::from_slice(&bytes).map_err(|_| "Cadangan rusak".to_string())?;
            let mut u = json!({ "u": doc["u"].clone() });
            let key = enc_key(&app, &v);
            let locked = crate::crypt::open_units(key.as_ref(), &mut u);
            Ok(json!({ "u": u["u"].clone(), "locked": locked }))
        }
        "backup_now" => {
            let c = ready(&app)?;
            make_backup(t, &c)?;
            cfg_set(&app, |x| x["lastBackup"] = json!(now_ms()));
            Ok(json!(true))
        }
        "diag" => {
            // Diagnostik bot: tiap pemeriksaan berdiri sendiri supaya satu kegagalan tidak menyembunyikan yang lain.
            let c = load(&app).ok_or("SETUP: Sambungkan bot Telegram dulu")?;
            let mut out: Vec<Value> = Vec::new();
            let mut add = |k: &str, ok: bool, msg: String| out.push(json!({ "k": k, "ok": ok, "msg": msg }));
            let me = call(&c.token, "getMe", json!({}));
            match &me {
                Ok(m) => add("Bot", true, format!("@{} aktif", m["username"].as_str().unwrap_or("?"))),
                Err(e) => add("Bot", false, format!("{e} — token salah, dicabut, atau tidak ada internet")),
            }
            if let Ok(w) = call(&c.token, "getWebhookInfo", json!({})) {
                let url = w["url"].as_str().unwrap_or("");
                add("Webhook", url.is_empty(), if url.is_empty() { "Tidak ada webhook (bagus)".into() } else { "Bot punya webhook aktif — bisa mengganggu bot lain; hapus bila tak dipakai".into() });
            }
            if c.chat == 0 {
                add("Grup", false, "Belum memilih grup Telegram".into());
            } else {
                match call(&c.token, "getChat", json!({ "chat_id": c.chat })) {
                    Ok(ch) => add("Grup", true, format!("{} ({})", ch["title"].as_str().unwrap_or("grup"), ch["type"].as_str().unwrap_or(""))),
                    Err(e) => add("Grup", false, format!("{e} — bot dikeluarkan dari grup atau grup berganti ID")),
                }
                if let Ok(m) = &me {
                    match call(&c.token, "getChatMember", json!({ "chat_id": c.chat, "user_id": m["id"] })) {
                        Ok(cm) => {
                            let st = cm["status"].as_str().unwrap_or("");
                            let pin = st == "creator" || cm["can_pin_messages"].as_bool() == Some(true);
                            add("Izin bot", st == "administrator" || st == "creator", format!("Status: {st}"));
                            add("Sematkan pesan", pin, if pin { "Boleh menyematkan indeks".into() } else { "Bot butuh izin 'Sematkan pesan' agar indeks sinkron tersimpan".into() });
                        }
                        Err(e) => add("Izin bot", false, e),
                    }
                }
            }
            let last = t.last_sync.load(Ordering::SeqCst);
            let err = t.err.lock().unwrap_or_else(|e| e.into_inner()).clone();
            add("Sinkron terakhir", err.is_empty(), if last == 0 { "Belum pernah di sesi ini".into() } else { format!("{} dtk lalu{}", (now_ms() - last) / 1000, if err.is_empty() { String::new() } else { format!(" — error: {err}") }) });
            if let Ok((_, v)) = read_index(t, &c, false) {
                let n = v["sb"]["u"].as_object().map(|o| o.len()).unwrap_or(0);
                let bytes = serde_json::to_vec(&v).map(|b| b.len()).unwrap_or(0);
                let max = if v["parts"].is_object() { 40_000_000 } else { 4_000_000 }; // terpecah: yang dikirim hanya bagian yang berubah
                add("Ukuran data", bytes < max, format!("{n} unit, {} KB di indeks{}", bytes / 1024, if bytes >= max { " — terlalu besar, kurangi kategori sinkron" } else { "" }));
                add("Cadangan", !backups_of(&v).is_empty(), format!("{} cadangan tersimpan", backups_of(&v).len()));
            }
            Ok(json!(out))
        }
        "enc_status" => {
            let c = ready(&app)?;
            let (_, v) = read_index(t, &c, false)?;
            let (_, locked) = open_for_ui(&app, &v);
            Ok(json!({ "on": v["sb"]["enc"].is_object(), "unlocked": store(&app).secret("tg_enc").is_some(), "locked": locked }))
        }
        "enc_on" => {
            let c = ready(&app)?;
            let pass = args["pass"].as_str().unwrap_or("").to_string();
            if pass.chars().count() < 8 {
                return Err("Kata sandi minimal 8 karakter".into());
            }
            let mut done = Ok(());
            let pass2 = pass.clone();
            edit_index(t, &c, |v| {
                if !v["sb"].is_object() {
                    v["sb"] = json!({});
                }
                if v["sb"]["enc"].is_object() {
                    done = Err("Enkripsi sudah aktif".to_string());
                    return false;
                }
                let salt = crate::crypt::new_salt();
                let Ok(k) = crate::crypt::derive(&pass2, &salt) else { return false };
                let Ok(chk) = crate::crypt::make_check(&k) else { return false };
                if crate::crypt::seal_units(&k, &mut v["sb"]).is_err() {
                    return false;
                }
                v["sb"]["enc"] = json!({ "salt": salt, "check": chk, "at": now_ms() });
                true
            })?;
            done?;
            store(&app).set_secret("tg_enc", Some(&pass));
            Ok(json!(true))
        }
        "enc_unlock" => {
            let c = ready(&app)?;
            let pass = args["pass"].as_str().unwrap_or("").to_string();
            let (_, v) = read_index(t, &c, false)?;
            let salt = v["sb"]["enc"]["salt"].as_str().ok_or("Enkripsi tidak aktif")?;
            let k = crate::crypt::derive(&pass, salt)?;
            if !crate::crypt::verify_check(&k, &v["sb"]["enc"]["check"]) {
                return Err("Kata sandi salah".into());
            }
            store(&app).set_secret("tg_enc", Some(&pass));
            Ok(json!(true))
        }
        "enc_off" => {
            let c = ready(&app)?;
            let mut done = Ok(());
            let app2 = app.clone();
            edit_index(t, &c, |v| {
                if !v["sb"]["enc"].is_object() {
                    return false;
                }
                let Some(k) = enc_key(&app2, v) else {
                    done = Err("Buka kunci dulu dengan kata sandi".to_string());
                    return false;
                };
                if !crate::crypt::verify_check(&k, &v["sb"]["enc"]["check"]) {
                    done = Err("Kata sandi salah".to_string());
                    return false;
                }
                if let Some(m) = v["sb"].as_object_mut() {
                    let mut tmp = json!({ "u": m.get("u").cloned().unwrap_or(json!({})) });
                    crate::crypt::open_units(Some(&k), &mut tmp);
                    m.insert("u".into(), tmp["u"].clone());
                    m.remove("enc");
                }
                true
            })?;
            done?;
            store(&app).set_secret("tg_enc", None);
            Ok(json!(true))
        }
        _ => Err("Perintah sinkron tidak dikenal".into()),
    }
}

// ------------------------------------------------------------------ latar belakang

/// Sinkron berkala (tiap ±90 dtk) dan cadangan otomatis tiap 6 jam, hanya bila Telegram sudah tersambung.
pub fn autostart(app: &AppHandle, tgs: Arc<Tg>) {
    if let Ok(d) = app.path().app_cache_dir() {
        tgs.parts.at(d.join("indeks"));
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(20));
        loop {
            if ready(&app).is_ok() {
                match do_sync(&app, &tgs) {
                    Ok(true) => {
                        let _ = app.emit("tg-changed", json!({}));
                    }
                    Ok(false) => {}
                    Err(e) => *tgs.err.lock().unwrap_or_else(|e| e.into_inner()) = e,
                }
                let last = cfg_json(&app)["lastBackup"].as_i64().unwrap_or(0);
                if now_ms() - last > BACKUP_EVERY_MS {
                    if let Ok(c) = ready(&app) {
                        let has_data = read_index(&tgs, &c, false).map(|(_, v)| v["sb"]["u"].as_object().is_some_and(|o| !o.is_empty())).unwrap_or(false);
                        if has_data && make_backup(&tgs, &c).is_ok() {
                            cfg_set(&app, |x| x["lastBackup"] = json!(now_ms()));
                        } else if !has_data {
                            cfg_set(&app, |x| x["lastBackup"] = json!(now_ms()));
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(90));
        }
    });
}

// ------------------------------------------------------------------ untuk Catatan Lapangan

/// Salinan indeks TeCloud terbaru (hanya baca).
pub fn lap_index(app: &AppHandle) -> Result<Arc<Value>, String> {
    let t = app.state::<Arc<Tg>>();
    let c = ready(app)?;
    read_index(&t, &c, false).map(|x| x.1)
}

/// Seperti `lap_index`, tetapi memakai indeks yang sudah ada di RAM bila tersedia.
pub fn lap_quick(app: &AppHandle) -> Result<Arc<Value>, String> {
    quick_index(&app.state::<Arc<Tg>>(), &ready(app)?)
}

/// Unduh berkas dari grup TeCloud berdasarkan file_id.
pub fn lap_download(app: &AppHandle, file_id: &str) -> Result<Vec<u8>, String> {
    let c = ready(app)?;
    download(&c.token, file_id)
}

pub fn lap_ready(app: &AppHandle) -> Option<String> {
    load(app).filter(|c| c.chat != 0).map(|c| c.title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caption_folder_and_percent() {
        let (d, c, p) = parse_caption("#Ruko_Sukun/Kolom Pengecoran lantai 2 45%");
        assert_eq!(d, "Ruko Sukun/Kolom/45%");
        assert_eq!(c, "Pengecoran lantai 2");
        assert_eq!(p, Some(45.0));
        let (d, c, p) = parse_caption("tanpa tag");
        assert_eq!((d.as_str(), c.as_str(), p), ("", "tanpa tag", None));
    }

    #[test]
    fn merge_last_writer_wins() {
        let mut dst = json!({ "u": { "a": { "at": 5, "h": "x" } } });
        let src = json!({ "u": { "a": { "at": 9, "h": "y" }, "b": { "at": 1, "h": "z" } } });
        assert!(sb_merge(&mut dst, &src, 10));
        assert_eq!(dst["u"]["a"]["h"], "y");
        assert!(!sb_merge(&mut dst, &json!({ "u": { "a": { "at": 2, "h": "q" } } }), 10));
    }

    #[test]
    fn rolling_snapshots() {
        const H: i64 = 3_600_000;
        let now = 100 * 86_400_000;
        // 12 cadangan, tiap 6 jam
        let l: Vec<Value> = (0..12).map(|i| json!({ "m": i, "at": now - (11 - i) * 6 * H })).collect();
        let (k, d) = rolling_keep(&l, now);
        assert_eq!(k.len() + d.len(), 12);
        assert!(k.iter().any(|b| b["m"] == 11), "terbaru dipertahankan");
        assert!(!d.is_empty() && k.len() >= 5);
        let (k2, d2) = rolling_keep(&l[..3], now);
        assert_eq!((k2.len(), d2.len()), (3, 0));
    }

    #[test]
    fn date_name() {
        assert_eq!(chrono_name(0), "19700101-000000");
        assert_eq!(chrono_name(1_700_000_000_000), "20231114-221320");
    }

    /// Dengan server Telegram tiruan (SB_TG_API): indeks besar dipecah, tulisan kecil tetap kecil,
    /// dan dua perangkat yang menulis bersamaan tidak saling menghapus.
    #[test]
    fn awan_tiruan() {
        if std::env::var("SB_TG_API").is_err() {
            return;
        }
        let c = Cfg { token: "8012345678:AAHfiqksKZ8WmR2zSjiQ7_v4TMAKdiHm9T0".into(), chat: -1001234567890, bot: String::new(), bot_id: 0, title: String::new() };
        let unit = |k: String, i: i64| json!({ "u": { k: { "at": i, "h": "x", "v": { "text": "isi" } } } });
        let role = std::env::var("SB_PERAN").unwrap_or_default();
        let t = Tg::default();
        t.parts.at(std::env::temp_dir().join(format!("dc-indeks-{role}")));
        if role == "awal" {
            write_index(&t, &c, 0, "", empty_index(c.chat)).unwrap();
            edit_index(&t, &c, |v| sb_merge(&mut v["sb"], &unit("a#1".into(), 1), 2)).unwrap();
            assert!(read_index(&t, &c, true).unwrap().1["parts"].is_null(), "kecil: tetap versi 1");
            edit_index(&t, &c, |v| {
                v["items"] = json!((1..=6000).map(|m| json!({ "m": m, "n": format!("Foto {m}.jpg"), "f": format!("BQACAgUAAx{m:0>50}"), "dir": "Proyek" })).collect::<Vec<_>>());
                true
            })
            .unwrap();
            let v = read_index(&Tg::default(), &c, true).unwrap().1;
            assert_eq!((v["tecloud"].as_i64(), v["items"].as_array().unwrap().len(), &v["sb"]["u"]["a#1"]["v"]["text"]), (Some(2), 6000, &json!("isi")));
            assert!(v["lama"]["f"].is_string());
            return;
        }
        for i in 0..15 {
            edit_index(&t, &c, |v| sb_merge(&mut v["sb"], &unit(format!("pc#{i}"), i), 20)).unwrap();
        }
        let v = read_index(&t, &c, true).unwrap().1;
        assert_eq!(v["items"].as_array().unwrap().len(), 6000);
    }

    #[test]
    fn percent_of_folder() {
        assert_eq!(pc_of("A/B/45%"), Some(45.0));
        assert_eq!(pc_of("A/B"), None);
    }
}

