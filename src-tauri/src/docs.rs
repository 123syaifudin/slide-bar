//! Alat dokumen: PDF (gabung, pisah, atur halaman, gambar→PDF, kecilkan, nomor halaman,
//! watermark, tanda tangan), gambar (ubah ukuran/format/kompres), ganti nama massal, QR.
//! Semua diproses di laptop sendiri — tanpa internet.

use std::{
    fs,
    path::{Path, PathBuf},
};

use image::{DynamicImage, GenericImageView, ImageEncoder};
use lopdf::{dictionary, Document, Object, ObjectId, Stream};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

type Res<T> = Result<T, String>;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

/// Nama file hasil yang belum dipakai: "Nama (diedit).pdf", "Nama (diedit) 2.pdf", …
pub fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{stem}.{ext}"));
    let mut i = 2;
    while p.exists() {
        p = dir.join(format!("{stem} {i}.{ext}"));
        i += 1;
    }
    p
}

fn parts(path: &str) -> (PathBuf, String) {
    let p = Path::new(path);
    let dir = p.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "dokumen".into());
    (dir, stem)
}

fn progress<R: tauri::Runtime>(app: &AppHandle<R>, job: &str, done: usize, total: usize) {
    let _ = app.emit("job-progress", json!({ "job": job, "done": done, "total": total }));
}

fn file_size(p: &Path) -> u64 {
    fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

// =====================================================================
//  PDF — dasar
// =====================================================================

fn load_pdf(path: &str) -> Res<Document> {
    let doc = Document::load(path).map_err(|err| {
        let m = err.to_string();
        if m.to_lowercase().contains("decrypt") || m.to_lowercase().contains("password") {
            format!("{} dikunci kata sandi", file_name(path))
        } else {
            format!("Gagal membaca {}: {m}", file_name(path))
        }
    })?;
    if doc.is_encrypted() {
        return Err(format!("{} dikunci kata sandi", file_name(path)));
    }
    Ok(doc)
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| path.into())
}

const INHERITABLE: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

/// Salin atribut yang diwarisi dari node induk ke setiap halaman, supaya halaman
/// tetap utuh ketika susunan halaman dibangun ulang.
fn materialize_inherited(doc: &mut Document) {
    let pages: Vec<ObjectId> = doc.get_pages().values().cloned().collect();
    for pid in pages {
        let mut found: Vec<(Vec<u8>, Object)> = Vec::new();
        {
            let Ok(page) = doc.get_dictionary(pid) else { continue };
            let mut missing: Vec<&[u8]> = INHERITABLE.iter().copied().filter(|k| !page.has(k)).collect();
            let mut parent = page.get(b"Parent").and_then(Object::as_reference).ok();
            let mut guard = 0;
            while let (Some(par), false) = (parent, missing.is_empty()) {
                guard += 1;
                if guard > 64 {
                    break;
                }
                let Ok(node) = doc.get_dictionary(par) else { break };
                missing.retain(|k| {
                    if let Ok(v) = node.get(k) {
                        found.push((k.to_vec(), v.clone()));
                        false
                    } else {
                        true
                    }
                });
                parent = node.get(b"Parent").and_then(Object::as_reference).ok();
            }
        }
        if let Ok(page) = doc.get_dictionary_mut(pid) {
            for (k, v) in found {
                page.set(k, v);
            }
        }
    }
}

/// Bangun ulang pohon halaman: satu node /Pages berisi `pages` sesuai urutan.
fn rebuild_pages(doc: &mut Document, pages: &[ObjectId]) -> Res<()> {
    let pages_id = doc.new_object_id();
    for &pid in pages {
        let page = doc.get_dictionary_mut(pid).map_err(e)?;
        page.set("Parent", pages_id);
    }
    let kids: Vec<Object> = pages.iter().map(|&id| Object::Reference(id)).collect();
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => pages.len() as i64 }),
    );
    let catalog = doc.catalog_mut().map_err(e)?;
    catalog.set("Pages", pages_id);
    // Bookmark & label halaman bisa menunjuk halaman yang sudah tidak ada
    catalog.remove(b"Outlines");
    catalog.remove(b"PageLabels");
    Ok(())
}

fn finish_and_save(doc: &mut Document, out: &Path) -> Res<()> {
    doc.prune_objects();
    doc.renumber_objects();
    doc.compress();
    doc.save(out).map_err(|err| format!("Gagal menyimpan: {err}"))?;
    Ok(())
}

/// "1-3, 5, 8-" → [1,2,3,5,8,…,total] (nomor halaman mulai 1)
pub fn parse_ranges(spec: &str, total: u32) -> Res<Vec<Vec<u32>>> {
    let mut out = Vec::new();
    for part in spec.split([',', ';']) {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let (a, b) = match p.split_once('-') {
            Some((a, b)) => {
                let a = if a.trim().is_empty() { 1 } else { a.trim().parse::<u32>().map_err(|_| format!("Rentang tidak valid: {p}"))? };
                let b = if b.trim().is_empty() { total } else { b.trim().parse::<u32>().map_err(|_| format!("Rentang tidak valid: {p}"))? };
                (a, b)
            }
            None => {
                let n = p.parse::<u32>().map_err(|_| format!("Nomor halaman tidak valid: {p}"))?;
                (n, n)
            }
        };
        if a == 0 || b == 0 || a > total || b > total || a > b {
            return Err(format!("Halaman {p} di luar jangkauan (1–{total})"));
        }
        out.push((a..=b).collect());
    }
    if out.is_empty() {
        return Err("Tulis halaman yang diinginkan, mis. 1-3, 5".into());
    }
    Ok(out)
}

#[derive(Serialize)]
pub struct PdfInfo {
    path: String,
    name: String,
    pages: u32,
    size: u64,
}

#[tauri::command(async)]
pub fn pdf_info(paths: Vec<String>) -> Vec<Value> {
    paths
        .into_iter()
        .map(|p| match load_pdf(&p) {
            Ok(doc) => json!(PdfInfo { name: file_name(&p), pages: doc.get_pages().len() as u32, size: file_size(Path::new(&p)), path: p }),
            Err(err) => json!({ "path": p, "name": file_name(&p), "error": err }),
        })
        .collect()
}

// =====================================================================
//  PDF — gabung, pisah, atur halaman
// =====================================================================

#[tauri::command(async)]
pub fn pdf_merge<R: tauri::Runtime>(app: AppHandle<R>, paths: Vec<String>) -> Res<Value> {
    if paths.len() < 2 {
        return Err("Pilih minimal 2 PDF untuk digabung".into());
    }
    let mut base: Option<Document> = None;
    let mut all_pages: Vec<ObjectId> = Vec::new();
    let mut max_id = 1;
    for (i, p) in paths.iter().enumerate() {
        progress(&app, "merge", i, paths.len());
        let mut doc = load_pdf(p)?;
        materialize_inherited(&mut doc);
        doc.renumber_objects_with(max_id);
        max_id = doc.max_id + 1;
        let pages: Vec<ObjectId> = doc.get_pages().values().cloned().collect();
        all_pages.extend(pages);
        match base.as_mut() {
            None => base = Some(doc),
            Some(b) => {
                b.objects.extend(doc.objects);
                b.max_id = b.max_id.max(doc.max_id);
            }
        }
    }
    let mut doc = base.unwrap();
    rebuild_pages(&mut doc, &all_pages)?;
    let (dir, stem) = parts(&paths[0]);
    let out = unique_path(&dir, &format!("{stem} (gabungan)"), "pdf");
    finish_and_save(&mut doc, &out)?;
    progress(&app, "merge", paths.len(), paths.len());
    Ok(json!({ "files": [out], "pages": all_pages.len(), "size": file_size(&out) }))
}

