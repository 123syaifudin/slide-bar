//! Pembaruan otomatis dari GitHub Releases.
//!
//! 1. Baca `latest.json` dari rilis terbaru di GitHub.
//! 2. Bila versinya lebih baru: unduh installer, cek SHA-256 dan tanda tangan digital
//!    (Ed25519, kunci publik ditanam di aplikasi) supaya tidak bisa dipalsukan.
//! 3. Jalankan installer secara diam-diam (/S), DeckCraft menutup, lalu installer
//!    membuka DeckCraft versi baru.

use std::io::{Read, Write};
use std::time::Duration;

use base64::Engine;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Runtime};

pub const REPO: &str = "123syaifudin/slide-bar";
const LATEST_URL: &str = "https://github.com/123syaifudin/slide-bar/releases/latest/download/latest.json";
/// Kunci publik untuk memeriksa tanda tangan rilis (pasangan kunci rahasia milik pembuat).
pub const PUBLIC_KEY: &str = "4lHxm5DSCzdPF++nH6/5Ly5DsFg1cho/XX/WZ4RphRc=";

fn latest_url() -> String {
    // hanya untuk pengujian (build debug)
    #[cfg(debug_assertions)]
    if let Ok(u) = std::env::var("SB_UPDATE_URL") {
        return u;
    }
    LATEST_URL.to_string()
}

pub fn agent() -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout_read(Duration::from_secs(30)).redirects(8).user_agent("SlideBar-Updater");
    // Koneksi https memakai sistem keamanan Windows (sama seperti login Google).
    if let Ok(tls) = native_tls::TlsConnector::new() {
        b = b.tls_connector(std::sync::Arc::new(tls));
    }
    b.build()
}

/// Pesan yang ditandatangani: mengikat versi dengan isi installer.
pub fn signed_message(version: &str, sha256_hex: &str) -> String {
    format!("slidebar-update|{}|{}", version.trim(), sha256_hex.trim().to_lowercase())
}

pub fn verify(version: &str, sha256_hex: &str, signature_b64: &str) -> Result<(), String> {
    let b64 = base64::engine::general_purpose::STANDARD;
    let key: [u8; 32] = b64.decode(PUBLIC_KEY).ok().and_then(|v| v.try_into().ok()).ok_or("Kunci publik rusak")?;
    let key = VerifyingKey::from_bytes(&key).map_err(|_| "Kunci publik rusak")?;
    let sig: [u8; 64] = b64.decode(signature_b64.trim()).ok().and_then(|v| v.try_into().ok()).ok_or("Tanda tangan pembaruan tidak valid")?;
    key.verify(signed_message(version, sha256_hex).as_bytes(), &Signature::from_bytes(&sig))
        .map_err(|_| "Tanda tangan pembaruan tidak cocok — pembaruan dibatalkan demi keamanan".to_string())
}

pub fn is_newer(remote: &str, current: &str) -> bool {
    match (semver::Version::parse(remote.trim().trim_start_matches('v')), semver::Version::parse(current)) {
        (Ok(r), Ok(c)) => r > c,
        _ => false,
    }
}

fn fetch_latest() -> Result<Option<Value>, String> {
    match agent().get(&latest_url()).call() {
        Ok(r) => r.into_json::<Value>().map(Some).map_err(|_| "Data pembaruan tidak terbaca".into()),
        // rilis "terbaru" di GitHub bisa saja rilis aplikasi HP (lite-v…) yang tidak punya
        // latest.json → cari rilis PC terbaru (tag v…) lewat daftar rilis
        Err(ureq::Error::Status(404, _)) => fetch_latest_pc(),
        Err(ureq::Error::Status(code, _)) => Err(format!("GitHub menjawab {code} — coba lagi nanti")),
        Err(e) => Err(format!("Tidak bisa terhubung ke GitHub — periksa koneksi internet ({})", short_err(&e.to_string()))),
    }
}

/// latest.json dari rilis PC terbaru (tag "v…", bukan "lite-v…").
fn fetch_latest_pc() -> Result<Option<Value>, String> {
    #[cfg(debug_assertions)]
    if std::env::var("SB_UPDATE_URL").is_ok() {
        return Ok(None);
    }
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=30");
    let Ok(resp) = agent().get(&url).set("Accept", "application/vnd.github+json").call() else { return Ok(None) };
    let list: Vec<Value> = resp.into_json().unwrap_or_default();
    let asset = list
        .iter()
        .filter(|r| r["draft"] != true && r["prerelease"] != true && is_pc_tag(r["tag_name"].as_str().unwrap_or("")))
        .find_map(|r| r["assets"].as_array()?.iter().find(|a| a["name"] == "latest.json")?["browser_download_url"].as_str().map(String::from));
    let Some(u) = asset.filter(|u| u.starts_with(&format!("https://github.com/{REPO}/releases/download/"))) else { return Ok(None) };
    match agent().get(&u).call() {
        Ok(r) => r.into_json::<Value>().map(Some).map_err(|_| "Data pembaruan tidak terbaca".into()),
        Err(_) => Ok(None),
    }
}

