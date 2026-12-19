//! Sambung HP: server web kecil di jaringan Wi-Fi yang sama. HP membuka tautan dari kode QR
//! (berisi kode rahasia), lalu bisa mengirim foto/file ke laptop, berbagi teks (clipboard),
//! dan mengunduh file yang disiapkan di laptop. Hanya aktif bila dinyalakan pengguna.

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
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn rand_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    let _ = getrandom::getrandom(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn pct_dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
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

fn cfg(app: &AppHandle) -> Value {
    app.try_state::<Arc<Store>>().map(|s| s.get("phone")).unwrap_or(Value::Null)
}

fn token(app: &AppHandle) -> String {
    let st = app.state::<Arc<Store>>();
    st.secret("phone_token").unwrap_or_else(|| {
        let t = rand_hex(12);
        st.set_secret("phone_token", Some(&t));
        t
    })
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
    q: HashMap<String, String>,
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
                let (path, q) = target.split_once('?').unwrap_or((target, ""));
                let q = q.split('&').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), pct_dec(v))).collect();
                let h = r.headers.iter().map(|x| (x.name.to_lowercase(), String::from_utf8_lossy(x.value).into_owned())).collect();
                return Some(Req { method: r.method.unwrap_or("GET").into(), path: path.to_string(), q, h, rest: buf[len..].to_vec() });
            }
            Ok(httparse::Status::Partial) if buf.len() < 65536 => continue,
            _ => return None,
        }
    }
}

