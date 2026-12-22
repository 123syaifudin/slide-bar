//! Sambung HP: server web kecil di jaringan Wi-Fi yang sama. HP membuka tautan dari kode QR
//! (berisi kode rahasia), lalu bisa mengirim foto/file ke laptop, berbagi teks (clipboard),
//! dan mengunduh file yang disiapkan di laptop. Hanya aktif bila dinyalakan pengguna.
//! Semua isi terenkripsi (lihat `hpenc.rs`); jaringan hanya melihat data acak.

use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    net::{IpAddr, TcpListener, TcpStream, UdpSocket},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::{
    docs::{sanitize, unique_path},
    hpenc,
    store::Store,
};

const PORT: u16 = 47822;

#[derive(Clone)]
struct Out {
    id: String,
    name: String,
    path: String,
    size: u64,
    at: u64,
}

#[derive(Default)]
pub struct Phone {
    running: AtomicBool,
    port: Mutex<u16>,
    outbox: Mutex<Vec<Out>>,
    devices: Mutex<HashMap<String, (String, Instant)>>,
    clip: Mutex<(u64, String, u64)>,
    /// berkas masuk per kelompok unggah (nama-nama untuk spanduk)
    batches: Mutex<HashMap<String, Vec<String>>>,
    uploads: Mutex<HashMap<String, Upload>>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn rand_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    let _ = getrandom::getrandom(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn cfg(app: &AppHandle) -> Value {
    app.try_state::<Arc<Store>>().map(|s| s.get("phone")).unwrap_or(Value::Null)
}

fn new_key(app: &AppHandle) -> hpenc::Key {
    let mut k = [0u8; 32];
    let _ = getrandom::getrandom(&mut k);
    let st = app.state::<Arc<Store>>();
    st.set_secret("phone_key", Some(&hpenc::key_text(&k)));
    st.set_secret("phone_token", None); // kode lama (0.24 ke bawah) dikirim terbuka: tidak dipakai lagi
    k
}

fn key(app: &AppHandle) -> hpenc::Key {
    app.state::<Arc<Store>>().secret("phone_key").and_then(|s| hpenc::key_parse(&s)).unwrap_or_else(|| new_key(app))
}

fn folder(app: &AppHandle) -> PathBuf {
    let c = cfg(app);
    let p = c["folder"].as_str().filter(|s| !s.trim().is_empty()).map(PathBuf::from).unwrap_or_else(|| app.path().download_dir().unwrap_or_else(|_| std::env::temp_dir()).join("Slide Bar").join("Dari HP"));
    let _ = fs::create_dir_all(&p);
    p
}

fn local_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?;
    s.local_addr().ok().map(|a| a.ip())
}

fn device_name(ua: &str) -> String {
    let u = ua.to_lowercase();
    if u.contains("iphone") {
        "iPhone".into()
    } else if u.contains("ipad") {
        "iPad".into()
    } else if u.contains("android") {
        "HP Android".into()
    } else if u.contains("windows") {
        "Komputer Windows".into()
    } else {
        "HP".into()
    }
}

struct Req {
    method: String,
    path: String,
    h: HashMap<String, String>,
    rest: Vec<u8>,
}

fn read_req(s: &mut TcpStream) -> Option<Req> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        let n = s.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        let mut hs = [httparse::EMPTY_HEADER; 40];
        let mut r = httparse::Request::new(&mut hs);
        match r.parse(&buf) {
            Ok(httparse::Status::Complete(len)) => {
                let target = r.path.unwrap_or("/");
                let path = target.split('?').next().unwrap_or("/");
                let h = r.headers.iter().map(|x| (x.name.to_lowercase(), String::from_utf8_lossy(x.value).into_owned())).collect();
                return Some(Req { method: r.method.unwrap_or("GET").into(), path: path.to_string(), h, rest: buf[len..].to_vec() });
            }
            Ok(httparse::Status::Partial) if buf.len() < 65536 => continue,
            _ => return None,
        }
    }
}

