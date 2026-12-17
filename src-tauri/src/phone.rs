//! Sambung HP ↔ Laptop: server web kecil di jaringan yang sama (port 47822).
//!
//! HP cukup memindai kode QR lalu membuka halaman di browser (tanpa aplikasi).
//! Dari halaman itu HP bisa mengirim foto/file ke laptop, mengunduh file yang
//! ditawarkan laptop, dan bertukar teks (clipboard bersama).
//!
//! Keamanan: setiap permintaan harus membawa kode rahasia acak yang ada di QR
//! (lewat `?t=` atau cookie). Kode bisa diganti kapan saja = semua HP terputus.
//! Server hanya mendengarkan setelah fitur dinyalakan, dan menolak saat dimatikan.
//! Laptop hanya memberikan file yang sengaja ditawarkan, bukan folder apa pun.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::{json, Value};

const PORT: u16 = 47822;
const PAGE: &str = include_str!("phone.html");
const ICON: &[u8] = include_bytes!("../icons/128x128.png");
const MAX_CLIP: usize = 200_000;

/// Hal-hal yang disediakan aplikasi (dipisah supaya server bisa diuji tanpa jendela).
pub trait Host: Send + Sync + 'static {
    fn emit(&self, event: &str, payload: Value);
    fn set_clipboard(&self, text: &str) -> bool;
    fn inbox_push(&self, item: Value);
    fn pc_name(&self) -> String;
}

#[derive(Clone)]
struct OutFile {
    id: String,
    name: String,
    path: PathBuf,
    size: u64,
    at: u64,
}

#[derive(Clone)]
struct Device {
    name: String,
    ip: String,
    last: Instant,
}

#[derive(Default)]
pub struct Phone {
    host: OnceLock<Arc<dyn Host>>,
    enabled: AtomicBool,
    listening: AtomicBool,
    port: AtomicU16,
    token: Mutex<String>,
    folder: Mutex<PathBuf>,
    autoclip: AtomicBool,
    outbox: Mutex<Vec<OutFile>>,
    clip: Mutex<(u64, String, u64)>,
    clip_seq: AtomicU64,
    devices: Mutex<HashMap<String, Device>>,
}

pub fn rand_token(n: usize) -> String {
    let mut buf = vec![0u8; n];
    let _ = getrandom::getrandom(&mut buf);
    buf.iter().map(|b| format!("{:02x}", b)).collect()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// IP lokal utama (tanpa mengirim paket ke internet).
pub fn local_ip() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(v) if !v.is_loopback() => Some(v),
        _ => None,
    }
}

/// Nama file aman dari HP: tanpa folder, tanpa karakter terlarang Windows.
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut s: String = base.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    s = s.trim().trim_matches('.').trim().to_string();
    if s.chars().count() > 150 {
        let ext = Path::new(&s).extension().map(|e| e.to_string_lossy().to_string()).filter(|e| e.len() <= 8);
        let stem: String = s.chars().take(140).collect();
        s = match ext {
            Some(e) => format!("{stem}.{e}"),
            None => stem,
        };
    }
    let upper = s.split('.').next().unwrap_or("").to_uppercase();
    if s.is_empty() || matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "LPT1" | "LPT2" | "LPT3") {
        s = format!("file_{s}");
    }
    s
}

fn unique(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let path = Path::new(name);
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| name.into());
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for i in 2..10_000 {
        let c = dir.join(format!("{stem} ({i}){ext}"));
        if !c.exists() {
            return c;
        }
    }
    dir.join(format!("{stem}-{}{ext}", rand_token(3)))
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let h = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|x| u8::from_str_radix(x, 16).ok());
                match h {
                    Some(v) => {
                        out.push(v);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|c| if c.is_ascii_alphanumeric() || b"-_.~".contains(&c) { (c as char).to_string() } else { format!("%{:02X}", c) })
        .collect()
}

fn query(q: &str) -> HashMap<String, String> {
    q.split('&').filter_map(|kv| kv.split_once('=').or(Some((kv, "")))).filter(|(k, _)| !k.is_empty()).map(|(k, v)| (url_decode(k), url_decode(v))).collect()
}

fn mime(name: &str) -> &'static str {
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "txt" => "text/plain; charset=utf-8",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