use std::sync::atomic::AtomicUsize;
static UPLOADS: AtomicUsize = AtomicUsize::new(0);
static CONNS: AtomicUsize = AtomicUsize::new(0);
const MAX_UPLOADS: usize = 3;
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
    let _ = s.set_read_timeout(Some(Duration::from_secs(120)));
    let Some(req) = read_req(&mut s) else { return };
    let tok = token(app);
    let given = req.q.get("t").cloned().unwrap_or_default();
    // perbandingan waktu-konstan sederhana
    let ok = given.len() == tok.len() && given.bytes().zip(tok.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0;
    if guess_blocked(ip, !ok) {
        return json_reply(&mut s, 429, json!({ "ok": false, "error": "Terlalu banyak percobaan, coba lagi sebentar" }));
    }
    if req.path == "/" && req.method == "GET" {
        if !ok {
            return send(&mut s, 403, "text/html; charset=utf-8", "<meta name=viewport content='width=device-width'><body style='font-family:sans-serif;padding:24px'><h3>DeckCraft</h3><p>Kode tidak valid. Pindai ulang kode QR di laptop.</p>".as_bytes());
        }
        return send(&mut s, 200, "text/html; charset=utf-8", PAGE.as_bytes());
    }
    if !ok || !cfg(app)["enabled"].as_bool().unwrap_or(false) {
        return json_reply(&mut s, 403, json!({ "ok": false, "error": "Kode tidak valid" }));
    }
    let name = device_name(req.h.get("user-agent").map(String::as_str).unwrap_or(""));
    ph.devices.lock().unwrap_or_else(|e| e.into_inner()).insert(ip.to_string(), (name.clone(), Instant::now()));
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/state") => {
            let out: Vec<Value> = ph.outbox.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|o| json!({ "id": o.id, "name": o.name, "size": o.size })).collect();
            let c = ph.clip.lock().unwrap_or_else(|e| e.into_inner()).clone();
            json_reply(&mut s, 200, json!({ "ok": true, "outbox": out, "clip": { "seq": c.0, "text": c.1, "at": c.2 } }));
        }
        ("POST", "/api/upload") => {
            let len: u64 = req.h.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
            if len > 2 * 1024 * 1024 * 1024 {
                return json_reply(&mut s, 413, json!({ "ok": false, "error": "Terlalu besar" }));
            }
            let fname = sanitize(req.q.get("name").map(String::as_str).unwrap_or("berkas"));
            let (stem, ext) = match fname.rsplit_once('.') {
                Some((a, b)) if !a.is_empty() && b.len() <= 8 => (a.to_string(), b.to_string()),
                _ => (fname.clone(), "bin".to_string()),
            };
            let out = unique_path(&folder(app), &stem, &ext);
            let Ok(mut f) = fs::File::create(&out) else { return json_reply(&mut s, 500, json!({ "ok": false })) };
            let Some(_slot) = Slot::take(&UPLOADS, MAX_UPLOADS) else {
                drop(f);
                let _ = fs::remove_file(&out);
                return json_reply(&mut s, 429, json!({ "ok": false, "error": "Terlalu banyak unggahan bersamaan, coba lagi sebentar" }));
            };
            // tulis paling banyak sepanjang Content-Length (sisa header bisa lebih panjang)
            let first = (req.rest.len() as u64).min(len) as usize;
            let mut got = first as u64;
            let mut werr = f.write_all(&req.rest[..first]).is_err();
            let mut buf = vec![0u8; 64 * 1024];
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
            }
            drop(f);
            if werr || got < len {
                let _ = fs::remove_file(&out);
                return json_reply(&mut s, 500, json!({ "ok": false, "error": "Unggahan terputus" }));
            }
            let batch = req.q.get("batch").cloned().unwrap_or_else(|| rand_hex(4));
            let file_name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            ph.batches.lock().unwrap_or_else(|e| e.into_inner()).entry(batch.clone()).or_default().push(file_name);
            if req.q.get("last").map(String::as_str) == Some("1") {
                let names = ph.batches.lock().unwrap_or_else(|e| e.into_inner()).remove(&batch).unwrap_or_default();
                let shown: Vec<&String> = names.iter().take(3).collect();
                let _ = app.emit("phone-batch", json!({ "device": name, "count": names.len(), "names": shown, "folder": folder(app).to_string_lossy() }));
            }
            json_reply(&mut s, 200, json!({ "ok": true }));
        }
        ("POST", "/api/text") => {
            let Some(body) = read_body(&mut s, &req, 1_000_000) else { return json_reply(&mut s, 400, json!({ "ok": false })) };
            let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let text: String = v["text"].as_str().unwrap_or("").chars().take(100_000).collect();
            if text.is_empty() {
                return json_reply(&mut s, 400, json!({ "ok": false }));
            }
            if cfg(app)["autoclip"].as_bool() != Some(false) {
                let _ = arboard::Clipboard::new().and_then(|mut c| c.set_text(text.clone()));
            }
            let _ = app.emit("phone-clip", json!({ "text": text, "device": name, "at": now_ms() }));
            json_reply(&mut s, 200, json!({ "ok": true }));
        }
        ("GET", p) if p.starts_with("/api/file/") => {
            let id = p.trim_start_matches("/api/file/");
            let o = ph.outbox.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|o| o.id == id).cloned();
            let Some(o) = o else { return json_reply(&mut s, 404, json!({ "ok": false })) };
            let Ok(mut f) = fs::File::open(&o.path) else { return json_reply(&mut s, 404, json!({ "ok": false })) };
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            let ascii: String = o.name.chars().map(|c| if c.is_ascii_graphic() && c != '"' { c } else { '_' }).collect();
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {len}\r\nContent-Disposition: attachment; filename=\"{ascii}\"\r\nConnection: close\r\n\r\n");
            let _ = std::io::copy(&mut f, &mut s);
        }
        _ => json_reply(&mut s, 404, json!({ "ok": false })),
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
    let _ = l.set_nonblocking(true);
    while ph.running.load(Ordering::SeqCst) {
        match l.accept() {
            Ok((s, addr)) => {
                let _ = s.set_nonblocking(false);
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

pub fn start(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(1000));
        let ph = app.state::<Arc<Phone>>().inner().clone();
        let want = cfg(&app)["enabled"].as_bool().unwrap_or(false);
        let on = ph.running.load(Ordering::SeqCst);
        if want && !on {
            ph.running.store(true, Ordering::SeqCst);
            let (a, p) = (app.clone(), ph.clone());
            std::thread::spawn(move || serve(a, p));
        } else if !want && on {
            ph.running.store(false, Ordering::SeqCst);
        }
    });
}

fn info(app: &AppHandle, ph: &Phone) -> Value {
    let on = cfg(app)["enabled"].as_bool().unwrap_or(false);
    let listening = ph.running.load(Ordering::SeqCst) && *ph.port.lock().unwrap_or_else(|e| e.into_inner()) != 0;
    let port = *ph.port.lock().unwrap_or_else(|e| e.into_inner());
    let ip = local_ip().map(|i| i.to_string());
    let url = match (&ip, on && listening) {
        (Some(ip), true) => Some(format!("http://{ip}:{port}/?t={}", token(app))),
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
    } else if !want {
        ph.running.store(false, Ordering::SeqCst);
    }
    info(&app, &ph)
}

