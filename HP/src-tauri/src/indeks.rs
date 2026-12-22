//! Indeks TeCloud versi 2: dipecah menjadi beberapa berkas kecil (dipadatkan gzip).
//!
//! Berkas ini SAMA PERSIS di PC dan HP; ubah keduanya bersamaan.
//!
//! Versi 1 menulis seluruh galeri dan data sinkron dalam satu JSON, jadi mencentang satu to-do
//! ikut mengirim ulang ribuan catatan foto. Versi 2:
//! - pesan yang di-pin tetap `tecloud-index.json`, isinya hanya daftar kecil: folder, titipan HP,
//!   cadangan, pengaturan enkripsi, dan `parts` (nama pecahan → pesan, berkas, sidik jari);
//! - `g0`, `g1`, … galeri, tiap pecahan memuat 2.000 nomor pesan;
//! - `s00` … data sinkron, dibagi menurut sidik jari kunci unitnya;
//! - hanya pecahan yang isinya berubah yang dikirim atau diunduh.
//!
//! Galeri dan data yang masih kecil tetap versi 1, supaya DeckCraft lama tetap bisa membacanya.
//! DeckCraft lama yang menulis ke versi 2 mempertahankan `parts` dan menambah `items`/`sb.u`
//! di daftar; saat dibaca, tambahan itu digabung kembali. Tidak ada data yang hilang.

use std::{
    collections::BTreeMap,
    io::{Read, Write},
};

use serde_json::{json, Map, Value};

/// Mulai dipecah saat indeks versi 1 melewati ukuran ini.
pub const SPLIT_AT: usize = 200 * 1024;
const PER_GALLERY: i64 = 2000;
const SYNC_PARTS: u64 = 16;
const MAX_PART: u64 = 64 * 1024 * 1024;

pub struct Part {
    pub name: String,
    pub hash: String,
    /// JSON yang sudah dipadatkan.
    pub gz: Vec<u8>,
}

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, x| (h ^ *x as u64).wrapping_mul(0x0100_0000_01b3))
}

fn digest(b: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(b).iter().take(16).map(|x| format!("{x:02x}")).collect()
}

/// Nama berkas pecahan di grup. Berkas berpola ini tidak pernah masuk galeri.
pub fn file_name(part: &str) -> String {
    format!("tecloud-bagian-{part}.json.gz")
}

pub fn is_part_file(name: &str) -> bool {
    name.starts_with("tecloud-bagian-") || name.starts_with("tecloud-index-lama")
}

/// Perlu dipecah: sudah versi 2, atau versi 1 yang sudah besar.
pub fn wants_split(v: &Value, size_v1: usize) -> bool {
    v["parts"].is_object() || size_v1 > SPLIT_AT
}

fn pack(name: String, v: &Value, keep: &mut BTreeMap<String, String>, old: &Value, out: &mut Vec<Part>) -> Result<(), String> {
    let raw = serde_json::to_vec(v).map_err(|e| e.to_string())?;
    let hash = digest(&raw);
    if old[&name]["h"].as_str() != Some(hash.as_str()) {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(&raw).map_err(|e| e.to_string())?;
        out.push(Part { name: name.clone(), hash: hash.clone(), gz: e.finish().map_err(|e| e.to_string())? });
    }
    keep.insert(name, hash);
    Ok(())
}

