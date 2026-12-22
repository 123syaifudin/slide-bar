//! Berbagi di jaringan yang sama (LAN): penemuan perangkat, obrolan, kirim/terima file,
//! dan folder bersama. Hanya aktif bila dinyalakan di Pengaturan alat "Berbagi jaringan".
//!
//! Protokol (HTTP sederhana, port 47821; penemuan lewat UDP broadcast port 47820):
//!   POST /chat   {from:{id,name}, text, group?:{id,name}}
//!   POST /offer  {from, tid, files:[{name,size}], total}   → menunggu jawaban pengguna
//!   PUT  /file/<tid>/<i>?name=..&last=0|1                  → isi berkas (mentah)
//!   GET  /shares | /list?share=&path= | /get?share=&path=  → folder bersama (perlu izin)
//!
//! Izin: perangkat di `lan.always`, `lan.trusted`, atau satu grup (`lan.groups`) diterima tanpa
//! bertanya; selain itu pengguna ditanya lewat event `lan-offer` / `lan-access`.
//! Keamanan (v2): sambungan antar DeckCraft 0.21+ terenkripsi dan identitas perangkat dibuktikan
//! dengan kunci (`lansec.rs`). HTTP di atas berjalan DI DALAM sambungan itu.
//! Masa transisi: DeckCraft lama masih dilayani tanpa enkripsi selama `lan.legacy` tidak dimatikan,
//! tetapi perangkat yang kuncinya sudah dikenal tidak pernah diterima lagi tanpa enkripsi.

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::{
    docs::{sanitize, unique_path},
    lansec::{self, Secure},
    store::Store,
};

const PORT: u16 = 47821;
const DISCO: u16 = 47820;

#[derive(Clone)]
struct Peer {
    id: String,
    name: String,
    ip: IpAddr,
    port: u16,
    seen: Instant,
    v2: bool,
    avatar: String,
}

#[derive(Default)]
pub struct Lan {
    peers: Mutex<HashMap<String, Peer>>,
    waits: Mutex<HashMap<String, mpsc::Sender<String>>>,
    allowed: Mutex<HashSet<String>>,
    running: AtomicBool,
    port: Mutex<u16>,
    /// jumlah berkas masuk per tid (untuk event "lan-received")
    incoming: Mutex<HashMap<String, Vec<String>>>,
}

// ----------------------------- pembantu -----------------------------

fn pct_enc(s: &str) -> String {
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

fn pct_dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query(q: &str) -> HashMap<String, String> {
    q.split('&').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), pct_dec(v))).collect()
}

fn rand_id() -> String {
    let mut b = [0u8; 6];
    let _ = getrandom::getrandom(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn cfg(app: &AppHandle) -> Value {
    app.try_state::<Arc<Store>>().map(|s| s.get("lan")).unwrap_or(Value::Null)
}

fn my_id(app: &AppHandle) -> String {
    let st = app.state::<Arc<Store>>();
    if let Some(id) = st.secret("lan_id") {
        return id;
    }
    let id = rand_id();
    st.set_secret("lan_id", Some(&id));
    id
}

fn computer_name() -> String {
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "Komputer".into())
}

fn my_name(app: &AppHandle) -> String {
    let c = cfg(app);
    c["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(computer_name)
}

fn local_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?; // tidak mengirim paket; hanya memilih antarmuka
    s.local_addr().ok().map(|a| a.ip())
}

fn downloads_dir(app: &AppHandle) -> PathBuf {
    let d = app.path().download_dir().unwrap_or_else(|_| std::env::temp_dir()).join("Slide Bar");
    let _ = fs::create_dir_all(&d);
    d
}

fn is_member(c: &Value, id: &str) -> bool {
    is_member_at(c, id, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0))
}

/// Dipercaya otomatis bila ada di `always`/`trusted`, atau anggota grup yang belum kedaluwarsa
/// dan bukan berperan "tamu" (tamu tetap ditanya).
fn is_member_at(c: &Value, id: &str, now: i64) -> bool {
    let has = |k: &str| c[k].as_array().map(|a| a.iter().any(|x| x["id"].as_str() == Some(id))).unwrap_or(false);
    let in_group = c["groups"]
        .as_array()
        .map(|gs| {
            gs.iter().any(|g| {
                let live = g["until"].as_i64().map(|u| u > now).unwrap_or(true);
                live && g["members"].as_array().map(|m| m.iter().any(|x| x["id"].as_str() == Some(id) && x["role"].as_str() != Some("tamu"))).unwrap_or(false)
            })
        })
        .unwrap_or(false);
    has("always") || has("trusted") || in_group
}

#[cfg(test)]
mod member_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn group_expiry_and_guest_role() {
        let c = json!({ "groups": [{ "id": "g1", "until": 1000, "members": [{ "id": "a" }, { "id": "t", "role": "tamu" }] }, { "id": "g2", "members": [{ "id": "b" }, { "id": "t2", "role": "tamu" }] }], "trusted": [{ "id": "x" }] });
        assert!(is_member_at(&c, "a", 999));
        assert!(!is_member_at(&c, "a", 1000), "grup kedaluwarsa");
        assert!(!is_member_at(&c, "t", 10), "tamu tetap ditanya");
        assert!(is_member_at(&c, "b", 9_999_999), "tanpa batas");
        assert!(!is_member_at(&c, "t2", 1));
        assert!(is_member_at(&c, "x", 1));
    }
}

