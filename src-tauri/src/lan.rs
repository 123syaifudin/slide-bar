//! Berbagi di jaringan yang sama (Wi-Fi / LAN): menemukan komputer lain yang menjalankan
//! Slide Bar, mengobrol, mengirim file, dan membuka folder yang dibagikan.
//!
//! Penemuan: siaran UDP kecil tiap beberapa detik (port 47820).
//! Data: koneksi TCP langsung antar komputer (port 47821), tanpa server internet.
//! Keamanan: file masuk selalu harus diterima dulu; folder bersama hanya bisa dibuka
//! setelah pemiliknya mengizinkan; path dibatasi di dalam folder yang dibagikan.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::store::{self, Store};

const UDP_PORT: u16 = 47820;
const TCP_PORT: u16 = 47821;
const MAGIC: &str = "SLIDEBAR-LAN-1";
const PEER_TTL: Duration = Duration::from_secs(14);

#[derive(Clone, Serialize)]
pub struct Peer {
    id: String,
    name: String,
    ip: String,
    port: u16,
    #[serde(skip)]
    last: Option<Instant>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Share {
    name: String,
    path: String,
}

#[derive(Default)]
pub struct Lan {
    enabled: AtomicBool,
    id: Mutex<String>,
    name: Mutex<String>,
    port: AtomicU16,
    peers: Mutex<HashMap<String, Peer>>,
    shares: Mutex<Vec<Share>>,
    always: Mutex<HashSet<String>>,
    session: Mutex<HashSet<String>>,
    denied: Mutex<HashMap<String, Instant>>,
    waits: Mutex<HashMap<String, mpsc::Sender<String>>>,
}

fn rand_id(n: usize) -> String {
    let mut buf = vec![0u8; n];
    let _ = getrandom::getrandom(&mut buf);
    buf.iter().map(|b| format!("{:02x}", b)).collect()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn default_name() -> String {
    let pc = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "Komputer".into());
    let user = std::env::var("USERNAME").unwrap_or_default();
    let pretty = |s: &str| {
        let s = s.to_lowercase();
        let mut c = s.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    };
    if user.is_empty() {
        pretty(&pc)
    } else {
        format!("{} ({})", pretty(&user), pretty(&pc))
    }
}

/// IP lokal utama (tanpa mengirim paket ke internet).
fn local_ip() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(v) if !v.is_loopback() => Some(v),
        _ => None,
    }
}

fn downloads(app: &AppHandle) -> PathBuf {
    let base = app.path().download_dir().unwrap_or_else(|_| std::env::temp_dir());
    let d = base.join("Slide Bar");
    let _ = fs::create_dir_all(&d);
    d
}

/// Nama file aman dari pengirim: tanpa folder, tanpa karakter terlarang Windows.
fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut s: String = base.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    s = s.trim().trim_matches('.').to_string();
    if s.chars().count() > 150 {
        s = s.chars().take(150).collect();
    }
    let upper = s.split('.').next().unwrap_or("").to_uppercase();
    if s.is_empty() || matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "LPT1" | "LPT2") {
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
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| name.to_string());
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|i| dir.join(format!("{stem} ({i}){ext}"))).find(|p| !p.exists()).unwrap()
}

/// Gabungkan path relatif dari perangkat lain dengan folder bersama, dan pastikan
/// hasilnya tetap di dalam folder itu (tidak bisa keluar dengan "..").
fn resolve_in(root: &Path, rel: &str) -> Option<PathBuf> {
    let rel = Path::new(rel.trim_start_matches(['/', '\\']));
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    let root_c = fs::canonicalize(root).ok()?;
    let full = fs::canonicalize(root_c.join(rel)).ok()?;
    full.starts_with(&root_c).then_some(full)
}

/* ---------- Bingkai pesan: 4 byte panjang + JSON ---------- */

fn write_frame(s: &mut TcpStream, v: &Value) -> std::io::Result<()> {
    let b = serde_json::to_vec(v)?;
    s.write_all(&(b.len() as u32).to_be_bytes())?;
    s.write_all(&b)?;
    s.flush()
}