/// Pecah indeks utuh → (daftar untuk di-pin, pecahan yang berubah dan perlu dikirim).
/// `parts` di daftar sudah memuat pecahan yang tidak berubah; yang baru ditambahkan pemanggil.
pub fn split(v: &Value) -> Result<(Value, Vec<Part>), String> {
    let old = &v["parts"];
    let (mut keep, mut out) = (BTreeMap::new(), Vec::new());

    let mut g: BTreeMap<i64, Vec<&Value>> = BTreeMap::new();
    for i in v["items"].as_array().map(Vec::as_slice).unwrap_or_default() {
        g.entry(i["m"].as_i64().unwrap_or(0).max(0) / PER_GALLERY).or_default().push(i);
    }
    for (n, l) in g {
        pack(format!("g{n}"), &json!(l), &mut keep, old, &mut out)?;
    }
    let mut s: BTreeMap<u64, Map<String, Value>> = BTreeMap::new();
    if let Some(u) = v["sb"]["u"].as_object() {
        for (k, x) in u {
            s.entry(fnv(k.as_bytes()) % SYNC_PARTS).or_default().insert(k.clone(), x.clone());
        }
    }
    for (n, m) in s {
        pack(format!("s{n:02}"), &Value::Object(m), &mut keep, old, &mut out)?;
    }

    let mut head = Map::new();
    if let Some(o) = v.as_object() {
        for (k, x) in o.iter().filter(|(k, _)| !matches!(k.as_str(), "items" | "sb" | "parts")) {
            head.insert(k.clone(), x.clone());
        }
    }
    let mut sb = Map::new();
    if let Some(o) = v["sb"].as_object() {
        for (k, x) in o.iter().filter(|(k, _)| *k != "u") {
            sb.insert(k.clone(), x.clone());
        }
    }
    sb.insert("u".into(), json!({}));
    head.insert("tecloud".into(), json!(2));
    head.insert("items".into(), json!([]));
    head.insert("sb".into(), Value::Object(sb));
    let same: Map<String, Value> = keep.keys().filter(|n| !out.iter().any(|p| p.name == **n)).map(|n| (n.clone(), old[n].clone())).collect();
    head.insert("parts".into(), Value::Object(same));
    Ok((Value::Object(head), out))
}

fn unpack(gz: &[u8], hash: &str) -> Result<Value, String> {
    let mut raw = Vec::new();
    flate2::read::GzDecoder::new(gz).take(MAX_PART).read_to_end(&mut raw).map_err(|_| "Bagian indeks rusak".to_string())?;
    if digest(&raw) != hash {
        return Err("Bagian indeks rusak".into());
    }
    serde_json::from_slice(&raw).map_err(|_| "Bagian indeks rusak".to_string())
}

/// Catatan satu pecahan yang baru dikirim; versi sebelumnya disimpan sebagai cadangan.
pub fn entry(msg: i64, file_id: &str, hash: &str, before: &Value) -> Value {
    let mut e = json!({ "m": msg, "f": file_id, "h": hash });
    if before["f"].is_string() {
        e["b"] = json!({ "f": before["f"], "h": before["h"] });
    }
    e
}

/// Satukan lagi daftar + pecahan menjadi indeks utuh. `get(nama, sidik jari, file_id)` mengambil isi
/// yang masih padat. Bila satu pecahan gagal, seluruh pembacaan gagal: indeks yang tidak lengkap
/// tidak boleh dianggap sah, karena bisa ditulis balik dan menghapus isinya.
pub fn join(mut head: Value, mut get: impl FnMut(&str, &str, &str) -> Result<Vec<u8>, String>, merge: impl Fn(&mut Value, &Value) -> bool) -> Result<Value, String> {
    let Some(parts) = head["parts"].as_object().cloned() else { return Ok(head) };
    let (mut items, mut units) = (Vec::new(), Map::new());
    for (name, p) in &parts {
        let mut one = |p: &Value| {
            let hash = p["h"].as_str().unwrap_or("");
            unpack(&get(name, hash, p["f"].as_str().unwrap_or(""))?, hash)
        };
        // berkasnya hilang dari Telegram: pakai versi sebelumnya (bukan bila hanya sedang offline)
        let v = match one(p) {
            Err(e) if !e.starts_with("OFFLINE") && p["b"].is_object() => one(&p["b"]).map_err(|_| e)?,
            r => r?,
        };
        match v {
            Value::Array(l) if name.starts_with('g') => items.extend(l),
            Value::Object(m) if name.starts_with('s') => units.extend(m),
            _ => return Err("Bagian indeks rusak".into()),
        }
    }
    items.sort_by_key(|i| i["m"].as_i64().unwrap_or(0));
    // tambahan dari DeckCraft lama yang menulis langsung ke daftar
    let have: std::collections::HashSet<i64> = items.iter().filter_map(|i| i["m"].as_i64()).collect();
    if let Some(l) = head["items"].as_array() {
        items.extend(l.iter().filter(|i| i["m"].as_i64().is_some_and(|m| !have.contains(&m))).cloned());
    }
    let extra = json!({ "u": head["sb"]["u"].clone() });
    if !head["sb"].is_object() {
        head["sb"] = json!({});
    }
    head["sb"]["u"] = Value::Object(units);
    if extra["u"].as_object().is_some_and(|o| !o.is_empty()) {
        merge(&mut head["sb"], &extra);
    }
    head["items"] = json!(items);
    Ok(head)
}

