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
//! Catatan keamanan: identitas pengirim berasal dari kiriman itu sendiri (jaringan tepercaya
//! rumah/kantor); jangan nyalakan di jaringan umum.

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

use crate::{docs::{sanitize, unique_path}, store::Store};

const PORT: u16 = 47821;
const DISCO: u16 = 47820;

#[derive(Clone)]
struct Peer {
    id: String,
    name: String,
    ip: IpAddr,
    port: u16,
    seen: Instant,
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

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(5)).timeout_read(Duration::from_secs(300)).timeout_write(Duration::from_secs(300)).build()
}

fn peer_of(lan: &Lan, id: &str) -> Result<Peer, String> {
    lan.peers.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned().ok_or_else(|| "Perangkat itu sedang tidak terhubung".to_string())
}

fn url(p: &Peer, path: &str) -> String {
    format!("http://{}:{}{}", p.ip, p.port, path)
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

fn read_req(s: &mut TcpStream) -> Option<Req> {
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

fn reply(s: &mut TcpStream, code: u16, body: &Value) {
    let b = body.to_string();
    let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
}

fn body_json(req: &Req, s: &mut TcpStream) -> Option<Value> {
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

fn handle(app: &AppHandle, lan: &Arc<Lan>, mut s: TcpStream, peer_ip: IpAddr) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(120)));
    let Some(req) = read_req(&mut s) else { return };
    let _ = peer_ip;
    match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/chat") => {
            let Some(v) = body_json(&req, &mut s) else { return reply(&mut s, 400, &json!({ "ok": false })) };
            let (id, name) = sender(&v);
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
            let (id, name) = sender(&v);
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
                let from = json!({ "id": req.headers.get("x-from-id").cloned().unwrap_or_default(), "name": pct_dec(req.headers.get("x-from-name").map(String::as_str).unwrap_or("Perangkat")) });
                let _ = app.emit("lan-received", json!({ "tid": tid, "files": files, "from": from, "folder": downloads_dir(app).to_string_lossy(), "total": total }));
            }
            reply(&mut s, 200, &json!({ "ok": true }));
        }
        ("GET", "/shares") | ("GET", "/list") | ("GET", "/get") => {
            let from = (req.headers.get("x-from-id").cloned().unwrap_or_default(), pct_dec(req.headers.get("x-from-name").map(String::as_str).unwrap_or("Perangkat")));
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
            let _ = std::io::copy(&mut f, &mut s);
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
    let _ = l.set_nonblocking(true);
    while lan.running.load(Ordering::SeqCst) {
        match l.accept() {
            Ok((s, addr)) => {
                let _ = s.set_nonblocking(false);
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
                    handle(&app, &lan, s, addr.ip())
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
    let _ = sock.set_read_timeout(Some(Duration::from_millis(500)));
    let mut last_beacon = Instant::now() - Duration::from_secs(10);
    let mut last_sig = String::new();
    let me = my_id(&app);
    let mut buf = [0u8; 1024];
    while lan.running.load(Ordering::SeqCst) {
        if last_beacon.elapsed() > Duration::from_secs(3) {
            last_beacon = Instant::now();
            let msg = json!({ "sb": 1, "id": me, "name": my_name(&app), "port": *lan.port.lock().unwrap_or_else(|e| e.into_inner()) }).to_string();
            let _ = sock.send_to(msg.as_bytes(), SocketAddr::from((Ipv4Addr::BROADCAST, DISCO)));
        }
        if let Ok((n, from)) = sock.recv_from(&mut buf) {
            if let Ok(v) = serde_json::from_slice::<Value>(&buf[..n]) {
                let id = v["id"].as_str().unwrap_or("").to_string();
                if v["sb"] == 1 && !id.is_empty() && id != me {
                    lan.peers.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), Peer { id, name: v["name"].as_str().unwrap_or("Perangkat").chars().take(60).collect(), ip: from.ip(), port: v["port"].as_u64().unwrap_or(PORT as u64) as u16, seen: Instant::now() });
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
    json!(v.iter().map(|p| json!({ "id": p.id, "name": p.name, "ip": p.ip.to_string(), "port": p.port })).collect::<Vec<_>>())
}

/// Pantau pengaturan; nyalakan/matikan layanan sesuai `lan.enabled`.
pub fn start(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(1000));
        let lan = app.state::<Arc<Lan>>().inner().clone();
        let want = cfg(&app)["enabled"].as_bool().unwrap_or(false);
        let on = lan.running.load(Ordering::SeqCst);
        if want && !on {
            lan.running.store(true, Ordering::SeqCst);
            let (a1, l1) = (app.clone(), lan.clone());
            std::thread::spawn(move || serve(a1, l1));
            let (a2, l2) = (app.clone(), lan.clone());
            std::thread::spawn(move || discover(a2, l2));
        } else if !want && on {
            lan.running.store(false, Ordering::SeqCst);
        }
    });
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
    agent().post(&url(&p, "/chat")).send_json(body).map_err(|_| "Pesan tidak terkirim — perangkat tidak menjawab".to_string())?;
    Ok(())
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
    let ag = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(5)).timeout_read(Duration::from_secs(300)).timeout_write(Duration::from_secs(300)).build();
    match ag.post(&url(p, "/offer")).send_json(json!({ "from": me, "tid": tid, "files": files, "total": total })) {
        Ok(_) => {}
        Err(ureq::Error::Status(403, _)) => return Err("DECLINED".into()),
        Err(_) => return Err("Perangkat tidak menjawab".into()),
    }
    let _ = app.emit("lan-progress", json!({ "tid": tid, "done": 0, "total": total, "dir": "out" }));
    let mut base = 0u64;
    for (i, path) in paths.iter().enumerate() {
        let f = fs::File::open(path).map_err(|e| e.to_string())?;
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let last = i + 1 == paths.len();
        let reader = Counting { inner: f, app: app.clone(), tid: tid.to_string(), base, total, sent: 0, last: Instant::now() };
        ag.put(&url(p, &format!("/file/{}/{}?name={}&last={}", pct_enc(tid), i, pct_enc(&name), if last { 1 } else { 0 })))
            .set("Content-Length", &len.to_string())
            .set("X-Total", &total.to_string())
            .set("X-Done", &base.to_string())
            .set("X-From-Id", me["id"].as_str().unwrap_or(""))
            .set("X-From-Name", &pct_enc(me["name"].as_str().unwrap_or("")))
            .send(reader)
            .map_err(|e| format!("Gagal mengirim {name}: {e}"))?;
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

fn get(app: &AppHandle, p: &Peer, path: &str) -> Result<ureq::Response, String> {
    let me = me_json(app);
    agent()
        .get(&url(p, path))
        .set("X-From-Id", me["id"].as_str().unwrap_or(""))
        .set("X-From-Name", &pct_enc(me["name"].as_str().unwrap_or("")))
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(403, r) => r.into_json::<Value>().ok().and_then(|v| v["error"].as_str().map(String::from)).unwrap_or_else(|| "Ditolak oleh pemilik komputer".into()),
            ureq::Error::Status(404, _) => "Tidak ditemukan".into(),
            _ => "Perangkat tidak menjawab".into(),
        })
}

#[tauri::command(async)]
pub fn lan_list(app: AppHandle, lan: State<Arc<Lan>>, peer: String, share: Option<String>, path: Option<String>) -> Result<Value, String> {
    let p = peer_of(&lan, &peer)?;
    let target = match share.as_deref().filter(|s| !s.is_empty()) {
        None => "/shares".to_string(),
        Some(s) => format!("/list?share={}&path={}", pct_enc(s), pct_enc(path.as_deref().unwrap_or(""))),
    };
    get(&app, &p, &target)?.into_json::<Value>().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn lan_download(app: AppHandle, lan: State<Arc<Lan>>, peer: String, share: String, path: String, tid: String) -> Result<(), String> {
    let run = || -> Result<String, String> {
        let p = peer_of(&lan, &peer)?;
        let resp = get(&app, &p, &format!("/get?share={}&path={}", pct_enc(&share), pct_enc(&path)))?;
        let total: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
        let name = sanitize(path.rsplit(['/', '\\']).next().unwrap_or("berkas"));
        let (stem, ext) = match name.rsplit_once('.') {
            Some((a, b)) if !a.is_empty() => (a.to_string(), b.to_string()),
            _ => (name.clone(), "bin".to_string()),
        };
        let out = unique_path(&downloads_dir(&app), &stem, &ext);
        let mut f = fs::File::create(&out).map_err(|e| e.to_string())?;
        let mut r = resp.into_reader();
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