fn read_frame(s: &mut TcpStream) -> std::io::Result<Value> {
    let mut l = [0u8; 4];
    s.read_exact(&mut l)?;
    let n = u32::from_be_bytes(l) as usize;
    if n > 4 << 20 {
        return Err(std::io::Error::other("pesan terlalu besar"));
    }
    let mut b = vec![0u8; n];
    s.read_exact(&mut b)?;
    serde_json::from_slice(&b).map_err(std::io::Error::other)
}

fn lan(app: &AppHandle) -> tauri::State<'_, Arc<Lan>> {
    app.state::<Arc<Lan>>()
}

fn me(app: &AppHandle) -> Value {
    let l = lan(app);
    let v = json!({ "id": *l.id.lock().unwrap(), "name": *l.name.lock().unwrap(), "port": l.port.load(Ordering::Relaxed) });
    v
}

fn emit_peers(app: &AppHandle) {
    let list: Vec<Peer> = lan(app).peers.lock().unwrap().values().cloned().collect();
    let _ = app.emit("lan-peers", list);
}

fn upsert_peer(app: &AppHandle, id: &str, name: &str, ip: IpAddr, port: u16) -> bool {
    if id.is_empty() || *lan(app).id.lock().unwrap() == id {
        return false;
    }
    let st = lan(app);
    let mut peers = st.peers.lock().unwrap();
    let changed = match peers.get(id) {
        Some(p) => p.name != name || p.ip != ip.to_string() || p.port != port,
        None => true,
    };
    peers.insert(id.to_string(), Peer { id: id.into(), name: name.into(), ip: ip.to_string(), port, last: Some(Instant::now()) });
    drop(peers);
    drop(st);
    if changed {
        emit_peers(app);
    }
    changed
}

/* ---------- Penemuan lewat siaran UDP ---------- */

fn announce(app: &AppHandle, sock: &UdpSocket, kind: &str, to: Option<SocketAddr>) {
    let msg = json!({ "m": MAGIC, "k": kind, "id": *lan(app).id.lock().unwrap(), "name": *lan(app).name.lock().unwrap(), "port": lan(app).port.load(Ordering::Relaxed) });
    let bytes = msg.to_string().into_bytes();
    if let Some(t) = to {
        let _ = sock.send_to(&bytes, t);
        return;
    }
    let _ = sock.send_to(&bytes, (Ipv4Addr::BROADCAST, UDP_PORT));
    if let Some(ip) = local_ip() {
        let o = ip.octets();
        let _ = sock.send_to(&bytes, (Ipv4Addr::new(o[0], o[1], o[2], 255), UDP_PORT));
    }
}

fn start_discovery(app: AppHandle) {
    let Ok(sock) = UdpSocket::bind(("0.0.0.0", UDP_PORT)) else { return };
    let _ = sock.set_broadcast(true);
    let _ = sock.set_read_timeout(Some(Duration::from_millis(1500)));
    let Ok(send) = sock.try_clone() else { return };

    // penerima
    let a = app.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 2048];
        loop {
            let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
            if !lan(&a).enabled.load(Ordering::Relaxed) {
                continue;
            }
            let Ok(v) = serde_json::from_slice::<Value>(&buf[..n]) else { continue };
            if v["m"] != MAGIC {
                continue;
            }
            let id = v["id"].as_str().unwrap_or("");
            if v["k"] == "bye" {
                if lan(&a).peers.lock().unwrap().remove(id).is_some() {
                    emit_peers(&a);
                }
                continue;
            }
            let port = v["port"].as_u64().unwrap_or(TCP_PORT as u64) as u16;
            let is_new = upsert_peer(&a, id, v["name"].as_str().unwrap_or("Komputer"), from.ip(), port);
            // perangkat baru menyapa: balas langsung supaya saling terlihat seketika
            if is_new && v["k"] == "hi" {
                if let Ok(s) = UdpSocket::bind("0.0.0.0:0") {
                    announce(&a, &s, "here", Some(SocketAddr::new(from.ip(), UDP_PORT)));
                }
            }
        }
    });

    // penyiar + pembersih perangkat yang sudah pergi
    std::thread::spawn(move || {
        let _ = send.set_broadcast(true);
        let mut was_on = false;
        loop {
            let on = app.state::<Arc<Lan>>().enabled.load(Ordering::Relaxed);
            if on {
                announce(&app, &send, "hi", None);
            } else if was_on {
                announce(&app, &send, "bye", None);
                app.state::<Arc<Lan>>().peers.lock().unwrap().clear();
                emit_peers(&app);
            }
            was_on = on;
            let removed = {
                let st = app.state::<Arc<Lan>>();
                let mut peers = st.peers.lock().unwrap();
                let before = peers.len();
                peers.retain(|_, p| p.last.map(|t| t.elapsed() < PEER_TTL).unwrap_or(false));
                before != peers.len()
            };
            if removed {
                emit_peers(&app);
            }
            std::thread::sleep(Duration::from_secs(if on { 4 } else { 2 }));
        }
    });
}