/// Sambungan ke/dari perangkat lain: terenkripsi (v2) atau biasa (DeckCraft lama).
enum Conn {
    Plain(TcpStream),
    Sec(Box<Secure<TcpStream>>),
}
impl Read for Conn {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Conn::Plain(s) => s.read(b),
            Conn::Sec(s) => s.read(b),
        }
    }
}
impl Write for Conn {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        match self {
            Conn::Plain(s) => s.write(b),
            Conn::Sec(s) => s.write(b),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Conn::Plain(s) => s.flush(),
            Conn::Sec(s) => s.flush(),
        }
    }
}

fn b64(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD_NO_PAD.encode(b)
}
fn unb64(s: &str) -> Vec<u8> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD_NO_PAD.decode(s).unwrap_or_default()
}

/// Kunci rahasia perangkat ini (dibuat sekali, disimpan di berkas rahasia).
fn my_key(app: &AppHandle) -> Vec<u8> {
    let st = app.state::<Arc<Store>>();
    if let Some(k) = st.secret("lan_sk").map(|s| unb64(&s)).filter(|k| k.len() == 32) {
        return k;
    }
    let k = lansec::new_key().unwrap_or_default();
    st.set_secret("lan_sk", Some(&b64(&k)));
    k
}

fn known_key(app: &AppHandle, id: &str) -> Option<String> {
    app.state::<Arc<Store>>().with("lanKeys", |v| v[id].as_str().map(String::from))
}

/// Cocokkan kunci lawan dengan catatan. Pertama bertemu = dicatat; berbeda = ditolak.
fn check_key(app: &AppHandle, id: &str, name: &str, key: &[u8]) -> bool {
    let k = b64(key);
    match known_key(app, id) {
        Some(old) if old == k => true,
        Some(_) => {
            let _ = app.emit("lan-keychange", json!({ "id": id, "name": name }));
            false
        }
        None => {
            let v = app.state::<Arc<Store>>().update("lanKeys", |v| {
                if !v.is_object() {
                    *v = json!({});
                }
                v[id] = json!(k);
            });
            crate::store::emit_changed(app, "lanKeys", v, "rust");
            true
        }
    }
}

fn connect(app: &AppHandle, p: &Peer) -> Result<Conn, String> {
    let gone = |_| "Perangkat tidak menjawab".to_string();
    let s = TcpStream::connect_timeout(&SocketAddr::new(p.ip, p.port), Duration::from_secs(5)).map_err(gone)?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(300)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(300)));
    let _ = s.set_nodelay(true);
    if !p.v2 {
        if known_key(app, &p.id).is_some() {
            return Err("Perangkat itu dulu memakai sambungan terenkripsi, sekarang tidak. Demi keamanan, sambungan dibatalkan.".into());
        }
        if cfg(app)["legacy"].as_bool() == Some(false) {
            return Err("Perangkat itu memakai DeckCraft lama tanpa enkripsi. Perbarui dulu di sana.".into());
        }
        return Ok(Conn::Plain(s));
    }
    let c = lansec::handshake(s, &my_key(app), true, &me_json(app)).map_err(gone)?;
    if c.remote["id"].as_str() != Some(p.id.as_str()) || !check_key(app, &p.id, &p.name, &c.remote_key) {
        return Err("Kunci keamanan perangkat itu berubah. Cocokkan kode keamanan dulu di info perangkat.".into());
    }
    Ok(Conn::Sec(Box::new(c)))
}

/// Jawaban HTTP: kode, panjang isi, dan pembaca isinya.
struct Resp {
    code: u16,
    len: u64,
    body: std::io::Take<std::io::Chain<std::io::Cursor<Vec<u8>>, Conn>>,
}
impl Resp {
    fn json(mut self) -> Value {
        let mut b = Vec::new();
        let _ = (&mut self.body).take(4 << 20).read_to_end(&mut b);
        serde_json::from_slice(&b).unwrap_or(Value::Null)
    }
}

fn http(mut c: Conn, method: &str, target: &str, headers: &[(&str, String)], len: u64, body: &mut dyn Read) -> Result<Resp, String> {
    let gone = |_| "Perangkat tidak menjawab".to_string();
    let mut h = format!("{method} {target} HTTP/1.1\r\nHost: deckcraft\r\nConnection: close\r\nContent-Length: {len}\r\n");
    for (k, v) in headers {
        h.push_str(&format!("{k}: {}\r\n", v.replace(['\r', '\n'], "")));
    }
    h.push_str("\r\n");
    c.write_all(h.as_bytes()).map_err(gone)?;
    let mut left = len;
    let mut buf = vec![0u8; 60_000];
    while left > 0 {
        let want = buf.len().min(left as usize);
        let n = body.read(&mut buf[..want]).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("Berkas berubah saat dikirim".into());
        }
        if c.write_all(&buf[..n]).is_err() {
            break; // penerima menolak di tengah jalan: baca alasannya di bawah
        }
        left -= n as u64;
    }
    let _ = c.flush();
    let mut got = Vec::new();
    loop {
        let n = c.read(&mut buf[..8192]).map_err(gone)?;
        if n == 0 {
            return Err("Perangkat tidak menjawab".into());
        }
        got.extend_from_slice(&buf[..n]);
        let mut hs = [httparse::EMPTY_HEADER; 32];
        let mut r = httparse::Response::new(&mut hs);
        match r.parse(&got) {
            Ok(httparse::Status::Complete(at)) => {
                let len: u64 = r.headers.iter().find(|h| h.name.eq_ignore_ascii_case("content-length")).and_then(|h| std::str::from_utf8(h.value).ok()?.trim().parse().ok()).unwrap_or(0);
                let code = r.code.unwrap_or(0);
                let rest = got[at..].to_vec();
                return Ok(Resp { code, len, body: std::io::Cursor::new(rest).chain(c).take(len) });
            }
            Ok(httparse::Status::Partial) if got.len() < 65536 => {}
            _ => return Err("Perangkat tidak menjawab".into()),
        }
    }
}

