//! Login Google (OAuth 2.0 untuk aplikasi desktop, dengan PKCE) dan
//! sinkronisasi satu file JSON di folder data aplikasi Google Drive
//! (scope drive.appdata: Slide Bar tidak bisa melihat file Drive lain).

use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, State};

use crate::store::{set_and_emit, Store};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
const USERINFO_URL: &str = "https://www.googleapis.com/oauth2/v3/userinfo";
const FILES_URL: &str = "https://www.googleapis.com/drive/v3/files";
const UPLOAD_URL: &str = "https://www.googleapis.com/upload/drive/v3/files";
const SCOPES: &str = "openid email profile https://www.googleapis.com/auth/drive.appdata";
const TASKS_SCOPE: &str = "https://www.googleapis.com/auth/tasks";
const FILE_NAME: &str = "slidebar-sync.json";
/// Awalan pesan galat saat tidak ada internet (dibaca oleh tampilan).
const OFFLINE: &str = "OFFLINE: Tidak ada koneksi internet";

#[derive(Default)]
pub struct Google {
    access: Mutex<Option<(String, Instant)>>,
    file_id: Mutex<Option<String>>,
    login_busy: Mutex<bool>,
}

// ---------- Penyimpanan token (Windows Credential Manager) ----------

#[cfg(windows)]
mod token_store {
    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new("SlideBar", "google-refresh-token").map_err(|e| e.to_string())
    }
    pub fn save(token: &str) -> Result<(), String> {
        entry()?.set_password(token).map_err(|e| e.to_string())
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
    // Hanya untuk pengembangan di luar Windows.
    fn path() -> std::path::PathBuf {
        std::env::temp_dir().join("slide-bar-google-token")
    }
    pub fn save(token: &str) -> Result<(), String> {
        std::fs::write(path(), token).map_err(|e| e.to_string())
    }
    pub fn load() -> Option<String> {
        std::fs::read_to_string(path()).ok()
    }
    pub fn delete() {
        let _ = std::fs::remove_file(path());
    }
}

// ---------- HTTP ----------

fn agent() -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new().timeout(Duration::from_secs(25));
    if let Ok(tls) = native_tls::TlsConnector::new() {
        b = b.tls_connector(Arc::new(tls));
    }
    b.build()
}

enum HttpErr {
    Status(u16, String),
    Net,
}

impl HttpErr {
    fn msg(self) -> String {
        match self {
            HttpErr::Net => OFFLINE.into(),
            HttpErr::Status(code, m) => {
                if m.is_empty() {
                    format!("Google menolak permintaan (kode {code})")
                } else {
                    m
                }
            }
        }
    }
}

fn read_err(code: u16, resp: ureq::Response) -> HttpErr {
    let body: Value = resp.into_json().unwrap_or_default();
    let m = body["error_description"]
        .as_str()
        .or_else(|| body["error"]["message"].as_str())
        .or_else(|| body["error"].as_str())
        .unwrap_or("")
        .to_string();
    HttpErr::Status(code, m)
}

fn run(r: Result<ureq::Response, ureq::Error>) -> Result<ureq::Response, HttpErr> {
    match r {
        Ok(r) => Ok(r),
        Err(ureq::Error::Status(code, resp)) => Err(read_err(code, resp)),
        Err(_) => Err(HttpErr::Net),
    }
}

fn post_form(url: &str, form: &[(&str, &str)]) -> Result<Value, HttpErr> {
    run(agent().post(url).send_form(form))?.into_json().map_err(|_| HttpErr::Net)
}

// ---------- Utilitas ----------

fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn random_str(n: usize) -> String {
    let mut buf = vec![0u8; n];
    let _ = getrandom::getrandom(&mut buf);
    b64url(&buf)
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn dec(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 2;
                } else {
                    out.push(b'%');
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query(path: &str) -> HashMap<String, String> {
    let q = path.split_once('?').map(|(_, q)| q).unwrap_or("");
    q.split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (dec(k), dec(v)))
        .collect()
}

fn client(store: &Store) -> Result<(String, String), String> {
    let c = store.get("googleClient");
    let id = c["id"].as_str().unwrap_or("").trim().to_string();
    let secret = c["secret"].as_str().unwrap_or("").trim().to_string();
    if id.is_empty() {
        return Err("Client ID Google belum diisi. Buka bagian Akun Google di Pengaturan.".into());
    }
    Ok((id, secret))
}

const PAGE_OK: &str = "<!doctype html><meta charset=utf-8><title>Slide Bar</title><body style=\"font-family:-apple-system,'Segoe UI',sans-serif;display:grid;place-items:center;height:100vh;margin:0;background:#f2f2f7;color:#1d1d1f\"><div style=\"text-align:center\"><div style=\"font-size:56px\">✅</div><h2 style=\"margin:10px 0 6px\">Berhasil masuk</h2><p style=\"color:#6e6e73\">Silakan tutup tab ini dan kembali ke Slide Bar.</p></div>";
const PAGE_FAIL: &str = "<!doctype html><meta charset=utf-8><title>Slide Bar</title><body style=\"font-family:-apple-system,'Segoe UI',sans-serif;display:grid;place-items:center;height:100vh;margin:0;background:#f2f2f7;color:#1d1d1f\"><div style=\"text-align:center\"><div style=\"font-size:56px\">⚠️</div><h2 style=\"margin:10px 0 6px\">Login dibatalkan</h2><p style=\"color:#6e6e73\">Tutup tab ini lalu coba lagi dari Slide Bar.</p></div>";

fn respond(mut s: TcpStream, status: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = s.write_all(resp.as_bytes());
    let _ = s.flush();
}

/// Tunggu browser kembali ke http://127.0.0.1:PORT/?code=...
fn wait_for_code(listener: TcpListener, state: &str) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        match listener.accept() {
            Ok((mut s, _)) => {
                let _ = s.set_nonblocking(false);
                let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0u8; 8192];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
                let q = parse_query(path);
                if q.contains_key("error") {
                    respond(s, "200 OK", PAGE_FAIL);
                    return Err("Login dibatalkan.".into());
                }
                if let Some(code) = q.get("code") {
                    if q.get("state").map(String::as_str) != Some(state) {
                        respond(s, "400 Bad Request", PAGE_FAIL);
                        return Err("Respons login tidak valid. Coba lagi.".into());
                    }
                    respond(s, "200 OK", PAGE_OK);
                    return Ok(code.clone());
                }
                respond(s, "404 Not Found", "");
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() > deadline {
                    return Err("Waktu login habis. Coba lagi.".into());
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn open_browser(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    return crate::win::open(url).map_err(|_| "Tidak bisa membuka browser".to_string());
    #[cfg(not(windows))]
    {
        let cmd = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        std::process::Command::new(cmd).arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
}

// ---------- Token ----------

fn cache_access(g: &Google, tok: &Value) -> Option<String> {
    let access = tok["access_token"].as_str()?.to_string();
    let secs = tok["expires_in"].as_u64().unwrap_or(3600).saturating_sub(90);
    *g.access.lock().unwrap() = Some((access.clone(), Instant::now() + Duration::from_secs(secs)));
    Some(access)
}

fn sign_out_local(app: &AppHandle, g: &Google) {
    token_store::delete();
    *g.access.lock().unwrap() = None;
    *g.file_id.lock().unwrap() = None;
    set_and_emit(app, "account", Value::Null, "rust");
}

fn access_token(app: &AppHandle, g: &Google, store: &Store) -> Result<String, String> {
    if let Some((t, exp)) = g.access.lock().unwrap().clone() {
        if Instant::now() < exp {
            return Ok(t);
        }
    }
    let refresh = token_store::load().ok_or("Belum masuk ke akun Google.")?;
    let (id, secret) = client(store)?;
    match post_form(
        TOKEN_URL,
        &[("client_id", &id), ("client_secret", &secret), ("refresh_token", &refresh), ("grant_type", "refresh_token")],
    ) {
        Ok(tok) => cache_access(g, &tok).ok_or_else(|| "Token Google tidak valid.".to_string()),
        Err(HttpErr::Status(400, _)) | Err(HttpErr::Status(401, _)) => {
            sign_out_local(app, g);
            Err("Sesi login berakhir. Silakan masuk lagi.".into())
        }
        Err(e) => Err(e.msg()),
    }
}

/// Jalankan permintaan dengan token; jika 401, perbarui token sekali lalu ulangi.
fn with_token<T>(
    app: &AppHandle,
    g: &Google,
    store: &Store,
    f: impl Fn(&str) -> Result<T, HttpErr>,
) -> Result<T, String> {
    let t = access_token(app, g, store)?;
    match f(&t) {
        Err(HttpErr::Status(401, _)) => {
            *g.access.lock().unwrap() = None;
            let t = access_token(app, g, store)?;
            f(&t).map_err(HttpErr::msg)
        }
        r => r.map_err(HttpErr::msg),
    }
}

fn userinfo(token: &str) -> Result<Value, HttpErr> {
    let u: Value = run(agent().get(USERINFO_URL).set("Authorization", &format!("Bearer {token}")).call())?
        .into_json()
        .map_err(|_| HttpErr::Net)?;
    Ok(json!({
        "email": u["email"].as_str().unwrap_or(""),
        "name": u["name"].as_str().unwrap_or(""),
        "picture": u["picture"].as_str().unwrap_or(""),
    }))
}

// ---------- Perintah ----------

#[tauri::command(async)]
pub fn google_login(app: AppHandle, g: State<'_, Google>, tasks: Option<bool>) -> Result<Value, String> {
    {
        let mut busy = g.login_busy.lock().unwrap();
        if *busy {
            return Err("Proses login sedang berjalan di browser.".into());
        }
        *busy = true;
    }
    let result = login_inner(&app, &g, tasks.unwrap_or(false));
    *g.login_busy.lock().unwrap() = false;
    result
}

fn login_inner(app: &AppHandle, g: &Google, tasks: bool) -> Result<Value, String> {
    let store = app.state::<Arc<Store>>().inner().clone();
    let (id, secret) = client(&store)?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}");
    let verifier = random_str(48);
    let challenge = b64url(&Sha256::digest(verifier.as_bytes()));
    let state = random_str(16);
    let scopes = if tasks { format!("{SCOPES} {TASKS_SCOPE}") } else { SCOPES.to_string() };

    let url = format!(
        "{AUTH_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={challenge}&code_challenge_method=S256&access_type=offline&prompt=consent&state={state}",
        enc(&id),
        enc(&redirect),
        enc(&scopes)
    );
    open_browser(&url)?;
    let code = wait_for_code(listener, &state)?;

    let tok = post_form(
        TOKEN_URL,
        &[
            ("code", &code),
            ("client_id", &id),
            ("client_secret", &secret),
            ("redirect_uri", &redirect),
            ("grant_type", "authorization_code"),
            ("code_verifier", &verifier),
        ],
    )
    .map_err(HttpErr::msg)?;
    let access = cache_access(g, &tok).ok_or("Google tidak memberikan token akses.")?;
    let refresh = tok["refresh_token"].as_str().ok_or("Google tidak memberikan refresh token. Coba lagi.")?;
    token_store::save(refresh)?;
    *g.file_id.lock().unwrap() = None;

    let mut account = userinfo(&access).map_err(HttpErr::msg)?;
    account["scopes"] = tok["scope"].clone();
    set_and_emit(app, "account", account.clone(), "rust");
    Ok(account)
}

#[tauri::command(async)]
pub fn google_logout(app: AppHandle, g: State<'_, Google>) -> Result<(), String> {
    if let Some(t) = token_store::load() {
        let _ = agent().post(REVOKE_URL).send_form(&[("token", &t)]);
    }
    sign_out_local(&app, &g);
    Ok(())
}

fn find_file(token: &str) -> Result<Option<String>, HttpErr> {
    let url = format!(
        "{FILES_URL}?spaces=appDataFolder&pageSize=1&fields=files(id)&q={}",
        enc(&format!("name='{FILE_NAME}' and trashed=false"))
    );
    let v: Value = run(agent().get(&url).set("Authorization", &format!("Bearer {token}")).call())?
        .into_json()
        .map_err(|_| HttpErr::Net)?;
    Ok(v["files"][0]["id"].as_str().map(String::from))
}

/// Ambil data sinkron dari Drive. `null` bila belum pernah ada.
#[tauri::command(async)]
pub fn drive_pull(app: AppHandle, g: State<'_, Google>) -> Result<Option<String>, String> {
    let store = app.state::<Arc<Store>>().inner().clone();
    let cached = g.file_id.lock().unwrap().clone();
    let id = match cached {
        Some(id) => Some(id),
        None => with_token(&app, &g, &store, find_file)?,
    };
    let Some(id) = id else { return Ok(None) };
    let res = with_token(&app, &g, &store, |t| {
        run(agent().get(&format!("{FILES_URL}/{id}?alt=media")).set("Authorization", &format!("Bearer {t}")).call())?
            .into_string()
            .map_err(|_| HttpErr::Net)
    });
    match res {
        Ok(text) => {
            *g.file_id.lock().unwrap() = Some(id);
            Ok(Some(text))
        }
        Err(e) if e.contains("not found") || e.contains("File not found") => {
            *g.file_id.lock().unwrap() = None;
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// Kirim data sinkron ke Drive (membuat file bila belum ada).
#[tauri::command(async)]
pub fn drive_push(app: AppHandle, g: State<'_, Google>, data: String) -> Result<(), String> {
    let store = app.state::<Arc<Store>>().inner().clone();
    let cached = g.file_id.lock().unwrap().clone();
    let id = match cached {
        Some(id) => id,
        None => match with_token(&app, &g, &store, find_file)? {
            Some(id) => id,
            None => with_token(&app, &g, &store, |t| {
                let v: Value = run(agent()
                    .post(FILES_URL)
                    .set("Authorization", &format!("Bearer {t}"))
                    .send_json(json!({ "name": FILE_NAME, "parents": ["appDataFolder"], "mimeType": "application/json" })))?
                .into_json()
                .map_err(|_| HttpErr::Net)?;
                v["id"].as_str().map(String::from).ok_or(HttpErr::Status(500, "Gagal membuat file di Drive".into()))
            })?,
        },
    };
    with_token(&app, &g, &store, |t| {
        run(agent()
            .request("PATCH", &format!("{UPLOAD_URL}/{id}?uploadType=media"))
            .set("Authorization", &format!("Bearer {t}"))
            .set("Content-Type", "application/json; charset=utf-8")
            .send_string(&data))
        .map(|_| ())
    })?;
    *g.file_id.lock().unwrap() = Some(id);
    Ok(())
}

/// Permintaan ke Google Tasks API dengan token login (hanya alamat tasks.googleapis.com).
#[tauri::command(async)]
pub fn google_request(app: AppHandle, g: State<'_, Google>, method: String, url: String, body: Option<Value>) -> Result<Value, String> {
    if !url.starts_with("https://tasks.googleapis.com/") {
        return Err("Alamat tidak diizinkan".into());
    }
    let method = method.to_uppercase();
    if !matches!(method.as_str(), "GET" | "POST" | "PATCH" | "PUT" | "DELETE") {
        return Err("Metode tidak diizinkan".into());
    }
    let store = app.state::<Arc<Store>>().inner().clone();
    with_token(&app, &g, &store, |t| {
        let req = agent().request(&method, &url).set("Authorization", &format!("Bearer {t}"));
        let resp = match &body {
            Some(b) => run(req.send_json(b.clone()))?,
            None => run(req.call())?,
        };
        let text = resp.into_string().map_err(|_| HttpErr::Net)?;
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn query_parsing() {
        let q = parse_query("/?state=ab%2Dc&code=4%2F0AX+y&scope=email%20profile");
        assert_eq!(q["state"], "ab-c");
        assert_eq!(q["code"], "4/0AX y");
        assert_eq!(q["scope"], "email profile");
        assert_eq!(enc("a b/c"), "a%20b%2Fc");
        assert_eq!(dec("100%"), "100%");
    }
}