/* ---------- Server: menerima obrolan, file, dan permintaan folder ---------- */

/// Tanya pengguna (lewat bar) dan tunggu jawabannya.
fn ask(app: &AppHandle, event: &str, mut payload: Value, timeout: Duration) -> String {
    let wid = rand_id(6);
    let (tx, rx) = mpsc::channel();
    lan(app).waits.lock().unwrap().insert(wid.clone(), tx);
    payload["wid"] = json!(wid);
    let _ = app.emit(event, payload);
    let ans = rx.recv_timeout(timeout).unwrap_or_else(|_| "no".into());
    lan(app).waits.lock().unwrap().remove(&wid);
    let _ = app.emit("lan-asked", json!({ "wid": wid }));
    ans
}

/// Boleh membuka folder bersama? Perangkat baru selalu ditanyakan dulu.
fn access_ok(app: &AppHandle, from: &Value) -> bool {
    let id = from["id"].as_str().unwrap_or("").to_string();
    let l = lan(app);
    if l.always.lock().unwrap().contains(&id) || l.session.lock().unwrap().contains(&id) {
        return true;
    }
    if l.denied.lock().unwrap().get(&id).map(|t| t.elapsed() < Duration::from_secs(30)).unwrap_or(false) {
        return false;
    }
    match ask(app, "lan-access", json!({ "from": from }), Duration::from_secs(60)).as_str() {
        "always" => {
            l.always.lock().unwrap().insert(id.clone());
            let store = app.state::<Arc<Store>>();
            let v = store.update("lan", |v| {
                if !v.is_object() {
                    *v = json!({});
                }
                let arr = v["always"].as_array().cloned().unwrap_or_default();
                if !arr.iter().any(|x| x == &json!(id)) {
                    let mut arr = arr;
                    arr.push(json!({ "id": id, "name": from["name"] }));
                    v["always"] = json!(arr);
                }
            });
            store::emit_changed(app, "lan", v, "rust");
            true
        }
        "once" => {
            l.session.lock().unwrap().insert(id);
            true
        }
        _ => {
            l.denied.lock().unwrap().insert(id, Instant::now());
            false
        }
    }
}

fn find_share(app: &AppHandle, name: &str) -> Option<PathBuf> {
    lan(app).shares.lock().unwrap().iter().find(|s| s.name == name).map(|s| PathBuf::from(&s.path))
}