fn post(app: &AppHandle, p: &Peer, path: &str, v: &Value) -> Result<Resp, String> {
    let b = v.to_string().into_bytes();
    http(connect(app, p)?, "POST", path, &[("Content-Type", "application/json".into())], b.len() as u64, &mut b.as_slice())
}

fn peer_of(lan: &Lan, id: &str) -> Result<Peer, String> {
    lan.peers.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned().ok_or_else(|| "Perangkat itu sedang tidak terhubung".to_string())
}

fn me_json(app: &AppHandle) -> Value {
    json!({ "id": my_id(app), "name": my_name(app) })
}

// ----------------------------- server HTTP -----------------------------

struct Req {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    rest: Vec<u8>,
}

fn read_req(s: &mut Conn) -> Option<Req> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        let n = s.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        let mut hs = [httparse::EMPTY_HEADER; 32];
        let mut r = httparse::Request::new(&mut hs);
        match r.parse(&buf) {
            Ok(httparse::Status::Complete(len)) => {
                let target = r.path.unwrap_or("/");
                let (path, q) = target.split_once('?').unwrap_or((target, ""));
                let headers = r.headers.iter().map(|h| (h.name.to_lowercase(), String::from_utf8_lossy(h.value).into_owned())).collect();
                return Some(Req { method: r.method.unwrap_or("GET").to_string(), path: pct_dec(path), query: query(q), headers, rest: buf[len..].to_vec() });
            }
            Ok(httparse::Status::Partial) if buf.len() < 65536 => continue,
            _ => return None,
        }
    }
}

fn reply(s: &mut Conn, code: u16, body: &Value) {
    let b = body.to_string();
    let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
}

fn body_json(req: &Req, s: &mut Conn) -> Option<Value> {
    let len: usize = req.headers.get("content-length")?.parse().ok()?;
    if len > 1_000_000 {
        return None;
    }
    let mut body = req.rest.clone();
    while body.len() < len {
        let mut tmp = [0u8; 4096];
        let n = s.read(&mut tmp).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    serde_json::from_slice(&body).ok()
}

fn sender(v: &Value) -> (String, String) {
    (v["from"]["id"].as_str().unwrap_or("").chars().take(40).collect(), v["from"]["name"].as_str().unwrap_or("Perangkat").chars().take(60).collect())
}

/// Tunggu jawaban pengguna untuk permintaan `wid` (maks. `secs`).
fn ask(lan: &Lan, wid: &str, secs: u64) -> Option<String> {
    let (tx, rx) = mpsc::channel();
    lan.waits.lock().unwrap_or_else(|e| e.into_inner()).insert(wid.to_string(), tx);
    let ans = rx.recv_timeout(Duration::from_secs(secs)).ok();
    lan.waits.lock().unwrap_or_else(|e| e.into_inner()).remove(wid);
    ans
}

fn authorize(app: &AppHandle, lan: &Lan, from: &(String, String)) -> bool {
    if from.0.is_empty() {
        return false;
    }
    if is_member(&cfg(app), &from.0) || lan.allowed.lock().unwrap_or_else(|e| e.into_inner()).contains(&from.0) {
        return true;
    }
    let wid = rand_id();
    let _ = app.emit("lan-access", json!({ "wid": wid, "from": { "id": from.0, "name": from.1 } }));
    let ans = ask(lan, &wid, 60);
    let _ = app.emit("lan-asked", json!({ "wid": wid }));
    match ans.as_deref() {
        Some("yes") | Some("once") => {
            lan.allowed.lock().unwrap_or_else(|e| e.into_inner()).insert(from.0.clone());
            true
        }
        _ => false,
    }
}

fn header_from(req: &Req) -> (String, String) {
    (req.headers.get("x-from-id").cloned().unwrap_or_default(), pct_dec(req.headers.get("x-from-name").map(String::as_str).unwrap_or("Perangkat")))
}

fn share_root(app: &AppHandle, name: &str) -> Option<PathBuf> {
    cfg(app)["shares"].as_array()?.iter().find(|s| s["name"].as_str() == Some(name)).and_then(|s| s["path"].as_str()).map(PathBuf::from)
}

/// Gabungkan `rel` ke `root` tanpa boleh keluar dari `root`.
fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let root = fs::canonicalize(root).ok()?;
    let mut p = root.clone();
    for part in rel.split(['/', '\\']).filter(|s| !s.is_empty()) {
        if part == ".." || part.contains(':') {
            return None;
        }
        p.push(part);
    }
    let real = fs::canonicalize(&p).ok()?;
    real.starts_with(&root).then_some(real)
}