/// Tag rilis PC: "v0.16.0" atau "0.16.0" (rilis aplikasi HP memakai "lite-v…").
pub fn is_pc_tag(t: &str) -> bool {
    let t = t.trim_start_matches('v');
    t.chars().next().is_some_and(|c| c.is_ascii_digit())
}

fn short_err(e: &str) -> String {
    e.chars().take(80).collect()
}

/// Periksa apakah ada versi baru.
#[tauri::command(async)]
pub fn update_check() -> Result<Value, String> {
    let current = env!("CARGO_PKG_VERSION");
    let Some(v) = fetch_latest()? else {
        return Ok(json!({ "available": false, "current": current }));
    };
    let version = v["version"].as_str().unwrap_or("").trim_start_matches('v').to_string();
    Ok(json!({
        "available": is_newer(&version, current),
        "current": current,
        "version": version,
        "notes": v["notes"],
        "date": v["pub_date"],
        "size": v["size"],
        "page": format!("https://github.com/{REPO}/releases/latest"),
    }))
}

/// Riwayat rilis dari GitHub (judul, tanggal, catatan) untuk ditampilkan di aplikasi.
#[tauri::command(async)]
pub fn update_releases() -> Result<Vec<Value>, String> {
    #[cfg(debug_assertions)]
    if std::env::var("SB_UPDATE_URL").is_ok() {
        return Ok(Vec::new());
    }
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=15");
    let list: Vec<Value> = agent()
        .get(&url)
        .set("User-Agent", "SlideBar-Updater")
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| "Tidak bisa memuat catatan rilis dari GitHub".to_string())?
        .into_json()
        .map_err(|_| "Catatan rilis tidak terbaca".to_string())?;
    Ok(list
        .into_iter()
        .filter(|r| r["draft"] != true && is_pc_tag(r["tag_name"].as_str().unwrap_or("")))
        .map(|r| {
            json!({
                "tag": r["tag_name"], "name": r["name"], "body": r["body"],
                "date": r["published_at"], "url": r["html_url"], "pre": r["prerelease"],
                // rilis yang menyertakan latest.json (bertanda tangan) bisa dipasang ulang
                "has_pkg": r["assets"].as_array().is_some_and(|a| a.iter().any(|x| x["name"] == "latest.json")),
            })
        })
        .collect())
}

/// Rilis aplikasi HP (DeckCraft Lite, tag `lite-v…`) untuk tab "Versi HP" di menu Pembaruan.
/// Mengembalikan catatan rilis + tautan APK. Hanya tautan https dari GitHub yang diteruskan.
#[tauri::command(async)]
pub fn update_releases_hp() -> Result<Vec<Value>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=30");
    let list: Vec<Value> = agent()
        .get(&url)
        .set("User-Agent", "SlideBar-Updater")
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| "Tidak bisa memuat rilis HP dari GitHub".to_string())?
        .into_json()
        .map_err(|_| "Rilis HP tidak terbaca".to_string())?;
    Ok(hp_releases(&list))
}

pub fn hp_releases(list: &[Value]) -> Vec<Value> {
    let gh = |u: &str| if u.starts_with("https://github.com/") { u.to_string() } else { String::new() };
    list.iter()
        .filter(|r| r["draft"] != true && r["tag_name"].as_str().is_some_and(|t| t.starts_with("lite-v") || t.starts_with("hp-v")))
        .take(10)
        .map(|r| {
            let apk = r["assets"].as_array().into_iter().flatten().find(|a| a["name"].as_str().is_some_and(|n| n.to_lowercase().ends_with(".apk")));
            json!({
                "tag": r["tag_name"], "version": r["tag_name"].as_str().unwrap_or("").trim_start_matches("lite-v").trim_start_matches("hp-v"),
                "name": r["name"], "body": r["body"], "date": r["published_at"],
                "url": gh(r["html_url"].as_str().unwrap_or("")),
                "apk": apk.map(|a| gh(a["browser_download_url"].as_str().unwrap_or(""))).unwrap_or_default(),
                "size": apk.and_then(|a| a["size"].as_u64()).unwrap_or(0),
            })
        })
        .collect()
}

