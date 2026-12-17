//! Penyimpanan data terpusat (satu file JSON) yang dipakai bersama oleh semua
//! jendela. Setiap perubahan disiarkan lewat event "state-changed".

use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use serde::Serialize;
use serde_json::{Map, Value};
use tauri::{AppHandle, Emitter, Manager};

pub struct Store {
    data: Mutex<Value>,
    path: PathBuf,
    dirty: AtomicBool,
    writing: Mutex<()>,
}

#[derive(Serialize, Clone)]
pub struct Changed {
    pub key: String,
    pub value: Value,
    pub origin: String,
}

impl Store {
    pub fn load(app: &AppHandle) -> Arc<Store> {
        let dir = app
            .path()
            .app_config_dir()
            .unwrap_or_else(|_| std::env::temp_dir().join("slide-bar"));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("state.json");
        // Coba file utama, lalu cadangan terakhir yang utuh (bila laptop mati mendadak
        // saat sedang menyimpan), supaya pengaturan tidak kembali ke awal.
        let read = |p: &PathBuf| {
            fs::read_to_string(p)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .filter(|v| v.as_object().map(|o| !o.is_empty()).unwrap_or(false))
        };
        let data = read(&path)
            .or_else(|| read(&path.with_extension("json.bak")))
            .or_else(|| read(&path.with_extension("json.tmp")))
            .unwrap_or_else(|| Value::Object(Map::new()));
        let store = Arc::new(Store { data: Mutex::new(data), path, dirty: AtomicBool::new(false), writing: Mutex::new(()) });

        // Penyimpan latar: tulis ke disk paling cepat tiap 0,8 detik bila ada perubahan.
        let s = store.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(800));
            s.flush();
        });
        store
    }

    pub fn snapshot(&self) -> Value {
        self.data.lock().unwrap().clone()
    }

    pub fn get(&self, key: &str) -> Value {
        self.data.lock().unwrap().get(key).cloned().unwrap_or(Value::Null)
    }

    pub fn set(&self, key: &str, value: Value) {
        if let Some(obj) = self.data.lock().unwrap().as_object_mut() {
            obj.insert(key.to_string(), value);
        }
        self.dirty.store(true, Ordering::SeqCst);
    }

    /// Ubah satu kunci lewat closure, lalu kembalikan nilai barunya.
    pub fn update(&self, key: &str, f: impl FnOnce(&mut Value)) -> Value {
        let mut guard = self.data.lock().unwrap();
        let obj = guard.as_object_mut().expect("state harus objek");
        let entry = obj.entry(key.to_string()).or_insert(Value::Null);
        f(entry);
        let out = entry.clone();
        drop(guard);
        self.dirty.store(true, Ordering::SeqCst);
        out
    }

    /// Simpan sekarang juga (dipakai saat Windows dimatikan).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn flush_now(&self) {
        self.dirty.store(true, Ordering::SeqCst);
        self.flush();
    }

    pub fn flush(&self) {
        if !self.dirty.swap(false, Ordering::SeqCst) {
            return;
        }
        let _guard = self.writing.lock().unwrap();
        let text = match serde_json::to_string(&*self.data.lock().unwrap()) {
            Ok(t) => t,
            Err(_) => return,
        };
        // Tulis ke file sementara, pastikan benar-benar tersimpan di disk (sync),
        // simpan versi sebelumnya sebagai cadangan, baru ganti file utama.
        let tmp = self.path.with_extension("json.tmp");
        let bak = self.path.with_extension("json.bak");
        let ok = (|| -> std::io::Result<()> {
            use std::io::Write;
            let mut f = fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            Ok(())
        })()
        .is_ok();
        if ok {
            if self.path.exists() {
                let _ = fs::copy(&self.path, &bak);
            }
            if fs::rename(&tmp, &self.path).is_err() {
                self.dirty.store(true, Ordering::SeqCst);
            }
        } else {
            self.dirty.store(true, Ordering::SeqCst);
        }
    }
}

/// Simpan nilai dan beri tahu semua jendela.
pub fn set_and_emit(app: &AppHandle, key: &str, value: Value, origin: &str) {
    let store = app.state::<Arc<Store>>();
    store.set(key, value.clone());
    let _ = app.emit("state-changed", Changed { key: key.into(), value, origin: origin.into() });
}

pub fn emit_changed(app: &AppHandle, key: &str, value: Value, origin: &str) {
    let _ = app.emit("state-changed", Changed { key: key.into(), value, origin: origin.into() });
}

#[tauri::command]
pub fn state_get(store: tauri::State<'_, Arc<Store>>) -> Value {
    store.snapshot()
}

#[tauri::command]
pub fn state_set(app: AppHandle, key: String, value: Value, origin: Option<String>) {
    set_and_emit(&app, &key, value, origin.as_deref().unwrap_or(""));
    if key == "lan" {
        crate::lan::lan_config(app);
    } else if key == "phone" {
        let _ = crate::phone::phone_config(app);
    }
}
