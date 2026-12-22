//! Catatan Lapangan: foto proyek dari TeCloud atau dari laptop/HP, dan laporan harian PDF.
//! Foto yang diimpor disalin (diperkecil) ke folder data aplikasi supaya tetap ada walau file
//! aslinya dipindah. PDF disimpan di Dokumen › Slide Bar › Catatan Lapangan › <proyek>.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use base64::Engine;
use image::{imageops::FilterType, DynamicImage};
use lopdf::{dictionary, Dictionary, Document, Object, Stream};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::docs::{pdf_text, sanitize, text_width, unique_path};

type R<T> = Result<T, String>;

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn photo_dir(app: &AppHandle) -> R<PathBuf> {
    let d = app.path().app_data_dir().map_err(|e| e.to_string())?.join("lapangan");
    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

fn jpeg(img: &DynamicImage, q: u8) -> R<Vec<u8>> {
    let mut buf = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, q).encode_image(&img.to_rgb8()).map_err(|e| e.to_string())?;
    Ok(buf)
}

fn fit(img: DynamicImage, max: u32) -> DynamicImage {
    if img.width().max(img.height()) > max {
        img.resize(max, max, FilterType::Triangle)
    } else {
        img
    }
}

/// Buka gambar dan tegakkan sesuai data orientasi kamera (foto HP sering tersimpan miring).
pub fn decode(b: &[u8]) -> R<DynamicImage> {
    use image::ImageDecoder;
    let bad = |_| "Bukan gambar yang didukung".to_string();
    let mut d = image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().map_err(|e| e.to_string())?.into_decoder().map_err(bad)?;
    let o = d.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(d).map_err(bad)?;
    img.apply_orientation(o);
    Ok(img)
}

/// Kerjakan `f` untuk semua butir memakai beberapa thread; urutan hasil sama dengan masukan.
/// Jumlah thread dibatasi supaya paling banyak segitu gambar besar terbuka bersamaan di RAM.
pub fn parallel<T: Sync, U: Send>(list: &[T], f: impl Fn(&T) -> U + Sync) -> Vec<U> {
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 4).min(list.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out: std::sync::Mutex<Vec<(usize, U)>> = std::sync::Mutex::new(Vec::with_capacity(list.len()));
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(x) = list.get(i) else { break };
                let r = f(x);
                out.lock().unwrap_or_else(|e| e.into_inner()).push((i, r));
            });
        }
    });
    let mut v = out.into_inner().unwrap_or_else(|e| e.into_inner());
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

/// Foto siap pakai (diperkecil ke `max` piksel) dari cache; dibuat sekali, lalu dipakai terus.
fn sized(app: &AppHandle, r: &str, kind: &str, max: u32, q: u8) -> R<Vec<u8>> {
    if let Some(b) = crate::cache::disk_get(app, kind, r) {
        return Ok(b);
    }
    // versi cetak sudah ada? perkecil dari sana, tidak perlu mengunduh aslinya lagi
    let src = if kind == "thumb" { crate::cache::disk_get(app, "cetak", r) } else { None };
    let b = match src {
        Some(b) => b,
        None => load_ref(app, r)?,
    };
    let out = shrink(&b, max, q)?;
    crate::cache::disk_put(app, kind, r, &out);
    Ok(out)
}

/// JPEG paling besar `max` piksel. JPEG yang sudah kecil dan tegak dipakai apa adanya (tanpa dibuka).
fn shrink(b: &[u8], max: u32, q: u8) -> R<Vec<u8>> {
    if b.starts_with(&[0xFF, 0xD8]) && b.len() < max as usize * 400 && !b[..b.len().min(4096)].windows(4).any(|w| w == b"Exif") {
        if let Ok((w, h)) = image::ImageReader::with_format(std::io::Cursor::new(b), image::ImageFormat::Jpeg).into_dimensions() {
            if w.max(h) <= max {
                return Ok(b.to_vec());
            }
        }
    }
    jpeg(&fit(decode(b)?, max), q)
}

fn data_url(b: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(b))
}