/// Unduh, periksa, lalu pasang versi terbaru. DeckCraft menutup sendiri setelahnya.
#[tauri::command(async)]
pub fn update_install<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let path = download_verified(&app)?;
    launch_installer(&app, path)
}

/// `latest.json` milik satu rilis tertentu (untuk kembali ke versi lama). Tanda tangannya
/// tetap diperiksa di `download_from`, jadi hanya rilis asli yang bisa dipasang.
fn fetch_release_json(version: &str) -> Result<Value, String> {
    let ver = semver::Version::parse(version.trim().trim_start_matches('v')).map_err(|_| "Nomor versi tidak valid".to_string())?;
    for tag in [format!("v{ver}"), ver.to_string()] {
        let url = format!("https://github.com/{REPO}/releases/download/{tag}/latest.json");
        match agent().get(&url).call() {
            Ok(r) => return r.into_json::<Value>().map_err(|_| "Data rilis tidak terbaca".to_string()),
            Err(ureq::Error::Status(404, _)) => continue,
            Err(_) => return Err("Tidak bisa terhubung ke GitHub — periksa koneksi internet".into()),
        }
    }
    Err(format!("Rilis {ver} tidak punya paket yang bisa dipasang ulang"))
}

/// Pasang versi tertentu (termasuk yang lebih lama) — jaga-jaga bila versi baru bermasalah.
#[tauri::command(async)]
pub fn update_install_version<R: Runtime>(app: AppHandle<R>, version: String) -> Result<(), String> {
    let want = version.trim().trim_start_matches('v').to_string();
    let v = fetch_release_json(&want)?;
    let got = v["version"].as_str().unwrap_or("").trim_start_matches('v');
    if got != want {
        return Err("Data rilis tidak cocok dengan versi yang dipilih — dibatalkan".into());
    }
    let path = download_from(&app, &v)?;
    launch_installer(&app, path)
}

fn launch_installer<R: Runtime>(app: &AppHandle<R>, path: std::path::PathBuf) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        std::process::Command::new(&path)
            .args(["/S", "/UPDATE"])
            .creation_flags(DETACHED_PROCESS)
            .spawn()
            .map_err(|e| format!("Installer tidak bisa dijalankan: {e}"))?;
        let _ = app.emit("update-progress", json!({ "stage": "install" }));
        std::thread::sleep(Duration::from_millis(600));
        app.exit(0);
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        let _ = (app, path);
        Err("Pembaruan otomatis hanya untuk Windows".into())
    }
}

/// Unduh installer ke folder sementara, cek SHA-256 + tanda tangan. Mengembalikan path-nya.
pub fn download_verified<R: Runtime>(app: &AppHandle<R>) -> Result<std::path::PathBuf, String> {
    let v = fetch_latest()?.ok_or("Belum ada rilis")?;
    download_from(app, &v)
}

