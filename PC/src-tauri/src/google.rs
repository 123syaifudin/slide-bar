//! Login Google (OAuth lewat browser, loopback + PKCE) dan penyimpanan cadangan di
//! folder tersembunyi aplikasi di Google Drive (`drive.appdata`), plus permintaan ke Google Tasks.
//! Memakai Client ID milik pengguna sendiri (Pengaturan › Cadangan & sinkron › Google Drive).

use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, State};

use crate::store::{self, Store};

const AUTH: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
const USERINFO: &str = "https://openidconnect.googleapis.com/v1/userinfo";
const DRIVE: &str = "https://www.googleapis.com/drive/v3";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3";
const FILE_NAME: &str = "slidebar-sync.json";
const SCOPE_BASE: &str = "openid email profile https://www.googleapis.com/auth/drive.appdata";
const SCOPE_TASKS: &str = "https://www.googleapis.com/auth/tasks";

#[derive(Default)]
pub struct Google {
    access: Mutex<Option<(String, Instant)>>,
}

fn b64url(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

fn rand_str(n: usize) -> String {
    let mut b = vec![0u8; n];
    let _ = getrandom::getrandom(&mut b);
    b64url(&b)
}

fn enc(s: &str) -> String {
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

fn dec(s: &str) -> String {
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

fn net(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, r) => {
            let v: Value = r.into_json().unwrap_or(Value::Null);
            let msg = v["error_description"].as_str().or(v["error"]["message"].as_str()).or(v["error"].as_str()).unwrap_or("galat dari Google");
            match code {
                401 => "Sesi Google berakhir — masuk lagi".to_string(),
                _ => format!("Google ({code}): {msg}"),
            }
        }
        other => format!("OFFLINE: {other}"),
    }
}

fn client(app: &AppHandle) -> Result<(String, String), String> {
    let st = app.state::<Arc<Store>>();
    let c = st.get("googleClient");
    let id = c["id"].as_str().unwrap_or("").trim().to_string();
    if id.is_empty() {
        return Err("Isi Client ID Google dulu".into());
    }
    Ok((id, c["secret"].as_str().unwrap_or("").trim().to_string()))
}

fn open_url(url: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).creation_flags(0x0800_0000).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }).arg(url).spawn();
    }
}

fn token_request(form: &[(&str, &str)]) -> Result<Value, String> {
    crate::update::agent().post(TOKEN).send_form(form).map_err(net)?.into_json::<Value>().map_err(|e| e.to_string())
}

/// Token akses yang masih berlaku (diperbarui otomatis dari refresh token).
fn access_token(app: &AppHandle, g: &Google) -> Result<String, String> {
    if let Some((t, exp)) = g.access.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if Instant::now() < *exp {
            return Ok(t.clone());
        }
    }
    let st = app.state::<Arc<Store>>();
    let refresh = st.secret("google_refresh").ok_or("Belum masuk ke Google")?;
    let (id, secret) = client(app)?;
    let mut form = vec![("client_id", id.as_str()), ("grant_type", "refresh_token"), ("refresh_token", refresh.as_str())];
    if !secret.is_empty() {
        form.push(("client_secret", secret.as_str()));
    }
    let v = token_request(&form)?;
    let t = v["access_token"].as_str().ok_or("Google tidak memberi token")?.to_string();
    let life = v["expires_in"].as_u64().unwrap_or(3000).saturating_sub(120);
    *g.access.lock().unwrap_or_else(|e| e.into_inner()) = Some((t.clone(), Instant::now() + Duration::from_secs(life)));
    Ok(t)
}

#[tauri::command(async)]
pub fn google_login(app: AppHandle, g: State<Google>, tasks: Option<bool>) -> Result<Value, String> {
    let (cid, secret) = client(&app)?;
    let verifier = rand_str(48);
    let challenge = b64url(&Sha256::digest(verifier.as_bytes()));
    let state = rand_str(16);
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}");
    let scope = if tasks.unwrap_or(false) { format!("{SCOPE_BASE} {SCOPE_TASKS}") } else { SCOPE_BASE.to_string() };
    let url = format!(
        "{AUTH}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={challenge}&code_challenge_method=S256&state={state}&access_type=offline&prompt=consent",
        enc(&cid),
        enc(&redirect),
        enc(&scope)
    );
    open_url(&url);
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let started = Instant::now();
    let code = loop {
        if started.elapsed() > Duration::from_secs(240) {
            return Err("Waktu login habis. Coba lagi.".into());
        }
        match listener.accept() {
            Ok((mut s, _)) => {
                let _ = s.set_nonblocking(false);
                let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_string();
                let q = line.split_whitespace().nth(1).and_then(|p| p.split_once('?')).map(|x| x.1.to_string()).unwrap_or_default();
                let get = |k: &str| q.split('&').filter_map(|kv| kv.split_once('=')).find(|(a, _)| *a == k).map(|(_, v)| dec(v));
                let ok = get("code").is_some() && get("state").as_deref() == Some(state.as_str());
                let page = if ok { "Berhasil masuk. Anda bisa menutup tab ini dan kembali ke DeckCraft." } else { "Login dibatalkan atau tidak valid. Kembali ke DeckCraft dan coba lagi." };
                let html = format!("<!doctype html><meta charset=utf-8><title>DeckCraft</title><body style=\"font-family:Segoe UI,sans-serif;text-align:center;margin-top:20vh\"><h2>DeckCraft</h2><p>{page}</p>");
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
                if let Some(c) = get("code").filter(|_| ok) {
                    break c;
                }
                if let Some(e) = get("error") {
                    return Err(format!("Google menolak: {e}"));
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(150)),
        }
    };
    let mut form = vec![("client_id", cid.as_str()), ("code", code.as_str()), ("code_verifier", verifier.as_str()), ("grant_type", "authorization_code"), ("redirect_uri", redirect.as_str())];
    if !secret.is_empty() {
        form.push(("client_secret", secret.as_str()));
    }
    let tok = token_request(&form)?;
    let access = tok["access_token"].as_str().ok_or("Google tidak memberi token")?.to_string();
    let st = app.state::<Arc<Store>>();
    if let Some(r) = tok["refresh_token"].as_str() {
        st.set_secret("google_refresh", Some(r));
    } else if st.secret("google_refresh").is_none() {
        return Err("Google tidak memberi izin offline. Cabut akses DeckCraft di akun Google lalu coba lagi.".into());
    }
    *g.access.lock().unwrap_or_else(|e| e.into_inner()) = Some((access.clone(), Instant::now() + Duration::from_secs(tok["expires_in"].as_u64().unwrap_or(3000).saturating_sub(120))));
    let info: Value = crate::update::agent().get(USERINFO).set("Authorization", &format!("Bearer {access}")).call().map_err(net)?.into_json().map_err(|e| e.to_string())?;
    let acc = json!({
        "email": info["email"], "name": info["name"].as_str().or(info["email"].as_str()).unwrap_or(""),
        "picture": info["picture"].as_str().unwrap_or(""), "scopes": tok["scope"].as_str().unwrap_or(&scope),
    });
    store::set_and_emit(&app, "account", acc.clone(), "rust");
    Ok(acc)
}