/// Buka sambungan masuk: v2 (terenkripsi, identitas terbukti) atau lama (HTTP biasa).
/// `Some(id)` pada hasil = identitas yang sudah dibuktikan dengan kunci.
fn accept(app: &AppHandle, s: TcpStream) -> Option<(Conn, Option<(String, String)>)> {
    let _ = s.set_read_timeout(Some(Duration::from_secs(120)));
    let _ = s.set_nodelay(true);
    let mut m = [0u8; 4];
    let mut n = 0;
    for _ in 0..50 {
        n = s.peek(&mut m).ok()?;
        if n == 0 || n == 4 || m[..n] != lansec::MAGIC[..n] {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if n == 4 && &m == lansec::MAGIC {
        let mut s = s;
        s.read_exact(&mut m).ok()?;
        let c = lansec::handshake(s, &my_key(app), false, &me_json(app)).ok()?;
        let who = sender(&json!({ "from": c.remote }));
        if who.0.is_empty() || !check_key(app, &who.0, &who.1, &c.remote_key) {
            return None;
        }
        return Some((Conn::Sec(Box::new(c)), Some(who)));
    }
    Some((Conn::Plain(s), None))
}

fn handle(app: &AppHandle, lan: &Arc<Lan>, s: TcpStream) {
    let Some((mut s, proven)) = accept(app, s) else { return };
    let Some(req) = read_req(&mut s) else { return };
    // Tanpa enkripsi: tolak bila dimatikan, atau bila pengirim mengaku perangkat yang kuncinya sudah dikenal.
    let refuse = |id: &str| proven.is_none() && (cfg(app)["legacy"].as_bool() == Some(false) || known_key(app, id).is_some());
    let identify = |claimed: (String, String)| proven.clone().unwrap_or(claimed);
    match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/chat") => {
            let Some(v) = body_json(&req, &mut s) else { return reply(&mut s, 400, &json!({ "ok": false })) };
            let (id, name) = identify(sender(&v));
            if refuse(&id) {
                return reply(&mut s, 426, &json!({ "ok": false, "error": "Perbarui DeckCraft di perangkat Anda" }));
            }
            let text: String = v["text"].as_str().unwrap_or("").chars().take(4000).collect();
            if id.is_empty() || text.is_empty() {
                return reply(&mut s, 400, &json!({ "ok": false }));
            }
            let mut ev = json!({ "from": { "id": id, "name": name }, "text": text, "at": now_ms() });
            if v["group"]["id"].is_string() {
                ev["group"] = json!({ "id": v["group"]["id"], "name": v["group"]["name"].as_str().unwrap_or("Grup").chars().take(40).collect::<String>() });
            }
            let _ = app.emit("lan-chat", ev);
            reply(&mut s, 200, &json!({ "ok": true }));
        }
        ("POST", "/offer") => {
            let Some(v) = body_json(&req, &mut s) else { return reply(&mut s, 400, &json!({ "ok": false })) };
            let (id, name) = identify(sender(&v));
            if refuse(&id) {
                return reply(&mut s, 426, &json!({ "ok": false, "error": "Perbarui DeckCraft di perangkat Anda" }));
            }
            let tid = v["tid"].as_str().unwrap_or("").chars().take(60).collect::<String>();
            if id.is_empty() || tid.is_empty() {
                return reply(&mut s, 400, &json!({ "ok": false }));
            }
            let files: Vec<Value> = v["files"].as_array().cloned().unwrap_or_default().into_iter().take(500).map(|f| json!({ "name": sanitize(f["name"].as_str().unwrap_or("berkas")), "size": f["size"].as_u64().unwrap_or(0) })).collect();
            let total: u64 = files.iter().map(|f| f["size"].as_u64().unwrap_or(0)).sum();
            let wid = rand_id();
            let _ = app.emit("lan-offer", json!({ "wid": wid, "tid": tid, "from": { "id": id, "name": name }, "files": files, "total": total }));
            let ans = ask(lan, &wid, 180);
            let _ = app.emit("lan-asked", json!({ "wid": wid }));
            if ans.as_deref() == Some("yes") {
                lan.incoming.lock().unwrap_or_else(|e| e.into_inner()).insert(tid, Vec::new());
                reply(&mut s, 200, &json!({ "ok": true }));
            } else {
                reply(&mut s, 403, &json!({ "ok": false, "declined": true }));
            }
        }
        ("PUT", p) if p.starts_with("/file/") => {
            let mut it = p.trim_start_matches("/file/").split('/');
            let tid = it.next().unwrap_or("").to_string();
            if !lan.incoming.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&tid) {
                return reply(&mut s, 403, &json!({ "ok": false }));
            }
            let len: u64 = req.headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
            if len > 16 * 1024 * 1024 * 1024 {
                return reply(&mut s, 413, &json!({ "ok": false, "error": "Terlalu besar" }));
            }
            let total: u64 = req.headers.get("x-total").and_then(|v| v.parse().ok()).unwrap_or(len);
            let done_before: u64 = req.headers.get("x-done").and_then(|v| v.parse().ok()).unwrap_or(0);
            let name = sanitize(req.query.get("name").map(String::as_str).unwrap_or("berkas"));
            let out = {
                let dir = downloads_dir(app);
                let (stem, ext) = match name.rsplit_once('.') {
                    Some((a, b)) if !a.is_empty() && b.len() <= 8 => (a.to_string(), b.to_string()),
                    _ => (name.clone(), "".to_string()),
                };
                if ext.is_empty() {
                    let p = unique_path(&dir, &stem, "tmp");
                    p.with_extension("")
                } else {
                    unique_path(&dir, &stem, &ext)
                }
            };
            let Ok(mut f) = fs::File::create(&out) else { return reply(&mut s, 500, &json!({ "ok": false })) };
            // tulis paling banyak sepanjang Content-Length (sisa header bisa lebih panjang)
            let first = (req.rest.len() as u64).min(len) as usize;
            let mut got = first as u64;
            let mut werr = f.write_all(&req.rest[..first]).is_err();
            let mut buf = vec![0u8; 64 * 1024];
            let mut last = Instant::now();
            while !werr && got < len {
                let want = ((len - got) as usize).min(buf.len());
                let n = match s.read(&mut buf[..want]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                if f.write_all(&buf[..n]).is_err() {
                    werr = true;
                    break;
                }
                got += n as u64;
                if last.elapsed() > Duration::from_millis(150) {
                    last = Instant::now();
                    let _ = app.emit("lan-progress", json!({ "tid": tid, "done": done_before + got, "total": total, "dir": "in" }));
                }
            }
            drop(f);
            if werr || got < len {
                let _ = fs::remove_file(&out);
                return reply(&mut s, 500, &json!({ "ok": false }));
            }
            lan.incoming.lock().unwrap_or_else(|e| e.into_inner()).entry(tid.clone()).or_default().push(out.to_string_lossy().into_owned());
            let _ = app.emit("lan-progress", json!({ "tid": tid, "done": done_before + got, "total": total, "dir": "in" }));
            if req.query.get("last").map(String::as_str) == Some("1") {
                let files = lan.incoming.lock().unwrap_or_else(|e| e.into_inner()).remove(&tid).unwrap_or_default();
                let who = identify(header_from(&req));
                let from = json!({ "id": who.0, "name": who.1 });
                let _ = app.emit("lan-received", json!({ "tid": tid, "files": files, "from": from, "folder": downloads_dir(app).to_string_lossy(), "total": total }));
            }
            reply(&mut s, 200, &json!({ "ok": true }));
        }
        // foto profil: kecil dan tidak rahasia, boleh dilihat tanpa bertanya
        ("GET", "/me") => {
            let c = cfg(app);
            reply(&mut s, 200, &json!({ "ok": true, "name": my_name(app), "photo": c["photo"].as_str().filter(|p| p.len() < 80_000) }));
        }
        ("GET", "/shares") | ("GET", "/list") | ("GET", "/get") => {
            let from = identify(header_from(&req));
            if refuse(&from.0) {
                return reply(&mut s, 426, &json!({ "ok": false, "error": "Perbarui DeckCraft di perangkat Anda" }));
            }
            if !authorize(app, lan, &from) {
                return reply(&mut s, 403, &json!({ "ok": false, "error": "Pemilik komputer tidak mengizinkan akses" }));
            }
            if req.path == "/shares" {
                let names: Vec<Value> = cfg(app)["shares"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str()).map(|n| json!(n)).collect()).unwrap_or_default();
                return reply(&mut s, 200, &json!({ "ok": true, "shares": names }));
            }
            let share = req.query.get("share").cloned().unwrap_or_default();
            let rel = req.query.get("path").cloned().unwrap_or_default();
            let Some(root) = share_root(app, &share) else { return reply(&mut s, 404, &json!({ "ok": false, "error": "Folder tidak dibagikan" })) };
            let Some(target) = safe_join(&root, &rel) else { return reply(&mut s, 404, &json!({ "ok": false, "error": "Tidak ditemukan" })) };
            if req.path == "/list" {
                let mut entries = Vec::new();
                if let Ok(rd) = fs::read_dir(&target) {
                    for e in rd.flatten().take(5000) {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if name.starts_with('.') {
                            continue;
                        }
                        let md = e.metadata().ok();
                        let modified = md.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0);
                        entries.push(json!({ "name": name, "dir": md.as_ref().map(|m| m.is_dir()).unwrap_or(false), "size": md.as_ref().map(|m| m.len()).unwrap_or(0), "modified": modified }));
                    }
                }
                entries.sort_by(|a, b| b["dir"].as_bool().cmp(&a["dir"].as_bool()).then(a["name"].as_str().unwrap_or("").to_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_lowercase())));
                return reply(&mut s, 200, &json!({ "ok": true, "entries": entries }));
            }
            // /get
            let Ok(mut f) = fs::File::open(&target) else { return reply(&mut s, 404, &json!({ "ok": false })) };
            if target.is_dir() {
                return reply(&mut s, 400, &json!({ "ok": false, "error": "Itu folder" }));
            }
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n");
            let mut buf = vec![0u8; 60_000];
            while let Ok(n) = f.read(&mut buf) {
                if n == 0 || s.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
        _ => reply(&mut s, 404, &json!({ "ok": false })),
    }
}

