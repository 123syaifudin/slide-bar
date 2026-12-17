//! Perekam riwayat clipboard (teks saja). Berjalan di thread latar.
//! Isi yang ditandai pribadi oleh pengelola kata sandi tidak direkam.

use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::store::{emit_changed, Store};

const MAX_TEXT: usize = 20_000;

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn start(app: AppHandle) {
    std::thread::spawn(move || {
        let store = app.state::<Arc<Store>>().inner().clone();
        let mut clipboard: Option<arboard::Clipboard> = None;
        let mut last_text: Option<String> = None;
        #[cfg(windows)]
        let mut last_seq = crate::win::clipboard_seq(); // jangan rekam isi lama saat baru dibuka

        loop {
            std::thread::sleep(Duration::from_millis(600));

            let settings = store.get("settings");
            if settings["clipEnabled"] == Value::Bool(false) {
                continue;
            }

            #[cfg(windows)]
            {
                let seq = crate::win::clipboard_seq();
                if seq == last_seq {
                    continue;
                }
                last_seq = seq;
                if crate::win::clipboard_is_private() {
                    continue;
                }
            }

            if clipboard.is_none() {
                clipboard = arboard::Clipboard::new().ok();
            }
            let Some(cb) = clipboard.as_mut() else { continue };
            let Ok(text) = cb.get_text() else { continue };

            if last_text.is_none() {
                // Proses pertama di luar Windows: catat saja, jangan simpan.
                #[cfg(not(windows))]
                {
                    last_text = Some(text);
                    continue;
                }
            }
            if text.trim().is_empty() || text.len() > MAX_TEXT || last_text.as_deref() == Some(text.as_str()) {
                last_text = Some(text);
                continue;
            }
            last_text = Some(text.clone());

            let max = settings["clipMax"].as_u64().unwrap_or(50).clamp(10, 200) as usize;
            let value = store.update("clipHistory", |v| {
                let mut list: Vec<Value> = v.as_array().cloned().unwrap_or_default();
                list.retain(|e| e["text"].as_str() != Some(text.as_str()));
                let id = format!("c{}", now_ms());
                list.insert(0, json!({ "id": id, "text": text, "at": now_ms() }));
                list.truncate(max);
                *v = Value::Array(list);
            });
            emit_changed(&app, "clipHistory", value, "rust");
        }
    });
}

/// Salin teks ke clipboard.
#[tauri::command]
pub fn copy_text(text: String) -> Result<(), String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    cb.set_text(text).map_err(|e| e.to_string())
}