/// Tanggal foto asli dari EXIF (DateTimeOriginal) → "YYYY-MM-DDTHH:MM", atau kosong.
pub fn exif_date(b: &[u8]) -> Option<String> {
    if b.len() < 12 || b[0] != 0xFF || b[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 4 < b.len() {
        if b[i] != 0xFF {
            return None;
        }
        let marker = b[i + 1];
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if marker == 0xE1 && b.get(i + 4..i + 10)? == b"Exif\0\0" {
            let t = b.get(i + 10..i + 2 + len)?;
            return exif_from_tiff(t);
        }
        if marker == 0xDA {
            return None;
        }
        i += 2 + len;
    }
    None
}

fn exif_from_tiff(t: &[u8]) -> Option<String> {
    let le = match t.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16at = |o: usize| -> Option<u16> {
        let x = t.get(o..o + 2)?;
        Some(if le { u16::from_le_bytes([x[0], x[1]]) } else { u16::from_be_bytes([x[0], x[1]]) })
    };
    let u32at = |o: usize| -> Option<u32> {
        let x = t.get(o..o + 4)?;
        Some(if le { u32::from_le_bytes([x[0], x[1], x[2], x[3]]) } else { u32::from_be_bytes([x[0], x[1], x[2], x[3]]) })
    };
    let find = |ifd: usize, tag: u16| -> Option<(u32, usize)> {
        let n = u16at(ifd)? as usize;
        for k in 0..n.min(200) {
            let e = ifd + 2 + k * 12;
            if u16at(e)? == tag {
                return Some((u32at(e + 4)?, e + 8));
            }
        }
        None
    };
    let ifd0 = u32at(4)? as usize;
    let sub = find(ifd0, 0x8769).and_then(|(_, p)| u32at(p)).map(|x| x as usize);
    let read = |ifd: usize, tag: u16| -> Option<String> {
        let (count, p) = find(ifd, tag)?;
        let off = if count > 4 { u32at(p)? as usize } else { p };
        let s = t.get(off..off + count as usize)?;
        let s = String::from_utf8_lossy(s).trim_end_matches('\0').to_string();
        // "2026:12:19 14:05:33" → "2026-12-19T14:05"
        (s.len() >= 16 && s.as_bytes()[4] == b':').then(|| format!("{}-{}-{}T{}", &s[0..4], &s[5..7], &s[8..10], &s[11..16]))
    };
    sub.and_then(|s| read(s, 0x9003)).or_else(|| read(ifd0, 0x0132))
}

// ------------------------------------------------------------------ perintah

#[tauri::command(async)]
pub fn lap(app: AppHandle, cmd: String, args: Value) -> R<Value> {
    match cmd.as_str() {
        "tg_status" => Ok(match crate::tg::lap_ready(&app) {
            Some(g) => json!({ "ok": true, "group": g }),
            None => json!({ "ok": false, "group": "" }),
        }),
        "tg_folders" => {
            let v = crate::tg::lap_index(&app)?;
            let mut map: BTreeMap<String, (u64, i64, i64, Vec<String>)> = BTreeMap::new();
            for i in v["items"].as_array().cloned().unwrap_or_default() {
                if i["k"] != "photo" || i["gone"].as_bool() == Some(true) || i["hid"].as_bool() == Some(true) {
                    continue;
                }
                let dir = i["dir"].as_str().unwrap_or("");
                if dir.is_empty() {
                    continue;
                }
                let mut parts = dir.split('/');
                let top = parts.next().unwrap_or("").to_string();
                let sub = parts.next().map(String::from);
                let d = i["d"].as_i64().unwrap_or(0);
                let e = map.entry(top).or_insert((0, i64::MAX, 0, Vec::new()));
                e.0 += 1;
                e.1 = e.1.min(d);
                e.2 = e.2.max(d);
                if let Some(s) = sub.filter(|s| !s.ends_with('%') && !e.3.contains(s)) {
                    e.3.push(s);
                }
            }
            Ok(json!(map.into_iter().map(|(n, (c, f, l, s))| json!({ "name": n, "count": c, "first": f, "last": l, "subs": s })).collect::<Vec<_>>()))
        }
        "tg_items" => {
            let folder = args["folder"].as_str().unwrap_or("").to_string();
            let v = crate::tg::lap_index(&app)?;
            let mut out: Vec<Value> = v["items"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter(|i| i["k"] == "photo" && i["gone"].as_bool() != Some(true) && i["hid"].as_bool() != Some(true))
                        .filter(|i| i["dir"].as_str().is_some_and(|d| d == folder || d.starts_with(&format!("{folder}/"))))
                        .map(|i| json!({ "ref": format!("tg:{}", i["m"].as_i64().unwrap_or(0)), "date": i["d"], "cap": i["cap"].as_str().unwrap_or(""), "pc": i["pc"], "from": i["from"] }))
                        .collect()
                })
                .unwrap_or_default();
            out.sort_by_key(|i| i["date"].as_i64().unwrap_or(0));
            Ok(json!(out))
        }
        "thumbs" => {
            let refs: Vec<String> = args["refs"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).take(40).collect()).unwrap_or_default();
            let done = parallel(&refs, |r| sized(&app, r, "thumb", 320, 72).ok().map(|j| data_url(&j)));
            Ok(Value::Object(refs.into_iter().zip(done).filter_map(|(r, u)| u.map(|u| (r, json!(u)))).collect()))
        }
        "view" => {
            let r = args["ref"].as_str().unwrap_or("");
            Ok(json!(data_url(&sized(&app, r, "cetak", PRINT_PX, 82)?)))
        }
        "import" => {
            let paths: Vec<String> = args["paths"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            let dir = photo_dir(&app)?;
            let base = now_ms();
            let list: Vec<(usize, String)> = paths.into_iter().enumerate().collect();
            let res = parallel(&list, |(n, p)| -> Result<Value, Value> {
                let name = Path::new(p).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                (|| -> R<Value> {
                    let b = fs::read(p).map_err(|_| "Tidak bisa dibaca".to_string())?;
                    let exif = exif_date(&b);
                    let img = fit(decode(&b)?, 1800);
                    drop(b);
                    let id = format!("{base:x}{n}");
                    fs::write(dir.join(format!("{id}.jpg")), jpeg(&img, 86)?).map_err(|e| e.to_string())?;
                    let mtime = fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64);
                    let th = jpeg(&fit(img, 320), 72)?;
                    crate::cache::disk_put(&app, "thumb", &format!("cl:{id}"), &th);
                    Ok(json!({ "ref": format!("cl:{id}"), "thumb": data_url(&th), "name": name, "exif": exif, "mtime": mtime }))
                })()
                .map_err(|e| json!({ "name": name, "error": e }))
            });
            let (mut photos, mut failed) = (Vec::new(), Vec::new());
            for r in res {
                match r {
                    Ok(v) => photos.push(v),
                    Err(e) => failed.push(e),
                }
            }
            Ok(json!({ "photos": photos, "failed": failed }))
        }
        "pdf" => {
            let bytes = build(&app, &args)?;
            let docs = app.path().document_dir().map_err(|e| e.to_string())?;
            let dir = docs.join("Slide Bar").join("Catatan Lapangan").join(sanitize(args["project"]["name"].as_str().unwrap_or("Proyek")));
            let stem = sanitize(args["file"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or("Laporan"));
            let out = unique_path(&dir, &stem, "pdf");
            fs::write(&out, bytes).map_err(|e| format!("Gagal menyimpan PDF: {e}"))?;
            Ok(json!(out.to_string_lossy()))
        }
        // Pratinjau = PDF yang sama persis, dibuat ke berkas sementara lalu halamannya digambar.
        "preview" => {
            let bytes = build(&app, &args)?;
            let n = Document::load_mem(&bytes).map(|d| d.get_pages().len()).unwrap_or(0);
            fs::write(preview_path(&app)?, bytes).map_err(|e| e.to_string())?;
            Ok(json!({ "pages": n }))
        }
        "preview_page" => {
            let p = preview_path(&app)?;
            let png = crate::docs::render_page(&p.to_string_lossy(), args["n"].as_u64().unwrap_or(0) as u32, args["w"].as_u64().unwrap_or(900).clamp(200, 1600) as u32)?;
            let img = image::load_from_memory(&png).map_err(|e| e.to_string())?;
            Ok(json!(data_url(&jpeg(&img, 85)?)))
        }
        _ => Err("Perintah Catatan Lapangan tidak dikenal".into()),
    }
}