/// mode "ranges": satu file per rentang · "each": satu file per halaman
#[tauri::command(async)]
pub fn pdf_split<R: tauri::Runtime>(app: AppHandle<R>, path: String, spec: String, mode: String) -> Res<Value> {
    let src = load_pdf(&path)?;
    let total = src.get_pages().len() as u32;
    let groups: Vec<Vec<u32>> = if mode == "each" { (1..=total).map(|n| vec![n]).collect() } else { parse_ranges(&spec, total)? };
    let (dir, stem) = parts(&path);
    let mut files = Vec::new();
    for (i, g) in groups.iter().enumerate() {
        progress(&app, "split", i, groups.len());
        let mut doc = src.clone();
        materialize_inherited(&mut doc);
        let pages = doc.get_pages();
        let keep: Vec<ObjectId> = g.iter().filter_map(|n| pages.get(n).cloned()).collect();
        rebuild_pages(&mut doc, &keep)?;
        let label = if g.len() == 1 { format!("hal {}", g[0]) } else { format!("hal {}-{}", g[0], g[g.len() - 1]) };
        let out = unique_path(&dir, &format!("{stem} ({label})"), "pdf");
        finish_and_save(&mut doc, &out)?;
        files.push(out);
    }
    progress(&app, "split", groups.len(), groups.len());
    Ok(json!({ "files": files }))
}

#[derive(Deserialize)]
pub struct PageOp {
    /// nomor halaman asli (mulai 1)
    page: u32,
    /// putaran tambahan: 0, 90, 180, 270
    #[serde(default)]
    rotate: i64,
}

/// Simpan susunan baru: urutan = daftar `pages` (yang tidak ada = dihapus), dengan putaran.
#[tauri::command(async)]
pub fn pdf_arrange(path: String, pages: Vec<PageOp>) -> Res<Value> {
    if pages.is_empty() {
        return Err("Tidak ada halaman tersisa".into());
    }
    let mut doc = load_pdf(&path)?;
    materialize_inherited(&mut doc);
    let map = doc.get_pages();
    let mut order = Vec::new();
    let mut used = std::collections::HashSet::new();
    for op in &pages {
        let Some(&pid) = map.get(&op.page) else { continue };
        // halaman yang sama dipakai dua kali → salin objek halamannya
        let pid = if used.insert(pid) {
            pid
        } else {
            let copy = doc.get_object(pid).map_err(e)?.clone();
            doc.add_object(copy)
        };
        if op.rotate % 360 != 0 {
            let page = doc.get_dictionary_mut(pid).map_err(e)?;
            let cur = page.get(b"Rotate").and_then(Object::as_i64).unwrap_or(0);
            page.set("Rotate", ((cur + op.rotate) % 360 + 360) % 360);
        }
        order.push(pid);
    }
    rebuild_pages(&mut doc, &order)?;
    let (dir, stem) = parts(&path);
    let out = unique_path(&dir, &format!("{stem} (diedit)"), "pdf");
    finish_and_save(&mut doc, &out)?;
    Ok(json!({ "files": [out], "pages": order.len() }))
}

// =====================================================================
//  Gambar → PDF
// =====================================================================

const MM: f32 = 72.0 / 25.4;

fn paper_size(paper: &str) -> Option<(f32, f32)> {
    match paper {
        "A4" => Some((210.0 * MM, 297.0 * MM)),
        "F4" => Some((215.0 * MM, 330.0 * MM)),
        "Letter" => Some((215.9 * MM, 279.4 * MM)),
        "A5" => Some((148.0 * MM, 210.0 * MM)),
        _ => None, // "fit": ukuran mengikuti gambar
    }
}

fn open_image(path: &str) -> Res<DynamicImage> {
    image::ImageReader::open(path)
        .map_err(e)?
        .with_guessed_format()
        .map_err(e)?
        .decode()
        .map_err(|err| format!("{} tidak bisa dibaca: {err}", file_name(path)))
}

fn jpeg_bytes(img: &DynamicImage, quality: u8) -> Res<Vec<u8>> {
    let rgb = img.to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(&rgb)
        .map_err(e)?;
    Ok(out)
}

/// Tambahkan gambar sebagai XObject. Gambar transparan disimpan lossless + SMask.
fn add_image_xobject(doc: &mut Document, img: &DynamicImage, jpeg_quality: Option<u8>) -> Res<ObjectId> {
    let (w, h) = img.dimensions();
    let has_alpha = img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p.0[3] < 255);
    if has_alpha || jpeg_quality.is_none() {
        let rgba = img.to_rgba8();
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        let mut alpha = Vec::with_capacity((w * h) as usize);
        for p in rgba.pixels() {
            rgb.extend_from_slice(&p.0[..3]);
            alpha.push(p.0[3]);
        }
        let mut dict = dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
        };
        if has_alpha {
            let mut s = Stream::new(
                dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 },
                alpha,
            );
            let _ = s.compress();
            let smask = doc.add_object(s);
            dict.set("SMask", smask);
        }
        let mut s = Stream::new(dict, rgb);
        let _ = s.compress();
        return Ok(doc.add_object(s));
    }
    let data = jpeg_bytes(img, jpeg_quality.unwrap_or(90))?;
    let s = Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8, "Filter" => "DCTDecode",
        },
        data,
    )
    .with_compression(false);
    Ok(doc.add_object(s))
}

#[derive(Deserialize)]
pub struct ImgPdfOpts {
    #[serde(default = "default_paper")]
    paper: String,
    #[serde(default)]
    orientation: String, // auto | portrait | landscape
    #[serde(default = "default_margin")]
    margin_mm: f32,
    #[serde(default)]
    name: Option<String>,
}
fn default_paper() -> String {
    "A4".into()
}
fn default_margin() -> f32 {
    10.0
}

#[tauri::command(async)]
pub fn images_to_pdf<R: tauri::Runtime>(app: AppHandle<R>, paths: Vec<String>, opts: ImgPdfOpts) -> Res<Value> {
    if paths.is_empty() {
        return Err("Pilih minimal 1 gambar".into());
    }
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut kids = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        progress(&app, "img2pdf", i, paths.len());
        let mut img = open_image(p)?;
        // batasi resolusi supaya file tidak membengkak (±300 dpi untuk A4)
        let (w0, h0) = img.dimensions();
        if w0.max(h0) > 3600 {
            img = img.resize(3600, 3600, image::imageops::FilterType::Lanczos3);
        }
        let (iw, ih) = img.dimensions();
        let (iw, ih) = (iw as f32, ih as f32);
        let (pw, ph) = match paper_size(&opts.paper) {
            Some((a, b)) => {
                let landscape = match opts.orientation.as_str() {
                    "landscape" => true,
                    "portrait" => false,
                    _ => iw > ih,
                };
                if landscape { (b, a) } else { (a, b) }
            }
            None => (iw * 72.0 / 150.0, ih * 72.0 / 150.0),
        };
        let m = if paper_size(&opts.paper).is_some() { opts.margin_mm.clamp(0.0, 50.0) * MM } else { 0.0 };
        let (bw, bh) = ((pw - 2.0 * m).max(1.0), (ph - 2.0 * m).max(1.0));
        let scale = (bw / iw).min(bh / ih);
        let (dw, dh) = (iw * scale, ih * scale);
        let (x, y) = ((pw - dw) / 2.0, (ph - dh) / 2.0);
        let xo = add_image_xobject(&mut doc, &img, Some(88))?;
        let content = format!("q {dw:.3} 0 0 {dh:.3} {x:.3} {y:.3} cm /Im0 Do Q");
        let cid = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), Object::Real(pw as f64), Object::Real(ph as f64)],
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => xo } },
            "Contents" => cid,
        });
        kids.push(Object::Reference(page));
    }
    let count = kids.len() as i64;
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    let (dir, stem) = parts(&paths[0]);
    let name = opts.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| if paths.len() == 1 { stem.clone() } else { format!("{stem} dkk") });
    let out = unique_path(&dir, &sanitize(&name), "pdf");
    doc.compress();
    doc.save(&out).map_err(|err| format!("Gagal menyimpan: {err}"))?;
    progress(&app, "img2pdf", paths.len(), paths.len());
    Ok(json!({ "files": [out], "pages": count, "size": file_size(&out) }))
}

pub fn sanitize(name: &str) -> String {
    name.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '-' } else { c }).collect::<String>().trim().to_string()
}

// =====================================================================
//  PDF — kecilkan ukuran (kompres ulang gambar di dalam PDF)
// =====================================================================