use std::sync::atomic::AtomicUsize;
static CONNS: AtomicUsize = AtomicUsize::new(0);
/// Berkas yang boleh diterima bersamaan, dan besar satu potongan.
const MAX_UPLOADS: usize = 6;
const PIECE: usize = 512 * 1024;
const MAX_SIZE: u64 = 2 * 1024 * 1024 * 1024;
const MAX_CONNS: usize = 24;

/// Penjaga hitungan: melepas slot otomatis saat keluar dari lingkup (termasuk saat error).
struct Slot(&'static AtomicUsize);
impl Slot {
    fn take(c: &'static AtomicUsize, max: usize) -> Option<Slot> {
        if c.fetch_add(1, Ordering::SeqCst) >= max {
            c.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(Slot(c))
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Percobaan kode salah per alamat IP: 8 kali dalam 60 detik → ditolak sementara (anti tebak-tebakan).
fn guess_blocked(ip: IpAddr, failed: bool) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static FAILS: OnceLock<Mutex<HashMap<IpAddr, (u32, Instant)>>> = OnceLock::new();
    let mut m = FAILS.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner());
    if m.len() > 512 {
        m.retain(|_, v| v.1.elapsed() < Duration::from_secs(60));
    }
    let e = m.entry(ip).or_insert((0, Instant::now()));
    if e.1.elapsed() >= Duration::from_secs(60) {
        *e = (0, Instant::now());
    }
    if failed {
        e.0 += 1;
    }
    e.0 > 8
}

fn send(s: &mut TcpStream, code: u16, ct: &str, body: &[u8]) {
    let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
    let _ = s.write_all(body);
}

fn json_reply(s: &mut TcpStream, code: u16, v: Value) {
    send(s, code, "application/json; charset=utf-8", v.to_string().as_bytes());
}

fn read_body(s: &mut TcpStream, req: &Req, limit: usize) -> Option<Vec<u8>> {
    let len: usize = req.h.get("content-length")?.parse().ok()?;
    if len > limit {
        return None;
    }
    let mut body = req.rest.clone();
    while body.len() < len {
        let mut tmp = [0u8; 8192];
        let n = s.read(&mut tmp).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    Some(body)
}

fn handle(app: &AppHandle, ph: &Arc<Phone>, mut s: TcpStream, ip: IpAddr) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(60)));
    let Some(req) = read_req(&mut s) else { return };
    // halamannya sendiri tidak memuat rahasia; kuncinya hanya ada di QR
    if req.path == "/" && req.method == "GET" {
        return send(&mut s, 200, "text/html; charset=utf-8", PAGE.as_bytes());
    }
    if req.path != "/x" || req.method != "POST" {
        return json_reply(&mut s, 404, json!({ "ok": false }));
    }
    if guess_blocked(ip, false) {
        return json_reply(&mut s, 429, json!({ "ok": false }));
    }
    let k = key(app);
    let Some(body) = read_body(&mut s, &req, PIECE + 16 * 1024) else { return json_reply(&mut s, 400, json!({ "ok": false })) };
    let msg = if cfg(app)["enabled"].as_bool().unwrap_or(false) { hpenc::open(&k, &body) } else { None };
    let Some((nonce, v, bin)) = msg else {
        guess_blocked(ip, true);
        return json_reply(&mut s, 403, json!({ "ok": false }));
    };
    let (out, data) = match hpenc::gate(v["s"].as_str().unwrap_or(""), &nonce) {
        hpenc::Gate::Ok => {
            let name = device_name(req.h.get("user-agent").map(String::as_str).unwrap_or(""));
            ph.devices.lock().unwrap_or_else(|e| e.into_inner()).insert(ip.to_string(), (name.clone(), Instant::now()));
            run_op(app, ph, &name, &v, &bin)
        }
        hpenc::Gate::Session(now) => (json!({ "ok": false, "s": now }), Vec::new()),
        hpenc::Gate::Replay => return json_reply(&mut s, 403, json!({ "ok": false })),
    };
    send(&mut s, 200, "application/octet-stream", &hpenc::seal(&k, &nonce, &out, &data));
}