fn local_path(app: &AppHandle, r: &str) -> Option<PathBuf> {
    let id = r.strip_prefix("cl:")?;
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(photo_dir(app).ok()?.join(format!("{id}.jpg")))
}

fn load_ref(app: &AppHandle, r: &str) -> R<Vec<u8>> {
    if let Some(id) = r.strip_prefix("tg:") {
        let m: i64 = id.parse().map_err(|_| "Foto tidak valid".to_string())?;
        let v = crate::tg::lap_quick(app)?;
        let i = v["items"].as_array().and_then(|a| a.iter().find(|i| i["m"].as_i64() == Some(m))).cloned().ok_or("Foto tidak ditemukan di TeCloud")?;
        if i["s"].as_u64().unwrap_or(0) > 20 * 1024 * 1024 {
            return Err("Foto lebih dari 20 MB".into());
        }
        return crate::tg::lap_download(app, i["f"].as_str().unwrap_or(""));
    }
    let p = local_path(app, r).ok_or("Foto tidak valid")?;
    fs::read(p).map_err(|_| "Foto lokal sudah tidak ada".to_string())
}

fn preview_path(app: &AppHandle) -> R<PathBuf> {
    let d = app.path().app_cache_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d.join("pratinjau-lapangan.pdf"))
}

/// Sisi terpanjang foto di PDF: ±300 dpi untuk 2 kolom A4.
const PRINT_PX: u32 = 1400;

// ------------------------------------------------------------------ PDF

const PW: f32 = 595.0;
const PH: f32 = 842.0;
const MX: f32 = 42.0;
const CW: f32 = PW - 2.0 * MX;
/// Batas bawah isi (di bawahnya kaki halaman).
const BOT: f32 = 52.0;

#[derive(Default)]
struct Pg {
    c: String,
    y: f32,
    /// indeks foto (di daftar `pics`) yang dipakai halaman ini
    imgs: Vec<usize>,
}

impl Pg {
    fn text(&mut self, x: f32, y: f32, s: &str, size: f32, bold: bool, gray: f32) {
        self.c.push_str(&format!("{gray:.2} g BT /{} {size:.1} Tf {x:.1} {y:.1} Td ({}) Tj ET\n", if bold { "F2" } else { "F1" }, pdf_text(s)));
    }
    fn center(&mut self, cx: f32, y: f32, s: &str, size: f32, bold: bool, gray: f32) {
        // huruf tebal ±6% lebih lebar daripada tabel lebar Helvetica biasa
        let w = text_width(s, size) * if bold { 1.06 } else { 1.0 };
        self.text(cx - w / 2.0, y, s, size, bold, gray);
    }
    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, gray: f32) {
        self.c.push_str(&format!("{gray:.2} g {x:.1} {y:.1} {w:.1} {h:.1} re f\n"));
    }
    fn frame(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.c.push_str(&format!("0.6 G 0.5 w {x:.1} {y:.1} {w:.1} {h:.1} re S\n"));
    }
    fn line(&mut self, x1: f32, x2: f32, y: f32, w: f32) {
        self.c.push_str(&format!("0.15 G {w:.1} w {x1:.1} {y:.1} m {x2:.1} {y:.1} l S\n"));
    }
    /// Gambar `im` pada kotak. `crop` = penuhi kotak (dipotong rapi), selain itu tampil utuh di tengah.
    /// Mengembalikan tinggi gambar yang terpakai.
    #[allow(clippy::too_many_arguments)]
    fn image(&mut self, id: usize, iw: f32, ih: f32, x: f32, top: f32, w: f32, h: f32, crop: bool) -> f32 {
        let s = if crop { (w / iw).max(h / ih) } else { (w / iw).min(h / ih) };
        let (dw, dh) = (iw * s, ih * s);
        let used = if crop { h } else { dh };
        let (ix, iy) = (x + (w - dw) / 2.0, top - used - (dh - used) / 2.0);
        if !self.imgs.contains(&id) {
            self.imgs.push(id);
        }
        self.c.push_str(&format!("q {x:.1} {:.1} {w:.1} {used:.1} re W n {dw:.1} 0 0 {dh:.1} {ix:.1} {iy:.1} cm /I{id} Do Q\n", top - used));
        used
    }
}

fn wrap(s: &str, size: f32, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in s.split('\n') {
        let mut cur = String::new();
        for w in para.split_whitespace() {
            let t = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
            if text_width(&t, size) > width && !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
                cur = w.to_string();
            } else {
                cur = t;
            }
        }
        lines.push(cur);
    }
    lines
}