fn handle(app: AppHandle, mut s: TcpStream) -> std::io::Result<()> {
    if !lan(&app).enabled.load(Ordering::Relaxed) {
        return Ok(());
    }
    s.set_read_timeout(Some(Duration::from_secs(30)))?;
    let req = read_frame(&mut s)?;
    let from = req["from"].clone();
    let peer_ip = s.peer_addr()?.ip();
    upsert_peer(&app, from["id"].as_str().unwrap_or(""), from["name"].as_str().unwrap_or("Komputer"), peer_ip, from["port"].as_u64().unwrap_or(TCP_PORT as u64) as u16);
    let from_pub = json!({ "id": from["id"], "name": from["name"] });

    match req["t"].as_str().unwrap_or("") {
        "ping" => write_frame(&mut s, &json!({ "ok": true, "me": me(&app) })),
        "chat" => {
            let text: String = req["text"].as_str().unwrap_or("").chars().take(4000).collect();
            let _ = app.emit("lan-chat", json!({ "from": from_pub, "text": text, "at": now_ms() }));
            write_frame(&mut s, &json!({ "ok": true }))
        }
        "offer" => {
            let files: Vec<(String, u64)> = req["files"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|f| (safe_name(f["name"].as_str().unwrap_or("file")), f["size"].as_u64().unwrap_or(0)))
                .take(500)
                .collect();
            let total: u64 = files.iter().map(|f| f.1).sum();
            let tid = req["tid"].as_str().unwrap_or("").to_string();
            let shown: Vec<Value> = files.iter().map(|(n, z)| json!({ "name": n, "size": z })).collect();
            let ans = ask(&app, "lan-offer", json!({ "from": from_pub, "files": shown, "total": total, "tid": tid }), Duration::from_secs(120));
            if ans != "yes" {
                return write_frame(&mut s, &json!({ "ok": false }));
            }
            write_frame(&mut s, &json!({ "ok": true }))?;
            s.set_read_timeout(Some(Duration::from_secs(60)))?;
            let dir = downloads(&app);
            let mut saved: Vec<String> = Vec::new();
            let mut done: u64 = 0;
            let mut last_emit = Instant::now();
            let mut buf = vec![0u8; 256 * 1024];
            for (name, size) in &files {
                let path = unique(&dir, name);
                let mut f = fs::File::create(&path)?;
                let mut left = *size;
                while left > 0 {
                    let want = (left as usize).min(buf.len());
                    let n = match s.read(&mut buf[..want]) {
                        Ok(0) | Err(_) => {
                            drop(f);
                            let _ = fs::remove_file(&path);
                            let _ = app.emit("lan-done", json!({ "tid": tid, "ok": false, "dir": "in", "from": from_pub }));
                            return Ok(());
                        }
                        Ok(n) => n,
                    };
                    f.write_all(&buf[..n])?;
                    left -= n as u64;
                    done += n as u64;
                    if last_emit.elapsed() > Duration::from_millis(150) {
                        last_emit = Instant::now();
                        let _ = app.emit("lan-progress", json!({ "tid": tid, "done": done, "total": total, "dir": "in" }));
                    }
                }
                saved.push(path.to_string_lossy().to_string());
            }
            let _ = write_frame(&mut s, &json!({ "ok": true }));
            let _ = app.emit("lan-received", json!({ "tid": tid, "from": from_pub, "files": saved, "folder": dir.to_string_lossy(), "total": total }));
            Ok(())
        }
        "list" => {
            let shares = lan(&app).shares.lock().unwrap().clone();
            if shares.is_empty() {
                return write_frame(&mut s, &json!({ "ok": true, "shares": [] }));
            }
            if !access_ok(&app, &from_pub) {
                return write_frame(&mut s, &json!({ "ok": false, "error": "Pemilik komputer tidak mengizinkan" }));
            }
            let share = req["share"].as_str().unwrap_or("");
            if share.is_empty() {
                let names: Vec<&str> = shares.iter().map(|x| x.name.as_str()).collect();
                return write_frame(&mut s, &json!({ "ok": true, "shares": names }));
            }
            let Some(root) = find_share(&app, share) else { return write_frame(&mut s, &json!({ "ok": false, "error": "Folder tidak lagi dibagikan" })) };
            let Some(dir) = resolve_in(&root, req["path"].as_str().unwrap_or("")) else {
                return write_frame(&mut s, &json!({ "ok": false, "error": "Folder tidak ditemukan" }));
            };
            let mut entries: Vec<Value> = fs::read_dir(&dir)
                .map(|rd| {
                    rd.filter_map(|e| e.ok())
                        .filter_map(|e| {
                            let name = e.file_name().to_string_lossy().to_string();
                            if name.starts_with('.') || name.starts_with("~$") || name.eq_ignore_ascii_case("desktop.ini") || name.eq_ignore_ascii_case("thumbs.db") {
                                return None;
                            }
                            let md = e.metadata().ok()?;
                            let modified = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0);
                            Some(json!({ "name": name, "dir": md.is_dir(), "size": if md.is_dir() { 0 } else { md.len() }, "modified": modified }))
                        })
                        .take(2000)
                        .collect()
                })
                .unwrap_or_default();
            entries.sort_by(|a, b| (b["dir"].as_bool() == Some(true)).cmp(&(a["dir"].as_bool() == Some(true))).then(a["name"].as_str().unwrap_or("").to_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_lowercase())));
            write_frame(&mut s, &json!({ "ok": true, "entries": entries }))
        }
        "get" => {
            if !access_ok(&app, &from_pub) {
                return write_frame(&mut s, &json!({ "ok": false, "error": "Pemilik komputer tidak mengizinkan" }));
            }
            let root = find_share(&app, req["share"].as_str().unwrap_or(""));
            let file = root.and_then(|r| resolve_in(&r, req["path"].as_str().unwrap_or(""))).filter(|p| p.is_file());
            let Some(file) = file else { return write_frame(&mut s, &json!({ "ok": false, "error": "File tidak ditemukan" })) };
            let size = fs::metadata(&file)?.len();
            write_frame(&mut s, &json!({ "ok": true, "size": size, "name": file.file_name().map(|n| n.to_string_lossy().to_string()) }))?;
            let mut f = fs::File::open(&file)?;
            std::io::copy(&mut f, &mut s)?;
            s.flush()
        }
        _ => write_frame(&mut s, &json!({ "ok": false, "error": "Permintaan tidak dikenal" })),
    }
}