#[tauri::command(async)]
pub fn pdf_compress<R: tauri::Runtime>(app: AppHandle<R>, path: String, level: String) -> Res<Value> {
    let (max_side, quality) = match level.as_str() {
        "kuat" => (1100u32, 45u8),
        "ringan" => (2400, 80),
        _ => (1600, 62),
    };
    let before = file_size(Path::new(&path));
    let bytes = compress_bytes(&app, &path, max_side, quality)?;
    let (dir, stem) = parts(&path);
    let out = unique_path(&dir, &format!("{stem} (kecil)"), "pdf");
    fs::write(&out, &bytes).map_err(|err| format!("Gagal menyimpan: {err}"))?;
    Ok(json!({ "files": [out], "before": before, "after": bytes.len() }))
}

/// Pas berkas: kecilkan PDF sampai di bawah batas ukuran (mis. maks 1 MB untuk pendaftaran).
/// Dicoba bertahap dari kualitas tertinggi; hasil terbaik yang memenuhi batas dipakai.
#[tauri::command(async)]
pub fn pdf_fit<R: tauri::Runtime>(app: AppHandle<R>, path: String, max_bytes: u64) -> Res<Value> {
    let before = file_size(Path::new(&path));
    let (dir, stem) = parts(&path);
    let kb = (max_bytes / 1024).max(1);
    let label = if kb >= 1024 { format!("maks {} MB", (kb as f64 / 1024.0 * 10.0).round() / 10.0).replace('.', ",") } else { format!("maks {kb} KB") };
    if before <= max_bytes {
        let out = unique_path(&dir, &format!("{stem} ({label})"), "pdf");
        fs::copy(&path, &out).map_err(e)?;
        return Ok(json!({ "files": [out], "before": before, "after": before, "reached": true }));
    }
    let ladder: [(u32, u8); 8] = [(2400, 82), (2000, 72), (1600, 62), (1300, 52), (1100, 45), (900, 38), (720, 32), (560, 26)];
    let mut best: Option<Vec<u8>> = None;
    for (i, (side, q)) in ladder.iter().enumerate() {
        progress(&app, "fit", i, ladder.len());
        let bytes = compress_bytes(&app, &path, *side, *q)?;
        let ok = bytes.len() as u64 <= max_bytes;
        if best.as_ref().map(|b| bytes.len() < b.len()).unwrap_or(true) {
            best = Some(bytes);
        }
        if ok {
            break;
        }
    }
    progress(&app, "fit", ladder.len(), ladder.len());
    let bytes = best.ok_or("Gagal memproses PDF")?;
    let out = unique_path(&dir, &format!("{stem} ({label})"), "pdf");
    fs::write(&out, &bytes).map_err(e)?;
    Ok(json!({ "files": [out], "before": before, "after": bytes.len(), "reached": bytes.len() as u64 <= max_bytes }))
}

fn compress_bytes<R: tauri::Runtime>(app: &AppHandle<R>, path: &str, max_side: u32, quality: u8) -> Res<Vec<u8>> {
    let mut doc = load_pdf(path)?;
    let ids: Vec<ObjectId> = doc.objects.keys().cloned().collect();
    let total = ids.len();
    for (n, id) in ids.into_iter().enumerate() {
        if n % 50 == 0 {
            progress(app, "compress", n, total);
        }
        let Ok(Object::Stream(stream)) = doc.get_object(id) else { continue };
        let d = &stream.dict;
        if d.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Image".as_slice()) {
            continue;
        }
        if d.has(b"SMask") || d.get(b"ImageMask").and_then(Object::as_bool).unwrap_or(false) {
            continue; // gambar transparan/masker dibiarkan agar tidak rusak
        }
        let filter = match d.get(b"Filter") {
            Ok(Object::Name(n)) => n.clone(),
            Ok(Object::Array(a)) if a.len() == 1 => a[0].as_name().map(|n| n.to_vec()).unwrap_or_default(),
            Ok(_) => continue,
            Err(_) => Vec::new(),
        };
        let bpc = d.get(b"BitsPerComponent").and_then(Object::as_i64).unwrap_or(8);
        let cs = d.get(b"ColorSpace").and_then(Object::as_name).map(|n| n.to_vec()).unwrap_or_default();
        let (w, h) = (
            d.get(b"Width").and_then(Object::as_i64).unwrap_or(0) as u32,
            d.get(b"Height").and_then(Object::as_i64).unwrap_or(0) as u32,
        );
        if w < 64 || h < 64 {
            continue;
        }
        let decoded: Option<DynamicImage> = if filter == b"DCTDecode" {
            image::load_from_memory_with_format(&stream.content, image::ImageFormat::Jpeg).ok()
        } else if (filter == b"FlateDecode" || filter.is_empty()) && bpc == 8 && (cs == b"DeviceRGB" || cs == b"DeviceGray") {
            stream.decompressed_content().ok().and_then(|raw| {
                if cs == b"DeviceRGB" {
                    image::RgbImage::from_raw(w, h, raw).map(DynamicImage::ImageRgb8)
                } else {
                    image::GrayImage::from_raw(w, h, raw).map(DynamicImage::ImageLuma8)
                }
            })
        } else {
            None
        };
        let Some(mut img) = decoded else { continue };
        if w.max(h) > max_side {
            img = img.resize(max_side, max_side, image::imageops::FilterType::Triangle);
        }
        let gray = matches!(img, DynamicImage::ImageLuma8(_));
        let mut data = Vec::new();
        let ok = if gray {
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, quality).encode_image(&img.to_luma8()).is_ok()
        } else {
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, quality).encode_image(&img.to_rgb8()).is_ok()
        };
        if !ok || data.len() >= stream.content.len() {
            continue;
        }
        let (nw, nh) = img.dimensions();
        if let Ok(Object::Stream(s)) = doc.get_object_mut(id) {
            s.dict.set("Filter", "DCTDecode");
            s.dict.remove(b"DecodeParms");
            s.dict.set("Width", nw as i64);
            s.dict.set("Height", nh as i64);
            s.dict.set("ColorSpace", if gray { "DeviceGray" } else { "DeviceRGB" });
            s.dict.set("BitsPerComponent", 8);
            s.set_content(data);
            s.allows_compression = false;
        }
    }
    doc.prune_objects();
    doc.compress();
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|err| format!("Gagal menyimpan: {err}"))?;
    progress(app, "compress", total, total);
    Ok(out)
}

// =====================================================================
//  PDF — nomor halaman, watermark, tanda tangan / stempel
// =====================================================================

#[derive(Deserialize)]
pub struct StampOpts {
    #[serde(default)]
    numbers: bool,
    #[serde(default = "default_numpos")]
    number_pos: String, // bottom-center | bottom-right | top-right
    #[serde(default = "one")]
    number_start: i64,
    #[serde(default)]
    number_format: String, // "n" | "n/total" | "Halaman n"
    #[serde(default)]
    watermark: String,
    #[serde(default = "default_opacity")]
    watermark_opacity: f32,
    #[serde(default)]
    image: Option<String>,
    #[serde(default)]
    image_pages: String, // all | first | last | "2,5"
    #[serde(default = "default_imgpos")]
    image_pos: String, // bottom-right | bottom-left | bottom-center | top-right | center
    #[serde(default = "default_imgw")]
    image_width_mm: f32,
}
fn default_numpos() -> String {
    "bottom-center".into()
}
fn one() -> i64 {
    1
}
fn default_opacity() -> f32 {
    0.15
}
fn default_imgpos() -> String {
    "bottom-right".into()
}
fn default_imgw() -> f32 {
    40.0
}

pub fn pdf_text(s: &str) -> String {
    // Helvetica + WinAnsi: ganti karakter di luar Latin-1 dengan '?'
    s.chars()
        .map(|c| match c {
            '(' => "\\(".to_string(),
            ')' => "\\)".to_string(),
            '\\' => "\\\\".to_string(),
            c if (c as u32) < 256 => {
                if (c as u32) < 128 { c.to_string() } else { format!("\\{:03o}", c as u32) }
            }
            _ => "?".to_string(),
        })
        .collect()
}

pub fn text_width(s: &str, size: f32) -> f32 {
    s.chars().map(|c| if c.is_ascii_digit() { 0.556 } else if c == ' ' { 0.278 } else if c.is_uppercase() { 0.68 } else { 0.52 }).sum::<f32>() * size
}