// ----------------------------- penemuan & siklus hidup -----------------------------

fn serve(app: AppHandle, lan: Arc<Lan>) {
    let mut listener = None;
    for p in PORT..PORT + 10 {
        if let Ok(l) = TcpListener::bind(("0.0.0.0", p)) {
            *lan.port.lock().unwrap_or_else(|e| e.into_inner()) = p;
            listener = Some(l);
            break;
        }
    }
    let Some(l) = listener else {
        lan.running.store(false, Ordering::SeqCst);
        return;
    };
    while lan.running.load(Ordering::SeqCst) {
        match l.accept() {
            Ok(_) if !lan.running.load(Ordering::SeqCst) => break,
            Ok((s, _)) => {
                // batasi koneksi aktif; yang berlebih ditutup agar thread tidak menumpuk
                if LAN_CONNS.fetch_add(1, Ordering::SeqCst) >= LAN_MAX_CONNS {
                    LAN_CONNS.fetch_sub(1, Ordering::SeqCst);
                    continue;
                }
                let (app, lan) = (app.clone(), lan.clone());
                std::thread::spawn(move || {
                    struct G;
                    impl Drop for G {
                        fn drop(&mut self) {
                            LAN_CONNS.fetch_sub(1, Ordering::SeqCst);
                        }
                    }
                    let _g = G;
                    handle(&app, &lan, s)
                });
            }
            Err(_) => std::thread::sleep(Duration::from_millis(80)),
        }
    }
}

