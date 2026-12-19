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
            let idx = if refs.iter().any(|r| r.starts_with("tg:")) { crate::tg::lap_index(&app).ok() } else { None };
            let mut out = serde_json::Map::new();
            for r in refs {
                let bytes = if let Some(id) = r.strip_prefix("tg:") {
                    let m: i64 = id.parse().unwrap_or(0);
                    idx.as_ref()
                        .and_then(|v| v["items"].as_array().and_then(|a| a.iter().find(|i| i["m"].as_i64() == Some(m)).cloned()))
                        .and_then(|i| {
                            let f = if i["s"].as_u64().unwrap_or(0) < 4_000_000 { i["f"].as_str() } else { i["th"].as_str() };
                            f.and_then(|f| crate::tg::lap_download(&app, f).ok())
                        })
                } else {
                    local_path(&app, &r).and_then(|p| fs::read(p).ok())
                };
                if let Some(b) = bytes {
                    if let Ok(img) = image::load_from_memory(&b) {
                        if let Ok(j) = jpeg(&fit(img, 320), 72) {
                            out.insert(r, json!(data_url(&j)));
                        }
                    }
                }
            }
            Ok(Value::Object(out))
        }
        "view" => {
            let r = args["ref"].as_str().unwrap_or("");
            let b = load_ref(&app, r)?;
            let img = image::load_from_memory(&b).map_err(|_| "Foto tidak bisa dibuka".to_string())?;
            Ok(json!(data_url(&jpeg(&fit(img, 1600), 82)?)))
        }
        "import" => {
            let paths: Vec<String> = args["paths"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            let dir = photo_dir(&app)?;
            let (mut photos, mut failed) = (Vec::new(), Vec::new());
            for (n, p) in paths.iter().enumerate() {
                let name = Path::new(p).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let r: R<Value> = (|| {
                    let b = fs::read(p).map_err(|_| "Tidak bisa dibaca".to_string())?;
                    let exif = exif_date(&b);
                    let img = image::load_from_memory(&b).map_err(|_| "Bukan gambar yang didukung".to_string())?;
                    let id = format!("{:x}{n}", now_ms());
                    let full = jpeg(&fit(img.clone(), 1800), 86)?;
                    fs::write(dir.join(format!("{id}.jpg")), &full).map_err(|e| e.to_string())?;
                    let mtime = fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64);
                    Ok(json!({ "ref": format!("cl:{id}"), "thumb": data_url(&jpeg(&fit(img, 320), 72)?), "name": name, "exif": exif, "mtime": mtime }))
                })();
                match r {
                    Ok(v) => photos.push(v),
                    Err(e) => failed.push(json!({ "name": name, "error": e })),
                }
            }
            Ok(json!({ "photos": photos, "failed": failed }))
        }
        "pdf" => make_pdf(&app, &args),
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
        let v = crate::tg::lap_index(app)?;
        let i = v["items"].as_array().and_then(|a| a.iter().find(|i| i["m"].as_i64() == Some(m))).cloned().ok_or("Foto tidak ditemukan di TeCloud")?;
        if i["s"].as_u64().unwrap_or(0) > 20 * 1024 * 1024 {
            return Err("Foto lebih dari 20 MB".into());
        }
        return crate::tg::lap_download(app, i["f"].as_str().unwrap_or(""));
    }
    let p = local_path(app, r).ok_or("Foto tidak valid")?;
    fs::read(p).map_err(|_| "Foto lokal sudah tidak ada".to_string())
}

// ------------------------------------------------------------------ PDF

const PW: f32 = 595.0;
const PH: f32 = 842.0;
const MX: f32 = 46.0;

struct Pg {
    c: String,
    y: f32,
    imgs: Vec<(String, u32)>,
}