fn start_server(app: AppHandle) {
    let listener = (TCP_PORT..TCP_PORT + 10).find_map(|p| TcpListener::bind(("0.0.0.0", p)).ok());
    let Some(listener) = listener else { return };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(TCP_PORT);
    lan(&app).port.store(port, Ordering::Relaxed);
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let a = app.clone();
            std::thread::spawn(move || {
                let _ = handle(a, conn);
            });
        }
    });
}

/// Mulai saat aplikasi menyala. Server & siaran hanya aktif bila fitur dinyalakan.
pub fn start(app: AppHandle) {
    let cfg = app.state::<Arc<Store>>().get("lan");
    let l = lan(&app);
    let id = cfg["id"].as_str().filter(|s| s.len() >= 8).map(String::from).unwrap_or_else(|| rand_id(8));
    *l.id.lock().unwrap() = id.clone();
    if cfg["id"].as_str() != Some(&id) || cfg["name"].as_str().map(|s| s.trim().is_empty()).unwrap_or(true) {
        let store = app.state::<Arc<Store>>();
        let name = cfg["name"].as_str().filter(|s| !s.trim().is_empty()).map(String::from).unwrap_or_else(default_name);
        let v = store.update("lan", |v| {
            if !v.is_object() {
                *v = json!({});
            }
            v["id"] = json!(id);
            v["name"] = json!(name);
        });
        store::emit_changed(&app, "lan", v, "rust");
    }
    apply_cfg(&app, &app.state::<Arc<Store>>().get("lan"));
    // Jaringan baru dibuka saat fitur dinyalakan, supaya Windows Firewall tidak bertanya
    // kepada pengguna yang tidak memakai fitur ini.
    std::thread::spawn(move || {
        while !app.state::<Arc<Lan>>().enabled.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(800));
        }
        start_server(app.clone());
        start_discovery(app);
    });
}

fn apply_cfg(app: &AppHandle, cfg: &Value) {
    let l = lan(app);
    *l.name.lock().unwrap() = cfg["name"].as_str().filter(|s| !s.trim().is_empty()).map(|s| s.chars().take(40).collect()).unwrap_or_else(default_name);
    *l.shares.lock().unwrap() = serde_json::from_value(cfg["shares"].clone()).unwrap_or_default();
    *l.always.lock().unwrap() = cfg["always"].as_array().map(|a| a.iter().filter_map(|x| x["id"].as_str().map(String::from)).collect()).unwrap_or_default();
    l.enabled.store(cfg["enabled"].as_bool().unwrap_or(false), Ordering::Relaxed);
}

/* ---------- Perintah dari tampilan ---------- */

