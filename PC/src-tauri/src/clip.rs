//! Riwayat clipboard. Memantau teks yang disalin dan menyimpannya di `clipHistory`
//! (maksimal `settings.clipMax`, bisa dijeda lewat `settings.clipEnabled`).
//! Riwayat tidak pernah disinkronkan ke cloud.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::json;
use tauri::{AppHandle, Manager};

use crate::store::{self, Store};

const MAX_LEN: usize = 100_000;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

struct Watch {
    last: u64,
    board: Option<arboard::Clipboard>,
}
static W: Mutex<Watch> = Mutex::new(Watch { last: 0, board: None });

fn hash(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// Baca clipboard sekali dan catat bila isinya teks baru. Dipanggil Windows tiap kali isi
/// clipboard berubah, jadi tidak ada pembacaan berulang saat tidak terjadi apa-apa.
pub fn check(app: &AppHandle) {
    let Some(store) = app.try_state::<Arc<Store>>() else { return };
    let (on, max) = store.with("settings", |s| (s["clipEnabled"].as_bool() != Some(false), s["clipMax"].as_u64().unwrap_or(50).clamp(5, 500) as usize));
    if !on {
        return;
    }
    // pengelola kata sandi & mode penyamaran menandai salinannya sebagai rahasia: jangan dibaca sama sekali
    #[cfg(windows)]
    if crate::win::clip_private() {
        return;
    }
    let mut w = W.lock().unwrap_or_else(|e| e.into_inner());
    if w.board.is_none() {
        w.board = arboard::Clipboard::new().ok();
    }
    // aplikasi yang baru menyalin kadang masih memegang clipboard: coba beberapa kali
    let mut text = None;
    for _ in 0..4 {
        match w.board.as_mut().map(|b| b.get_text()) {
            Some(Ok(t)) => {
                text = Some(t);
                break;
            }
            Some(Err(arboard::Error::ClipboardOccupied)) => std::thread::sleep(Duration::from_millis(60)),
            _ => return, // kosong atau bukan teks
        }
    }
    let Some(text) = text.filter(|t| !t.trim().is_empty() && t.len() <= MAX_LEN) else { return };
    let h = hash(&text);
    if w.last == h {
        return;
    }
    w.last = h;
    drop(w);
    let v = store.update("clipHistory", |v| {
        if !v.is_array() {
            *v = json!([]);
        }
        if let Some(list) = v.as_array_mut() {
            list.retain(|h| h["text"].as_str() != Some(text.as_str()));
            list.insert(0, json!({ "id": format!("c{}", now_ms()), "text": text, "at": now_ms() }));
            list.truncate(max);
        }
    });
    store::emit_changed(app, "clipHistory", v, "rust");
}

/// Hanya untuk sistem tanpa pemberitahuan clipboard (bukan Windows): periksa berkala.
#[cfg(not(windows))]
pub fn start(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(1200));
        check(&app);
    });
}

#[tauri::command(async)]
pub fn copy_text(text: String) -> Result<(), String> {
    arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).map_err(|e| e.to_string())
}
