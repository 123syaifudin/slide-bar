//! Riwayat clipboard. Memantau teks yang disalin dan menyimpannya di `clipHistory`
//! (maksimal `settings.clipMax`, bisa dijeda lewat `settings.clipEnabled`).
//! Riwayat tidak pernah disinkronkan ke cloud.

use std::{sync::Arc, time::Duration};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::store::{self, Store};

const MAX_LEN: usize = 100_000;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Mulai pemantau di thread latar.
pub fn start(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last: Option<String> = None;
        let mut board: Option<arboard::Clipboard> = None;
        loop {
            std::thread::sleep(Duration::from_millis(700));
            let Some(store) = app.try_state::<Arc<Store>>() else { continue };
            let settings = store.get("settings");
            if settings["clipEnabled"].as_bool() == Some(false) {
                continue;
            }
            if board.is_none() {
                board = arboard::Clipboard::new().ok();
            }
            let Some(cb) = board.as_mut() else { continue };
            let Ok(text) = cb.get_text() else {
                continue; // kosong / bukan teks / sedang dipakai aplikasi lain
            };
            if text.trim().is_empty() || text.len() > MAX_LEN || last.as_deref() == Some(text.as_str()) {
                continue;
            }
            last = Some(text.clone());
            let max = settings["clipMax"].as_u64().unwrap_or(50).clamp(5, 500) as usize;
            let v = store.update("clipHistory", |v| {
                let mut list: Vec<Value> = v.as_array().cloned().unwrap_or_default();
                list.retain(|h| h["text"].as_str() != Some(text.as_str()));
                list.insert(0, json!({ "id": format!("c{}", now_ms()), "text": text, "at": now_ms() }));
                list.truncate(max);
                *v = Value::Array(list);
            });
            store::emit_changed(&app, "clipHistory", v, "rust");
        }
    });
}

#[tauri::command(async)]
pub fn copy_text(text: String) -> Result<(), String> {
    arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).map_err(|e| e.to_string())
}