/// Pengaturan berubah (nama, folder bersama, aktif/nonaktif).
#[tauri::command]
pub fn lan_config(app: AppHandle) {
    let cfg = app.state::<Arc<Store>>().get("lan");
    apply_cfg(&app, &cfg);
}

#[tauri::command]
pub fn lan_info(app: AppHandle) -> Value {
    let l = lan(&app);
    json!({
        "id": *l.id.lock().unwrap(),
        "name": *l.name.lock().unwrap(),
        "enabled": l.enabled.load(Ordering::Relaxed),
        "ip": local_ip().map(|i| i.to_string()),
        "port": l.port.load(Ordering::Relaxed),
        "downloads": downloads(&app).to_string_lossy(),
    })
}

#[tauri::command]
pub fn lan_peers(app: AppHandle) -> Vec<Peer> {
    lan(&app).peers.lock().unwrap().values().cloned().collect()
}

/// Jawaban pengguna untuk tawaran file ("yes"/"no") atau izin folder ("once"/"always"/"no").
#[tauri::command]
pub fn lan_answer(app: AppHandle, wid: String, answer: String) {
    if let Some(tx) = lan(&app).waits.lock().unwrap().remove(&wid) {
        let _ = tx.send(answer);
    }
}

/// Lupakan izin "selalu" untuk sebuah perangkat.
#[tauri::command]
pub fn lan_forget(app: AppHandle, id: String) {
    lan(&app).always.lock().unwrap().remove(&id);
    lan(&app).session.lock().unwrap().remove(&id);
}

fn connect(app: &AppHandle, peer: &str) -> Result<TcpStream, String> {
    let p = lan(app).peers.lock().unwrap().get(peer).cloned().ok_or("Perangkat sedang tidak terhubung")?;
    let ip: IpAddr = p.ip.parse().map_err(|_| "Alamat tidak valid")?;
    let s = TcpStream::connect_timeout(&SocketAddr::new(ip, p.port), Duration::from_secs(4)).map_err(|_| format!("Tidak bisa terhubung ke {}. Pastikan Slide Bar terbuka dan diizinkan Windows Firewall.", p.name))?;
    let _ = s.set_nodelay(true);
    Ok(s)
}

fn request(app: &AppHandle, peer: &str, mut req: Value, wait: Duration) -> Result<(TcpStream, Value), String> {
    let mut s = connect(app, peer)?;
    req["from"] = me(app);
    write_frame(&mut s, &req).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(wait)).map_err(|e| e.to_string())?;
    let resp = read_frame(&mut s).map_err(|_| "Tidak ada jawaban dari perangkat itu".to_string())?;
    Ok((s, resp))
}