/// Nama perangkat yang mudah dibaca dari User-Agent.
fn device_name(ua: &str) -> String {
    if ua.contains("iPhone") {
        return "iPhone".into();
    }
    if ua.contains("iPad") || (ua.contains("Macintosh") && ua.contains("Mobile")) {
        return "iPad".into();
    }
    if let Some(i) = ua.find("Android") {
        // "Linux; Android 13; SM-A546E)" → "SM-A546E"
        let rest = &ua[i..];
        let inside = rest.split(')').next().unwrap_or("");
        let model = inside.split(';').nth(1).map(|m| m.trim()).unwrap_or("");
        let model = model.split(" Build").next().unwrap_or("").trim();
        if !model.is_empty() && model != "K" {
            return format!("Android ({model})");
        }
        return "HP Android".into();
    }
    if ua.contains("Windows") {
        return "Komputer Windows".into();
    }
    if ua.contains("Mac OS") {
        return "Mac".into();
    }
    "Perangkat".into()
}

impl Phone {
    fn host(&self) -> Option<&Arc<dyn Host>> {
        self.host.get()
    }

    pub fn set_host(&self, h: Arc<dyn Host>) {
        let _ = self.host.set(h);
    }

    /// Terapkan pengaturan. Mengembalikan token baru bila perlu disimpan.
    pub fn apply(&self, enabled: bool, token: Option<&str>, folder: PathBuf, autoclip: bool) -> Option<String> {
        let mut fresh = None;
        {
            let mut t = self.token.lock().unwrap();
            match token.filter(|t| t.len() >= 16 && t.chars().all(|c| c.is_ascii_hexdigit())) {
                Some(v) => *t = v.to_string(),
                None if t.is_empty() => {
                    *t = rand_token(12);
                    fresh = Some(t.clone());
                }
                None => fresh = Some(t.clone()),
            }
        }
        let _ = fs::create_dir_all(&folder);
        *self.folder.lock().unwrap() = folder;
        self.autoclip.store(autoclip, Ordering::Relaxed);
        self.enabled.store(enabled, Ordering::Relaxed);
        if !enabled {
            self.devices.lock().unwrap().clear();
        }
        fresh
    }

    pub fn reset_token(&self) -> String {
        let t = rand_token(12);
        *self.token.lock().unwrap() = t.clone();
        self.devices.lock().unwrap().clear();
        t
    }

    pub fn token(&self) -> String {
        self.token.lock().unwrap().clone()
    }

    pub fn port(&self) -> u16 {
        self.port.load(Ordering::Relaxed)
    }