/// Satu permintaan HP yang sudah dibuka sandinya → (jawaban, data biner).
fn run_op(app: &AppHandle, ph: &Phone, device: &str, v: &Value, bin: &[u8]) -> (Value, Vec<u8>) {
    let no = || (json!({ "ok": false }), Vec::new());
    let yes = |v: Value| (v, Vec::new());
    match v["op"].as_str().unwrap_or("") {
        "state" => {
            let out: Vec<Value> = ph.outbox.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|o| json!({ "id": o.id, "name": o.name, "size": o.size })).collect();
            let c = ph.clip.lock().unwrap_or_else(|e| e.into_inner()).clone();
            yes(json!({ "ok": true, "outbox": out, "clip": { "seq": c.0, "text": c.1, "at": c.2 }, "remote": remote_state(app) }))
        }
        // Kendali dari HP: hanya bila pengguna menyalakannya di laptop.
        "remote" => yes(json!({ "ok": cfg(app)["remote"].as_bool() == Some(true) && remote_do(v) })),
        "text" => {
            let text: String = v["text"].as_str().unwrap_or("").chars().take(100_000).collect();
            if text.is_empty() {
                return no();
            }
            if cfg(app)["autoclip"].as_bool() != Some(false) {
                let _ = arboard::Clipboard::new().and_then(|mut c| c.set_text(text.clone()));
            }
            let _ = app.emit("phone-clip", json!({ "text": text, "device": device, "at": now_ms() }));
            yes(json!({ "ok": true }))
        }
        "up" => match receive(&mut ph.uploads.lock().unwrap_or_else(|e| e.into_inner()), &folder(app), v, bin) {
            Err(e) => yes(json!({ "ok": false, "error": e })),
            Ok((got, done)) => {
                if let Some(path) = done {
                    let batch = v["batch"].as_str().unwrap_or("").to_string();
                    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let mut b = ph.batches.lock().unwrap_or_else(|e| e.into_inner());
                    b.entry(batch.clone()).or_default().push(file_name);
                    if v["last"].as_bool() == Some(true) {
                        let names = b.remove(&batch).unwrap_or_default();
                        let _ = app.emit("phone-batch", json!({ "device": device, "count": names.len(), "names": names.iter().take(3).collect::<Vec<_>>(), "folder": folder(app).to_string_lossy() }));
                    }
                }
                yes(json!({ "ok": true, "got": got }))
            }
        },
        "file" => {
            let o = ph.outbox.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|o| Some(o.id.as_str()) == v["id"].as_str()).cloned();
            let piece = o.and_then(|o| {
                use std::io::Seek;
                let mut f = fs::File::open(&o.path).ok()?;
                f.seek(std::io::SeekFrom::Start(v["off"].as_u64().unwrap_or(0))).ok()?;
                let mut b = Vec::new();
                f.take(PIECE as u64).read_to_end(&mut b).ok()?;
                Some(b)
            });
            piece.map(|b| (json!({ "ok": true }), b)).unwrap_or_else(no)
        }
        _ => no(),
    }
}

pub struct Upload {
    tmp: PathBuf,
    file: fs::File,
    got: u64,
    at: Instant,
}