#[tauri::command]
pub async fn lan_chat(app: AppHandle, peer: String, text: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_, r) = request(&app, &peer, json!({ "t": "chat", "text": text }), Duration::from_secs(8))?;
        if r["ok"] == true {
            Ok(())
        } else {
            Err("Pesan tidak terkirim".into())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Kirim file ke perangkat lain. Penerima harus menerimanya dulu. Progres lewat
/// event "lan-progress", hasil akhir lewat "lan-done".
#[tauri::command]
pub fn lan_send(app: AppHandle, peer: String, paths: Vec<String>, tid: String) -> Result<(), String> {
    let files: Vec<(PathBuf, u64)> = paths.iter().map(PathBuf::from).filter(|p| p.is_file()).filter_map(|p| fs::metadata(&p).ok().map(|m| (p, m.len()))).collect();
    if files.is_empty() {
        return Err("Pilih file (folder belum bisa dikirim langsung — kompres jadi .zip dulu)".into());
    }
    std::thread::spawn(move || {
        let total: u64 = files.iter().map(|f| f.1).sum();
        let list: Vec<Value> = files.iter().map(|(p, z)| json!({ "name": p.file_name().map(|n| n.to_string_lossy().to_string()), "size": z })).collect();
        let fail = |msg: &str| {
            let _ = app.emit("lan-done", json!({ "tid": tid, "ok": false, "dir": "out", "peer": peer, "error": msg }));
        };
        let (mut s, r) = match request(&app, &peer, json!({ "t": "offer", "files": list, "tid": tid }), Duration::from_secs(130)) {
            Ok(x) => x,
            Err(e) => return fail(&e),
        };
        if r["ok"] != true {
            let _ = app.emit("lan-done", json!({ "tid": tid, "ok": false, "declined": true, "dir": "out", "peer": peer }));
            return;
        }
        let _ = app.emit("lan-progress", json!({ "tid": tid, "done": 0, "total": total, "dir": "out" }));
        let mut done = 0u64;
        let mut last = Instant::now();
        let mut buf = vec![0u8; 256 * 1024];
        for (p, size) in &files {
            let Ok(mut f) = fs::File::open(p) else { return fail("File tidak bisa dibaca") };
            let mut left = *size;
            while left > 0 {
                let want = (left as usize).min(buf.len());
                let n = match f.read(&mut buf[..want]) {
                    Ok(0) | Err(_) => return fail("File berubah saat dikirim"),
                    Ok(n) => n,
                };
                if s.write_all(&buf[..n]).is_err() {
                    return fail("Koneksi terputus");
                }
                left -= n as u64;
                done += n as u64;
                if last.elapsed() > Duration::from_millis(150) {
                    last = Instant::now();
                    let _ = app.emit("lan-progress", json!({ "tid": tid, "done": done, "total": total, "dir": "out" }));
                }
            }
        }
        let _ = s.flush();
        let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
        match read_frame(&mut s) {
            Ok(v) if v["ok"] == true => {
                let _ = app.emit("lan-done", json!({ "tid": tid, "ok": true, "dir": "out", "peer": peer }));
            }
            _ => fail("Penerima tidak mengonfirmasi"),
        }
    });
    Ok(())
}

/// Lihat folder yang dibagikan perangkat lain. `share` kosong = daftar folder bersamanya.
#[tauri::command]
pub async fn lan_list(app: AppHandle, peer: String, share: String, path: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_, r) = request(&app, &peer, json!({ "t": "list", "share": share, "path": path }), Duration::from_secs(70))?;
        if r["ok"] == true {
            Ok(r)
        } else {
            Err(r["error"].as_str().unwrap_or("Tidak bisa membuka folder").to_string())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Unduh satu file dari folder bersama perangkat lain ke Downloads\Slide Bar.
#[tauri::command]
pub fn lan_download(app: AppHandle, peer: String, share: String, path: String, tid: String) {
    std::thread::spawn(move || {
        let fail = |msg: String| {
            let _ = app.emit("lan-done", json!({ "tid": tid, "ok": false, "dir": "get", "error": msg }));
        };
        let (mut s, r) = match request(&app, &peer, json!({ "t": "get", "share": share, "path": path }), Duration::from_secs(70)) {
            Ok(x) => x,
            Err(e) => return fail(e),
        };
        if r["ok"] != true {
            return fail(r["error"].as_str().unwrap_or("Gagal mengunduh").to_string());
        }
        let size = r["size"].as_u64().unwrap_or(0);
        let name = safe_name(r["name"].as_str().unwrap_or("file"));
        let dest = unique(&downloads(&app), &name);
        let Ok(mut f) = fs::File::create(&dest) else { return fail("Tidak bisa menyimpan file".into()) };
        let _ = s.set_read_timeout(Some(Duration::from_secs(60)));
        let mut left = size;
        let mut buf = vec![0u8; 256 * 1024];
        let mut last = Instant::now();
        while left > 0 {
            let want = (left as usize).min(buf.len());
            match s.read(&mut buf[..want]) {
                Ok(0) | Err(_) => {
                    drop(f);
                    let _ = fs::remove_file(&dest);
                    return fail("Koneksi terputus".into());
                }
                Ok(n) => {
                    if f.write_all(&buf[..n]).is_err() {
                        return fail("Disk penuh?".into());
                    }
                    left -= n as u64;
                    if last.elapsed() > Duration::from_millis(150) {
                        last = Instant::now();
                        let _ = app.emit("lan-progress", json!({ "tid": tid, "done": size - left, "total": size, "dir": "get" }));
                    }
                }
            }
        }
        let _ = app.emit("lan-done", json!({ "tid": tid, "ok": true, "dir": "get", "path": dest.to_string_lossy() }));
    });
}