fn page_box(doc: &Document, pid: ObjectId) -> (f32, f32, f32, f32) {
    let dict = doc.get_dictionary(pid).ok();
    let arr = dict
        .and_then(|d| d.get(b"CropBox").or_else(|_| d.get(b"MediaBox")).ok())
        .and_then(|o| match o {
            Object::Reference(r) => doc.get_object(*r).ok(),
            o => Some(o),
        })
        .and_then(|o| o.as_array().ok());
    let num = |o: &Object| o.as_float().unwrap_or(0.0);
    match arr {
        Some(a) if a.len() == 4 => (num(&a[0]), num(&a[1]), num(&a[2]), num(&a[3])),
        _ => (0.0, 0.0, 595.0, 842.0),
    }
}

/// Ambil (atau buat) kamus Resources milik halaman sendiri, lalu jalankan `f` padanya.
fn with_resources(doc: &mut Document, pid: ObjectId, f: impl FnOnce(&mut lopdf::Dictionary)) -> Res<()> {
    let res_obj = doc.get_dictionary(pid).map_err(e)?.get(b"Resources").ok().cloned();
    match res_obj {
        Some(Object::Reference(rid)) => {
            // salin supaya halaman lain yang berbagi Resources tidak ikut berubah
            let mut d = doc.get_dictionary(rid).map_err(e)?.clone();
            f(&mut d);
            doc.get_dictionary_mut(pid).map_err(e)?.set("Resources", Object::Dictionary(d));
        }
        Some(Object::Dictionary(mut d)) => {
            f(&mut d);
            doc.get_dictionary_mut(pid).map_err(e)?.set("Resources", Object::Dictionary(d));
        }
        _ => {
            let mut d = lopdf::Dictionary::new();
            f(&mut d);
            doc.get_dictionary_mut(pid).map_err(e)?.set("Resources", Object::Dictionary(d));
        }
    }
    Ok(())
}

fn sub_dict_set(res: &mut lopdf::Dictionary, cat: &[u8], key: &str, val: Object) {
    let mut sub = match res.get(cat) {
        Ok(Object::Dictionary(d)) => d.clone(),
        _ => lopdf::Dictionary::new(),
    };
    // kategori berupa referensi tidak bisa diubah langsung; diganti salinan berisi entri lama + baru
    sub.set(key, val);
    res.set(cat.to_vec(), Object::Dictionary(sub));
}

/// Tambahkan isi baru di atas halaman, dengan isi lama dibungkus q/Q supaya tidak saling memengaruhi.
fn overlay(doc: &mut Document, pid: ObjectId, content: String) -> Res<()> {
    let q = doc.add_object(Stream::new(dictionary! {}, b"q\n".to_vec()));
    let qq = doc.add_object(Stream::new(dictionary! {}, format!("\nQ\n{content}").into_bytes()));
    let page = doc.get_dictionary_mut(pid).map_err(e)?;
    let mut list = vec![Object::Reference(q)];
    match page.get(b"Contents") {
        Ok(Object::Reference(r)) => list.push(Object::Reference(*r)),
        Ok(Object::Array(a)) => list.extend(a.iter().cloned()),
        _ => {}
    }
    list.push(Object::Reference(qq));
    page.set("Contents", list);
    Ok(())
}

fn resolve_ref_dicts(doc: &mut Document, pid: ObjectId) {
    // Jika /Font atau /XObject di Resources berupa referensi, salin isinya agar bisa ditambah
    let Ok(Object::Dictionary(res)) = doc.get_dictionary(pid).and_then(|p| p.get(b"Resources")).cloned() else { return };
    let mut res = res;
    let mut changed = false;
    for cat in [b"Font".as_slice(), b"XObject", b"ExtGState"] {
        if let Ok(Object::Reference(r)) = res.get(cat) {
            if let Ok(d) = doc.get_dictionary(*r) {
                res.set(cat.to_vec(), Object::Dictionary(d.clone()));
                changed = true;
            }
        }
    }
    if changed {
        if let Ok(p) = doc.get_dictionary_mut(pid) {
            p.set("Resources", Object::Dictionary(res));
        }
    }
}

#[tauri::command(async)]
pub fn pdf_stamp<R: tauri::Runtime>(app: AppHandle<R>, path: String, opts: StampOpts) -> Res<Value> {
    if !opts.numbers && opts.watermark.trim().is_empty() && opts.image.is_none() {
        return Err("Pilih minimal satu: nomor halaman, watermark, atau tanda tangan".into());
    }
    let mut doc = load_pdf(&path)?;
    materialize_inherited(&mut doc);
    let pages: Vec<(u32, ObjectId)> = doc.get_pages().into_iter().collect();
    let total = pages.len() as u32;
    let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let font_b = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica-Bold", "Encoding" => "WinAnsiEncoding" });
    let gs = doc.add_object(dictionary! { "Type" => "ExtGState", "ca" => Object::Real(opts.watermark_opacity.clamp(0.03, 1.0) as f64), "CA" => Object::Real(opts.watermark_opacity.clamp(0.03, 1.0) as f64) });
    let stamp = match &opts.image {
        Some(p) => {
            let img = open_image(p)?;
            let (iw, ih) = img.dimensions();
            Some((add_image_xobject(&mut doc, &img, None)?, iw as f32, ih as f32))
        }
        None => None,
    };
    let stamp_pages: Vec<u32> = match opts.image_pages.as_str() {
        "first" => vec![1],
        "last" | "" => vec![total],
        "all" => (1..=total).collect(),
        spec => parse_ranges(spec, total)?.into_iter().flatten().collect(),
    };

    for (i, (num, pid)) in pages.iter().enumerate() {
        if i % 20 == 0 {
            progress(&app, "stamp", i, pages.len());
        }
        resolve_ref_dicts(&mut doc, *pid);
        let (x0, y0, x1, y1) = page_box(&doc, *pid);
        let (w, h) = (x1 - x0, y1 - y0);
        let mut c = String::new();
        // Watermark diagonal di tengah halaman
        let wm = opts.watermark.trim();
        if !wm.is_empty() {
            let size = (w.min(h) / (wm.chars().count() as f32 * 0.62)).clamp(24.0, 110.0);
            let tw = text_width(wm, size);
            let ang = (h / w).atan();
            let (cs, sn) = (ang.cos(), ang.sin());
            let cx = x0 + w / 2.0 - (tw / 2.0) * cs + (size * 0.35) * sn;
            let cy = y0 + h / 2.0 - (tw / 2.0) * sn - (size * 0.35) * cs;
            c += &format!(
                "q /SBgs gs 0.85 0.15 0.15 rg BT /SBfb {size:.1} Tf {cs:.4} {sn:.4} {:.4} {cs:.4} {cx:.2} {cy:.2} Tm ({}) Tj ET Q\n",
                -sn,
                pdf_text(wm)
            );
        }
        // Nomor halaman
        if opts.numbers {
            let n = opts.number_start + i as i64;
            let label = match opts.number_format.as_str() {
                "n/total" => format!("{n} / {}", opts.number_start + total as i64 - 1),
                "Halaman n" => format!("Halaman {n}"),
                _ => n.to_string(),
            };
            let size = 10.0;
            let tw = text_width(&label, size);
            let (tx, ty) = match opts.number_pos.as_str() {
                "bottom-right" => (x1 - 36.0 - tw, y0 + 24.0),
                "top-right" => (x1 - 36.0 - tw, y1 - 30.0),
                _ => (x0 + (w - tw) / 2.0, y0 + 24.0),
            };
            c += &format!("q 0.25 0.25 0.25 rg BT /SBf {size} Tf {tx:.2} {ty:.2} Td ({}) Tj ET Q\n", pdf_text(&label));
        }
        // Tanda tangan / stempel
        if let Some((_xo, iw, ih)) = stamp {
            if stamp_pages.contains(num) {
                let dw = opts.image_width_mm.clamp(5.0, 200.0) * MM;
                let dh = dw * ih / iw;
                let mgn = 15.0 * MM;
                let (px, py) = match opts.image_pos.as_str() {
                    "bottom-left" => (x0 + mgn, y0 + mgn),
                    "bottom-center" => (x0 + (w - dw) / 2.0, y0 + mgn),
                    "top-right" => (x1 - mgn - dw, y1 - mgn - dh),
                    "center" => (x0 + (w - dw) / 2.0, y0 + (h - dh) / 2.0),
                    _ => (x1 - mgn - dw, y0 + mgn),
                };
                c += &format!("q {dw:.3} 0 0 {dh:.3} {px:.3} {py:.3} cm /SBim Do Q\n");
            }
        }
        if c.is_empty() {
            continue;
        }
        with_resources(&mut doc, *pid, |res| {
            sub_dict_set(res, b"Font", "SBf", Object::Reference(font));
            sub_dict_set(res, b"Font", "SBfb", Object::Reference(font_b));
            sub_dict_set(res, b"ExtGState", "SBgs", Object::Reference(gs));
            if let Some((xo, _, _)) = stamp {
                sub_dict_set(res, b"XObject", "SBim", Object::Reference(xo));
            }
        })?;
        overlay(&mut doc, *pid, c)?;
    }
    let (dir, stem) = parts(&path);
    let out = unique_path(&dir, &format!("{stem} (ditandai)"), "pdf");
    doc.prune_objects();
    doc.compress();
    doc.save(&out).map_err(|err| format!("Gagal menyimpan: {err}"))?;
    progress(&app, "stamp", pages.len(), pages.len());
    Ok(json!({ "files": [out] }))
}