#[tauri::command]
pub fn phone_reset(app: AppHandle, ph: State<Arc<Phone>>) -> Value {
    app.state::<Arc<Store>>().set_secret("phone_token", Some(&rand_hex(12)));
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
const PAGE: &str = r##"<!doctype html><html lang="id"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover"><title>DeckCraft</title>
<style>
:root{color-scheme:light dark;--bg:#f2f2f7;--card:#fff;--tx:#1c1c1e;--mu:#8e8e93;--ac:#0a84ff;--ln:#e5e5ea}
@media(prefers-color-scheme:dark){:root{--bg:#000;--card:#1c1c1e;--tx:#f2f2f7;--ln:#2c2c2e}}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--tx);font:16px/1.4 -apple-system,Segoe UI,Roboto,sans-serif;padding:max(16px,env(safe-area-inset-top)) 16px 40px}
h1{font-size:22px;margin:6px 0 2px}p.s{color:var(--mu);margin:0 0 16px;font-size:14px}
.c{background:var(--card);border-radius:16px;padding:16px;margin-bottom:14px}.c h2{font-size:15px;margin:0 0 10px}
button,label.b{display:block;width:100%;border:0;border-radius:12px;background:var(--ac);color:#fff;font:600 16px inherit;padding:13px;text-align:center;margin-top:8px}
button.g{background:transparent;color:var(--ac);border:1px solid var(--ln)}textarea{width:100%;min-height:90px;border-radius:12px;border:1px solid var(--ln);background:transparent;color:var(--tx);padding:10px;font:16px inherit}
input[type=file]{display:none}.f{display:flex;justify-content:space-between;gap:10px;padding:10px 0;border-top:1px solid var(--ln);font-size:14px;word-break:break-all}.f a{color:var(--ac);text-decoration:none;font-weight:600;white-space:nowrap}
#st{font-size:13px;color:var(--mu);margin-top:8px;min-height:18px}
</style></head><body>
<h1>DeckCraft</h1><p class="s" id="dev">Tersambung ke laptop</p>
<div class="c"><h2>Kirim foto &amp; file ke laptop</h2>
<label class="b" for="pf">Pilih foto / file</label><input id="pf" type="file" multiple>
<label class="b" for="cf" style="background:#34c759">Foto dokumen (kamera)</label><input id="cf" type="file" accept="image/*" capture="environment" multiple>
<div id="st"></div></div>
<div class="c"><h2>Teks bersama</h2><textarea id="tx" placeholder="Ketik atau tempel teks di sini"></textarea>
<button id="sd">Kirim ke laptop</button><button class="g" id="gt">Ambil teks dari laptop</button><div id="cl" style="margin-top:8px;white-space:pre-wrap;font-size:14px"></div></div>
<div class="c"><h2>File dari laptop</h2><div id="ob" style="font-size:14px;color:var(--mu)">Belum ada file.</div></div>
<script>
const T=new URLSearchParams(location.search).get('t')||'';const $=s=>document.getElementById(s);const q=(p,x)=>p+(p.includes('?')?'&':'?')+'t='+encodeURIComponent(T)+(x||'');
async function up(files){if(!files.length)return;const b=Math.random().toString(36).slice(2);let ok=0;for(let i=0;i<files.length;i++){const f=files[i];$('st').textContent='Mengirim '+(i+1)+'/'+files.length+': '+f.name;try{const r=await fetch(q('/api/upload','&name='+encodeURIComponent(f.name)+'&batch='+b+'&last='+(i==files.length-1?1:0)),{method:'POST',body:f});if((await r.json()).ok)ok++}catch(e){}}
$('st').textContent=ok+' dari '+files.length+' file terkirim'+(ok==files.length?' ✓':'')}
$('pf').onchange=e=>up([...e.target.files]);$('cf').onchange=e=>up([...e.target.files]);
$('sd').onclick=async()=>{const t=$('tx').value.trim();if(!t)return;const r=await fetch(q('/api/text'),{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({text:t})});$('st').textContent=(await r.json()).ok?'Teks terkirim ✓':'Gagal mengirim';if(r.ok)$('tx').value=''};
let last='';async function poll(){try{const r=await (await fetch(q('/api/state'))).json();if(!r.ok)return;last=r.clip.text||'';
$('ob').innerHTML=r.outbox.length?r.outbox.map(o=>'<div class="f"><span>'+o.name.replace(/[<>&]/g,'')+'</span><a href="'+q('/api/file/'+o.id)+'" download>Unduh</a></div>').join(''):'Belum ada file.'}catch(e){}}
$('gt').onclick=()=>{$('cl').textContent=last||'(kosong)';if(last&&navigator.clipboard)navigator.clipboard.writeText(last).catch(()=>{})};
poll();setInterval(poll,4000);
</script></body></html>"##;

#[cfg(test)]
mod slot_tests {
    use super::*;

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