impl Pg {
    fn new() -> Pg {
        Pg { c: String::new(), y: PH - 50.0, imgs: Vec::new() }
    }
    fn text(&mut self, x: f32, s: &str, size: f32, bold: bool) {
        self.c.push_str(&format!("BT /{} {size:.1} Tf {x:.1} {:.1} Td ({}) Tj ET\n", if bold { "F2" } else { "F1" }, self.y, pdf_text(s)));
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, gray: f32) {
        self.c.push_str(&format!("{gray:.2} g {x:.1} {y:.1} {w:.1} {h:.1} re f 0 g\n"));
    }
    fn line(&mut self, x1: f32, x2: f32, y: f32) {
        self.c.push_str(&format!("0.6 G 0.5 w {x1:.1} {y:.1} m {x2:.1} {y:.1} l S 0 G\n"));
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

fn row_text(r: &Value) -> String {
    match r {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from).or_else(|| x.as_f64().map(|n| if n.fract() == 0.0 { format!("{}", n as i64) } else { format!("{n}") }))).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" - "),
        Value::String(s) => s.clone(),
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

fn make_pdf(app: &AppHandle, a: &Value) -> R<Value> {
    let proj = &a["project"];
    let on: Vec<&str> = a["fmt"]["on"].as_array().map(|l| l.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_else(|| vec!["prog", "foto", "sig"]);
    let has = |k: &str| on.contains(&k);
    let per = a["fmt"]["per"].as_u64().unwrap_or(4).clamp(1, 9) as usize;
    let reports = a["reports"].as_array().cloned().unwrap_or_default();
    if reports.is_empty() {
        return Err("Belum ada laporan yang bisa dibuat".into());
    }
    let pname = proj["name"].as_str().unwrap_or("Proyek");
    let company = proj["company"].as_str().filter(|s| !s.is_empty()).unwrap_or(pname).to_uppercase();

    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let f1 = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let f2 = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica-Bold", "Encoding" => "WinAnsiEncoding" });
    let logo = proj["logo"].as_str().and_then(|u| u.split_once(',')).and_then(|(_, b)| base64::engine::general_purpose::STANDARD.decode(b).ok()).and_then(|b| image::load_from_memory(&b).ok()).and_then(|img| {
        let img = fit(img, 300);
        let (w, h) = (img.width(), img.height());
        jpeg(&img, 85).ok().map(|j| (embed_jpeg(&mut doc, j, w, h), w, h))
    });

    let mut pages: Vec<Pg> = Vec::new();
    let kop = |pg: &mut Pg| {
        let mut x = MX;
        if let Some((id, w, h)) = logo {
            let s = 38.0 / h as f32;
            pg.c.push_str(&format!("q {:.1} 0 0 38 {MX} {:.1} cm /Lg Do Q\n", w as f32 * s, pg.y - 28.0));
            pg.imgs.push(("Lg".into(), id));
            x += w as f32 * s + 10.0;
        }
        pg.text(x, &company, 13.0, true);
        pg.y -= 14.0;
        let sub = [proj["name"].as_str(), proj["loc"].as_str()].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" - ");
        pg.text(x, &sub, 9.5, false);
        pg.y -= 22.0;
        pg.line(MX, PW - MX, pg.y);
        pg.y -= 20.0;
    };
    let heading = |pg: &mut Pg, n: &mut u32, t: &str| {
        pg.y -= 6.0;
        *n += 1;
        pg.text(MX, &format!("{}. {t}", n), 10.5, true);
        pg.y -= 15.0;
    };

    for (ri, r) in reports.iter().enumerate() {
        let mut pg = Pg::new();
        kop(&mut pg);
        let title = a["title"].as_str().map(String::from).unwrap_or_else(|| "LAPORAN HARIAN".into());
        pg.text(MX, &title.to_uppercase(), 12.0, true);
        pg.y -= 15.0;
        pg.text(MX, &long_date(r["date"].as_str().unwrap_or("")), 10.0, false);
        pg.y -= 18.0;
        let mut n = 0u32;
        let lines = |pg: &mut Pg, txt: &str, indent: f32| {
            for l in wrap(txt, 9.5, PW - 2.0 * MX - indent) {
                if pg.y < 90.0 {
                    return;
                }
                pg.text(MX + indent, &l, 9.5, false);
                pg.y -= 13.0;
            }
        };
        if has("prog") {
            heading(&mut pg, &mut n, "Kemajuan fisik");
            let p = r["prog"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0) as f32;
            let w = PW - 2.0 * MX - 90.0;
            pg.rect(MX, pg.y - 3.0, w, 10.0, 0.88);
            pg.rect(MX, pg.y - 3.0, w * p / 100.0, 10.0, 0.35);
            pg.text(MX + w + 8.0, &pc_text(&json!(p)), 10.0, true);
            pg.y -= 16.0;
            if let Some(pv) = r["prevProg"].as_f64() {
                lines(&mut pg, &format!("Sebelumnya {}, bertambah {}", pc_text(&json!(pv)), pc_text(&json!((p as f64 - pv).max(0.0)))), 0.0);
            }
        }
        let wx: Vec<&str> = r["wx"].as_array().map(|a| a.iter().map(|x| x.as_str().unwrap_or("")).collect()).unwrap_or_default();
        if has("wx") && wx.iter().any(|s| !s.is_empty()) {
            heading(&mut pg, &mut n, "Cuaca");
            lines(&mut pg, &format!("Pagi: {} | Siang: {} | Sore: {}", wx.first().unwrap_or(&"-"), wx.get(1).unwrap_or(&"-"), wx.get(2).unwrap_or(&"-")), 0.0);
        }
        let crew: Vec<&Value> = r["crew"].as_array().map(|a| a.iter().filter(|c| c[1].as_f64().unwrap_or(0.0) > 0.0).collect()).unwrap_or_default();
        if has("crew") && !crew.is_empty() {
            heading(&mut pg, &mut n, "Tenaga kerja");
            let mut tot = 0.0;
            for c in &crew {
                tot += c[1].as_f64().unwrap_or(0.0);
                lines(&mut pg, &format!("{}  -  {} orang", c[0].as_str().unwrap_or(""), c[1].as_f64().unwrap_or(0.0)), 8.0);
            }
            lines(&mut pg, &format!("Jumlah {tot} orang"), 0.0);
        }
        for (key, label, field) in [("task", "Pekerjaan hari ini", "tasks"), ("mat", "Material", "mats"), ("tool", "Peralatan", "tools")] {
            let rows: Vec<String> = r[field].as_array().map(|a| a.iter().map(row_text).filter(|s| !s.is_empty()).collect()).unwrap_or_default();
            if has(key) && !rows.is_empty() {
                heading(&mut pg, &mut n, label);
                for t in rows {
                    lines(&mut pg, &format!("- {t}"), 8.0);
                }
            }
        }
        if has("note") && r["note"].as_str().is_some_and(|s| !s.trim().is_empty()) {
            heading(&mut pg, &mut n, "Catatan");
            lines(&mut pg, r["note"].as_str().unwrap_or(""), 0.0);
        }
        let photos: Vec<Value> = if has("foto") { r["photos"].as_array().cloned().unwrap_or_default() } else { Vec::new() };
        let sig = |pg: &mut Pg| {
            if !has("sig") {
                return;
            }
            let y0 = pg.y.min(170.0).max(60.0) - 10.0;
            pg.y = y0;
            let cols = [(MX, proj["signerRole"].as_str().unwrap_or("Pelaksana"), proj["signer"].as_str().unwrap_or("")), (PW - MX - 190.0, proj["checkerRole"].as_str().unwrap_or("Pengawas"), proj["checker"].as_str().unwrap_or(""))];
            for (x, role, name) in cols {
                pg.y = y0;
                pg.text(x, role, 9.5, false);
                pg.y = y0 - 52.0;
                pg.text(x, name, 9.5, true);
                pg.line(x, x + 150.0, y0 - 54.0);
            }
        };
        if photos.is_empty() {
            sig(&mut pg);
            pages.push(pg);
        } else {
            pages.push(pg);
            let cols = if per <= 1 { 1 } else { 2 };
            let rows = per.div_ceil(cols);
            let cw = (PW - 2.0 * MX - 14.0 * (cols as f32 - 1.0)) / cols as f32;
            let top = PH - 80.0;
            let ch = (top - 70.0 - 14.0 * (rows as f32 - 1.0)) / rows as f32;
            for (gi, grp) in photos.chunks(per).enumerate() {
                let mut pg = Pg::new();
                pg.text(MX, &format!("Dokumentasi - {}", short_date(r["date"].as_str().unwrap_or(""))), 10.5, true);
                for (k, p) in grp.iter().enumerate() {
                    let (col, row) = (k % cols, k / cols);
                    let x = MX + col as f32 * (cw + 14.0);
                    let ytop = top - row as f32 * (ch + 14.0);
                    let bytes = load_ref(app, p["ref"].as_str().unwrap_or(""));
                    let cap_lines = {
                        let mut t = p["cap"].as_str().unwrap_or("").to_string();
                        if !p["pc"].is_null() {
                            t = format!("{t} ({})", pc_text(&p["pc"])).trim().to_string();
                        }
                        let stamp = [p["date"].as_str().map(short_date), p["time"].as_str().map(String::from)].into_iter().flatten().collect::<Vec<_>>().join(" ");
                        if !stamp.is_empty() {
                            t = format!("{t}  [{stamp}]").trim().to_string();
                        }
                        wrap(&t, 8.5, cw).into_iter().take(3).collect::<Vec<_>>()
                    };
                    let cap_h = 12.0 * cap_lines.len() as f32;
                    match bytes.ok().and_then(|b| image::load_from_memory(&b).ok()) {
                        Some(img) => {
                            let img = fit(img, 1400);
                            let (iw, ih) = (img.width() as f32, img.height() as f32);
                            let s = (cw / iw).min((ch - cap_h) / ih);
                            let (dw, dh) = (iw * s, ih * s);
                            let name = format!("I{k}");
                            if let Ok(j) = jpeg(&img, 80) {
                                let id = embed_jpeg(&mut doc, j, img.width(), img.height());
                                pg.c.push_str(&format!("q {dw:.1} 0 0 {dh:.1} {x:.1} {:.1} cm /{name} Do Q\n", ytop - dh));
                                pg.imgs.push((name, id));
                            }
                            let mut ty = ytop - dh - 11.0;
                            for l in cap_lines {
                                pg.c.push_str(&format!("BT /F1 8.5 Tf {x:.1} {ty:.1} Td ({}) Tj ET\n", pdf_text(&l)));
                                ty -= 11.0;
                            }
                        }
                        None => {
                            pg.rect(x, ytop - 60.0, cw, 60.0, 0.93);
                            pg.c.push_str(&format!("BT /F1 8.5 Tf {:.1} {:.1} Td (Foto tidak tersedia) Tj ET\n", x + 8.0, ytop - 34.0));
                        }
                    }
                }
                if (gi + 1) * per >= photos.len() {
                    sig(&mut pg);
                }
                pages.push(pg);
            }
        }
        let _ = ri;
    }

    let mut kids = Vec::new();
    let total = pages.len();
    for (i, mut pg) in pages.into_iter().enumerate() {
        pg.c.push_str(&format!("BT /F1 8 Tf {:.1} 28 Td (Halaman {} dari {}) Tj ET\n", PW - MX - 70.0, i + 1, total));
        let cid = doc.add_object(Stream::new(Dictionary::new(), pg.c.into_bytes()));
        let mut xo = Dictionary::new();
        for (n, id) in &pg.imgs {
            xo.set(n.as_str(), Object::Reference((*id, 0)));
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

    let docs = app.path().document_dir().map_err(|e| e.to_string())?;
    let dir = docs.join("Slide Bar").join("Catatan Lapangan").join(sanitize(pname));
    let stem = sanitize(a["file"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or("Laporan"));
    let out = unique_path(&dir, &stem, "pdf");
    doc.save(&out).map_err(|e| format!("Gagal menyimpan PDF: {e}"))?;
    Ok(json!(out.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekday_names() {
        assert_eq!(long_date("2026-12-19"), "Sabtu, 19 Desember 2026");
        assert_eq!(long_date("1970-01-01"), "Kamis, 1 Januari 1970");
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
