//! Penyimpanan keadaan aplikasi (satu berkas JSON) dan penyiaran perubahan ke semua jendela.
//!
//! Frontend memakai `state_get` (sekali, saat jendela dibuka) dan `state_set` (tiap perubahan).
//! Setiap perubahan disiarkan sebagai event `state-changed {key,value,origin}`.
//! Rahasia (token bot, token Google) disimpan terpisah dan terenkripsi di `secrets.dat`
//! (lihat `rahasia.rs`) dan TIDAK pernah dikirim ke tampilan.

use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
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
    /// Nomor perubahan; thread latar tidur di sini sampai ada perubahan (tidak bangun sia-sia).
    rev: Mutex<u64>,
    bell: Condvar,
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

type Secrets = HashMap<String, String>;

fn read_secrets(path: &PathBuf) -> Option<Secrets> {
    fs::read(path).ok().and_then(|b| crate::rahasia::dpapi(&b, false)).and_then(|b| serde_json::from_slice(&b).ok())
}

/// Simpan terenkripsi, lalu dibaca ulang. `false` = gagal; berkas lama tidak dianggap tergantikan.
fn save_secrets(path: &PathBuf, s: &Secrets) -> bool {
    let Some(enc) = serde_json::to_vec(s).ok().and_then(|b| crate::rahasia::dpapi(&b, true)) else { return false };
    write_atomic(path, &enc);
    read_secrets(path).as_ref() == Some(s)
}

/// Baca rahasia. `secrets.json` (teks biasa, versi 0.24 ke bawah) dipindah ke berkas terenkripsi
/// dan baru dihapus setelah berkas terenkripsi terbukti bisa dibaca kembali.
fn load_secrets(path: &PathBuf) -> Secrets {
    let old = path.with_extension("json");
    let mut s = read_secrets(path);
    if s.is_none() && path.exists() {
        // tidak bisa dibuka (disalin dari laptop/akun lain): sisihkan, jangan ditimpa diam-diam
        let _ = fs::rename(path, path.with_extension("rusak"));
    }
    if let Some(plain) = fs::read(&old).ok().and_then(|b| serde_json::from_slice::<Secrets>(&b).ok()) {
        // yang terenkripsi lebih baru; dari berkas lama hanya diambil yang belum ada
        let mut m = plain;
        m.extend(s.take().unwrap_or_default());
        if save_secrets(path, &m) {
            let _ = fs::remove_file(&old);
        }
        return m;
    }
    s.unwrap_or_default()
}

impl Store {
    /// Muat dari disk dan jalankan penyimpan latar (menulis paling lambat 1,5 dtk setelah perubahan).
    pub fn load(app: &AppHandle) -> Arc<Store> {
        let dir = data_dir(app);
        let path = dir.join("state.json");
        let secrets_path = dir.join("secrets.dat");
        let read = |p: &PathBuf| fs::read_to_string(p).ok();
        // bila berkas utama rusak (mati listrik saat menulis), coba salinan cadangan
        let data = read(&path)
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .or_else(|| read(&path.with_extension("bak")).and_then(|s| serde_json::from_str::<Value>(&s).ok()))
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let secrets = load_secrets(&secrets_path);
        let st = Arc::new(Store { path, secrets_path, data: Mutex::new(data), secrets: Mutex::new(secrets), dirty: AtomicBool::new(false), rev: Mutex::new(0), bell: Condvar::new() });
        let bg = st.clone();
        let _ = std::thread::Builder::new().name("dc-simpan".into()).stack_size(256 * 1024).spawn(move || {
            let mut seen = 0;
            loop {
                seen = bg.wait_change(seen, None);
                std::thread::sleep(Duration::from_millis(1500)); // kumpulkan perubahan beruntun
                bg.flush();
            }
        });
        st
    }

    pub fn get(&self, key: &str) -> Value {
        self.data.lock().unwrap_or_else(|e| e.into_inner()).get(key).cloned().unwrap_or(Value::Null)
    }

    /// Baca nilai tanpa menyalinnya. Pakai ini di kode yang sering berjalan.
    pub fn with<T>(&self, key: &str, f: impl FnOnce(&Value) -> T) -> T {
        f(self.data.lock().unwrap_or_else(|e| e.into_inner()).get(key).unwrap_or(&Value::Null))
    }

