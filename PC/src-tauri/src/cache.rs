//! Cache berbatas. Semua gambar kecil (ikon, thumbnail galeri, tangkapan layar Shop) lewat sini,
//! supaya pemakaian RAM punya batas pasti berapa pun lamanya aplikasi menyala.
//!
//! - `Lru`: di RAM, dibatasi jumlah BYTE (bukan jumlah butir); yang paling lama tak dipakai keluar dulu.
//! - `Disk`: di folder cache aplikasi, dibatasi ukuran total; foto yang sudah pernah dirender
//!   tidak diunduh atau dirender ulang walau aplikasi dibuka lagi.

use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, SystemTime},
};

use tauri::{AppHandle, Manager};

struct Inner {
    map: HashMap<String, (u64, String)>,
    bytes: usize,
    tick: u64,
}

pub struct Lru {
    inner: Mutex<Inner>,
    max: usize,
}

impl Lru {
    pub fn new(max_bytes: usize) -> Lru {
        Lru { inner: Mutex::new(Inner { map: HashMap::new(), bytes: 0, tick: 0 }), max: max_bytes }
    }

    pub fn get(&self, k: &str) -> Option<String> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.tick += 1;
        let t = g.tick;
        g.map.get_mut(k).map(|e| {
            e.0 = t;
            e.1.clone()
        })
    }

    pub fn put(&self, k: &str, v: String) {
        // butir raksasa tidak disimpan: ia akan mengusir semua yang lain
        if v.len() > self.max / 4 {
            return;
        }
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.tick += 1;
        let t = g.tick;
        g.bytes += v.len() + k.len();
        if let Some((_, old)) = g.map.insert(k.to_string(), (t, v)) {
            g.bytes -= old.len() + k.len();
        }
        while g.bytes > self.max {
            let Some(old) = g.map.iter().min_by_key(|(_, (t, _))| *t).map(|(k, _)| k.clone()) else { break };
            if let Some((_, v)) = g.map.remove(&old) {
                g.bytes -= v.len() + old.len();
            }
        }
    }

    pub fn clear(&self) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.map = HashMap::new();
        g.bytes = 0;
    }

    pub fn bytes(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).bytes
    }
}

/// Batas total cache di disk.
const DISK_MAX: u64 = 300 * 1024 * 1024;

fn dir(app: &AppHandle, kind: &str) -> Option<PathBuf> {
    let d = app.path().app_cache_dir().ok()?.join("foto").join(kind);
    fs::create_dir_all(&d).ok()?;
    Some(d)
}

fn name(key: &str) -> String {
    crate::ext::sha256_hex(key.as_bytes())[..32].to_string()
}

/// Ambil dari disk. `kind` = subfolder ("thumb", "cetak", …).
pub fn disk_get(app: &AppHandle, kind: &str, key: &str) -> Option<Vec<u8>> {
    let p = dir(app, kind)?.join(name(key));
    let b = fs::read(&p).ok().filter(|b| !b.is_empty())?;
    // tandai baru dipakai (paling sering sekali sehari) supaya tidak ikut terbuang
    if let Ok(f) = fs::File::options().append(true).open(&p) {
        if f.metadata().and_then(|m| m.modified()).map(|t| t.elapsed().unwrap_or_default() > Duration::from_secs(86400)).unwrap_or(false) {
            let _ = f.set_modified(SystemTime::now());
        }
    }
    Some(b)
}

pub fn disk_put(app: &AppHandle, kind: &str, key: &str, data: &[u8]) {
    let Some(d) = dir(app, kind) else { return };
    let p = d.join(name(key));
    let tmp = d.join(format!("{}.{:?}.tmp", name(key), std::thread::current().id()).replace(['(', ')'], ""));
    if fs::write(&tmp, data).is_ok() && fs::rename(&tmp, &p).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

fn walk(app: &AppHandle) -> Vec<(SystemTime, u64, PathBuf)> {
    let Some(root) = app.path().app_cache_dir().ok().map(|d| d.join("foto")) else { return vec![] };
    let mut v = Vec::new();
    for k in fs::read_dir(root).into_iter().flatten().flatten() {
        for f in fs::read_dir(k.path()).into_iter().flatten().flatten() {
            if let Ok(m) = f.metadata() {
                v.push((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), f.path()));
            }
        }
    }
    v
}

pub fn disk_size(app: &AppHandle) -> u64 {
    walk(app).iter().map(|x| x.1).sum()
}

/// Buang berkas terlama sampai cache kembali di bawah batas (dipanggil sekali saat mulai).
pub fn disk_prune(app: &AppHandle) {
    let mut v = walk(app);
    let mut total: u64 = v.iter().map(|x| x.1).sum();
    if total <= DISK_MAX {
        return;
    }
    v.sort_by_key(|x| x.0);
    for (_, n, p) in v {
        if total <= DISK_MAX * 8 / 10 {
            break;
        }
        if fs::remove_file(p).is_ok() {
            total -= n;
        }
    }
}

pub fn disk_clear(app: &AppHandle) {
    if let Ok(d) = app.path().app_cache_dir() {
        let _ = fs::remove_dir_all(d.join("foto"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_menjaga_batas_byte() {
        let c = Lru::new(1000);
        for i in 0..100 {
            c.put(&format!("k{i:02}"), "x".repeat(97));
        }
        assert!(c.bytes() <= 1000, "{}", c.bytes());
        assert!(c.get("k00").is_none());
        assert!(c.get("k99").is_some());
    }

    #[test]
    fn lru_yang_dipakai_bertahan() {
        let c = Lru::new(300);
        c.put("a", "x".repeat(70));
        c.put("b", "x".repeat(70));
        c.put("c", "x".repeat(70));
        c.put("d", "x".repeat(70));
        assert!(c.get("a").is_some());
        c.put("e", "x".repeat(70));
        assert!(c.get("a").is_some() && c.get("b").is_none());
        c.put("besar", "x".repeat(200));
        assert!(c.get("besar").is_none());
        c.put("a", "y".into());
        c.clear();
        assert_eq!(c.bytes(), 0);
    }
}