const BULAN: [&str; 12] = ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus", "September", "Oktober", "November", "Desember"];
const HARI: [&str; 7] = ["Minggu", "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu"];

fn long_date(s: &str) -> String {
    let p: Vec<i64> = s.get(0..10).unwrap_or("").split('-').filter_map(|x| x.parse().ok()).collect();
    if p.len() != 3 || !(1..=12).contains(&p[1]) {
        return s.to_string();
    }
    let (y, m, d) = (if p[1] <= 2 { p[0] - 1 } else { p[0] }, p[1], p[2]);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468 + 0; // hari sejak 1970-01-01
    let wd = (days + 4).rem_euclid(7) as usize;
    format!("{}, {} {} {}", HARI[wd], p[2], BULAN[(p[1] - 1) as usize], p[0])
}

fn short_date(s: &str) -> String {
    let p: Vec<i64> = s.get(0..10).unwrap_or("").split('-').filter_map(|x| x.parse().ok()).collect();
    if p.len() == 3 && (1..=12).contains(&p[1]) {
        format!("{} {} {}", p[2], &BULAN[(p[1] - 1) as usize][..3], p[0])
    } else {
        s.to_string()
    }
}

fn cell(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.as_f64().map(|n| if n.fract() == 0.0 { format!("{}", n as i64) } else { format!("{n}").replace('.', ",") }).unwrap_or_default(),
        _ => String::new(),
    }
}

fn pc_text(v: &Value) -> String {
    v.as_f64().map(|n| format!("{}%", (n * 10.0).round() / 10.0).replace('.', ",")).unwrap_or_default()
}

fn embed_jpeg(doc: &mut Document, bytes: Vec<u8>, w: u32, h: u32) -> u32 {
    let mut d = Dictionary::new();
    for (k, v) in [("Type", Object::from("XObject")), ("Subtype", Object::from("Image")), ("ColorSpace", Object::from("DeviceRGB")), ("Filter", Object::from("DCTDecode"))] {
        d.set(k, v);
    }
    d.set("Width", w as i64);
    d.set("Height", h as i64);
    d.set("BitsPerComponent", 8);
    doc.add_object(Stream::new(d, bytes)).0
}

/// Susunan foto: (kolom, baris) untuk `per` foto per halaman.
pub fn grid(per: usize) -> (usize, usize) {
    match per {
        0 | 1 => (1, 1),
        2 => (1, 2),
        3 => (1, 3),
        4 => (2, 2),
        5 | 6 => (2, 3),
        7 | 8 => (2, 4),
        9 => (3, 3),
        _ => (3, 4),
    }
}

struct Pic {
    jpg: Vec<u8>,
    w: u32,
    h: u32,
}

/// Susun PDF laporan. Dipakai ekspor DAN pratinjau, jadi keduanya tidak mungkin berbeda.
fn build(app: &AppHandle, a: &Value) -> R<Vec<u8>> {
    // 1) kumpulkan semua foto sekali, siapkan bersamaan (dari cache bila sudah pernah)
    let mut refs: Vec<String> = Vec::new();
    let show_photos = a["fmt"]["on"].as_array().map(|l| l.iter().any(|x| x == "foto")).unwrap_or(true);
    for r in a["reports"].as_array().into_iter().flatten() {
        for p in r["photos"].as_array().into_iter().flatten().filter(|_| show_photos) {
            if let Some(x) = p["ref"].as_str().filter(|x| !x.is_empty() && !refs.iter().any(|y| y == x)) {
                refs.push(x.to_string());
            }
        }
    }
    let pics: Vec<Option<Pic>> = parallel(&refs, |r| {
        let jpg = sized(app, r, "cetak", PRINT_PX, 82).ok()?;
        let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(&jpg), image::ImageFormat::Jpeg).into_dimensions().ok()?;
        Some(Pic { jpg, w, h })
    });
    layout(a, &refs, pics)
}