/// Terima satu potongan berkas. Potongan yang terkirim dua kali diabaikan, jadi HP boleh mengulang
/// dan melanjutkan setelah WiFi putus. Mengembalikan (byte diterima, berkas jadi bila lengkap).
fn receive(ups: &mut HashMap<String, Upload>, dir: &std::path::Path, v: &Value, bin: &[u8]) -> Result<(u64, Option<PathBuf>), &'static str> {
    ups.retain(|_, u| {
        let fresh = u.at.elapsed() < Duration::from_secs(600);
        if !fresh {
            let _ = fs::remove_file(&u.tmp);
        }
        fresh
    });
    let (id, size, off) = (v["id"].as_str().unwrap_or(""), v["size"].as_u64().unwrap_or(0), v["off"].as_u64().unwrap_or(0));
    if id.is_empty() || id.len() > 40 {
        return Err("Permintaan tidak dikenal");
    }
    if size > MAX_SIZE {
        return Err("Terlalu besar");
    }
    if !ups.contains_key(id) {
        if off != 0 {
            return Ok((0, None)); // laptop sempat dimatikan: HP mulai lagi dari awal
        }
        if ups.len() >= MAX_UPLOADS {
            return Err("Terlalu banyak unggahan bersamaan, coba lagi sebentar");
        }
        let tmp = dir.join(format!("dari-hp-{}.part", rand_hex(6)));
        let file = fs::File::create(&tmp).map_err(|_| "Folder tujuan tidak bisa ditulis")?;
        ups.insert(id.into(), Upload { tmp, file, got: 0, at: Instant::now() });
    }
    let Some(u) = ups.get_mut(id) else { return Err("Permintaan tidak dikenal") };
    u.at = Instant::now();
    if off == u.got {
        if u.got + bin.len() as u64 > size {
            return Err("Ukuran tidak cocok");
        }
        if u.file.write_all(bin).is_err() {
            if let Some(u) = ups.remove(id) {
                drop(u.file);
                let _ = fs::remove_file(u.tmp);
            }
            return Err("Penyimpanan laptop penuh");
        }
        u.got += bin.len() as u64;
    }
    if u.got < size {
        return Ok((u.got, None));
    }
    let Some(u) = ups.remove(id) else { return Err("Permintaan tidak dikenal") };
    drop(u.file);
    let fname = sanitize(v["name"].as_str().unwrap_or("berkas"));
    let (stem, ext) = match fname.rsplit_once('.') {
        Some((a, b)) if !a.is_empty() && b.len() <= 8 => (a.to_string(), b.to_string()),
        _ => (fname.clone(), "bin".to_string()),
    };
    let out = unique_path(dir, &stem, &ext);
    fs::rename(&u.tmp, &out).map_err(|_| "Folder tujuan tidak bisa ditulis")?;
    Ok((size, Some(out)))
}

/// Baterai laptop selalu ditampilkan; musik dan volume hanya bila remote dinyalakan.
fn remote_state(app: &AppHandle) -> Value {
    let on = cfg(app)["remote"].as_bool() == Some(true);
    json!({
        "on": on,
        "battery": crate::battery_status(),
        "media": if on { crate::media_info(false).map(|m| json!({ "title": m.title, "artist": m.artist, "playing": m.playing })) } else { None },
        "volume": if on { crate::volume_get().map(|v| json!({ "level": v.level, "muted": v.muted })) } else { None },
    })
}

/// Hanya tombol media, volume, dan empat tombol presentasi; tidak ada perintah lain yang diterima.
fn remote_do(v: &Value) -> bool {
    if let Some(m) = v["media"].as_str().filter(|m| matches!(*m, "prev" | "next" | "toggle")) {
        return crate::media_control(m.to_string());
    }
    if let Some(l) = v["volume"].as_f64() {
        return crate::volume_set(Some(l.clamp(0.0, 1.0) as f32), None);
    }
    match v["key"].as_str() {
        #[cfg(windows)]
        Some(k) => crate::win::press_key(k),
        _ => false,
    }
}