/// Unduh installer sesuai `latest.json` (`v`), cek tanda tangan lalu SHA-256.
fn download_from<R: Runtime>(app: &AppHandle<R>, v: &Value) -> Result<std::path::PathBuf, String> {
    let version = v["version"].as_str().unwrap_or("").trim_start_matches('v').to_string();
    let sha = v["sha256"].as_str().unwrap_or("").to_lowercase();
    let url = v["url"].as_str().unwrap_or("").to_string();
    // tanda tangan dicek DULU (sebelum mengunduh apa pun)
    verify(&version, &sha, v["signature"].as_str().unwrap_or(""))?;
    let allowed = url.starts_with(&format!("https://github.com/{REPO}/releases/download/"));
    #[cfg(debug_assertions)]
    let allowed = allowed || std::env::var("SB_UPDATE_URL").is_ok();
    if !allowed {
        return Err("Alamat unduhan pembaruan tidak dikenal".into());
    }
    // tag rilis kadang dibuat tanpa "v" (0.15.0 bukan v0.15.0) → coba alamat lainnya juga
    let alt = if url.contains(&format!("/download/v{version}/")) {
        url.replacen(&format!("/download/v{version}/"), &format!("/download/{version}/"), 1)
    } else {
        url.replacen(&format!("/download/{version}/"), &format!("/download/v{version}/"), 1)
    };
    let resp = match agent().get(&url).timeout(Duration::from_secs(600)).call() {
        Ok(r) => r,
        Err(ureq::Error::Status(404, _)) if alt != url => agent().get(&alt).timeout(Duration::from_secs(600)).call().map_err(|_| "Gagal mengunduh pembaruan (file installer tidak ditemukan di rilis)")?,
        Err(ureq::Error::Status(404, _)) => return Err("Gagal mengunduh pembaruan (file installer tidak ditemukan di rilis)".into()),
        Err(_) => return Err("Gagal mengunduh pembaruan — periksa koneksi internet".into()),
    };
    let total: u64 = resp.header("Content-Length").and_then(|s| s.parse().ok()).unwrap_or(0);
    let path = std::env::temp_dir().join(format!("SlideBar-Update-{version}.exe"));
    let mut file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    let mut reader = resp.into_reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 128 * 1024];
    let mut done = 0u64;
    let mut last = std::time::Instant::now();
    loop {
        let n = reader.read(&mut buf).map_err(|_| "Unduhan terputus")?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        if last.elapsed() > Duration::from_millis(150) {
            last = std::time::Instant::now();
            let _ = app.emit("update-progress", json!({ "stage": "download", "done": done, "total": total }));
        }
    }
    drop(file);
    let got = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>();
    if got != sha {
        let _ = std::fs::remove_file(&path);
        return Err("File pembaruan rusak atau tidak cocok — dibatalkan".into());
    }
    let _ = app.emit("update-progress", json!({ "stage": "verified", "done": done, "total": total }));
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cek sungguhan ke GitHub lewat https: SB_UPDATE_REAL=1 cargo test real_github -- --nocapture
    #[test]
    fn real_github() {
        if std::env::var("SB_UPDATE_REAL").is_err() {
            return;
        }
        match fetch_latest() {
            Ok(v) => println!("GitHub OK: {}", v.map(|x| x["version"].to_string()).unwrap_or("belum ada rilis (404)".into())),
            Err(e) => panic!("gagal: {e}"),
        }
        let r = update_releases();
        println!("releases: {:?}", r.map(|l| l.iter().map(|x| x["tag"].to_string()).collect::<Vec<_>>()));
    }

    #[test]
    fn rilis_tertentu_harus_semver() {
        assert!(fetch_release_json("../../evil").is_err());
        assert!(fetch_release_json("0.18").is_err());
        assert!(fetch_release_json("").is_err());
    }

    #[test]
    fn version_compare() {
        assert!(is_newer("0.9.1", "0.9.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("0.9.0", "0.9.0"));
        assert!(!is_newer("0.8.9", "0.9.0"));
        assert!(!is_newer("rusak", "0.9.0"));
    }

    /// SB_UPDATE_TEST=/tmp/upd cargo test update_flow -- --nocapture
    /// (folder berisi latest.json, latest-bad.json dan installer palsu, disajikan via http)
    #[test]
    fn update_flow() {
        let Ok(base) = std::env::var("SB_UPDATE_TEST") else { return };
        let app = tauri::test::mock_app();
        let h = app.handle().clone();
        std::env::set_var("SB_UPDATE_URL", format!("{base}/latest.json"));
        let c = update_check().unwrap();
        println!("check: {c}");
        assert_eq!(c["available"], true);
        let p = download_verified(&h).unwrap();
        println!("downloaded + verified: {}", p.display());
        std::env::set_var("SB_UPDATE_URL", format!("{base}/latest-bad.json"));
        let e = download_verified(&h).unwrap_err();
        println!("bad signature rejected: {e}");
        std::env::set_var("SB_UPDATE_URL", format!("{base}/latest-tampered.json"));
        let e = download_verified(&h).unwrap_err();
        println!("tampered file rejected: {e}");
    }
}

#[cfg(test)]
mod hp_tests {
    use serde_json::json;
    #[test]
    fn rilis_hp_saja() {
        let list = vec![
            json!({"tag_name": "v0.16.2", "assets": []}),
            json!({"tag_name": "lite-v0.6.0", "html_url": "https://github.com/a/b/releases/tag/lite-v0.6.0", "assets": [{"name": "Slide-Bar-Lite-0.6.0.apk", "browser_download_url": "https://github.com/a/b/releases/download/lite-v0.6.0/x.apk", "size": 9000000}]}),
            json!({"tag_name": "lite-v0.5.9", "draft": true}),
            json!({"tag_name": "lite-v0.5.0", "html_url": "javascript:alert(1)", "assets": [{"name": "a.APK", "browser_download_url": "http://evil/x.apk"}]}),
        ];
        let r = super::hp_releases(&list);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0]["version"], "0.6.0");
        assert_eq!(r[0]["size"], 9000000);
        assert!(r[0]["apk"].as_str().unwrap().ends_with(".apk"));
        assert_eq!(r[1]["url"], "");
        assert_eq!(r[1]["apk"], "");
    }
}