// =====================================================================
//  PDF → gambar, pratinjau halaman, Office → PDF  (Windows)
// =====================================================================

/// Pratinjau halaman (indeks mulai 0) sebagai data URL PNG kecil.
#[tauri::command(async)]
pub fn pdf_thumbs(path: String, pages: Vec<u32>, width: u32) -> Res<Vec<Value>> {
    #[cfg(windows)]
    {
        use base64::Engine;
        let mut out = Vec::new();
        crate::win::pdf_render(&path, Some(&pages), Some(width.clamp(40, 600)), 96.0, |i, png, _| {
            out.push(json!({ "page": i, "url": format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)) }));
        })?;
        return Ok(out);
    }
    #[cfg(not(windows))]
    {
        let _ = (path, pages, width);
        Err("Pratinjau PDF hanya tersedia di Windows".into())
    }
}

#[tauri::command(async)]
pub fn pdf_to_images<R: tauri::Runtime>(app: AppHandle<R>, path: String, pages: Vec<u32>, format: String, dpi: f64) -> Res<Value> {
    #[cfg(windows)]
    {
        let (dir, stem) = parts(&path);
        let folder = unique_path(&dir, &format!("{stem} (gambar)"), "x").with_extension("");
        fs::create_dir_all(&folder).map_err(e)?;
        let jpg = format == "jpg";
        let mut files = Vec::new();
        let mut err: Option<String> = None;
        let sel = if pages.is_empty() { None } else { Some(pages.as_slice()) };
        let mut done = 0usize;
        crate::win::pdf_render(&path, sel, None, dpi.clamp(36.0, 600.0), |i, png, total| {
            done += 1;
            progress(&app, "pdf2img", done, total as usize);
            let name = format!("{stem} - hal {:03}.{}", i + 1, if jpg { "jpg" } else { "png" });
            let target = folder.join(name);
            let res = if jpg {
                image::load_from_memory(&png).map_err(e).and_then(|img| jpeg_bytes(&img, 90)).and_then(|b| fs::write(&target, b).map_err(e))
            } else {
                fs::write(&target, png).map_err(e)
            };
            match res {
                Ok(_) => files.push(target),
                Err(x) => err = Some(x),
            }
        })?;
        if let Some(x) = err {
            return Err(x);
        }
        return Ok(json!({ "files": files, "folder": folder }));
    }
    #[cfg(not(windows))]
    {
        let _ = (app, path, pages, format, dpi);
        Err("Hanya tersedia di Windows".into())
    }
}

#[tauri::command(async)]
pub fn office_to_pdf<R: tauri::Runtime>(paths: Vec<String>, app: AppHandle<R>) -> Res<Value> {
    #[cfg(windows)]
    {
        let mut files = Vec::new();
        for (i, p) in paths.iter().enumerate() {
            progress(&app, "office", i, paths.len());
            let (dir, stem) = parts(p);
            let out = unique_path(&dir, &stem, "pdf");
            crate::win::office_to_pdf(p, &out.to_string_lossy())?;
            files.push(out);
        }
        progress(&app, "office", paths.len(), paths.len());
        return Ok(json!({ "files": files }));
    }
    #[cfg(not(windows))]
    {
        let _ = (paths, app);
        Err("Hanya tersedia di Windows".into())
    }
}

// =====================================================================
//  Alat gambar
// =====================================================================

#[tauri::command(async)]
pub fn image_info(paths: Vec<String>) -> Vec<Value> {
    paths
        .into_iter()
        .map(|p| {
            let dim = image::image_dimensions(&p).ok();
            json!({ "path": p, "name": file_name(&p), "size": file_size(Path::new(&p)), "w": dim.map(|d| d.0), "h": dim.map(|d| d.1) })
        })
        .collect()
}

#[derive(Deserialize)]
pub struct ImgOpts {
    #[serde(default)]
    max_side: Option<u32>,
    #[serde(default)]
    percent: Option<u32>,
    #[serde(default = "default_fmt")]
    format: String, // same | jpg | png | webp
    #[serde(default = "default_q")]
    quality: u8,
}
fn default_fmt() -> String {
    "same".into()
}
fn default_q() -> u8 {
    82
}

#[tauri::command(async)]
pub fn image_process<R: tauri::Runtime>(app: AppHandle<R>, paths: Vec<String>, opts: ImgOpts) -> Res<Value> {
    let mut results = Vec::new();
    let (mut before, mut after) = (0u64, 0u64);
    for (i, p) in paths.iter().enumerate() {
        progress(&app, "image", i, paths.len());
        let mut img = open_image(p)?;
        let (w, h) = img.dimensions();
        if let Some(pct) = opts.percent.filter(|v| *v > 0 && *v < 100) {
            img = img.resize((w * pct / 100).max(1), (h * pct / 100).max(1), image::imageops::FilterType::Lanczos3);
        } else if let Some(m) = opts.max_side.filter(|m| *m > 0 && w.max(h) > *m) {
            img = img.resize(m, m, image::imageops::FilterType::Lanczos3);
        }
        let src_ext = Path::new(p).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let fmt = match opts.format.as_str() {
            "same" => match src_ext.as_str() {
                "png" => "png",
                "webp" => "webp",
                _ => "jpg",
            },
            f => f,
        };
        let mut data = Vec::new();
        match fmt {
            "png" => {
                let rgba = img.to_rgba8();
                image::codecs::png::PngEncoder::new_with_quality(&mut data, image::codecs::png::CompressionType::Best, image::codecs::png::FilterType::Adaptive)
                    .write_image(&rgba, rgba.width(), rgba.height(), image::ExtendedColorType::Rgba8)
                    .map_err(e)?
            }
            "webp" => {
                let rgba = img.to_rgba8();
                image::codecs::webp::WebPEncoder::new_lossless(&mut data)
                    .encode(&rgba, rgba.width(), rgba.height(), image::ExtendedColorType::Rgba8)
                    .map_err(e)?
            }
            _ => data = jpeg_bytes(&img, opts.quality.clamp(30, 100))?,
        }
        let (dir, stem) = parts(p);
        let out = unique_path(&dir, &format!("{stem} (baru)"), fmt);
        fs::write(&out, &data).map_err(e)?;
        before += file_size(Path::new(p));
        after += data.len() as u64;
        let (nw, nh) = img.dimensions();
        results.push(json!({ "path": out, "w": nw, "h": nh, "size": data.len() }));
    }
    progress(&app, "image", paths.len(), paths.len());
    Ok(json!({ "files": results, "before": before, "after": after }))
}

// =====================================================================
//  Pas berkas: foto di bawah batas ukuran (mis. pas foto maks 200 KB)
// =====================================================================