    /// Isi untuk jendela `label` sebagai teks JSON (langsung dari data asli, tanpa salinan).
    /// Data besar hanya dikirim ke jendela yang memakainya: bilah (mesin sinkron) menerima
    /// semuanya; jendela lain mengambil data alat dan riwayat clipboard lewat `state_get_key`.
    pub fn snapshot(&self, label: &str) -> String {
        let d = self.data.lock().unwrap_or_else(|e| e.into_inner());
        let full = matches!(label, "main" | "settings"); // bilah: sinkron · pengaturan: ekspor cadangan
        let view: std::collections::BTreeMap<&String, &Value> = d.iter().filter(|(k, _)| full || !is_lazy(k)).collect();
        serde_json::to_string(&view).unwrap_or_else(|_| "{}".into())
    }

    /// Ukuran tiap kunci (byte JSON), terbesar dulu — untuk Laporan diagnostik.
    pub fn sizes(&self) -> Vec<(String, usize)> {
        let d = self.data.lock().unwrap_or_else(|e| e.into_inner());
        let mut v: Vec<(String, usize)> = d.iter().map(|(k, x)| (k.clone(), json_len(x))).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        v
    }

    fn touch(&self) {
        self.dirty.store(true, Ordering::SeqCst);
        *self.rev.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.bell.notify_all();
    }

    /// Tidur sampai ada perubahan setelah `seen` (atau `max` habis). Mengembalikan nomor terbaru.
    pub fn wait_change(&self, seen: u64, max: Option<Duration>) -> u64 {
        let g = self.rev.lock().unwrap_or_else(|e| e.into_inner());
        match max {
            None => *self.bell.wait_while(g, |r| *r == seen).unwrap_or_else(|e| e.into_inner()),
            Some(d) => *self.bell.wait_timeout_while(g, d, |r| *r == seen).unwrap_or_else(|e| e.into_inner()).0,
        }
    }

    pub fn set(&self, key: &str, value: Value) {
        let mut d = self.data.lock().unwrap_or_else(|e| e.into_inner());
        if value.is_null() {
            d.remove(key);
        } else {
            d.insert(key.to_string(), value);
        }
        drop(d);
        self.touch();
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
        drop(d);
        self.touch();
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
        // tulis langsung dari data asli ke berkas: tanpa menyalin seluruh isi di RAM
        let tmp = self.path.with_extension("tmp");
        let ok = {
            let d = self.data.lock().unwrap_or_else(|e| e.into_inner());
            fs::File::create(&tmp).is_ok_and(|f| {
                let mut w = std::io::BufWriter::with_capacity(64 * 1024, f);
                serde_json::to_writer(&mut w, &*d).is_ok() && std::io::Write::flush(&mut w).is_ok()
            })
        };
        if !ok {
            let _ = fs::remove_file(&tmp);
            self.dirty.store(true, Ordering::SeqCst); // coba lagi pada penyimpanan berikutnya
            return;
        }
        if self.path.exists() {
            let _ = fs::copy(&self.path, self.path.with_extension("bak"));
        }
        if fs::rename(&tmp, &self.path).is_err() {
            let _ = fs::copy(&tmp, &self.path);
            let _ = fs::remove_file(&tmp);
        }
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
            s.clone()
        };
        if !save_secrets(&self.secrets_path, &snapshot) {
            eprintln!("rahasia tidak bisa disimpan");
        }
    }
}

/// Data yang bisa besar dan hanya dipakai jendela tertentu.
pub fn is_lazy(key: &str) -> bool {
    key.starts_with("ext:") || key == "clipHistory"
}

/// Panjang JSON tanpa benar-benar membuat teksnya.
fn json_len(v: &Value) -> usize {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0 += b.len();
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut c = Count(0);
    let _ = serde_json::to_writer(&mut c, v);
    c.0
}

/// Siarkan perubahan ke jendela lain (pengirim sudah tahu isinya, jadi dilewati).
pub fn emit_changed(app: &AppHandle, key: &str, value: Value, origin: &str) {
    let _ = app.emit_filter("state-changed", json!({ "key": key, "value": value, "origin": origin }), |t| match t {
        tauri::EventTarget::Window { label } | tauri::EventTarget::Webview { label } | tauri::EventTarget::WebviewWindow { label } => label != origin && !(label == "dock" && is_lazy(key)),
        _ => true,
    });
}

/// Simpan lalu siarkan.
pub fn set_and_emit(app: &AppHandle, key: &str, value: Value, origin: &str) {
    if let Some(st) = app.try_state::<Arc<Store>>() {
        st.set(key, value.clone());
    }
    emit_changed(app, key, value, origin);
}