fn layout(a: &Value, refs: &[String], mut pics: Vec<Option<Pic>>) -> R<Vec<u8>> {
    let proj = &a["project"];
    let f = &a["fmt"];
    let on: Vec<&str> = f["on"].as_array().map(|l| l.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_else(|| vec!["prog", "foto", "sig"]);
    let has = |k: &str| on.contains(&k);
    let per = f["per"].as_u64().unwrap_or(4).clamp(1, 12) as usize;
    let gap = match f["gap"].as_str() {
        Some("rapat") => 6.0,
        Some("lega") => 22.0,
        _ => 13.0,
    };
    let crop = f["crop"].as_bool().unwrap_or(false);
    let frame = f["frame"].as_bool().unwrap_or(false);
    let caps = f["cap"].as_bool().unwrap_or(true);
    let split = f["split"].as_bool().unwrap_or(true);
    let reports = a["reports"].as_array().cloned().unwrap_or_default();
    if reports.is_empty() {
        return Err("Belum ada laporan yang bisa dibuat".into());
    }
    let ps = |k: &str| proj[k].as_str().unwrap_or("").trim().to_string();
    let pname = if ps("name").is_empty() { "Proyek".into() } else { ps("name") };
    let company = if ps("company").is_empty() { pname.clone() } else { ps("company") }.to_uppercase();
    let title = a["title"].as_str().unwrap_or("Laporan progres pekerjaan").to_uppercase();

    // logo ikut daftar foto sebagai butir terakhir
    let logo = proj["logo"].as_str().and_then(|u| u.split_once(',')).and_then(|(_, b)| base64::engine::general_purpose::STANDARD.decode(b).ok()).and_then(|b| decode(&b).ok()).and_then(|img| {
        // latar putih untuk logo transparan (JPEG tidak punya transparansi)
        let img = fit(img, 300).to_rgba8();
        let mut bg = image::RgbaImage::from_pixel(img.width(), img.height(), image::Rgba([255, 255, 255, 255]));
        image::imageops::overlay(&mut bg, &img, 0, 0);
        let img = DynamicImage::ImageRgba8(bg);
        jpeg(&img, 88).ok().map(|jpg| Pic { jpg, w: img.width(), h: img.height() })
    });
    let logo_id = logo.map(|l| {
        pics.push(Some(l));
        pics.len() - 1
    });
    let dims: Vec<Option<(f32, f32)>> = pics.iter().map(|p| p.as_ref().map(|p| (p.w as f32, p.h as f32))).collect();

    let kop = |sub: &str| -> Pg {
        let mut p = Pg { y: PH - 44.0, ..Default::default() };
        let mut x = MX;
        if let Some((id, (w, h))) = logo_id.and_then(|i| dims[i].map(|d| (i, d))) {
            let lw = (34.0 * w / h).min(90.0);
            p.image(id, w, h, MX, p.y + 10.0, lw, 34.0, false);
            x += lw + 10.0;
        }
        p.text(x, p.y - 2.0, &company, 12.5, true, 0.0);
        for (i, l) in wrap(sub, 8.5, PW - MX - x).into_iter().take(2).enumerate() {
            p.text(x, p.y - 15.0 - i as f32 * 10.0, &l, 8.5, false, 0.35);
        }
        p.y -= 32.0;
        p.line(MX, PW - MX, p.y, 1.2);
        p.y -= 22.0;
        p
    };

    let mut pages: Vec<Pg> = Vec::new();
    for r in &reports {
        let date = r["date"].as_str().unwrap_or("");
        let sub2 = format!("{pname} \u{b7} {}", long_date(date));
        let mut pg = kop(&ps("addr"));
        pg.center(PW / 2.0, pg.y, &title, 12.0, true, 0.0);
        pg.y -= 20.0;

        // keterangan proyek (dua kolom)
        let prog = r["prog"].as_f64();
        let kv = |pg: &mut Pg, l: (&str, String), rr: (&str, String)| {
            let mut used = 1;
            for (x, w, (k, v)) in [(MX, CW * 0.56, l), (MX + CW * 0.58, CW * 0.42, rr)] {
                if v.is_empty() {
                    continue;
                }
                pg.text(x, pg.y, k, 9.0, false, 0.35);
                let ls = wrap(&v, 9.0, w - 62.0);
                for (i, t) in ls.iter().take(3).enumerate() {
                    pg.text(x + 58.0, pg.y - i as f32 * 11.0, &if i == 0 { format!(": {t}") } else { format!("  {t}") }, 9.0, false, 0.0);
                }
                used = used.max(ls.len().min(3));
            }
            pg.y -= 11.0 * used as f32 + 3.0;
        };
        kv(&mut pg, ("Proyek", pname.clone()), ("Tanggal", long_date(date)));
        let pv = if has("prog") { prog.map(|p| format!("{}{}", pc_text(&json!(p)), r["prevProg"].as_f64().map(|v| format!(" (laporan lalu {})", pc_text(&json!(v)))).unwrap_or_default())).unwrap_or_default() } else { String::new() };
        kv(&mut pg, ("Lokasi", ps("loc")), ("Kemajuan", pv));
        if !ps("owner").is_empty() {
            kv(&mut pg, ("Pemilik", ps("owner")), ("", String::new()));
        }
        pg.y -= 4.0;
        if has("prog") {
            if let Some(p) = prog {
                let p = p.clamp(0.0, 100.0) as f32;
                pg.fill(MX, pg.y - 2.0, CW, 7.0, 0.90);
                pg.fill(MX, pg.y - 2.0, CW * p / 100.0, 7.0, 0.30);
                pg.y -= 16.0;
            }
        }

        // tabel dengan ganti halaman otomatis; judul kolom diulang di halaman berikutnya
        let mut letter = 0u8;
        let mut done: Vec<Pg> = Vec::new();
        let mut table = |pg: &mut Pg, done: &mut Vec<Pg>, name: Option<&str>, head: &[&str], widths: &[f32], rows: &[Vec<String>], last_bold: bool| {
            const S: f32 = 8.8;
            const LH: f32 = 11.0;
            let flex = CW - widths.iter().sum::<f32>();
            let n0 = widths.iter().filter(|w| **w == 0.0).count().max(1) as f32;
            let ws: Vec<f32> = widths.iter().map(|w| if *w == 0.0 { flex / n0 } else { *w }).collect();
            let row_h = |cells: &[String]| cells.iter().zip(&ws).map(|(c, w)| wrap(c, S, w - 10.0).len()).max().unwrap_or(1) as f32 * LH + 6.0;
            let draw = |pg: &mut Pg, cells: &[String], bold: bool, shade: bool| {
                let h = row_h(cells);
                if shade {
                    pg.fill(MX, pg.y - h, CW, h, 0.93);
                }
                let mut x = MX;
                for (c, w) in cells.iter().zip(&ws) {
                    pg.frame(x, pg.y - h, *w, h);
                    for (i, l) in wrap(c, S, w - 10.0).iter().enumerate() {
                        pg.text(x + 5.0, pg.y - 11.0 - i as f32 * LH, l, S, bold, 0.0);
                    }
                    x += w;
                }
                pg.y -= h;
            };
            let heads: Vec<String> = head.iter().map(|s| s.to_string()).collect();
            let need = 34.0 + rows.first().map(|r| row_h(r)).unwrap_or(0.0);
            if pg.y - need < BOT {
                done.push(std::mem::replace(pg, kop(&sub2)));
            }
            if let Some(n) = name {
                let t = if letter < 26 { format!("{}. {n}", (b'A' + letter) as char) } else { n.to_string() };
                letter += 1;
                pg.text(MX, pg.y, &t, 10.0, true, 0.0);
                pg.y -= 6.0;
            }
            if !heads.is_empty() {
                draw(pg, &heads, true, true);
            }
            for (i, r) in rows.iter().enumerate() {
                if pg.y - row_h(r) < BOT {
                    done.push(std::mem::replace(pg, kop(&sub2)));
                    if !heads.is_empty() {
                        draw(pg, &heads, true, true);
                    }
                }
                draw(pg, r, last_bold && i + 1 == rows.len(), false);
            }
            pg.y -= 17.0;
        };
        let mut any = false;

        let wx: Vec<String> = (0..3).map(|i| cell(&r["wx"][i])).collect();
        if has("wx") && wx.iter().any(|s| !s.is_empty()) {
            table(&mut pg, &mut done, Some("Cuaca"), &["Pagi", "Siang", "Sore"], &[0.0, 0.0, 0.0], &[wx.iter().map(|s| if s.is_empty() { "-".into() } else { s.clone() }).collect()], false);
            any = true;
        }
        let crew: Vec<(String, f64)> = r["crew"].as_array().into_iter().flatten().map(|c| (cell(&c[0]), c[1].as_f64().unwrap_or(0.0))).filter(|c| !c.0.is_empty() && c.1 > 0.0).collect();
        if has("crew") && !crew.is_empty() {
            let mut rows: Vec<Vec<String>> = crew.iter().map(|c| vec![c.0.clone(), cell(&json!(c.1))]).collect();
            rows.push(vec!["Jumlah tenaga kerja".into(), cell(&json!(crew.iter().map(|c| c.1).sum::<f64>()))]);
            table(&mut pg, &mut done, Some("Tenaga kerja"), &["Jenis pekerja", "Orang"], &[0.0, 70.0], &rows, true);
            any = true;
        }
        let pairs = |k: &str| -> Vec<Vec<String>> {
            r[k].as_array().into_iter().flatten().map(|c| if c.is_array() { vec![cell(&c[0]), cell(&c[1])] } else { vec![cell(c), String::new()] }).filter(|c| !c[0].is_empty()).collect()
        };
        let tasks = pairs("tasks");
        if has("task") && !tasks.is_empty() {
            let rows: Vec<Vec<String>> = tasks.iter().enumerate().map(|(i, t)| vec![(i + 1).to_string(), t[0].clone(), t[1].clone()]).collect();
            table(&mut pg, &mut done, Some("Uraian pekerjaan"), &["No", "Uraian pekerjaan", "Foto"], &[28.0, 0.0, 90.0], &rows, false);
            any = true;
        }
        for (k, field, name, h) in [("mat", "mats", "Material masuk", ["Material", "Volume"]), ("tool", "tools", "Alat", ["Alat", "Jumlah"])] {
            let rows = pairs(field);
            if has(k) && !rows.is_empty() {
                table(&mut pg, &mut done, Some(name), &h, &[0.0, 110.0], &rows, false);
                any = true;
            }
        }
        let note = cell(&r["note"]);
        if has("note") && !note.is_empty() {
            table(&mut pg, &mut done, Some("Kendala & catatan"), &[], &[0.0], &[vec![note]], false);
            any = true;
        }

        // foto dikelompokkan per persen (0% → 100%, tanpa persen di akhir) — sama dengan alatnya
        let photos: Vec<&Value> = if has("foto") { r["photos"].as_array().into_iter().flatten().collect() } else { Vec::new() };
        let mut groups: Vec<(Option<f64>, Vec<&Value>)> = Vec::new();
        let covers = split && photos.iter().any(|p| p["pc"].is_number());
        if covers {
            for p in &photos {
                let k = p["pc"].as_f64();
                match groups.iter_mut().find(|g| g.0 == k) {
                    Some(g) => g.1.push(p),
                    None => groups.push((k, vec![p])),
                }
            }
            groups.sort_by(|a, b| a.0.is_none().cmp(&b.0.is_none()).then(a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal)));
            let first_cap = |l: &[&Value]| l.iter().map(|p| cell(&p["cap"])).find(|c| !c.is_empty()).unwrap_or_default();
            let rows: Vec<Vec<String>> = groups.iter().map(|(k, l)| vec![k.map(|k| pc_text(&json!(k))).unwrap_or_else(|| "Lainnya".into()), first_cap(l), format!("{} foto", l.len())]).collect();
            table(&mut pg, &mut done, Some("Daftar tahap kemajuan fisik"), &["Tahap", "Uraian", "Foto"], &[62.0, 0.0, 62.0], &rows, false);
            any = true;
        } else if !photos.is_empty() {
            groups.push((None, photos.clone()));
        }

        let sig = |pg: &mut Pg, done: &mut Vec<Pg>| {
            if !has("sig") {
                return;
            }
            if pg.y - 92.0 < BOT {
                done.push(std::mem::replace(pg, kop(&sub2)));
            }
            let y0 = pg.y - 6.0;
            let or = |k: &str, d: &str| if ps(k).is_empty() { d.to_string() } else { ps(k) };
            for (cx, by, role, name) in [(MX + CW * 0.22, "Dibuat oleh,", or("signerRole", "Pelaksana"), ps("signer")), (MX + CW * 0.78, "Diperiksa oleh,", or("checkerRole", "Pengawas"), ps("checker"))] {
                pg.center(cx, y0, by, 9.0, false, 0.0);
                pg.center(cx, y0 - 12.0, &role, 9.0, false, 0.0);
                pg.line(cx - 72.0, cx + 72.0, y0 - 74.0, 0.6);
                if !name.is_empty() {
                    pg.center(cx, y0 - 70.0, &name, 9.5, true, 0.0);
                }
            }
            pg.y = y0 - 84.0;
        };

        // laporan tanpa isian: foto langsung menyambung di halaman pertama
        let mut carry = None;
        if any || groups.is_empty() {
            sig(&mut pg, &mut done);
            done.push(pg);
        } else {
            carry = Some(pg);
        }
        let mut no = 0;
        let (cols, rows) = grid(per);
        for (k, list) in &groups {
            if covers {
                let mut c = kop(&sub2);
                let m = PH / 2.0;
                c.center(PW / 2.0, m + 62.0, if k.is_some() { "DOKUMENTASI KEMAJUAN FISIK" } else { "DOKUMENTASI LAINNYA" }, 11.0, false, 0.35);
                c.line(PW / 2.0 - 30.0, PW / 2.0 + 30.0, m + 48.0, 1.5);
                c.center(PW / 2.0, m - 10.0, &k.map(|k| pc_text(&json!(k))).unwrap_or_else(|| "Tanpa tahap".into()), 54.0, true, 0.0);
                if let Some(t) = list.iter().map(|p| cell(&p["cap"])).find(|c| !c.is_empty()) {
                    for (i, l) in wrap(&t, 12.0, CW - 60.0).iter().take(3).enumerate() {
                        c.center(PW / 2.0, m - 38.0 - i as f32 * 15.0, l, 12.0, false, 0.1);
                    }
                }
                c.center(PW / 2.0, m - 96.0, &format!("{} foto \u{b7} {}", list.len(), long_date(date)), 9.5, false, 0.35);
                done.push(c);
            }
            for (ci, chunk) in list.chunks(per).enumerate() {
                let mut p = match carry.take() {
                    Some(p) => p,
                    None => {
                        let mut p = kop(&sub2);
                        let h = match (covers, k) {
                            (true, Some(k)) => format!("LAMPIRAN FOTO \u{b7} KEMAJUAN {}", pc_text(&json!(k))),
                            (true, None) => "LAMPIRAN FOTO \u{b7} DOKUMENTASI LAINNYA".into(),
                            _ => "LAMPIRAN FOTO DOKUMENTASI".into(),
                        };
                        p.center(PW / 2.0, p.y, &h, 11.0, true, 0.0);
                        p.y -= 14.0;
                        p
                    }
                };
                let last = (ci + 1) * per >= list.len();
                let need_sig = !any && !covers && last && has("sig");
                let bottom = BOT + if need_sig { 96.0 } else { 4.0 };
                let cw = (CW - gap * (cols as f32 - 1.0)) / cols as f32;
                let ch = (p.y - bottom - gap * (rows as f32 - 1.0)) / rows as f32;
                let cap_h = if caps { if rows >= 4 { 24.0 } else { 35.0 } } else { 0.0 };
                let top0 = p.y;
                for (j, ph) in chunk.iter().enumerate() {
                    no += 1;
                    let (c, rw) = (j % cols, j / cols);
                    let x = MX + c as f32 * (cw + gap);
                    let top = top0 - rw as f32 * (ch + gap);
                    let ih = ch - cap_h;
                    let id = refs.iter().position(|r| Some(r.as_str()) == ph["ref"].as_str());
                    let used = match id.and_then(|i| dims[i].map(|d| (i, d))) {
                        Some((i, (w, h))) => {
                            let u = p.image(i, w, h, x, top, cw, ih, crop);
                            if frame {
                                let dw = if crop { cw } else { (w * (cw / w).min(ih / h)).min(cw) };
                                p.frame(x + (cw - dw) / 2.0, top - u, dw, u);
                            }
                            u
                        }
                        None => {
                            p.fill(x, top - ih, cw, ih, 0.94);
                            p.center(x + cw / 2.0, top - ih / 2.0, "Foto tidak tersedia", 9.0, false, 0.45);
                            ih
                        }
                    };
                    if caps {
                        let stamp = [ph["date"].as_str().map(short_date).unwrap_or_default(), ph["time"].as_str().filter(|t| !t.is_empty()).map(|t| format!("{t} WIB")).unwrap_or_default(), if ph["pc"].is_number() { format!("kemajuan {}", pc_text(&ph["pc"])) } else { String::new() }].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
                        let room = if stamp.is_empty() { cap_h } else { cap_h - 11.0 };
                        let mut y = top - used - 11.0;
                        let n = ((room - 2.0) / 10.5).max(1.0) as usize;
                        for (i, l) in wrap(&format!("Foto {no}. {}", cell(&ph["cap"])), 8.5, cw).iter().take(n).enumerate() {
                            p.text(x, y, l, 8.5, i == 0 && cell(&ph["cap"]).is_empty(), 0.0);
                            y -= 10.5;
                        }
                        if !stamp.is_empty() {
                            p.text(x, y, &stamp, 7.5, false, 0.4);
                        }
                    }
                }
                if need_sig {
                    p.y = bottom - 2.0;
                    sig(&mut p, &mut done);
                }
                done.push(p);
            }
        }
        pages.extend(done);
    }

    // 2) rakit: tiap foto disimpan satu kali walau dipakai di beberapa halaman
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let f1 = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let f2 = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica-Bold", "Encoding" => "WinAnsiEncoding" });
    let ids: Vec<Option<u32>> = pics.into_iter().map(|p| p.map(|p| embed_jpeg(&mut doc, p.jpg, p.w, p.h))).collect();
    let mut kids = Vec::new();
    let total = pages.len();
    for (i, mut pg) in pages.into_iter().enumerate() {
        pg.text(MX, 30.0, "Catatan Lapangan \u{b7} DeckCraft", 7.5, false, 0.5);
        let n = format!("Hal. {} / {total}", i + 1);
        pg.text(PW - MX - text_width(&n, 7.5), 30.0, &n, 7.5, false, 0.5);
        let mut st = Stream::new(Dictionary::new(), pg.c.into_bytes());
        let _ = st.compress();
        let cid = doc.add_object(st);
        let mut xo = Dictionary::new();
        for k in &pg.imgs {
            if let Some(id) = ids[*k] {
                xo.set(format!("I{k}"), Object::Reference((id, 0)));
            }
        }
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), PW.into(), PH.into()],
            "Contents" => cid,
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => f1, "F2" => f2 }, "XObject" => xo },
        });
        kids.push(Object::Reference(page));
    }
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => total as i64 }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| format!("Gagal menyimpan PDF: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekday_names() {
        assert_eq!(long_date("2026-12-19"), "Sabtu, 19 Desember 2026");
        assert_eq!(long_date("1970-01-01"), "Kamis, 1 Januari 1970");
    }

    fn foto(w: u32, h: u32) -> Pic {
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 120])));
        Pic { jpg: jpeg(&img, 80).unwrap(), w, h }
    }

    /// Tulis contoh PDF ke `SB_PDF_OUT` untuk dilihat mata; selalu memeriksa jumlah halaman.
    #[test]
    fn tata_letak_laporan() {
        let refs: Vec<String> = (0..7).map(|i| format!("cl:{i}")).collect();
        let photos: Vec<Value> = (0..7).map(|i| json!({ "ref": format!("cl:{i}"), "cap": format!("Pengecoran kolom lantai {} as A-{i}", i / 3 + 1), "pc": if i < 5 { json!(if i < 2 { 10 } else { 45 }) } else { Value::Null }, "date": "2026-12-19", "time": "08.12" })).collect();
        let args = |per: u64, split: bool, crop: bool| json!({
            "project": { "name": "Ruko Sukun 2 Lantai", "company": "CV Karya Mandiri", "loc": "Jl. Sukun Raya 12, Malang", "addr": "Kontraktor Umum, Jl. Ijen 45 Malang", "signer": "Budi", "checker": "Hendra" },
            "fmt": { "on": ["prog", "wx", "crew", "task", "mat", "tool", "note", "foto", "sig"], "per": per, "split": split, "crop": crop, "frame": true },
            "reports": [{ "date": "2026-12-19", "prog": 45, "prevProg": 32.5, "wx": ["Cerah", "Hujan", ""], "crew": [["Tukang batu", 4], ["Pekerja", 6]], "tasks": [["Pengecoran kolom", "No. 1, 2"], ["Pasang bekisting balok", ""]], "mats": [["Semen", "40 sak"]], "tools": [["Molen", "1 unit"]], "note": "Hujan siang hari.\nPengecoran dilanjut sore.", "photos": photos }]
        });
        let pages = |b: &[u8]| Document::load_mem(b).unwrap().get_pages().len();
        let mk = || -> Vec<Option<Pic>> { (0..7).map(|i| Some(if i % 2 == 0 { foto(800, 600) } else { foto(600, 800) })).collect() };
        let a = layout(&args(4, true, false), &refs, mk()).unwrap();
        // 1 laporan + (sampul + 1) untuk 10%, (sampul + 1) untuk 45%, (sampul + 1) tanpa persen
        assert_eq!(pages(&a), 7);
        let b = layout(&args(6, false, true), &refs, mk()).unwrap();
        assert_eq!(pages(&b), 1 + 2);
        if let Ok(d) = std::env::var("SB_PDF_OUT") {
            fs::write(format!("{d}/a.pdf"), &a).unwrap();
            fs::write(format!("{d}/b.pdf"), &b).unwrap();
        }
        // foto yang hilang tidak menggagalkan laporan
        assert_eq!(pages(&layout(&args(4, true, false), &refs, (0..7).map(|_| None).collect()).unwrap()), 7);
    }

    #[test]
    fn tabel_panjang_ganti_halaman() {
        let tasks: Vec<Value> = (0..90).map(|i| json!([format!("Pekerjaan nomor {i}"), ""])).collect();
        let b = layout(&json!({ "project": { "name": "P" }, "fmt": { "on": ["task", "sig"] }, "reports": [{ "date": "2026-12-19", "tasks": tasks }] }), &[], vec![]).unwrap();
        assert!((3..=4).contains(&Document::load_mem(&b).unwrap().get_pages().len()));
    }

    #[test]
    fn paralel_menjaga_urutan() {
        let v: Vec<u64> = (0..50).collect();
        assert_eq!(parallel(&v, |x| { std::thread::sleep(std::time::Duration::from_millis(50 - x)); x * 2 }), v.iter().map(|x| x * 2).collect::<Vec<_>>());
        assert_eq!(parallel(&Vec::<u8>::new(), |x| *x), Vec::<u8>::new());
    }

    #[test]
    fn jpeg_kecil_tidak_dibuka_ulang() {
        let p = foto(400, 300);
        assert_eq!(shrink(&p.jpg, 1400, 80).unwrap(), p.jpg);
        let big = foto(2000, 1000);
        let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(shrink(&big.jpg, 1400, 80).unwrap()), image::ImageFormat::Jpeg).into_dimensions().unwrap();
        assert_eq!((w, h), (1400, 700));
    }

    #[test]
    fn exif_none_for_plain_jpeg() {
        assert_eq!(exif_date(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 2]), None);
    }

    #[test]
    fn wrap_breaks_long_text() {
        let l = wrap(&"kata ".repeat(60), 9.5, 200.0);
        assert!(l.len() > 3 && l.iter().all(|x| text_width(x, 9.5) <= 205.0));
    }
}