#[derive(Deserialize)]
pub struct FitOpts {
    max_kb: u64,
    /// Ukuran tepat dalam piksel (dipotong dari tengah), mis. 300×400 untuk pas foto 3×4.
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
}

#[tauri::command(async)]
pub fn image_fit<R: tauri::Runtime>(app: AppHandle<R>, paths: Vec<String>, opts: FitOpts) -> Res<Value> {
    let max = opts.max_kb.max(10) * 1024;
    let mut results = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        progress(&app, "fit", i, paths.len());
        let mut img = open_image(p)?;
        if let (Some(tw), Some(th)) = (opts.width.filter(|w| *w > 0), opts.height.filter(|h| *h > 0)) {
            // potong dari tengah sesuai rasio, lalu ubah ke ukuran tepat
            let (w, h) = img.dimensions();
            let target = tw as f64 / th as f64;
            let (cw, ch) = if w as f64 / h as f64 > target { ((h as f64 * target) as u32, h) } else { (w, (w as f64 / target) as u32) };
            img = img.crop_imm((w - cw) / 2, (h - ch) / 2, cw.max(1), ch.max(1)).resize_exact(tw, th, image::imageops::FilterType::Lanczos3);
        }
        // cari kualitas JPG tertinggi yang masih di bawah batas; bila tidak cukup, perkecil gambar
        let mut best: Option<Vec<u8>> = None;
        for _round in 0..8 {
            let (mut lo, mut hi) = (20u8, 95u8);
            let mut found: Option<Vec<u8>> = None;
            while lo <= hi {
                let mid = (lo + hi) / 2;
                let data = jpeg_bytes(&img, mid)?;
                if data.len() as u64 <= max {
                    found = Some(data);
                    lo = mid + 1;
                } else {
                    if mid == 0 {
                        break;
                    }
                    hi = mid - 1;
                }
            }
            if let Some(f) = found {
                best = Some(f);
                break;
            }
            if opts.width.is_some() && opts.height.is_some() {
                best = Some(jpeg_bytes(&img, 20)?);
                break; // ukuran tepat diminta: jangan diperkecil lagi
            }
            let (w, h) = img.dimensions();
            img = img.resize(((w as f32) * 0.8) as u32, ((h as f32) * 0.8) as u32, image::imageops::FilterType::Lanczos3);
        }
        let data = best.ok_or("Gagal memproses gambar")?;
        let (dir, stem) = parts(p);
        let out = unique_path(&dir, &format!("{stem} (pas {} KB)", opts.max_kb), "jpg");
        fs::write(&out, &data).map_err(e)?;
        let (w, h) = img.dimensions();
        results.push(json!({ "path": out, "size": data.len(), "w": w, "h": h, "reached": data.len() as u64 <= max }));
    }
    progress(&app, "fit", paths.len(), paths.len());
    let before: u64 = paths.iter().map(|p| file_size(Path::new(p))).sum();
    let after: u64 = results.iter().map(|r| r["size"].as_u64().unwrap_or(0)).sum();
    Ok(json!({ "files": results, "before": before, "after": after }))
}

// =====================================================================
//  Kuitansi PDF
// =====================================================================

#[derive(Deserialize)]
pub struct ReceiptOpts {
    number: String,
    from: String,
    amount: String,  // "1.250.000"
    words: String,   // terbilang
    purpose: String,
    place_date: String, // "Surabaya, 15 Desember 2026"
    receiver: String,
    #[serde(default)]
    org: String,
    #[serde(default)]
    address: String,
    #[serde(default)]
    signature: Option<String>,
    #[serde(default)]
    stamp_box: bool,
    #[serde(default)]
    folder: Option<String>,
}

/// Pecah teks jadi beberapa baris sesuai lebar.
pub fn wrap_text(t: &str, size: f32, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for w in t.split_whitespace() {
        let next = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
        if text_width(&next, size) > width && !cur.is_empty() {
            lines.push(cur);
            cur = w.to_string();
        } else {
            cur = next;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

#[tauri::command(async)]
pub fn receipt_pdf<R: tauri::Runtime>(app: AppHandle<R>, opts: ReceiptOpts) -> Res<Value> {
    // A5 mendatar
    let (pw, ph) = (595.28f32, 419.53f32);
    let mut doc = Document::with_version("1.5");
    let f = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let fb = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica-Bold", "Encoding" => "WinAnsiEncoding" });
    let fi = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica-BoldOblique", "Encoding" => "WinAnsiEncoding" });
    let mut xobjects = lopdf::Dictionary::new();
    let mut c = String::new();
    let txt = |c: &mut String, font: &str, size: f32, x: f32, y: f32, s: &str| {
        c.push_str(&format!("BT /{font} {size} Tf {x:.1} {y:.1} Td ({}) Tj ET\n", pdf_text(s)));
    };
    let m = 28.0;
    // bingkai
    c.push_str(&format!("0.75 w 0.25 0.25 0.3 RG {m} {m} {:.1} {:.1} re S\n", pw - 2.0 * m, ph - 2.0 * m));
    c.push_str(&format!("0.3 w {:.1} {:.1} {:.1} {:.1} re S\n", m + 4.0, m + 4.0, pw - 2.0 * m - 8.0, ph - 2.0 * m - 8.0));
    // kop
    let top = ph - m - 30.0;
    if !opts.org.trim().is_empty() {
        txt(&mut c, "FB", 13.0, m + 18.0, top, opts.org.trim());
        for (i, line) in wrap_text(opts.address.trim(), 8.5, 300.0).iter().take(2).enumerate() {
            txt(&mut c, "F", 8.5, m + 18.0, top - 13.0 - i as f32 * 10.5, line);
        }
    }
    let title = "KUITANSI";
    txt(&mut c, "FB", 20.0, pw - m - 18.0 - text_width(title, 20.0) * 1.08, top - 2.0, title);
    let no = format!("No. {}", opts.number.trim());
    txt(&mut c, "F", 9.5, pw - m - 18.0 - text_width(&no, 9.5), top - 16.0, &no);
    let line_y = top - 34.0;
    c.push_str(&format!("0.8 w {:.1} {line_y:.1} m {:.1} {line_y:.1} l S\n", m + 14.0, pw - m - 14.0));
    // isi
    let lx = m + 22.0;
    let vx = m + 140.0;
    let vw = pw - vx - m - 22.0;
    let mut y = line_y - 28.0;
    txt(&mut c, "F", 10.5, lx, y, "Telah terima dari");
    txt(&mut c, "F", 10.5, vx - 10.0, y, ":");
    txt(&mut c, "FB", 11.0, vx, y, opts.from.trim());
    c.push_str(&format!("0.3 w 0.6 0.6 0.6 RG {vx:.1} {:.1} m {:.1} {:.1} l S 0 0 0 RG\n", y - 4.0, vx + vw, y - 4.0));
    y -= 26.0;
    txt(&mut c, "F", 10.5, lx, y, "Uang sejumlah");
    txt(&mut c, "F", 10.5, vx - 10.0, y, ":");
    let words = wrap_text(opts.words.trim(), 10.5, vw - 14.0);
    let bh = 10.0 + words.len().max(1) as f32 * 14.0;
    c.push_str(&format!("q 0.93 0.95 0.98 rg {vx:.1} {:.1} {vw:.1} {bh:.1} re f Q\n", y + 12.0 - bh));
    for (i, l) in words.iter().enumerate() {
        txt(&mut c, "FI", 10.5, vx + 7.0, y - i as f32 * 14.0, l);
    }
    y -= bh + 12.0;
    txt(&mut c, "F", 10.5, lx, y, "Untuk pembayaran");
    txt(&mut c, "F", 10.5, vx - 10.0, y, ":");
    for (i, l) in wrap_text(opts.purpose.trim(), 10.5, vw).iter().take(4).enumerate() {
        let yy = y - i as f32 * 16.0;
        txt(&mut c, "F", 10.5, vx, yy, l);
        c.push_str(&format!("0.3 w 0.6 0.6 0.6 RG {vx:.1} {:.1} m {:.1} {:.1} l S 0 0 0 RG\n", yy - 4.0, vx + vw, yy - 4.0));
    }
    // jumlah
    let amount = format!("Rp {},-", opts.amount.trim());
    let aw = text_width(&amount, 15.0) * 1.1 + 28.0;
    let ay = m + 34.0;
    c.push_str(&format!("q 0.92 0.92 0.94 rg {lx:.1} {ay:.1} {aw:.1} 30 re f Q 1 w {lx:.1} {ay:.1} {aw:.1} 30 re S\n"));
    txt(&mut c, "FB", 15.0, lx + 14.0, ay + 10.0, &amount);
    // tanda tangan
    let sx = pw - m - 190.0;
    txt(&mut c, "F", 10.0, sx, ay + 104.0, opts.place_date.trim());
    txt(&mut c, "F", 10.0, sx, ay + 90.0, "Yang menerima,");
    if opts.stamp_box {
        c.push_str(&format!("q 0.6 0.6 0.6 RG [2 2] 0 d 0.6 w {:.1} {:.1} 52 34 re S Q\n", sx - 8.0, ay + 34.0));
        txt(&mut c, "F", 7.0, sx + 2.0, ay + 48.0, "Materai");
    }
    if let Some(sig) = opts.signature.as_ref().filter(|s| !s.is_empty()) {
        let img = open_image(sig)?;
        let (iw, ih) = img.dimensions();
        let id = add_image_xobject(&mut doc, &img, None)?;
        xobjects.set("Sig", id);
        let h = 46.0f32;
        let w = (iw as f32 / ih.max(1) as f32 * h).min(150.0);
        c.push_str(&format!("q {w:.1} 0 0 {h:.1} {:.1} {:.1} cm /Sig Do Q\n", sx + 46.0, ay + 34.0));
    }
    let name = opts.receiver.trim();
    txt(&mut c, "FB", 10.5, sx, ay + 16.0, name);
    c.push_str(&format!("0.6 w {sx:.1} {:.1} m {:.1} {:.1} l S\n", ay + 12.0, sx + text_width(name, 10.5).max(120.0), ay + 12.0));

    let content = doc.add_object(Stream::new(dictionary! {}, c.into_bytes()));
    let mut res = dictionary! { "Font" => dictionary! { "F" => f, "FB" => fb, "FI" => fi } };
    if !xobjects.is_empty() {
        res.set("XObject", xobjects);
    }
    let pages_id = doc.new_object_id();
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), Object::Real(pw as f64), Object::Real(ph as f64)],
        "Contents" => content, "Resources" => res,
    });
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.compress();

    let dir = match opts.folder.as_ref().filter(|f| Path::new(f).is_dir()) {
        Some(f) => PathBuf::from(f),
        None => {
            use tauri::Manager;
            let d = app.path().document_dir().map_err(e)?.join("Slide Bar").join("Kuitansi");
            fs::create_dir_all(&d).map_err(e)?;
            d
        }
    };
    let clean = |s: &str| sanitize(s).chars().take(40).collect::<String>();
    let num = clean(&opts.number.replace('/', "-"));
    let out = unique_path(&dir, &format!("Kuitansi {} - {}", num, clean(opts.from.trim())), "pdf");
    doc.save(&out).map_err(|err| format!("Gagal menyimpan: {err}"))?;
    Ok(json!({ "files": [out], "folder": dir }))
}