static LAN_CONNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const LAN_MAX_CONNS: usize = 32;

fn discover(app: AppHandle, lan: Arc<Lan>) {
    let Ok(sock) = UdpSocket::bind(("0.0.0.0", DISCO)) else { return };
    let _ = sock.set_broadcast(true);
    let _ = sock.set_read_timeout(Some(Duration::from_millis(3000)));
    let mut last_beacon = Instant::now() - Duration::from_secs(10);
    let mut last_sig = String::new();
    let me = my_id(&app);
    let mut buf = [0u8; 1024];
    while lan.running.load(Ordering::SeqCst) {
        if last_beacon.elapsed() > Duration::from_secs(3) {
            last_beacon = Instant::now();
            let msg = json!({ "sb": 1, "id": me, "name": my_name(&app), "port": *lan.port.lock().unwrap_or_else(|e| e.into_inner()), "v": 2, "av": cfg(&app)["avatar"].as_str().unwrap_or("") }).to_string();
            let _ = sock.send_to(msg.as_bytes(), SocketAddr::from((Ipv4Addr::BROADCAST, DISCO)));
        }
        if let Ok((n, from)) = sock.recv_from(&mut buf) {
            if let Ok(v) = serde_json::from_slice::<Value>(&buf[..n]) {
                let id = v["id"].as_str().unwrap_or("").to_string();
                if v["sb"] == 1 && !id.is_empty() && id != me {
                    lan.peers.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), Peer { id, name: v["name"].as_str().unwrap_or("Perangkat").chars().take(60).collect(), ip: from.ip(), port: v["port"].as_u64().unwrap_or(PORT as u64) as u16, seen: Instant::now(), v2: v["v"].as_u64().unwrap_or(1) >= 2, avatar: v["av"].as_str().unwrap_or("").chars().take(40).collect() });
                }
            }
        }
        let list = peer_list(&lan);
        let sig = list.to_string();
        if sig != last_sig {
            last_sig = sig;
            let _ = app.emit("lan-peers", list);
        }
    }
    lan.peers.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let _ = app.emit("lan-peers", json!([]));
}

fn peer_list(lan: &Lan) -> Value {
    let mut g = lan.peers.lock().unwrap_or_else(|e| e.into_inner());
    g.retain(|_, p| p.seen.elapsed() < Duration::from_secs(10));
    let mut v: Vec<&Peer> = g.values().collect();
    v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    json!(v.iter().map(|p| json!({ "id": p.id, "name": p.name, "ip": p.ip.to_string(), "port": p.port, "secure": p.v2, "av": p.avatar })).collect::<Vec<_>>())
}

/// Nyalakan/matikan layanan sesuai `lan.enabled` (dipanggil tiap ada perubahan data).
pub fn tick(app: &AppHandle) {
    let lan = app.state::<Arc<Lan>>().inner().clone();
    let want = app.state::<Arc<Store>>().with("lan", |c| c["enabled"].as_bool().unwrap_or(false));
    let on = lan.running.load(Ordering::SeqCst);
    if want && !on {
        lan.running.store(true, Ordering::SeqCst);
        let (a1, l1) = (app.clone(), lan.clone());
        std::thread::spawn(move || serve(a1, l1));
        let (a2, l2) = (app.clone(), lan.clone());
        std::thread::spawn(move || discover(a2, l2));
    } else if !want && on {
        lan.running.store(false, Ordering::SeqCst);
        // "ketuk" pintunya supaya `accept` yang sedang tidur bangun dan berhenti
        let port = *lan.port.lock().unwrap_or_else(|e| e.into_inner());
        let _ = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(300));
    }
}

// ----------------------------- perintah -----------------------------

#[tauri::command]
pub fn lan_info(app: AppHandle, lan: State<Arc<Lan>>) -> Value {
    json!({
        "id": my_id(&app), "name": my_name(&app),
        "enabled": cfg(&app)["enabled"].as_bool().unwrap_or(false),
        "ip": local_ip().map(|i| i.to_string()).unwrap_or_default(),
        "port": *lan.port.lock().unwrap_or_else(|e| e.into_inner()),
        "downloads": downloads_dir(&app).to_string_lossy(),
    })
}