#[tauri::command(async)]
pub fn google_logout(app: AppHandle, g: State<Google>) {
    if let Some(r) = app.state::<Arc<Store>>().secret("google_refresh") {
        let _ = crate::update::agent().post("https://oauth2.googleapis.com/revoke").send_form(&[("token", r.as_str())]);
    }
    app.state::<Arc<Store>>().set_secret("google_refresh", None);
    *g.access.lock().unwrap_or_else(|e| e.into_inner()) = None;
    store::set_and_emit(&app, "account", Value::Null, "rust");
}

fn find_file(token: &str) -> Result<Option<String>, String> {
    let url = format!("{DRIVE}/files?spaces=appDataFolder&q={}&fields=files(id)&pageSize=1", enc(&format!("name='{FILE_NAME}'")));
    let v: Value = crate::update::agent().get(&url).set("Authorization", &format!("Bearer {token}")).call().map_err(net)?.into_json().map_err(|e| e.to_string())?;
    Ok(v["files"][0]["id"].as_str().map(String::from))
}

#[tauri::command(async)]
pub fn drive_pull(app: AppHandle, g: State<Google>) -> Result<Option<String>, String> {
    let t = access_token(&app, &g)?;
    let Some(id) = find_file(&t)? else { return Ok(None) };
    let resp = crate::update::agent().get(&format!("{DRIVE}/files/{id}?alt=media")).set("Authorization", &format!("Bearer {t}")).call().map_err(net)?;
    let mut s = String::new();
    resp.into_reader().take(64 * 1024 * 1024).read_to_string(&mut s).map_err(|e| e.to_string())?;
    Ok(Some(s))
}

#[tauri::command(async)]
pub fn drive_push(app: AppHandle, g: State<Google>, data: String) -> Result<(), String> {
    let t = access_token(&app, &g)?;
    let existing = find_file(&t)?;
    let boundary = format!("sb{}", rand_str(8).replace(['-', '_'], "x"));
    let meta = match &existing {
        Some(_) => json!({ "name": FILE_NAME }),
        None => json!({ "name": FILE_NAME, "parents": ["appDataFolder"] }),
    };
    let body = format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: application/json\r\n\r\n{data}\r\n--{boundary}--");
    let ct = format!("multipart/related; boundary={boundary}");
    let ag = crate::update::agent();
    let req = match existing {
        Some(id) => ag.request("PATCH", &format!("{UPLOAD}/files/{id}?uploadType=multipart")),
        None => ag.post(&format!("{UPLOAD}/files?uploadType=multipart")),
    };
    req.set("Authorization", &format!("Bearer {t}")).set("Content-Type", &ct).send_string(&body).map_err(net)?;
    Ok(())
}

#[tauri::command(async)]
pub fn google_request(app: AppHandle, g: State<Google>, method: String, url: String, body: Option<Value>) -> Result<Value, String> {
    // hanya API Google yang diizinkan (token tidak boleh dikirim ke alamat lain)
    if !(url.starts_with("https://tasks.googleapis.com/") || url.starts_with("https://www.googleapis.com/")) {
        return Err("Alamat tidak diizinkan".into());
    }
    let t = access_token(&app, &g)?;
    let req = crate::update::agent().request(&method.to_uppercase(), &url).set("Authorization", &format!("Bearer {t}"));
    let resp = match body.filter(|b| !b.is_null()) {
        Some(b) => req.send_json(b),
        None => req.call(),
    }
    .map_err(net)?;
    if resp.status() == 204 {
        return Ok(Value::Null);
    }
    resp.into_json::<Value>().or(Ok(Value::Null))
}
