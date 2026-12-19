//! Penyimpanan keadaan aplikasi (satu berkas JSON) dan penyiaran perubahan ke semua jendela.
//!
//! Frontend memakai `state_get` (sekali, saat jendela dibuka) dan `state_set` (tiap perubahan).
//! Setiap perubahan disiarkan sebagai event `state-changed {key,value,origin}`.
//! Rahasia (token bot, token Google) disimpan terpisah di `secrets.json` dan TIDAK pernah
//! dikirim ke tampilan.

use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use serde_json::{json, Map, Value};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct Store {
    path: PathBuf,
    secrets_path: PathBuf,
    data: Mutex<Map<String, Value>>,
    secrets: Mutex<HashMap<String, String>>,
    dirty: AtomicBool,
}

fn data_dir(app: &AppHandle) -> PathBuf {
    let d = app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("slide-bar"));
    let _ = fs::create_dir_all(&d);
    d
}

fn write_atomic(path: &PathBuf, bytes: &[u8]) {
    let tmp = path.with_extension("tmp");
    if fs::write(&tmp, bytes).is_ok() {
        if fs::rename(&tmp, path).is_err() {
            let _ = fs::write(path, bytes);
            let _ = fs::remove_file(&tmp);
        }
    }
}

impl Store {
    /// Muat dari disk dan jalankan penyimpan latar (menulis paling lambat 1,5 dtk setelah perubahan).
    pub fn load(app: &AppHandle) -> Arc<Store> {
        let dir = data_dir(app);
        let path = dir.join("state.json");
        let secrets_path = dir.join("secrets.json");
        let read = |p: &PathBuf| fs::read_to_string(p).ok();
        // bila berkas utama rusak (mati listrik saat menulis), coba salinan cadangan
        let data = read(&path)
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .or_else(|| read(&path.with_extension("bak")).and_then(|s| serde_json::from_str::<Value>(&s).ok()))
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let secrets = read(&secrets_path).and_then(|s| serde_json::from_str::<HashMap<String, String>>(&s).ok()).unwrap_or_default();
        let st = Arc::new(Store { path, secrets_path, data: Mutex::new(data), secrets: Mutex::new(secrets), dirty: AtomicBool::new(false) });
        let bg = st.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(1500));
            bg.flush();
        });
        st
    }

    pub fn get(&self, key: &str) -> Value {
        self.data.lock().unwrap_or_else(|e| e.into_inner()).get(key).cloned().unwrap_or(Value::Null)
    }

    pub fn all(&self) -> Value {
        Value::Object(self.data.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    pub fn set(&self, key: &str, value: Value) {
        let mut d = self.data.lock().unwrap_or_else(|e| e.into_inner());
        if value.is_null() {
            d.remove(key);
        } else {
            d.insert(key.to_string(), value);
        }
        self.dirty.store(true, Ordering::SeqCst);
    }

    /// Ubah nilai di tempat, kembalikan nilai barunya.
    pub fn update(&self, key: &str, f: impl FnOnce(&mut Value)) -> Value {
        let mut d = self.data.lock().unwrap_or_else(|e| e.into_inner());
        let mut v = d.get(key).cloned().unwrap_or(Value::Null);
        f(&mut v);
        if v.is_null() {
            d.remove(key);
        } else {
            d.insert(key.to_string(), v.clone());
        }
        self.dirty.store(true, Ordering::SeqCst);
        v
    }

    /// Tulis ke disk bila ada perubahan.
    pub fn flush(&self) {
        if self.dirty.swap(false, Ordering::SeqCst) {
            self.flush_now();
        }
    }

    /// Tulis ke disk sekarang juga (dipakai saat Windows dimatikan).
    pub fn flush_now(&self) {
        let text = {
            let d = self.data.lock().unwrap_or_else(|e| e.into_inner());
            serde_json::to_vec(&Value::Object(d.clone())).unwrap_or_default()
        };
        if text.len() < 2 {
            return;
        }
        if self.path.exists() {
            let _ = fs::copy(&self.path, self.path.with_extension("bak"));
        }
        write_atomic(&self.path, &text);
        self.dirty.store(false, Ordering::SeqCst);
    }

    // ----- rahasia -----

    pub fn secret(&self, name: &str) -> Option<String> {
        self.secrets.lock().unwrap_or_else(|e| e.into_inner()).get(name).cloned().filter(|s| !s.is_empty())
    }

    pub fn set_secret(&self, name: &str, value: Option<&str>) {
        let snapshot = {
            let mut s = self.secrets.lock().unwrap_or_else(|e| e.into_inner());
            match value {
                Some(v) if !v.is_empty() => {
                    s.insert(name.to_string(), v.to_string());
                }
                _ => {
                    s.remove(name);
                }
            }
            serde_json::to_vec(&*s).unwrap_or_default()
        };
        write_atomic(&self.secrets_path, &snapshot);
    }
}

/// Siarkan perubahan ke semua jendela (kecuali pengirim, yang mengenali `origin`-nya sendiri).
pub fn emit_changed(app: &AppHandle, key: &str, value: Value, origin: &str) {
    let _ = app.emit("state-changed", json!({ "key": key, "value": value, "origin": origin }));
}

/// Simpan lalu siarkan.
pub fn set_and_emit(app: &AppHandle, key: &str, value: Value, origin: &str) {
    if let Some(st) = app.try_state::<Arc<Store>>() {
        st.set(key, value.clone());
    }
    emit_changed(app, key, value, origin);
}

#[tauri::command]
pub fn state_get(store: State<Arc<Store>>) -> Value {
    store.all()
}

#[tauri::command]
pub fn state_set(app: AppHandle, store: State<Arc<Store>>, key: String, value: Value, origin: String) {
    store.set(&key, value.clone());
    if key == "settings" {
        crate::sync_dock_from_settings(&app, &value);
    }
    emit_changed(&app, &key, value, &origin);
}