/// Seluruh keadaan untuk jendela yang baru dibuka (lihat `Store::snapshot`).
#[tauri::command]
pub fn state_get(window: tauri::WebviewWindow, store: State<Arc<Store>>) -> tauri::ipc::Response {
    tauri::ipc::Response::new(store.snapshot(window.label()))
}

/// Satu kunci (untuk data yang tidak ikut `state_get`).
#[tauri::command]
pub fn state_get_key(store: State<Arc<Store>>, key: String) -> Value {
    store.get(&key)
}

#[tauri::command]
pub fn state_set(app: AppHandle, store: State<Arc<Store>>, key: String, value: Value, origin: String) {
    store.set(&key, value.clone());
    if key == "settings" {
        crate::sync_dock_from_settings(&app, &value);
    }
    emit_changed(&app, &key, value, &origin);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(dir: &std::path::Path) -> Arc<Store> {
        Arc::new(Store { path: dir.join("state.json"), secrets_path: dir.join("secrets.dat"), data: Mutex::new(Map::new()), secrets: Mutex::new(HashMap::new()), dirty: AtomicBool::new(false), rev: Mutex::new(0), bell: Condvar::new() })
    }

    #[test]
    fn jendela_kecil_tidak_menerima_data_besar() {
        let d = std::env::temp_dir().join("dc-store-a");
        let _ = fs::create_dir_all(&d);
        let s = mk(&d);
        s.set("settings", json!({ "side": "left" }));
        s.set("ext:catatan", json!({ "isi": "x".repeat(500_000) }));
        s.set("clipHistory", json!([{ "text": "y".repeat(100_000) }]));
        let (full, small) = (s.snapshot("main"), s.snapshot("panel"));
        assert!(full.len() > 600_000 && small.len() < 100, "{} {}", full.len(), small.len());
        assert_eq!(serde_json::from_str::<Value>(&small).unwrap()["settings"]["side"], "left");
        assert_eq!(s.sizes()[0].0, "ext:catatan");
    }

    #[test]
    fn simpan_dan_cadangan() {
        let d = std::env::temp_dir().join("dc-store-b");
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let s = mk(&d);
        s.set("a", json!(1));
        s.flush();
        s.set("a", json!(2));
        s.flush();
        let rd = |n: &str| serde_json::from_str::<Value>(&fs::read_to_string(d.join(n)).unwrap()).unwrap();
        assert_eq!(rd("state.json")["a"], 2);
        assert_eq!(rd("state.bak")["a"], 1);
        assert!(!d.join("state.tmp").exists());
    }

    #[test]
    fn rahasia_lama_dipindah_terenkripsi() {
        let d = std::env::temp_dir().join("dc-store-c");
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let (dat, old) = (d.join("secrets.dat"), d.join("secrets.json"));
        fs::write(&old, r#"{"tg_token":"123:RAHASIA","google_refresh":"g"}"#).unwrap();
        let s = load_secrets(&dat);
        assert_eq!(s["tg_token"], "123:RAHASIA");
        assert!(!old.exists() && dat.exists(), "teks biasa dihapus setelah pindah");
        assert_eq!(load_secrets(&dat), s);
        #[cfg(windows)]
        assert!(!fs::read(&dat).unwrap().windows(7).any(|w| w == b"RAHASIA"));
        // turun ke versi lama lalu naik lagi: yang terenkripsi menang, yang baru di berkas lama ikut
        fs::write(&old, r#"{"tg_token":"lama","lan_id":"x"}"#).unwrap();
        let s = load_secrets(&dat);
        assert_eq!((s["tg_token"].as_str(), s["lan_id"].as_str()), ("123:RAHASIA", "x"));
        // berkas rusak disisihkan, bukan ditimpa
        fs::write(&dat, b"\x00bukan").unwrap();
        assert!(load_secrets(&dat).is_empty());
        assert!(d.join("secrets.rusak").exists());
    }

    #[test]
    fn menunggu_perubahan() {
        let s = mk(&std::env::temp_dir());
        assert_eq!(s.wait_change(0, Some(Duration::from_millis(5))), 0);
        let s2 = s.clone();
        let t = std::thread::spawn(move || s2.wait_change(0, Some(Duration::from_secs(5))));
        s.set("x", json!(1));
        assert_eq!(t.join().unwrap(), 1);
    }
}