// =====================================================================
//  Ganti nama massal
// =====================================================================

#[tauri::command(async)]
pub fn file_meta(paths: Vec<String>) -> Vec<Value> {
    paths
        .into_iter()
        .map(|p| {
            let m = fs::metadata(&p).ok();
            let modified = m
                .as_ref()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            json!({ "path": p, "name": file_name(&p), "size": m.map(|m| m.len()).unwrap_or(0), "modified": modified })
        })
        .collect()
}

#[derive(Deserialize, Serialize, Clone)]
pub struct RenamePair {
    from: String,
    to: String,
}

/// Ganti nama dalam dua tahap (lewat nama sementara) supaya pertukaran nama aman.
#[tauri::command(async)]
pub fn rename_files(pairs: Vec<RenamePair>) -> Res<Value> {
    let mut seen = std::collections::HashSet::new();
    for p in &pairs {
        let to = Path::new(&p.to);
        let name = to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if name.trim().is_empty() || name.chars().any(|c| r#"\/:*?"<>|"#.contains(c)) {
            return Err(format!("Nama tidak valid: {name}"));
        }
        if !seen.insert(p.to.to_lowercase()) {
            return Err(format!("Nama ganda: {name}"));
        }
        let renaming_itself = pairs.iter().any(|q| q.from.to_lowercase() == p.to.to_lowercase());
        if to.exists() && !renaming_itself && p.from.to_lowercase() != p.to.to_lowercase() {
            return Err(format!("Sudah ada file bernama {name}"));
        }
    }
    let mut temps = Vec::new();
    for (i, p) in pairs.iter().enumerate() {
        let tmp = format!("{}.sbtmp{i}", p.from);
        fs::rename(&p.from, &tmp).map_err(|err| format!("{}: {err}", file_name(&p.from)))?;
        temps.push((tmp, p.to.clone(), p.from.clone()));
    }
    let mut done = Vec::new();
    for (tmp, to, from) in &temps {
        if let Err(err) = fs::rename(tmp, to) {
            // kembalikan yang belum berhasil
            let _ = fs::rename(tmp, from);
            return Err(format!("{}: {err}", file_name(to)));
        }
        done.push(RenamePair { from: from.clone(), to: to.clone() });
    }
    Ok(json!({ "done": done }))
}

// =====================================================================
//  QR & simpan gambar
// =====================================================================

#[tauri::command]
pub fn qr_matrix(text: String) -> Res<Value> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).map_err(|_| "Teks terlalu panjang untuk QR".to_string())?;
    let size = code.width();
    let bits: Vec<u8> = code.to_colors().into_iter().map(|c| if c == qrcode::Color::Dark { 1 } else { 0 }).collect();
    Ok(json!({ "size": size, "bits": bits }))
}

/// Simpan data URL PNG lewat dialog "Simpan sebagai".
#[tauri::command]
pub async fn save_png(app: AppHandle, data_url: String, name: String) -> Res<Option<String>> {
    use base64::Engine;
    use tauri_plugin_dialog::DialogExt;
    let b64 = data_url.split_once(',').map(|x| x.1).ok_or("Data tidak valid")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(e)?;
    let picked = app.dialog().file().set_file_name(&format!("{}.png", sanitize(&name))).add_filter("Gambar PNG", &["png"]).blocking_save_file();
    let Some(fp) = picked else { return Ok(None) };
    let p = fp.into_path().map_err(e)?;
    fs::write(&p, bytes).map_err(e)?;
    Ok(Some(p.to_string_lossy().to_string()))
}

/// Salin gambar (data URL PNG) ke clipboard.
#[tauri::command]
pub fn copy_png(data_url: String) -> Res<()> {
    use base64::Engine;
    let b64 = data_url.split_once(',').map(|x| x.1).ok_or("Data tidak valid")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(e)?;
    let img = image::load_from_memory(&bytes).map_err(e)?.to_rgba8();
    let mut cb = arboard::Clipboard::new().map_err(e)?;
    cb.set_image(arboard::ImageData { width: img.width() as usize, height: img.height() as usize, bytes: std::borrow::Cow::Owned(img.into_raw()) })
        .map_err(e)
}

/// Pilih file berdasarkan jenis (untuk alat dokumen).
#[tauri::command]
pub async fn pick_files(app: AppHandle, kind: String, multiple: bool, dir: Option<String>) -> Vec<String> {
    use tauri_plugin_dialog::DialogExt;
    let (label, exts): (&str, &[&str]) = match kind.as_str() {
        "pdf" => ("PDF", &["pdf"]),
        "html" => ("Alat Slide Bar (index.html)", &["html", "htm"]),
        "image" => ("Gambar", &["jpg", "jpeg", "png", "webp", "bmp", "gif", "tif", "tiff"]),
        "office" => ("Dokumen Office", &["doc", "docx", "rtf", "odt", "xls", "xlsx", "csv", "ods", "ppt", "pptx", "odp"]),
        _ => ("Semua file", &["*"]),
    };
    let mut d = app.dialog().file().add_filter(label, exts);
    // "phone" = folder kiriman Sambung HP
    if dir.as_deref() == Some("phone") {
        if let Ok(dl) = tauri::Manager::path(&app).download_dir() {
            let p = dl.join("Slide Bar").join("Dari HP");
            if p.is_dir() {
                d = d.set_directory(p);
            }
        }
    }
    let res = if multiple { d.blocking_pick_files() } else { d.blocking_pick_file().map(|f| vec![f]) };
    res.unwrap_or_default().into_iter().filter_map(|f| f.into_path().ok()).map(|p| p.to_string_lossy().to_string()).collect()
}