fn serve(app: AppHandle, ph: Arc<Phone>) {
    let mut listener = None;
    for p in PORT..PORT + 10 {
        if let Ok(l) = TcpListener::bind(("0.0.0.0", p)) {
            *ph.port.lock().unwrap_or_else(|e| e.into_inner()) = p;
            listener = Some(l);
            break;
        }
    }
    let Some(l) = listener else {
        ph.running.store(false, Ordering::SeqCst);
        return;
    };
    while ph.running.load(Ordering::SeqCst) {
        match l.accept() {
            Ok(_) if !ph.running.load(Ordering::SeqCst) => break,
            Ok((s, addr)) => {
                // batasi koneksi aktif; yang berlebih ditutup agar thread tidak menumpuk
                let Some(slot) = Slot::take(&CONNS, MAX_CONNS) else { continue };
                let (app, ph) = (app.clone(), ph.clone());
                std::thread::spawn(move || {
                    let _slot = slot;
                    handle(&app, &ph, s, addr.ip())
                });
            }
            Err(_) => std::thread::sleep(Duration::from_millis(80)),
        }
    }
}

/// Nyalakan/matikan server sesuai pengaturan (dipanggil tiap ada perubahan data).
pub fn tick(app: &AppHandle) {
    let ph = app.state::<Arc<Phone>>().inner().clone();
    let want = app.state::<Arc<Store>>().with("phone", |c| c["enabled"].as_bool().unwrap_or(false));
    let on = ph.running.load(Ordering::SeqCst);
    if want && !on {
        ph.running.store(true, Ordering::SeqCst);
        let (a, p) = (app.clone(), ph.clone());
        std::thread::spawn(move || serve(a, p));
    } else if !want && on {
        stop(&ph);
    }
}

/// Hentikan server: tandai berhenti, lalu "ketuk" pintunya supaya `accept` yang sedang tidur bangun.
fn stop(ph: &Phone) {
    ph.running.store(false, Ordering::SeqCst);
    let port = *ph.port.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(300));
}

fn info(app: &AppHandle, ph: &Phone) -> Value {
    let on = cfg(app)["enabled"].as_bool().unwrap_or(false);
    let listening = ph.running.load(Ordering::SeqCst) && *ph.port.lock().unwrap_or_else(|e| e.into_inner()) != 0;
    let port = *ph.port.lock().unwrap_or_else(|e| e.into_inner());
    let ip = local_ip().map(|i| i.to_string());
    let url = match (&ip, on && listening) {
        (Some(ip), true) => Some(format!("http://{ip}:{port}/#{}", hpenc::key_text(&key(app)))),
        _ => None,
    };
    let devices: Vec<Value> = {
        let mut d = ph.devices.lock().unwrap_or_else(|e| e.into_inner());
        d.retain(|_, (_, t)| t.elapsed() < Duration::from_secs(90));
        d.iter().map(|(ip, (n, _))| json!({ "id": ip, "name": n, "ip": ip })).collect()
    };
    let out: Vec<Value> = ph.outbox.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|o| json!({ "id": o.id, "name": o.name, "path": o.path, "size": o.size, "at": o.at })).collect();
    let c = ph.clip.lock().unwrap_or_else(|e| e.into_inner()).clone();
    json!({
        "enabled": on, "listening": listening, "ip": ip, "port": port, "url": url, "devices": devices, "outbox": out,
        "clip": { "seq": c.0, "text": c.1, "at": c.2 }, "folder": folder(app).to_string_lossy(),
        "autoclip": cfg(app)["autoclip"].as_bool() != Some(false),
    })
}

#[tauri::command]
pub fn phone_info(app: AppHandle, ph: State<Arc<Phone>>) -> Value {
    info(&app, &ph)
}

/// Terapkan pengaturan (nyalakan/matikan) sekarang juga tanpa menunggu pemantau.
#[tauri::command]
pub fn phone_config(app: AppHandle, ph: State<Arc<Phone>>) -> Value {
    let want = cfg(&app)["enabled"].as_bool().unwrap_or(false);
    if want && !ph.running.load(Ordering::SeqCst) {
        ph.running.store(true, Ordering::SeqCst);
        let (a, p) = (app.clone(), ph.inner().clone());
        std::thread::spawn(move || serve(a, p));
        std::thread::sleep(Duration::from_millis(250));
    } else if !want && ph.running.load(Ordering::SeqCst) {
        stop(&ph);
    }
    info(&app, &ph)
}