    /// Buka port (sekali saja). Dipanggil saat fitur pertama kali dinyalakan.
    pub fn listen(self: &Arc<Self>, base_port: u16) -> Result<u16, String> {
        if self.listening.load(Ordering::Relaxed) {
            return Ok(self.port());
        }
        let listener = (base_port..base_port + 10).find_map(|p| TcpListener::bind(("0.0.0.0", p)).ok()).ok_or("Port untuk Sambung HP sedang dipakai aplikasi lain")?;
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(base_port);
        self.port.store(port, Ordering::Relaxed);
        self.listening.store(true, Ordering::Relaxed);
        let me = self.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let m = me.clone();
                std::thread::spawn(move || {
                    let _ = m.handle(conn);
                });
            }
        });
        Ok(port)
    }

    pub fn url(&self) -> Option<String> {
        let ip = local_ip()?;
        Some(format!("http://{}:{}/?t={}", ip, self.port(), self.token()))
    }

    pub fn info(&self) -> Value {
        let devs: Vec<Value> = self
            .devices
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, d)| d.last.elapsed() < Duration::from_secs(12))
            .map(|(id, d)| json!({ "id": id, "name": d.name, "ip": d.ip }))
            .collect();
        let clip = self.clip.lock().unwrap().clone();
        json!({
            "enabled": self.enabled.load(Ordering::Relaxed),
            "listening": self.listening.load(Ordering::Relaxed),
            "ip": local_ip().map(|i| i.to_string()),
            "port": self.port(),
            "url": if self.listening.load(Ordering::Relaxed) { self.url() } else { None },
            "devices": devs,
            "outbox": self.outbox_json(),
            "clip": { "seq": clip.0, "text": clip.1, "at": clip.2 },
            "folder": self.folder.lock().unwrap().to_string_lossy(),
            "autoclip": self.autoclip.load(Ordering::Relaxed),
        })
    }

    fn outbox_json(&self) -> Vec<Value> {
        self.outbox.lock().unwrap().iter().map(|f| json!({ "id": f.id, "name": f.name, "size": f.size, "at": f.at, "path": f.path.to_string_lossy() })).collect()
    }

    pub fn offer(&self, paths: &[String]) -> Vec<Value> {
        let mut ob = self.outbox.lock().unwrap();
        for p in paths {
            let path = PathBuf::from(p);
            let Ok(meta) = fs::metadata(&path) else { continue };
            if !meta.is_file() || ob.iter().any(|f| f.path == path) {
                continue;
            }
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
            ob.insert(0, OutFile { id: rand_token(6), name, path, size: meta.len(), at: now_ms() });
        }
        ob.truncate(100);
        drop(ob);
        self.outbox_json()
    }

    pub fn unoffer(&self, id: Option<&str>) -> Vec<Value> {
        match id {
            Some(id) => self.outbox.lock().unwrap().retain(|f| f.id != id),
            None => self.outbox.lock().unwrap().clear(),
        }
        self.outbox_json()
    }

    pub fn send_clip(&self, text: &str) -> u64 {
        let seq = self.clip_seq.fetch_add(1, Ordering::Relaxed) + 1;
        *self.clip.lock().unwrap() = (seq, text.chars().take(MAX_CLIP).collect(), now_ms());
        seq
    }

    fn emit(&self, ev: &str, v: Value) {
        if let Some(h) = self.host() {
            h.emit(ev, v);
        }
    }

    /* ---------------- HTTP ---------------- */

    fn handle(&self, mut s: TcpStream) -> std::io::Result<()> {
        let _ = s.set_read_timeout(Some(Duration::from_secs(60)));
        let _ = s.set_nodelay(true);
        let peer_ip = s.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default();

        // Baca kepala permintaan
        let mut buf = Vec::with_capacity(4096);
        let mut tmp = [0u8; 8192];
        let head_end = loop {
            let n = s.read(&mut tmp)?;
            if n == 0 {
                return Ok(());
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break p + 4;
            }
            if buf.len() > 32 * 1024 {
                return respond(&mut s, "431 Request Header Fields Too Large", "text/plain", &[], b"");
            }
        };
        let mut hdrs = [httparse::EMPTY_HEADER; 48];
        let mut req = httparse::Request::new(&mut hdrs);
        if req.parse(&buf[..head_end]).is_err() {
            return respond(&mut s, "400 Bad Request", "text/plain", &[], b"");
        }
        let method = req.method.unwrap_or("GET").to_string();
        let target = req.path.unwrap_or("/").to_string();
        let mut h: HashMap<String, String> = HashMap::new();
        for x in req.headers.iter() {
            h.insert(x.name.to_ascii_lowercase(), String::from_utf8_lossy(x.value).into_owned());
        }
        let body_start = buf[head_end..].to_vec();
        let (path, qs) = target.split_once('?').unwrap_or((&target, ""));
        let q = query(qs);

        if path == "/favicon.ico" || path == "/icon.png" || path == "/apple-touch-icon.png" {
            return respond(&mut s, "200 OK", "image/png", &[("Cache-Control", "max-age=86400".into())], ICON);
        }

        if !self.enabled.load(Ordering::Relaxed) {
            return respond(&mut s, "503 Service Unavailable", "text/html; charset=utf-8", &[], info_page("Sambung HP sedang dimatikan", "Nyalakan lagi di laptop: Slide Bar → Alat → Sambung HP.").as_bytes());
        }

        // Kode rahasia: dari ?t= atau cookie
        let token = self.token();
        let cookie_tok = h.get("cookie").and_then(|c| c.split(';').find_map(|kv| kv.trim().strip_prefix("sbt=").map(|v| v.to_string())));
        let given = q.get("t").cloned().or(cookie_tok).unwrap_or_default();
        let authed = !token.is_empty() && given.len() == token.len() && given.bytes().zip(token.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0;
        if !authed {
            if path.starts_with("/api/") {
                return respond(&mut s, "401 Unauthorized", "application/json", &[], br#"{"error":"Kode tidak berlaku. Pindai ulang QR di laptop."}"#);
            }
            return respond(&mut s, "403 Forbidden", "text/html; charset=utf-8", &[], info_page("Kode QR sudah tidak berlaku", "Buka Slide Bar di laptop → Alat → Sambung HP, lalu pindai ulang kode QR-nya.").as_bytes());
        }

        let dev_id: String = q.get("dev").map(|d| d.chars().filter(|c| c.is_ascii_alphanumeric()).take(32).collect()).unwrap_or_default();
        let ua = h.get("user-agent").cloned().unwrap_or_default();
        if !dev_id.is_empty() {
            self.seen(&dev_id, &ua, &peer_ip);
        }

        match (method.as_str(), path) {
            ("GET", "/") | ("GET", "/index.html") => {
                let cookie = format!("sbt={token}; Path=/; Max-Age=31536000; SameSite=Strict; HttpOnly");
                let page = PAGE.replace("{{PC}}", &html_esc(&self.host().map(|h| h.pc_name()).unwrap_or_else(|| "Laptop".into())));
                respond(&mut s, "200 OK", "text/html; charset=utf-8", &[("Set-Cookie", cookie), ("Cache-Control", "no-store".into())], page.as_bytes())
            }
            ("GET", "/api/state") => {
                let clip = self.clip.lock().unwrap().clone();
                let ob: Vec<Value> = self.outbox.lock().unwrap().iter().map(|f| json!({ "id": f.id, "name": f.name, "size": f.size, "at": f.at, "kind": kind(&f.name) })).collect();
                let v = json!({
                    "pc": self.host().map(|h| h.pc_name()).unwrap_or_else(|| "Laptop".into()),
                    "outbox": ob,
                    "clip": { "seq": clip.0, "text": clip.1, "at": clip.2 },
                });
                respond_json(&mut s, &v)
            }
            ("POST", "/api/up") => self.upload(&mut s, &q, &h, body_start, &dev_id, &ua),
            ("POST", "/api/done") => {
                let n: usize = q.get("n").and_then(|n| n.parse().ok()).unwrap_or(0);
                let names: Vec<String> = q.get("names").map(|x| x.split('\n').take(3).map(String::from).collect()).unwrap_or_default();
                let folder = self.folder.lock().unwrap().to_string_lossy().to_string();
                self.emit("phone-batch", json!({ "count": n, "names": names, "folder": folder, "device": device_name(&ua), "dev": dev_id }));
                respond_json(&mut s, &json!({ "ok": true }))
            }
            ("POST", "/api/clip") => {
                let len: usize = h.get("content-length").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                if len > MAX_CLIP * 4 {
                    return respond(&mut s, "413 Payload Too Large", "application/json", &[], br#"{"error":"Teks terlalu panjang"}"#);
                }
                let body = read_body(&mut s, body_start, len)?;
                let text = String::from_utf8_lossy(&body).to_string();
                if text.trim().is_empty() {
                    return respond_json(&mut s, &json!({ "ok": false, "error": "Teks kosong" }));
                }
                let auto = self.autoclip.load(Ordering::Relaxed);
                let copied = auto && self.host().map(|h| h.set_clipboard(&text)).unwrap_or(false);
                self.emit("phone-clip", json!({ "text": text, "copied": copied, "device": device_name(&ua), "at": now_ms() }));
                respond_json(&mut s, &json!({ "ok": true, "copied": copied }))
            }
            ("GET", p) if p.starts_with("/api/dl/") => {
                let id = &p["/api/dl/".len()..];
                let f = self.outbox.lock().unwrap().iter().find(|f| f.id == id).cloned();
                let Some(f) = f else {
                    return respond(&mut s, "404 Not Found", "text/html; charset=utf-8", &[], info_page("File sudah tidak ditawarkan", "Minta laptop mengirim ulang file ini.").as_bytes());
                };
                let inline = q.contains_key("view");
                self.download(&mut s, &f, inline, &ua)
            }
            _ => respond(&mut s, "404 Not Found", "text/plain", &[], b"Tidak ditemukan"),
        }
    }

    fn seen(&self, id: &str, ua: &str, ip: &str) {
        let mut d = self.devices.lock().unwrap();
        let fresh = d.get(id).map(|x| x.last.elapsed() > Duration::from_secs(20)).unwrap_or(true);
        let name = device_name(ua);
        d.insert(id.to_string(), Device { name: name.clone(), ip: ip.to_string(), last: Instant::now() });
        drop(d);
        if fresh {
            self.emit("phone-device", json!({ "id": id, "name": name, "ip": ip }));
        }
    }

    fn upload(&self, s: &mut TcpStream, q: &HashMap<String, String>, h: &HashMap<String, String>, start: Vec<u8>, dev: &str, ua: &str) -> std::io::Result<()> {
        let Some(len) = h.get("content-length").and_then(|v| v.trim().parse::<u64>().ok()) else {
            return respond(s, "411 Length Required", "application/json", &[], br#"{"error":"Ukuran file tidak diketahui"}"#);
        };
        let name = safe_name(q.get("name").map(|s| s.as_str()).unwrap_or("file"));
        let uid = q.get("u").cloned().unwrap_or_else(|| rand_token(4));
        let dir = self.folder.lock().unwrap().clone();
        let _ = fs::create_dir_all(&dir);
        let part = dir.join(format!(".{}.{}.part", uid.chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect::<String>(), rand_token(3)));
        let mut file = match fs::File::create(&part) {
            Ok(f) => std::io::BufWriter::with_capacity(1 << 20, f),
            Err(_) => return respond(s, "500 Internal Server Error", "application/json", &[], br#"{"error":"Folder tujuan di laptop tidak bisa ditulisi"}"#),
        };
        let device = device_name(ua);
        let mut done: u64 = 0;
        let mut last_emit = Instant::now();
        let mut ok = true;
        let take = (start.len() as u64).min(len) as usize;
        if take > 0 {
            ok &= file.write_all(&start[..take]).is_ok();
            done += take as u64;
        }
        let mut chunk = vec![0u8; 256 * 1024];
        while ok && done < len {
            let want = ((len - done) as usize).min(chunk.len());
            match s.read(&mut chunk[..want]) {
                Ok(0) | Err(_) => ok = false,
                Ok(n) => {
                    if file.write_all(&chunk[..n]).is_err() {
                        ok = false;
                        break;
                    }
                    done += n as u64;
                    if last_emit.elapsed() > Duration::from_millis(250) {
                        last_emit = Instant::now();
                        self.emit("phone-progress", json!({ "u": uid, "name": name, "done": done, "total": len, "device": device }));
                    }
                }
            }
        }
        let flushed = ok && file.flush().is_ok();
        drop(file);
        if !flushed {
            let _ = fs::remove_file(&part);
            self.emit("phone-progress", json!({ "u": uid, "name": name, "done": done, "total": len, "device": device, "failed": true }));
            return respond(s, "500 Internal Server Error", "application/json", &[], br#"{"error":"Pengiriman terputus"}"#);
        }
        let dest = unique(&dir, &name);
        if fs::rename(&part, &dest).is_err() {
            let _ = fs::remove_file(&part);
            return respond(s, "500 Internal Server Error", "application/json", &[], br#"{"error":"Gagal menyimpan file"}"#);
        }
        let item = json!({
            "name": dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(name.clone()),
            "path": dest.to_string_lossy(),
            "size": len,
            "at": now_ms(),
            "device": device,
            "dev": dev,
        });
        if let Some(h) = self.host() {
            h.inbox_push(item.clone());
        }
        self.emit("phone-progress", json!({ "u": uid, "name": name, "done": len, "total": len, "device": device, "ok": true }));
        self.emit("phone-received", item.clone());
        respond_json(s, &json!({ "ok": true, "name": item["name"] }))
    }

    fn download(&self, s: &mut TcpStream, f: &OutFile, inline: bool, ua: &str) -> std::io::Result<()> {
        let Ok(mut file) = fs::File::open(&f.path) else {
            return respond(s, "404 Not Found", "text/html; charset=utf-8", &[], info_page("File tidak ditemukan di laptop", "Mungkin sudah dipindah atau dihapus.").as_bytes());
        };
        let size = file.metadata().map(|m| m.len()).unwrap_or(f.size);
        let ascii: String = f.name.chars().map(|c| if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' { c } else { '_' }).collect();
        let disp = format!("{}; filename=\"{}\"; filename*=UTF-8''{}", if inline { "inline" } else { "attachment" }, ascii, url_encode(&f.name));
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nContent-Disposition: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
            mime(&f.name),
            size,
            disp
        );
        s.write_all(head.as_bytes())?;
        let _ = s.set_write_timeout(Some(Duration::from_secs(60)));
        let mut buf = vec![0u8; 256 * 1024];
        let mut sent = 0u64;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            s.write_all(&buf[..n])?;
            sent += n as u64;
        }
        s.flush()?;
        if sent >= size {
            self.emit("phone-sent", json!({ "id": f.id, "name": f.name, "device": device_name(ua) }));
        }
        Ok(())
    }
}

fn kind(name: &str) -> &'static str {
    let m = mime(name);
    if m.starts_with("image/") {
        "image"
    } else if m.starts_with("video/") {
        "video"
    } else if m == "application/pdf" {
        "pdf"
    } else {
        "file"
    }
}

fn read_body(s: &mut TcpStream, start: Vec<u8>, len: usize) -> std::io::Result<Vec<u8>> {
    let mut body = start;
    body.truncate(len);
    let mut tmp = [0u8; 16384];
    while body.len() < len {
        let n = s.read(&mut tmp[..(len - body.len()).min(16384)])?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    Ok(body)
}

fn respond(s: &mut TcpStream, status: &str, ctype: &str, extra: &[(&str, String)], body: &[u8]) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n", body.len());
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes())?;
    s.write_all(body)?;
    s.flush()
}

fn respond_json(s: &mut TcpStream, v: &Value) -> std::io::Result<()> {
    respond(s, "200 OK", "application/json; charset=utf-8", &[("Cache-Control", "no-store".into())], v.to_string().as_bytes())
}

fn html_esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn info_page(title: &str, msg: &str) -> String {
    format!(
        r#"<!doctype html><html lang="id"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Slide Bar</title>
<style>body{{margin:0;min-height:100vh;display:grid;place-items:center;font:16px -apple-system,system-ui,Segoe UI,Roboto,sans-serif;background:#f2f2f7;color:#1d1d1f;text-align:center;padding:24px;box-sizing:border-box}}
img{{width:64px;height:64px;border-radius:15px;box-shadow:0 6px 20px rgba(0,0,0,.12)}}h1{{font-size:20px;margin:18px 0 8px}}p{{color:#6e6e73;margin:0;line-height:1.45;max-width:320px}}
@media(prefers-color-scheme:dark){{body{{background:#000;color:#f5f5f7}}p{{color:#a1a1a6}}}}</style></head>
<body><div><img src="/icon.png" alt=""><h1>{}</h1><p>{}</p></div></body></html>"#,
        html_esc(title),
        html_esc(msg)
    )
}

/* ================= Sambungan ke aplikasi Tauri ================= */

use crate::store::{self, Store};
use tauri::{AppHandle, Emitter, Manager};

struct AppHost(AppHandle);

impl Host for AppHost {
    fn emit(&self, event: &str, payload: Value) {
        let _ = self.0.emit(event, payload);
    }
    fn set_clipboard(&self, text: &str) -> bool {
        arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_string())).is_ok()
    }
    fn inbox_push(&self, item: Value) {
        let st = self.0.state::<Arc<Store>>();
        let v = st.update("phoneInbox", |v| {
            if !v.is_array() {
                *v = json!([]);
            }
            let a = v.as_array_mut().unwrap();
            a.insert(0, item);
            a.truncate(120);
        });
        store::emit_changed(&self.0, "phoneInbox", v, "rust");
    }
    fn pc_name(&self) -> String {
        let n = self.0.state::<Arc<Store>>().get("lan")["name"].as_str().map(String::from).filter(|s| !s.trim().is_empty());
        n.unwrap_or_else(|| std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Laptop".into()))
    }
}

fn phone(app: &AppHandle) -> Arc<Phone> {
    app.state::<Arc<Phone>>().inner().clone()
}

fn default_folder(app: &AppHandle) -> PathBuf {
    let base = app.path().download_dir().unwrap_or_else(|_| std::env::temp_dir());
    base.join("Slide Bar").join("Dari HP")
}

fn apply_store(app: &AppHandle) -> Result<(), String> {
    let st = app.state::<Arc<Store>>();
    let cfg = st.get("phone");
    let p = phone(app);
    let enabled = cfg["enabled"].as_bool().unwrap_or(false);
    let folder = cfg["folder"].as_str().filter(|s| !s.trim().is_empty()).map(PathBuf::from).unwrap_or_else(|| default_folder(app));
    let fresh = p.apply(enabled, cfg["token"].as_str(), folder, cfg["autoclip"].as_bool().unwrap_or(true));
    if let Some(t) = fresh {
        if cfg["token"].as_str() != Some(t.as_str()) {
            let v = st.update("phone", |v| {
                if !v.is_object() {
                    *v = json!({});
                }
                v["token"] = json!(t);
            });
            store::emit_changed(app, "phone", v, "rust");
        }
    }
    if enabled {
        p.listen(PORT)?;
    }
    Ok(())
}

/// Mulai saat aplikasi menyala. Port baru dibuka bila fitur pernah dinyalakan.
pub fn start(app: AppHandle) {
    let p = phone(&app);
    p.set_host(Arc::new(AppHost(app.clone())));
    let _ = apply_store(&app);
}

#[tauri::command]
pub fn phone_config(app: AppHandle) -> Result<Value, String> {
    apply_store(&app)?;
    Ok(phone(&app).info())
}

#[tauri::command]
pub fn phone_info(app: AppHandle) -> Value {
    phone(&app).info()
}

#[tauri::command]
pub fn phone_offer(app: AppHandle, paths: Vec<String>) -> Vec<Value> {
    phone(&app).offer(&paths)
}

#[tauri::command]
pub fn phone_unoffer(app: AppHandle, id: Option<String>) -> Vec<Value> {
    phone(&app).unoffer(id.as_deref())
}

#[tauri::command]
pub fn phone_clip(app: AppHandle, text: String) -> u64 {
    phone(&app).send_clip(&text)
}

/// Ganti kode rahasia: semua HP yang tersambung harus memindai ulang.
#[tauri::command]
pub fn phone_reset(app: AppHandle) -> Value {
    let p = phone(&app);
    let t = p.reset_token();
    let st = app.state::<Arc<Store>>();
    let v = st.update("phone", |v| {
        if !v.is_object() {
            *v = json!({});
        }
        v["token"] = json!(t);
    });
    store::emit_changed(&app, "phone", v, "rust");
    p.info()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct TestHost {
        events: Mutex<Vec<(String, Value)>>,
        clip: Mutex<String>,
        inbox: Mutex<Vec<Value>>,
    }
    impl Host for TestHost {
        fn emit(&self, event: &str, payload: Value) {
            self.events.lock().unwrap().push((event.into(), payload));
        }
        fn set_clipboard(&self, text: &str) -> bool {
            *self.clip.lock().unwrap() = text.into();
            true
        }
        fn inbox_push(&self, item: Value) {
            self.inbox.lock().unwrap().push(item);
        }
        fn pc_name(&self) -> String {
            "Laptop Uji <Ahmad>".into()
        }
    }

    fn http(port: u16, raw: &[u8]) -> (String, Vec<u8>) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(raw).unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).unwrap();
        let p = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (String::from_utf8_lossy(&out[..p]).into_owned(), out[p + 4..].to_vec())
    }

    #[test]
    fn names_and_decoding() {
        assert_eq!(safe_name("../../Windows/evil.exe"), "evil.exe");
        assert_eq!(safe_name("C:\\a\\b:c?.jpg"), "b_c_.jpg");
        assert_eq!(safe_name("CON.txt"), "file_CON.txt");
        assert_eq!(safe_name("..."), "file_");
        assert_eq!(url_decode("Foto%20Survei+1.jpg"), "Foto Survei 1.jpg");
        assert_eq!(url_decode("%E2%9C%93"), "✓");
        assert_eq!(url_decode("100%"), "100%");
        assert_eq!(device_name("Mozilla/5.0 (Linux; Android 13; SM-A546E Build/TP1A) Chrome"), "Android (SM-A546E)");
        assert_eq!(device_name("Mozilla/5.0 (Linux; Android 10; K) Chrome/120"), "HP Android");
        assert_eq!(device_name("Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X)"), "iPhone");
    }

    /// Jalankan server sungguhan di port lokal dan uji semua jalur.
    /// Bila SB_PHONE_SERVE=1, server dibiarkan hidup untuk uji browser (Playwright).
    #[test]
    fn server_flow() {
        let dir = std::env::temp_dir().join(format!("sb-phone-{}", rand_token(4)));
        let p = Arc::new(Phone::default());
        let host = Arc::new(TestHost::default());
        p.set_host(host.clone());
        let tok = "00112233445566778899aabb";
        let serve = std::env::var("SB_PHONE_SERVE").is_ok();
        p.apply(true, Some(tok), dir.clone(), true);
        let port = p.listen(if serve { 47822 } else { 47900 }).unwrap();

        // Tanpa kode → ditolak
        let (h, _) = http(port, b"GET / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(h.starts_with("HTTP/1.1 403"), "{h}");
        let (h, _) = http(port, b"GET /api/state?t=ffffffffffffffffffffffff HTTP/1.1\r\n\r\n");
        assert!(h.starts_with("HTTP/1.1 401"), "{h}");

        // Halaman + cookie
        let (h, body) = http(port, format!("GET /?t={tok} HTTP/1.1\r\nUser-Agent: iPhone\r\n\r\n").as_bytes());
        assert!(h.starts_with("HTTP/1.1 200") && h.contains("Set-Cookie: sbt="), "{h}");
        assert!(String::from_utf8_lossy(&body).contains("Laptop Uji &lt;Ahmad&gt;"));

        // Unggah lewat cookie (nama file berbahaya dibersihkan)
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let mut req = format!("POST /api/up?name=..%2F..%2Fsurvei%20lokasi.jpg&u=a1&dev=hp1 HTTP/1.1\r\nCookie: x=1; sbt={tok}\r\nUser-Agent: Mozilla/5.0 (iPhone)\r\nContent-Length: {}\r\n\r\n", data.len()).into_bytes();
        req.extend_from_slice(&data);
        let (h, body) = http(port, &req);
        assert!(h.starts_with("HTTP/1.1 200"), "{h} {}", String::from_utf8_lossy(&body));
        let saved = dir.join("survei lokasi.jpg");
        assert_eq!(fs::read(&saved).unwrap(), data);
        // nama sama → tidak menimpa
        let mut req2 = format!("POST /api/up?name=survei%20lokasi.jpg&u=a2&dev=hp1&t={tok} HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc").into_bytes();
        req2.truncate(req2.len());
        let (h, _) = http(port, &req2);
        assert!(h.starts_with("HTTP/1.1 200"));
        assert_eq!(fs::read(dir.join("survei lokasi (2).jpg")).unwrap(), b"abc");
        assert_eq!(host.inbox.lock().unwrap().len(), 2);
        assert!(fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".part")));

        // Clipboard HP → laptop
        let (h, _) = http(port, format!("POST /api/clip?t={tok}&dev=hp1 HTTP/1.1\r\nContent-Length: 12\r\n\r\nHalo laptop!").as_bytes());
        assert!(h.starts_with("HTTP/1.1 200"));
        assert_eq!(*host.clip.lock().unwrap(), "Halo laptop!");

        // Laptop → HP: tawarkan file & teks
        let offered = dir.join("Denah lantai 2 ✓.pdf");
        fs::write(&offered, b"%PDF-1.4 uji").unwrap();
        let list = p.offer(&[offered.to_string_lossy().to_string(), "/tidak/ada.pdf".into()]);
        assert_eq!(list.len(), 1);
        p.send_clip("Kode Wi-Fi: rahasia123");
        let (_, body) = http(port, format!("GET /api/state?t={tok}&dev=hp1 HTTP/1.1\r\n\r\n").as_bytes());
        let st: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(st["clip"]["text"], "Kode Wi-Fi: rahasia123");
        assert_eq!(st["outbox"][0]["kind"], "pdf");
        assert!(st["outbox"][0].get("path").is_none(), "path laptop tidak boleh bocor ke HP");
        let id = st["outbox"][0]["id"].as_str().unwrap().to_string();
        let (h, body) = http(port, format!("GET /api/dl/{id}?t={tok} HTTP/1.1\r\n\r\n").as_bytes());
        assert!(h.contains("attachment") && h.contains("filename*=UTF-8''Denah%20lantai%202%20%E2%9C%93.pdf"), "{h}");
        assert_eq!(body, b"%PDF-1.4 uji");
        let (h, _) = http(port, format!("GET /api/dl/tidakada?t={tok} HTTP/1.1\r\n\r\n").as_bytes());
        assert!(h.starts_with("HTTP/1.1 404"));

        // Perangkat terlihat
        assert_eq!(p.info()["devices"].as_array().unwrap().len(), 1);
        let ev: Vec<String> = host.events.lock().unwrap().iter().map(|e| e.0.clone()).collect();
        assert!(ev.contains(&"phone-device".into()) && ev.contains(&"phone-received".into()) && ev.contains(&"phone-clip".into()));

        if serve {
            println!("SERVE http://127.0.0.1:{port}/?t={tok} folder={}", dir.display());
            std::thread::sleep(Duration::from_secs(600));
        }

        // Ganti kode → kode lama ditolak
        p.reset_token();
        let (h, _) = http(port, format!("GET /api/state?t={tok} HTTP/1.1\r\n\r\n").as_bytes());
        assert!(h.starts_with("HTTP/1.1 401"));
        // Dimatikan → ditolak
        let t2 = p.token();
        p.apply(false, Some(&t2), dir.clone(), true);
        let (h, _) = http(port, format!("GET /?t={t2} HTTP/1.1\r\n\r\n").as_bytes());
        assert!(h.starts_with("HTTP/1.1 503"));
        let _ = fs::remove_dir_all(&dir);
    }
}