/// Ekspor cadangan data Slide Bar ke file JSON (dialog "Simpan sebagai").
#[tauri::command]
pub async fn backup_export(app: AppHandle, data: String, name: String) -> Res<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let mut d = app.dialog().file().add_filter("Cadangan Slide Bar", &["json"]).set_file_name(&name);
    if let Ok(dir) = tauri::Manager::path(&app).document_dir() {
        d = d.set_directory(dir);
    }
    let Some(f) = d.blocking_save_file() else { return Ok(None) };
    let path = f.into_path().map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, data.as_bytes()).map_err(|e| format!("Gagal menyimpan: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("Gagal menyimpan: {e}"))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// Pilih file cadangan dan baca isinya (maks. 64 MB).
#[tauri::command]
pub async fn backup_import(app: AppHandle) -> Res<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let Some(f) = app.dialog().file().add_filter("Cadangan Slide Bar", &["json"]).blocking_pick_file() else { return Ok(None) };
    let path = f.into_path().map_err(|e| e.to_string())?;
    let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if len > 64 * 1024 * 1024 {
        return Err("File terlalu besar untuk cadangan Slide Bar".into());
    }
    std::fs::read_to_string(&path).map(Some).map_err(|e| format!("File tidak bisa dibaca: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app() -> AppHandle<tauri::test::MockRuntime> {
        tauri::test::mock_app().handle().clone()
    }
    fn out_files(v: &Value) -> Vec<String> {
        v["files"].as_array().unwrap().iter().map(|f| f.as_str().map(String::from).unwrap_or_else(|| f["path"].as_str().unwrap().to_string())).collect()
    }
    fn pages_of(p: &str) -> u32 {
        Document::load(p).unwrap().get_pages().len() as u32
    }
    /// Jalankan dengan: SB_TESTDIR=/tmp/pdftest cargo test docs -- --nocapture
    #[test]
    fn pdf_pipeline() {
        let Ok(dir) = std::env::var("SB_TESTDIR") else { return };
        let a = format!("{dir}/a.pdf"); // 3 halaman
        let b = format!("{dir}/b.pdf"); // 2 halaman, pohon halaman bertingkat
        let img1 = format!("{dir}/foto.jpg");
        let img2 = format!("{dir}/ttd.png");
        let app = app();
        let m = pdf_merge(app.clone(), vec![a.clone(), b.clone()]).unwrap();
        let mf = &out_files(&m)[0];
        assert_eq!(pages_of(mf), 5, "gabung");
        let s = pdf_split(app.clone(), mf.clone(), "1-2, 5".into(), "ranges".into()).unwrap();
        let sf = out_files(&s);
        assert_eq!(sf.len(), 2);
        assert_eq!(pages_of(&sf[0]), 2);
        assert_eq!(pages_of(&sf[1]), 1);
        let each = pdf_split(app.clone(), a.clone(), "".into(), "each".into()).unwrap();
        assert_eq!(out_files(&each).len(), 3);
        let ar = pdf_arrange(mf.clone(), vec![PageOp { page: 5, rotate: 90 }, PageOp { page: 1, rotate: 0 }, PageOp { page: 1, rotate: 180 }]).unwrap();
        let af = &out_files(&ar)[0];
        assert_eq!(pages_of(af), 3, "atur");
        let ip = images_to_pdf(app.clone(), vec![img1.clone(), img2.clone()], ImgPdfOpts { paper: "A4".into(), orientation: "auto".into(), margin_mm: 10.0, name: Some("Album".into()) }).unwrap();
        assert_eq!(pages_of(&out_files(&ip)[0]), 2, "gambar->pdf");
        let c = pdf_compress(app.clone(), out_files(&ip)[0].clone(), "kuat".into()).unwrap();
        println!("kompres: {} -> {}", c["before"], c["after"]);
        assert!(c["after"].as_u64().unwrap() < c["before"].as_u64().unwrap());
        let st = pdf_stamp(app.clone(), mf.clone(), StampOpts {
            numbers: true, number_pos: "bottom-center".into(), number_start: 1, number_format: "n/total".into(),
            watermark: "DRAFT".into(), watermark_opacity: 0.15,
            image: Some(img2.clone()), image_pages: "last".into(), image_pos: "bottom-right".into(), image_width_mm: 40.0,
        }).unwrap();
        assert_eq!(pages_of(&out_files(&st)[0]), 5, "stempel");
        let im = image_process(app.clone(), vec![img1.clone()], ImgOpts { max_side: Some(800), percent: None, format: "webp".into(), quality: 80 }).unwrap();
        println!("gambar: {}", im);
        let q = qr_matrix("https://www.misterx.web.id".into()).unwrap();
        assert!(q["size"].as_u64().unwrap() >= 21);
        println!("OK semua. File di {dir}");
    }
    #[test]
    fn ranges() {
        assert_eq!(parse_ranges("1-3, 5, 7-", 8).unwrap(), vec![vec![1, 2, 3], vec![5], vec![7, 8]]);
        assert!(parse_ranges("0-2", 5).is_err());
        assert!(parse_ranges("4-9", 5).is_err());
        assert!(parse_ranges("", 5).is_err());
    }

    /// SB_TESTDIR=/tmp/pdftest cargo test fit_and_receipt -- --nocapture
    #[test]
    fn fit_and_receipt() {
        let Ok(dir) = std::env::var("SB_TESTDIR") else { return };
        let app = app();
        // pas foto 3x4 maks 60 KB
        let r = image_fit(app.clone(), vec![format!("{dir}/foto.jpg")], FitOpts { max_kb: 60, width: Some(300), height: Some(400) }).unwrap();
        let f = &r["files"][0];
        println!("pas foto: {} bytes {}x{}", f["size"], f["w"], f["h"]);
        assert!(f["size"].as_u64().unwrap() <= 60 * 1024);
        assert_eq!((f["w"].as_u64(), f["h"].as_u64()), (Some(300), Some(400)));
        // bebas ukuran, maks 25 KB (harus memperkecil gambar)
        let r = image_fit(app.clone(), vec![format!("{dir}/foto.jpg")], FitOpts { max_kb: 25, width: None, height: None }).unwrap();
        assert!(r["files"][0]["size"].as_u64().unwrap() <= 25 * 1024, "maks 25 KB");
        // PDF maks 300 KB
        let big = format!("{dir}/Album.pdf");
        let r = pdf_fit(app.clone(), big.clone(), 300 * 1024).unwrap();
        println!("pdf fit: {} -> {} reached={}", r["before"], r["after"], r["reached"]);
        assert!(r["reached"].as_bool().unwrap());
        let out = out_files(&r)[0].clone();
        assert_eq!(pages_of(&out), pages_of(&big));
        // kuitansi
        let r = receipt_pdf(
            app.clone(),
            ReceiptOpts {
                number: "007/KW/XII/2026".into(),
                from: "Bapak Budi Santoso".into(),
                amount: "1.250.000".into(),
                words: "Satu Juta Dua Ratus Lima Puluh Ribu Rupiah".into(),
                purpose: "Pembayaran jasa perencanaan dan penyusunan RAB renovasi gedung sekolah tahap pertama".into(),
                place_date: "Surabaya, 15 Desember 2026".into(),
                receiver: "Ahmad Syaifudin S.".into(),
                org: "XYZ Institut".into(),
                address: "www.misterx.web.id".into(),
                signature: Some(format!("{dir}/ttd.png")),
                stamp_box: true,
                folder: Some(dir.clone()),
            },
        )
        .unwrap();
        let out = out_files(&r)[0].clone();
        println!("kuitansi: {out}");
        assert_eq!(pages_of(&out), 1);
    }
}