/// Simpanan lokal pecahan (menurut sidik jari), supaya yang tidak berubah tidak diunduh lagi.
#[derive(Default)]
pub struct Cache(std::sync::OnceLock<std::path::PathBuf>);

impl Cache {
    pub fn at(&self, dir: std::path::PathBuf) {
        let _ = self.0.set(dir);
    }
    fn path(&self, hash: &str) -> Option<std::path::PathBuf> {
        let ok = !hash.is_empty() && hash.len() <= 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        self.0.get().filter(|_| ok).map(|d| d.join(format!("{hash}.gz")))
    }
    pub fn get(&self, hash: &str) -> Option<Vec<u8>> {
        std::fs::read(self.path(hash)?).ok()
    }
    pub fn put(&self, hash: &str, gz: &[u8]) {
        let Some(p) = self.path(hash) else { return };
        let _ = p.parent().map(std::fs::create_dir_all);
        let tmp = p.with_extension("tmp");
        if std::fs::write(&tmp, gz).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
    /// Buang pecahan yang tidak lagi dipakai daftar `parts`.
    pub fn prune(&self, parts: &Value) {
        let keep: Vec<&str> = parts.as_object().map(|o| o.values().filter_map(|p| p["h"].as_str()).collect()).unwrap_or_default();
        let Some(l) = self.0.get().and_then(|d| std::fs::read_dir(d).ok()) else { return };
        for e in l.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if !keep.iter().any(|h| n.strip_suffix(".gz") == Some(h)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn big() -> Value {
        let items: Vec<Value> = (1..=5000).map(|m| json!({ "m": m, "n": format!("Foto {m}.jpg"), "f": format!("BQACAgUAAx{m:0>40}"), "dir": "Proyek/45%" })).collect();
        let u: Map<String, Value> = (0..300).map(|i| (format!("todos#{i}"), json!({ "at": i, "h": "x", "v": { "text": format!("tugas {i}") } }))).collect();
        json!({ "tecloud": 1, "chat": -1, "items": items, "folders": [{ "name": "Proyek" }], "inbox": [], "backups": [{ "m": 3 }], "sb": { "u": u, "enc": { "salt": "g" } } })
    }

    /// Kirim pecahan ke "awan" tiruan dan lengkapi daftarnya.
    fn put(v: &Value, cloud: &mut HashMap<String, Vec<u8>>) -> (Value, Vec<String>) {
        let (mut head, parts) = split(v).unwrap();
        let mut sent = vec![];
        for p in parts {
            cloud.insert(p.hash.clone(), p.gz);
            head["parts"][&p.name] = entry(1, &p.hash, &p.hash, &v["parts"][&p.name]);
            sent.push(p.name);
        }
        (head, sent)
    }
    fn get(head: &Value, cloud: &HashMap<String, Vec<u8>>) -> Result<Value, String> {
        join(head.clone(), |_, h, _| cloud.get(h).cloned().ok_or("OFFLINE".into()), |_, _| false)
    }

    #[test]
    fn utuh_setelah_dipecah_dan_disatukan() {
        let (v, mut cloud) = (big(), HashMap::new());
        let (head, sent) = put(&v, &mut cloud);
        assert_eq!(sent.iter().filter(|n| n.starts_with('g')).count(), 3);
        let r = get(&head, &cloud).unwrap();
        for k in ["items", "folders", "inbox", "backups", "sb", "chat"] {
            assert_eq!(r[k], v[k], "{k}");
        }
        let (a, b) = (serde_json::to_vec(&v).unwrap().len(), serde_json::to_vec(&head).unwrap().len());
        assert!(b * 20 < a, "daftar {b} byte, versi 1 {a} byte");
    }

    #[test]
    fn hanya_yang_berubah_dikirim() {
        let mut cloud = HashMap::new();
        let (head, _) = put(&big(), &mut cloud);
        let mut v = get(&head, &cloud).unwrap();
        assert_eq!(put(&v, &mut cloud).1.len(), 0, "tidak ada perubahan, tidak ada kiriman");
        v["sb"]["u"]["todos#7"]["v"]["text"] = json!("baru");
        v["items"][4999]["fav"] = json!(true);
        let (head, sent) = put(&v, &mut cloud);
        assert_eq!(sent.len(), 2, "{sent:?}");
        let r = get(&head, &cloud).unwrap();
        assert_eq!((&r["sb"]["u"]["todos#7"]["v"]["text"], &r["items"][4999]["fav"]), (&json!("baru"), &json!(true)));
        // semua unit di satu pecahan dihapus: pecahannya ikut hilang dari daftar
        v["sb"]["u"] = json!({});
        let (head, _) = put(&v, &mut cloud);
        assert!(!head["parts"].as_object().unwrap().keys().any(|k| k.starts_with('s')));
    }

    #[test]
    fn tulisan_deckcraft_lama_digabung() {
        let mut cloud = HashMap::new();
        let (mut head, _) = put(&big(), &mut cloud);
        head["items"] = json!([{ "m": 9001, "n": "baru.jpg" }, { "m": 5, "n": "salinan" }]);
        head["sb"]["u"] = json!({ "todos#hp": { "at": 1 } });
        let r = join(head, |_, h, _| Ok(cloud[h].clone()), |d, s| {
            d["u"]["todos#hp"] = s["u"]["todos#hp"].clone();
            true
        })
        .unwrap();
        assert_eq!(r["items"].as_array().unwrap().len(), 5001);
        assert_eq!(r["items"][4]["n"], "Foto 5.jpg");
        assert_eq!(r["sb"]["u"].as_object().unwrap().len(), 301);
    }

    #[test]
    fn bagian_hilang_atau_rusak_ditolak() {
        let mut cloud = HashMap::new();
        let (head, _) = put(&big(), &mut cloud);
        let k = head["parts"]["g1"]["h"].as_str().unwrap().to_string();
        let ok = cloud.insert(k.clone(), b"rusak".to_vec()).unwrap();
        assert!(get(&head, &cloud).is_err());
        cloud.remove(&k);
        assert_eq!(get(&head, &cloud).unwrap_err(), "OFFLINE");
        cloud.insert(k.clone(), ok);
        let mut v = get(&head, &cloud).unwrap();
        // versi terbaru hilang dari Telegram: versi sebelumnya dipakai, dan dikirim ulang nanti
        v["items"][2500]["fav"] = json!(true);
        let (head, _) = put(&v, &mut cloud);
        cloud.insert(head["parts"]["g1"]["h"].as_str().unwrap().into(), vec![]);
        let r = get(&head, &cloud).unwrap();
        assert!(r["items"][2500]["fav"].is_null() && r["items"].as_array().unwrap().len() == 5000);
        assert_eq!(split(&r).unwrap().1.len(), 1);
    }

    #[test]
    fn kecil_tetap_versi_satu() {
        assert!(!wants_split(&json!({ "items": [] }), 5_000));
        assert!(wants_split(&json!({}), SPLIT_AT + 1));
        assert!(wants_split(&json!({ "parts": {} }), 0));
        assert!(is_part_file(&file_name("g0")) && !is_part_file("laporan.json.gz"));
    }
}