#[tauri::command]
pub fn phone_reset(app: AppHandle, ph: State<Arc<Phone>>) -> Value {
    new_key(&app);
    ph.devices.lock().unwrap_or_else(|e| e.into_inner()).clear();
    info(&app, &ph)
}

#[tauri::command]
pub fn phone_offer(ph: State<Arc<Phone>>, paths: Vec<String>) -> Vec<Value> {
    {
        let mut o = ph.outbox.lock().unwrap_or_else(|e| e.into_inner());
        for p in paths {
            if let Ok(md) = fs::metadata(&p) {
                if md.is_file() {
                    let name = std::path::Path::new(&p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    o.insert(0, Out { id: rand_hex(5), name, path: p, size: md.len(), at: now_ms() });
                }
            }
        }
        o.truncate(100);
    }
    outbox_json(&ph)
}

#[tauri::command]
pub fn phone_unoffer(ph: State<Arc<Phone>>, id: Option<String>) -> Vec<Value> {
    {
        let mut o = ph.outbox.lock().unwrap_or_else(|e| e.into_inner());
        match id {
            Some(id) => o.retain(|x| x.id != id),
            None => o.clear(),
        }
    }
    outbox_json(&ph)
}

fn outbox_json(ph: &Phone) -> Vec<Value> {
    ph.outbox.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|o| json!({ "id": o.id, "name": o.name, "path": o.path, "size": o.size, "at": o.at })).collect()
}

/// Teks dari laptop untuk diambil HP.
#[tauri::command]
pub fn phone_clip(ph: State<Arc<Phone>>, text: String) -> u64 {
    let mut c = ph.clip.lock().unwrap_or_else(|e| e.into_inner());
    *c = (c.0 + 1, text.chars().take(100_000).collect(), now_ms());
    c.0
}

/// Halaman web untuk HP (satu berkas, tanpa pustaka luar).
const PAGE: &str = include_str!("hp.html");

#[cfg(test)]
mod slot_tests {
    use super::*;

    #[test]
    fn unggah_bertahap_dan_dilanjutkan() {
        let d = std::env::temp_dir().join("dc-hp-up");
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let mut u = HashMap::new();
        let m = |off: u64| json!({ "id": "a", "name": "../foto 1.jpg", "size": 5, "off": off });
        assert_eq!(receive(&mut u, &d, &m(3), b"de").unwrap(), (0, None), "belum dikenal: mulai dari awal");
        assert_eq!(receive(&mut u, &d, &m(0), b"abc").unwrap(), (3, None));
        assert_eq!(receive(&mut u, &d, &m(0), b"abc").unwrap(), (3, None), "potongan ulang tidak ditulis dua kali");
        assert!(receive(&mut u, &d, &m(3), b"terlalu panjang").is_err());
        let (n, p) = receive(&mut u, &d, &m(3), b"de").unwrap();
        let p = p.unwrap();
        assert_eq!((n, fs::read(&p).unwrap().as_slice(), p.parent()), (5, b"abcde".as_slice(), Some(d.as_path())));
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "tidak ada sisa .part");
        assert!(receive(&mut u, &d, &json!({ "id": "k", "name": "kosong.txt", "size": 0, "off": 0 }), b"").unwrap().1.is_some());
    }

    #[test]
    fn slot_dilepas_dan_dibatasi() {
        static C: AtomicUsize = AtomicUsize::new(0);
        let a = Slot::take(&C, 2).unwrap();
        let b = Slot::take(&C, 2).unwrap();
        assert!(Slot::take(&C, 2).is_none());
        drop(a);
        let c = Slot::take(&C, 2);
        assert!(c.is_some());
        drop(b);
        drop(c);
        assert_eq!(C.load(Ordering::SeqCst), 0);
    }
}