/// Pengaturan dibaca langsung dari penyimpanan; perintah ini hanya memicu pembacaan ulang.
#[tauri::command]
pub fn lan_config(app: AppHandle, lan: State<Arc<Lan>>) -> Value {
    lan_info(app, lan)
}

#[tauri::command]
pub fn lan_peers(lan: State<Arc<Lan>>) -> Value {
    peer_list(&lan)
}

#[tauri::command]
pub fn lan_answer(lan: State<Arc<Lan>>, wid: String, answer: String) {
    if let Some(tx) = lan.waits.lock().unwrap_or_else(|e| e.into_inner()).get(&wid) {
        let _ = tx.send(answer);
    }
}

#[tauri::command]
pub fn lan_forget(lan: State<Arc<Lan>>, id: String) {
    lan.allowed.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
}

#[tauri::command(async)]
pub fn lan_chat(app: AppHandle, lan: State<Arc<Lan>>, peer: String, text: String, group: Option<Value>) -> Result<(), String> {
    let p = peer_of(&lan, &peer)?;
    let mut body = json!({ "from": me_json(&app), "text": text });
    if let Some(g) = group {
        body["group"] = g;
    }
    match post(&app, &p, "/chat", &body)?.code {
        200 => Ok(()),
        _ => Err("Pesan tidak terkirim".into()),
    }
}

struct Counting<R: Read> {
    inner: R,
    app: AppHandle,
    tid: String,
    base: u64,
    total: u64,
    sent: u64,
    last: Instant,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.sent += n as u64;
        if self.last.elapsed() > Duration::from_millis(150) {
            self.last = Instant::now();
            let _ = self.app.emit("lan-progress", json!({ "tid": self.tid, "done": self.base + self.sent, "total": self.total, "dir": "out" }));
        }
        Ok(n)
    }
}

fn send_files(app: &AppHandle, p: &Peer, paths: &[String], tid: &str) -> Result<(), String> {
    let mut files = Vec::new();
    let mut total = 0u64;
    for path in paths {
        let md = fs::metadata(path).map_err(|_| format!("{} tidak ditemukan", path))?;
        if md.is_dir() {
            return Err("Folder belum bisa dikirim langsung — kirim isinya atau kompres dulu".into());
        }
        total += md.len();
        files.push(json!({ "name": Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), "size": md.len() }));
    }
    let me = me_json(app);
    match post(app, p, "/offer", &json!({ "from": me, "tid": tid, "files": files, "total": total }))?.code {
        200 => {}
        403 => return Err("DECLINED".into()),
        _ => return Err("Perangkat tidak menjawab".into()),
    }
    let _ = app.emit("lan-progress", json!({ "tid": tid, "done": 0, "total": total, "dir": "out" }));
    let mut base = 0u64;
    for (i, path) in paths.iter().enumerate() {
        let f = fs::File::open(path).map_err(|e| e.to_string())?;
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let last = i + 1 == paths.len();
        let mut reader = Counting { inner: f, app: app.clone(), tid: tid.to_string(), base, total, sent: 0, last: Instant::now() };
        let target = format!("/file/{}/{}?name={}&last={}", pct_enc(tid), i, pct_enc(&name), if last { 1 } else { 0 });
        let heads = [("X-Total", total.to_string()), ("X-Done", base.to_string()), ("X-From-Id", me["id"].as_str().unwrap_or("").to_string()), ("X-From-Name", pct_enc(me["name"].as_str().unwrap_or("")))];
        let r = http(connect(app, p)?, "PUT", &target, &heads, len, &mut reader).map_err(|e| format!("Gagal mengirim {name}: {e}"))?;
        if r.code != 200 {
            return Err(format!("Gagal mengirim {name}: ditolak penerima"));
        }
        base += len;
    }
    let _ = app.emit("lan-progress", json!({ "tid": tid, "done": total, "total": total, "dir": "out" }));
    Ok(())
}

#[tauri::command(async)]
pub fn lan_send(app: AppHandle, lan: State<Arc<Lan>>, peer: String, paths: Vec<String>, tid: String) -> Result<(), String> {
    let p = peer_of(&lan, &peer)?;
    let r = send_files(&app, &p, &paths, &tid);
    match &r {
        Ok(()) => {
            let _ = app.emit("lan-done", json!({ "tid": tid, "dir": "out", "ok": true, "peer": peer }));
        }
        Err(e) => {
            let declined = e == "DECLINED";
            let _ = app.emit("lan-done", json!({ "tid": tid, "dir": "out", "ok": false, "declined": declined, "error": if declined { "Ditolak".to_string() } else { e.clone() }, "peer": peer }));
        }
    }
    if matches!(&r, Err(e) if e == "DECLINED") {
        return Ok(());
    }
    r
}

fn get(app: &AppHandle, p: &Peer, path: &str) -> Result<Resp, String> {
    let me = me_json(app);
    let heads = [("X-From-Id", me["id"].as_str().unwrap_or("").to_string()), ("X-From-Name", pct_enc(me["name"].as_str().unwrap_or("")))];
    let r = http(connect(app, p)?, "GET", path, &heads, 0, &mut std::io::empty())?;
    match r.code {
        200 => Ok(r),
        404 => Err("Tidak ditemukan".into()),
        403 | 426 => Err(r.json()["error"].as_str().unwrap_or("Ditolak oleh pemilik komputer").to_string()),
        _ => Err("Perangkat tidak menjawab".into()),
    }
}

#[tauri::command(async)]
pub fn lan_list(app: AppHandle, lan: State<Arc<Lan>>, peer: String, share: Option<String>, path: Option<String>) -> Result<Value, String> {
    let p = peer_of(&lan, &peer)?;
    let target = match share.as_deref().filter(|s| !s.is_empty()) {
        None => "/shares".to_string(),
        Some(s) => format!("/list?share={}&path={}", pct_enc(s), pct_enc(path.as_deref().unwrap_or(""))),
    };
    Ok(get(&app, &p, &target)?.json())
}

#[tauri::command(async)]
pub fn lan_download(app: AppHandle, lan: State<Arc<Lan>>, peer: String, share: String, path: String, tid: String) -> Result<(), String> {
    let run = || -> Result<String, String> {
        let p = peer_of(&lan, &peer)?;
        let resp = get(&app, &p, &format!("/get?share={}&path={}", pct_enc(&share), pct_enc(&path)))?;
        let total = resp.len;
        let name = sanitize(path.rsplit(['/', '\\']).next().unwrap_or("berkas"));
        let (stem, ext) = match name.rsplit_once('.') {
            Some((a, b)) if !a.is_empty() => (a.to_string(), b.to_string()),
            _ => (name.clone(), "bin".to_string()),
        };
        let out = unique_path(&downloads_dir(&app), &stem, &ext);
        let mut f = fs::File::create(&out).map_err(|e| e.to_string())?;
        let mut r = resp.body;
        let mut buf = vec![0u8; 64 * 1024];
        let (mut done, mut last) = (0u64, Instant::now());
        loop {
            let n = r.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            if last.elapsed() > Duration::from_millis(150) {
                last = Instant::now();
                let _ = app.emit("lan-progress", json!({ "tid": tid, "done": done, "total": total, "dir": "get" }));
            }
        }
        drop(f);
        if done < total {
            let _ = fs::remove_file(&out);
            return Err("Unduhan terputus".into());
        }
        Ok(out.to_string_lossy().into_owned())
    };
    match run() {
        Ok(path) => {
            let _ = app.emit("lan-done", json!({ "tid": tid, "dir": "get", "ok": true, "path": path }));
            Ok(())
        }
        Err(e) => {
            let _ = app.emit("lan-done", json!({ "tid": tid, "dir": "get", "ok": false, "error": e }));
            Err(e)
        }
    }
}

/// Pratinjau berkas di folder bersama tanpa menyimpannya ke Unduhan (maks. 40 MB).
#[tauri::command(async)]
pub fn lan_preview(app: AppHandle, lan: State<Arc<Lan>>, peer: String, share: String, path: String, page: Option<u32>) -> Result<Value, String> {
    let name = sanitize(path.rsplit(['/', '\\']).next().unwrap_or("berkas"));
    let dir = std::env::temp_dir().join("DeckCraft-pratinjau");
    let tmp = dir.join(&name);
    // halaman berikutnya: berkasnya sudah ada di sini, tidak perlu diambil lagi
    if page.unwrap_or(0) > 0 && tmp.exists() {
        return crate::preview::preview_file(tmp.to_string_lossy().into_owned(), page);
    }
    let p = peer_of(&lan, &peer)?;
    let mut r = get(&app, &p, &format!("/get?share={}&path={}", pct_enc(&share), pct_enc(&path)))?;
    if r.len > 40 << 20 {
        return Err("Lebih dari 40 MB, unduh dulu untuk membukanya".into());
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // hanya satu berkas sementara pada satu waktu: yang lama dibuang
    for f in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let _ = fs::remove_file(f.path());
    }
    let mut f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let want = r.len;
    if std::io::copy(&mut r.body, &mut f).map_err(|_| "Unduhan terputus".to_string())? < want {
        return Err("Unduhan terputus".into());
    }
    drop(f);
    crate::preview::preview_file(tmp.to_string_lossy().into_owned(), page)
}

/// Nama dan foto profil perangkat lain.
#[tauri::command(async)]
pub fn lan_profile(app: AppHandle, lan: State<Arc<Lan>>, peer: String) -> Result<Value, String> {
    let p = peer_of(&lan, &peer)?;
    if !p.v2 {
        return Ok(Value::Null);
    }
    let v = get(&app, &p, "/me")?.json();
    let ok = v["photo"].as_str().is_some_and(|s| s.len() < 80_000 && (s.starts_with("data:image/jpeg;base64,") || s.starts_with("data:image/png;base64,") || s.starts_with("data:image/webp;base64,")));
    Ok(json!({ "photo": if ok { v["photo"].clone() } else { Value::Null } }))
}

/// Kode keamanan untuk dicocokkan di kedua layar; `null` bila belum pernah terhubung terenkripsi.
#[tauri::command(async)]
pub fn lan_code(app: AppHandle, peer: String) -> Option<String> {
    known_key(&app, &peer).map(|k| lansec::code(&lansec::public_of(&my_key(&app)), &unb64(&k)))
}

/// Terima kunci baru perangkat itu (pengguna sudah mencocokkan kodenya).
#[tauri::command]
pub fn lan_rekey(app: AppHandle, peer: String) {
    let v = app.state::<Arc<Store>>().update("lanKeys", |v| {
        if let Some(o) = v.as_object_mut() {
            o.remove(&peer);
        }
    });
    crate::store::emit_changed(&app, "lanKeys", v, "rust");
}
