//! Alat dokumen: PDF (gabung, pisah, susun, kecilkan, nomor halaman/tanda air, ke gambar),
//! gambar (kecilkan, ubah ukuran/format, pas ke ukuran KB), kuitansi, QR, ganti nama massal,
//! cadangan, dan dialog pilih file. Semua pekerjaan berat berjalan di thread latar.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use base64::Engine;
use image::{DynamicImage, GenericImageView, ImageFormat};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;

type R<T> = Result<T, String>;

// ---------------------------------------------------------------------------
// Pembantu bersama (dipakai juga oleh ext.rs untuk laporan PDF)
// ---------------------------------------------------------------------------

/// Escape teks untuk string literal PDF (WinAnsi: karakter di luar Latin-1 jadi "?").
pub fn pdf_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '\\' | '(' | ')' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' | '\r' | '\t' => out.push(' '),
            c if (c as u32) < 32 => {}
            c if (c as u32) < 127 => out.push(c),
            c if (c as u32) <= 255 => out.push_str(&format!("\\{:03o}", c as u32)),
            _ => out.push('?'),
        }
    }
    out
}

const HELV: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778,
    722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

/// Lebar teks Helvetica (poin) untuk ukuran huruf `size`.
pub fn text_width(s: &str, size: f32) -> f32 {
    let units: u32 = s
        .chars()
        .map(|c| {
            let u = c as u32;
            if (32..127).contains(&u) {
                HELV[(u - 32) as usize] as u32
            } else {
                556
            }
        })
        .sum();
    units as f32 * size / 1000.0
}

/// Nama file yang aman untuk Windows.
pub fn sanitize(name: &str) -> String {
    let s: String = name.chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 32 { '_' } else { c }).collect();
    let s = s.trim().trim_end_matches('.').trim().to_string();
    if s.is_empty() {
        "Berkas".into()
    } else {
        s
    }
}

/// Path yang belum dipakai: `nama.ext`, `nama (2).ext`, ... (folder dibuat bila belum ada).
pub fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let _ = fs::create_dir_all(dir);
    let mk = |n: u32| {
        let name = if n <= 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") };
        dir.join(name)
    };
    let mut n = 1;
    loop {
        let p = mk(n);
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

fn base_name(p: &str) -> String {
    Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string())
}
fn stem_of(p: &str) -> String {
    Path::new(p).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Berkas".into())
}
fn dir_of(p: &str) -> PathBuf {
    Path::new(p).parent().map(|d| d.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
}
fn fsize(p: &str) -> u64 {
    fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}
fn progress(app: &AppHandle, job: &str, done: usize, total: usize) {
    let _ = app.emit("job-progress", json!({ "job": job, "done": done, "total": total }));
}
fn pstr(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn load_pdf(path: &str) -> R<Document> {
    Document::load(path).map_err(|e| format!("Tidak bisa membuka {}: {e}", base_name(path)))
}
fn save_pdf(doc: &mut Document, out: &Path) -> R<()> {
    doc.save(out).map(|_| ()).map_err(|e| format!("Gagal menyimpan PDF: {e}"))
}

/// Parser rentang halaman "1-3, 5, 8-" → nomor halaman berurutan (mulai 1).
fn parse_ranges(spec: &str, total: u32) -> R<Vec<Vec<u32>>> {
    let mut groups = Vec::new();
    for part in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => {
                let a = if a.trim().is_empty() { 1 } else { a.trim().parse::<u32>().map_err(|_| format!("Rentang tidak valid: {part}"))? };
                let b = if b.trim().is_empty() { total } else { b.trim().parse::<u32>().map_err(|_| format!("Rentang tidak valid: {part}"))? };
                (a, b)
            }
            None => {
                let n = part.parse::<u32>().map_err(|_| format!("Halaman tidak valid: {part}"))?;
                (n, n)
            }
        };
        if a == 0 || a > b || b > total {
            return Err(format!("Rentang {part} di luar dokumen ({total} halaman)"));
        }
        groups.push((a..=b).collect());
    }
    if groups.is_empty() {
        return Err("Isi halaman yang ingin dipisah, mis. 1-3, 5".into());
    }
    Ok(groups)
}

// ---------------------------------------------------------------------------
// Info
// ---------------------------------------------------------------------------

#[tauri::command(async)]
pub fn pdf_info(paths: Vec<String>) -> Vec<Value> {
    paths
        .iter()
        .map(|p| match Document::load(p) {
            Ok(d) => json!({ "path": p, "name": base_name(p), "pages": d.get_pages().len(), "size": fsize(p) }),
            Err(e) => json!({ "path": p, "name": base_name(p), "size": fsize(p), "error": format!("Tidak bisa dibaca ({e})") }),
        })
        .collect()
}

#[tauri::command(async)]
pub fn image_info(paths: Vec<String>) -> Vec<Value> {
    paths
        .iter()
        .map(|p| match image::image_dimensions(p) {
            Ok((w, h)) => json!({ "path": p, "name": base_name(p), "size": fsize(p), "w": w, "h": h }),
            Err(_) => json!({ "path": p, "name": base_name(p), "size": fsize(p), "error": "Bukan gambar yang dikenali" }),
        })
        .collect()
}

#[tauri::command(async)]
pub fn file_meta(paths: Vec<String>) -> Vec<Value> {
    paths
        .iter()
        .map(|p| {
            let m = fs::metadata(p).ok();
            let modified = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0);
            json!({ "path": p, "name": base_name(p), "size": m.map(|m| m.len()).unwrap_or(0), "modified": modified })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// PDF: gabung / pisah / susun
// ---------------------------------------------------------------------------

fn merge_docs(docs: Vec<Document>) -> R<Document> {
    let mut max_id = 1;
    let mut pages: BTreeMap<ObjectId, Object> = BTreeMap::new();
    let mut objects: BTreeMap<ObjectId, Object> = BTreeMap::new();
    let mut out = Document::with_version("1.5");
    for mut doc in docs {
        doc.renumber_objects_with(max_id);
        max_id = doc.max_id + 1;
        pages.extend(doc.get_pages().into_values().map(|id| (id, doc.get_object(id).cloned().unwrap_or(Object::Null))).collect::<BTreeMap<_, _>>());
        objects.extend(doc.objects);
    }
    let mut catalog: Option<(ObjectId, Object)> = None;
    let mut pages_root: Option<(ObjectId, Object)> = None;
    for (id, obj) in objects.iter() {
        match obj.type_name().unwrap_or(b"") {
            b"Catalog" => {
                catalog.get_or_insert((*id, obj.clone()));
            }
            b"Pages" => {
                if let Ok(d) = obj.as_dict() {
                    let mut d = d.clone();
                    if let Some((_, Object::Dictionary(old))) = &pages_root {
                        d.extend(old);
                    }
                    pages_root = Some((pages_root.as_ref().map(|(i, _)| *i).unwrap_or(*id), Object::Dictionary(d)));
                }
            }
            b"Page" | b"Outlines" | b"Outline" => {}
            _ => {
                out.objects.insert(*id, obj.clone());
            }
        }
    }
    let (catalog_id, catalog_obj) = catalog.ok_or("Salah satu PDF tidak punya katalog")?;
    let (pages_id, pages_obj) = pages_root.ok_or("Salah satu PDF tidak punya daftar halaman")?;
    for (id, obj) in pages.iter() {
        if let Ok(d) = obj.as_dict() {
            let mut d = d.clone();
            d.set("Parent", pages_id);
            out.objects.insert(*id, Object::Dictionary(d));
        }
    }
    let mut pd = pages_obj.as_dict().map_err(|e| e.to_string())?.clone();
    pd.set("Count", pages.len() as u32);
    pd.set("Kids", pages.keys().map(|id| Object::Reference(*id)).collect::<Vec<_>>());
    out.objects.insert(pages_id, Object::Dictionary(pd));
    let mut cd = catalog_obj.as_dict().map_err(|e| e.to_string())?.clone();
    cd.set("Pages", pages_id);
    cd.remove(b"Outlines");
    out.objects.insert(catalog_id, Object::Dictionary(cd));
    out.trailer.set("Root", catalog_id);
    out.max_id = out.objects.keys().map(|k| k.0).max().unwrap_or(1);
    out.renumber_objects();
    out.compress();
    Ok(out)
}

#[tauri::command(async)]
pub fn pdf_merge(app: AppHandle, paths: Vec<String>) -> R<Value> {
    if paths.len() < 2 {
        return Err("Pilih minimal dua PDF".into());
    }
    let before: u64 = paths.iter().map(|p| fsize(p)).sum();
    let mut docs = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        docs.push(load_pdf(p)?);
        progress(&app, "pdf_merge", i + 1, paths.len() + 1);
    }
    let mut out = merge_docs(docs)?;
    let pages = out.get_pages().len();
    let dir = dir_of(&paths[0]);
    let file = unique_path(&dir, &sanitize(&format!("{} (gabungan {} file)", stem_of(&paths[0]), paths.len())), "pdf");
    save_pdf(&mut out, &file)?;
    progress(&app, "pdf_merge", paths.len() + 1, paths.len() + 1);
    Ok(json!({ "files": [pstr(&file)], "folder": pstr(&dir), "before": before, "after": fsize(&pstr(&file)), "pages": pages, "size": fsize(&pstr(&file)) }))
}

fn keep_pages(path: &str, keep: &[u32]) -> R<Document> {
    let mut doc = load_pdf(path)?;
    let all: Vec<u32> = doc.get_pages().keys().copied().collect();
    let drop: Vec<u32> = all.into_iter().filter(|n| !keep.contains(n)).collect();
    doc.delete_pages(&drop);
    doc.prune_objects();
    doc.renumber_objects();
    doc.compress();
    Ok(doc)
}

#[tauri::command(async)]
pub fn pdf_split(app: AppHandle, path: String, spec: String, mode: String) -> R<Value> {
    let total = load_pdf(&path)?.get_pages().len() as u32;
    let groups: Vec<Vec<u32>> = if mode == "each" { (1..=total).map(|n| vec![n]).collect() } else { parse_ranges(&spec, total)? };
    let dir = dir_of(&path);
    let out_dir = dir.join(sanitize(&format!("{} (dipisah)", stem_of(&path))));
    let mut files = Vec::new();
    let n = groups.len();
    for (i, g) in groups.iter().enumerate() {
        let mut doc = keep_pages(&path, g)?;
        let label = if g.len() == 1 { format!("hal {}", g[0]) } else { format!("hal {}-{}", g[0], g[g.len() - 1]) };
        let file = unique_path(&out_dir, &sanitize(&format!("{} ({label})", stem_of(&path))), "pdf");
        save_pdf(&mut doc, &file)?;
        files.push(pstr(&file));
        progress(&app, "pdf_split", i + 1, n);
    }
    Ok(json!({ "files": files, "folder": pstr(&out_dir), "pages": total }))
}

#[derive(Deserialize)]
pub struct PageSel {
    page: u32,
    #[serde(default)]
    rotate: i64,
}

#[tauri::command(async)]
pub fn pdf_arrange(app: AppHandle, path: String, pages: Vec<PageSel>) -> R<Value> {
    if pages.is_empty() {
        return Err("Tidak ada halaman yang dipilih".into());
    }
    let mut doc = load_pdf(&path)?;
    let map = doc.get_pages();
    let root = {
        let cat = doc.trailer.get(b"Root").and_then(Object::as_reference).map_err(|e| e.to_string())?;
        doc.get_dictionary(cat).and_then(|c| c.get(b"Pages")).and_then(Object::as_reference).map_err(|e| e.to_string())?
    };
    let mut kids = Vec::new();
    for p in &pages {
        let id = *map.get(&p.page).ok_or_else(|| format!("Halaman {} tidak ada", p.page))?;
        if p.rotate % 360 != 0 {
            let cur = doc.get_dictionary(id).ok().and_then(|d| d.get(b"Rotate").ok()).and_then(|o| o.as_i64().ok()).unwrap_or(0);
            if let Ok(d) = doc.get_object_mut(id).and_then(Object::as_dict_mut) {
                d.set("Rotate", (cur + p.rotate).rem_euclid(360));
            }
        }
        if let Ok(d) = doc.get_object_mut(id).and_then(Object::as_dict_mut) {
            d.set("Parent", root);
        }
        kids.push(Object::Reference(id));
    }
    let n = kids.len();
    if let Ok(d) = doc.get_object_mut(root).and_then(Object::as_dict_mut) {
        d.set("Kids", kids);
        d.set("Count", n as u32);
    }
    doc.prune_objects();
    doc.renumber_objects();
    doc.compress();
    let dir = dir_of(&path);
    let file = unique_path(&dir, &sanitize(&format!("{} (disusun)", stem_of(&path))), "pdf");
    save_pdf(&mut doc, &file)?;
    progress(&app, "pdf_arrange", 1, 1);
    Ok(json!({ "files": [pstr(&file)], "folder": pstr(&dir), "before": fsize(&path), "after": fsize(&pstr(&file)), "pages": n, "size": fsize(&pstr(&file)) }))
}

// ---------------------------------------------------------------------------
// PDF: kecilkan
// ---------------------------------------------------------------------------

/// Kecilkan gambar JPEG di dalam PDF: skala (0–1) dan kualitas JPEG (1–100).
fn shrink_images(doc: &mut Document, scale: f32, quality: u8) {
    let ids: Vec<ObjectId> = doc.objects.iter().filter(|(_, o)| matches!(o, Object::Stream(s) if is_jpeg_image(s))).map(|(id, _)| *id).collect();
    for id in ids {
        let Some(Object::Stream(s)) = doc.objects.get(&id) else { continue };
        let Ok(img) = image::load_from_memory_with_format(&s.content, ImageFormat::Jpeg) else { continue };
        let (w, h) = img.dimensions();
        let (nw, nh) = (((w as f32 * scale) as u32).max(16), ((h as f32 * scale) as u32).max(16));
        let img = if scale < 0.99 { img.resize_exact(nw, nh, image::imageops::FilterType::Triangle) } else { img };
        let mut buf = Vec::new();
        let rgb = img.to_rgb8();
        if image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality).encode_image(&rgb).is_err() {
            continue;
        }
        if buf.len() >= s.content.len() && scale >= 0.99 {
            continue;
        }
        if let Some(Object::Stream(s)) = doc.objects.get_mut(&id) {
            s.content = buf;
            s.dict.set("Width", rgb.width() as i64);
            s.dict.set("Height", rgb.height() as i64);
            s.dict.set("ColorSpace", "DeviceRGB");
            s.dict.set("BitsPerComponent", 8);
            s.dict.set("Filter", "DCTDecode");
            s.dict.remove(b"DecodeParms");
            s.dict.remove(b"SMask");
            let len = s.content.len() as i64;
            s.dict.set("Length", len);
        }
    }
}

fn is_jpeg_image(s: &Stream) -> bool {
    let sub = s.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()).unwrap_or(b"");
    let filter = match s.dict.get(b"Filter") {
        Ok(Object::Name(n)) => n.clone(),
        Ok(Object::Array(a)) if a.len() == 1 => a[0].as_name().map(|n| n.to_vec()).unwrap_or_default(),
        _ => Vec::new(),
    };
    sub == b"Image" && filter == b"DCTDecode" && !s.dict.has(b"SMask")
}

fn compress_to(path: &str, scale: f32, quality: u8, out: &Path) -> R<u64> {
    let mut doc = load_pdf(path)?;
    if scale < 1.0 || quality < 95 {
        shrink_images(&mut doc, scale, quality);
    }
    doc.prune_objects();
    doc.delete_zero_length_streams();
    doc.renumber_objects();
    doc.compress();
    save_pdf(&mut doc, out)?;
    Ok(fsize(&pstr(out)))
}

fn level_params(level: &str) -> (f32, u8) {
    match level {
        "ringan" => (1.0, 85),
        "kuat" => (0.55, 50),
        _ => (0.8, 70),
    }
}

#[tauri::command(async)]
pub fn pdf_compress(app: AppHandle, path: String, level: String) -> R<Value> {
    let (scale, q) = level_params(&level);
    let dir = dir_of(&path);
    let file = unique_path(&dir, &sanitize(&format!("{} (kecil)", stem_of(&path))), "pdf");
    progress(&app, "pdf_compress", 0, 1);
    let after = compress_to(&path, scale, q, &file)?;
    progress(&app, "pdf_compress", 1, 1);
    Ok(json!({ "files": [pstr(&file)], "folder": pstr(&dir), "before": fsize(&path), "after": after }))
}

#[tauri::command(async)]
pub fn pdf_fit(app: AppHandle, path: String, max_bytes: u64) -> R<Value> {
    let dir = dir_of(&path);
    let kb = if max_bytes >= 1_048_576 { format!("{} MB", max_bytes / 1_048_576) } else { format!("{} KB", max_bytes / 1024) };
    let file = unique_path(&dir, &sanitize(&format!("{} (maks {kb})", stem_of(&path))), "pdf");
    let steps: [(f32, u8); 6] = [(1.0, 85), (0.8, 70), (0.65, 55), (0.5, 45), (0.4, 35), (0.3, 25)];
    let tmp = file.with_extension("tmp.pdf");
    let mut best = u64::MAX;
    let mut reached = false;
    for (i, (s, q)) in steps.iter().enumerate() {
        let size = compress_to(&path, *s, *q, &tmp)?;
        progress(&app, "pdf_fit", i + 1, steps.len());
        if size < best {
            best = size;
            fs::copy(&tmp, &file).map_err(|e| e.to_string())?;
        }
        if size <= max_bytes {
            reached = true;
            break;
        }
    }
    let _ = fs::remove_file(&tmp);
    Ok(json!({ "files": [pstr(&file)], "folder": pstr(&dir), "before": fsize(&path), "after": best, "reached": reached }))
}

// ---------------------------------------------------------------------------
// PDF: nomor halaman, tanda air, gambar (tanda tangan/logo)
// ---------------------------------------------------------------------------

#[derive(Deserialize, Default)]
pub struct StampOpts {
    #[serde(default)]
    numbers: bool,
    #[serde(default)]
    number_pos: String,
    #[serde(default)]
    number_start: i64,
    #[serde(default)]
    number_format: String,
    #[serde(default)]
    watermark: String,
    #[serde(default)]
    watermark_opacity: f32,
    #[serde(default)]
    image: Option<String>,
    #[serde(default)]
    image_pages: String,
    #[serde(default)]
    image_pos: String,
    #[serde(default)]
    image_width_mm: f32,
}

fn page_box(doc: &Document, id: ObjectId) -> (f32, f32) {
    let mut cur = Some(id);
    let mut guard = 0;
    while let Some(c) = cur {
        guard += 1;
        if guard > 16 {
            break;
        }
        let Ok(d) = doc.get_dictionary(c) else { break };
        if let Ok(Object::Array(a)) = d.get(b"MediaBox") {
            let v: Vec<f32> = a.iter().map(|o| o.as_float().unwrap_or(0.0)).collect();
            if v.len() == 4 {
                return ((v[2] - v[0]).abs(), (v[3] - v[1]).abs());
            }
        }
        cur = d.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
    }
    (595.0, 842.0)
}

fn helvetica(doc: &mut Document) -> ObjectId {
    doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" })
}

fn add_font_res(doc: &mut Document, page: ObjectId, name: &str, font: ObjectId) -> R<()> {
    let res = doc.get_or_create_resources(page).and_then(Object::as_dict_mut).map_err(|e| e.to_string())?;
    let fonts = match res.get_mut(b"Font") {
        Ok(Object::Dictionary(d)) => d,
        _ => {
            res.set("Font", Dictionary::new());
            res.get_mut(b"Font").and_then(Object::as_dict_mut).map_err(|e| e.to_string())?
        }
    };
    fonts.set(name, font);
    Ok(())
}

#[tauri::command(async)]
pub fn pdf_stamp(app: AppHandle, path: String, opts: StampOpts) -> R<Value> {
    let mut doc = load_pdf(&path)?;
    let pages = doc.get_pages();
    let total = pages.len();
    let font = helvetica(&mut doc);
    let wm = opts.watermark.trim().to_string();
    let gs = doc.add_object(dictionary! { "Type" => "ExtGState", "ca" => opts.watermark_opacity.clamp(0.02, 1.0), "CA" => opts.watermark_opacity.clamp(0.02, 1.0) });
    let img = match opts.image.as_deref().filter(|p| !p.is_empty()) {
        Some(p) => Some(embed_image_file(&mut doc, p)?),
        None => None,
    };
    for (idx, (num, id)) in pages.iter().enumerate() {
        let (w, h) = page_box(&doc, *id);
        let mut c = String::new();
        if opts.numbers {
            let n = opts.number_start.max(1) + idx as i64;
            let label = match opts.number_format.as_str() {
                "n/total" => format!("{n} / {}", total as i64 + opts.number_start.max(1) - 1),
                "Halaman n" => format!("Halaman {n}"),
                _ => n.to_string(),
            };
            let tw = text_width(&label, 10.0);
            let (x, y) = match opts.number_pos.as_str() {
                "bottom-right" => (w - 36.0 - tw, 24.0),
                "top-right" => (w - 36.0 - tw, h - 34.0),
                _ => ((w - tw) / 2.0, 24.0),
            };
            c.push_str(&format!("q BT /SBF 10 Tf 0.2 0.2 0.2 rg {x:.1} {y:.1} Td ({}) Tj ET Q\n", pdf_text(&label)));
        }
        if !wm.is_empty() {
            let size = (w * 0.9 / text_width(&wm, 1.0).max(1.0)).clamp(18.0, 90.0);
            let tw = text_width(&wm, size);
            let (cx, cy) = (w / 2.0, h / 2.0);
            let a = 45f32.to_radians();
            let (s, co) = (a.sin(), a.cos());
            c.push_str(&format!("q /SBGS gs BT /SBF {size:.1} Tf 0.5 0.5 0.5 rg {co:.4} {s:.4} {:.4} {co:.4} {:.1} {:.1} Tm ({}) Tj ET Q\n", -s, cx - tw / 2.0 * co, cy - tw / 2.0 * s, pdf_text(&wm)));
        }
        let want_img = match opts.image_pages.as_str() {
            "first" => idx == 0,
            "all" => true,
            _ => idx == total - 1,
        };
        if let (Some((oid, iw, ih)), true) = (img, want_img) {
            let wpt = opts.image_width_mm.max(5.0) * 72.0 / 25.4;
            let hpt = wpt * ih as f32 / iw as f32;
            let x = match opts.image_pos.as_str() {
                "bottom-left" => 36.0,
                "bottom-center" => (w - wpt) / 2.0,
                _ => w - 36.0 - wpt,
            };
            c.push_str(&format!("q {wpt:.1} 0 0 {hpt:.1} {x:.1} 48 cm /SBIM Do Q\n"));
            doc.add_xobject(*id, "SBIM", oid).map_err(|e| e.to_string())?;
        }
        if !c.is_empty() {
            add_font_res(&mut doc, *id, "SBF", font)?;
            doc.add_graphics_state(*id, "SBGS", gs).map_err(|e| e.to_string())?;
            doc.add_page_contents(*id, c.into_bytes()).map_err(|e| e.to_string())?;
        }
        progress(&app, "pdf_stamp", *num as usize, total);
    }
    doc.compress();
    let dir = dir_of(&path);
    let file = unique_path(&dir, &sanitize(&format!("{} (ditandai)", stem_of(&path))), "pdf");
    save_pdf(&mut doc, &file)?;
    Ok(json!({ "files": [pstr(&file)], "folder": pstr(&dir), "pages": total, "size": fsize(&pstr(&file)) }))
}

// ---------------------------------------------------------------------------
// Gambar → objek PDF
// ---------------------------------------------------------------------------

/// Sematkan gambar dari berkas. JPEG dipakai apa adanya (tanpa kompresi ulang), lainnya dikodekan ulang.
fn embed_image_file(doc: &mut Document, path: &str) -> R<(ObjectId, u32, u32)> {
    let bytes = fs::read(path).map_err(|e| format!("Gagal membaca {}: {e}", base_name(path)))?;
    let fmt = image::guess_format(&bytes).map_err(|_| format!("{} bukan gambar yang dikenali", base_name(path)))?;
    let img = image::load_from_memory(&bytes).map_err(|e| format!("{}: {e}", base_name(path)))?;
    let (w, h) = img.dimensions();
    if fmt == ImageFormat::Jpeg && !matches!(img, DynamicImage::ImageLuma8(_)) {
        let id = doc.add_object(Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64, "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8, "Filter" => "DCTDecode" },
            bytes,
        ));
        return Ok((id, w, h));
    }
    Ok((embed_dynamic(doc, &img), w, h))
}

fn embed_dynamic(doc: &mut Document, img: &DynamicImage) -> ObjectId {
    let (w, h) = img.dimensions();
    let rgba = img.to_rgba8();
    let has_alpha = rgba.pixels().any(|p| p[3] < 255);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    let mut alpha = Vec::with_capacity((w * h) as usize);
    for p in rgba.pixels() {
        rgb.extend_from_slice(&p.0[..3]);
        alpha.push(p[3]);
    }
    let mut dict = dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64, "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8 };
    if has_alpha {
        let mut sm = Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 }, alpha);
        let _ = sm.compress();
        let sid = doc.add_object(sm);
        dict.set("SMask", sid);
    }
    let mut st = Stream::new(dict, rgb);
    let _ = st.compress();
    doc.add_object(st)
}

#[derive(Deserialize, Default)]
pub struct ImgPdfOpts {
    #[serde(default)]
    paper: String,
    #[serde(default)]
    orientation: String,
    #[serde(default)]
    margin_mm: f32,
    #[serde(default)]
    name: Option<String>,
}

fn paper_size(p: &str) -> Option<(f32, f32)> {
    match p {
        "A4" => Some((595.0, 842.0)),
        "F4" => Some((609.0, 936.0)),
        "Letter" => Some((612.0, 792.0)),
        _ => None,
    }
}

#[tauri::command(async)]
pub fn images_to_pdf(app: AppHandle, paths: Vec<String>, opts: ImgPdfOpts) -> R<Value> {
    if paths.is_empty() {
        return Err("Pilih gambar dulu".into());
    }
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut kids = Vec::new();
    let m = opts.margin_mm.max(0.0) * 72.0 / 25.4;
    for (i, p) in paths.iter().enumerate() {
        let (oid, iw, ih) = embed_image_file(&mut doc, p)?;
        let (iw, ih) = (iw as f32, ih as f32);
        let (pw, ph) = match paper_size(&opts.paper) {
            Some((w, h)) => {
                let landscape = match opts.orientation.as_str() {
                    "landscape" => true,
                    "portrait" => false,
                    _ => iw > ih,
                };
                if landscape {
                    (h, w)
                } else {
                    (w, h)
                }
            }
            None => (iw * 0.75 + 2.0 * m, ih * 0.75 + 2.0 * m),
        };
        let (aw, ah) = ((pw - 2.0 * m).max(10.0), (ph - 2.0 * m).max(10.0));
        let s = (aw / iw).min(ah / ih);
        let (dw, dh) = (iw * s, ih * s);
        let (x, y) = ((pw - dw) / 2.0, (ph - dh) / 2.0);
        let content = format!("q {dw:.2} 0 0 {dh:.2} {x:.2} {y:.2} cm /Im0 Do Q");
        let cid = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), pw.into(), ph.into()],
            "Contents" => cid,
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => oid } },
        });
        kids.push(Object::Reference(page));
        progress(&app, "images_to_pdf", i + 1, paths.len());
    }
    let n = kids.len();
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => n as i64 }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    let dir = dir_of(&paths[0]);
    let name = opts.name.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("Gambar ({n} halaman)"));
    let file = unique_path(&dir, &sanitize(&name), "pdf");
    save_pdf(&mut doc, &file)?;
    let before: u64 = paths.iter().map(|p| fsize(p)).sum();
    Ok(json!({ "files": [pstr(&file)], "folder": pstr(&dir), "before": before, "after": fsize(&pstr(&file)), "pages": n, "size": fsize(&pstr(&file)) }))
}

// ---------------------------------------------------------------------------
// Gambar: ubah ukuran / format / pas ke KB
// ---------------------------------------------------------------------------

pub fn encode_jpeg(img: &DynamicImage, q: u8) -> R<Vec<u8>> {
    let mut buf = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, q.clamp(1, 100)).encode_image(&img.to_rgb8()).map_err(|e| e.to_string())?;
    Ok(buf)
}
fn encode_as(img: &DynamicImage, ext: &str, q: u8) -> R<Vec<u8>> {
    match ext {
        "png" => {
            let mut c = std::io::Cursor::new(Vec::new());
            img.write_to(&mut c, ImageFormat::Png).map_err(|e| e.to_string())?;
            Ok(c.into_inner())
        }
        "webp" => {
            let mut c = std::io::Cursor::new(Vec::new());
            img.write_to(&mut c, ImageFormat::WebP).map_err(|e| e.to_string())?;
            Ok(c.into_inner())
        }
        _ => encode_jpeg(img, q),
    }
}

#[derive(Deserialize, Default)]
pub struct ImgOpts {
    #[serde(default)]
    max_side: Option<u32>,
    #[serde(default)]
    percent: Option<f32>,
    #[serde(default)]
    format: String,
    #[serde(default)]
    quality: u8,
}

#[tauri::command(async)]
pub fn image_process(app: AppHandle, paths: Vec<String>, opts: ImgOpts) -> R<Value> {
    let mut files = Vec::new();
    let (mut before, mut after) = (0u64, 0u64);
    for (i, p) in paths.iter().enumerate() {
        let img = image::open(p).map_err(|e| format!("{}: {e}", base_name(p)))?;
        let (w, h) = img.dimensions();
        let img = if let Some(ms) = opts.max_side.filter(|m| *m > 0 && *m < w.max(h)) {
            img.resize(ms, ms, image::imageops::FilterType::Lanczos3)
        } else if let Some(pc) = opts.percent.filter(|p| *p > 0.0 && *p < 100.0) {
            img.resize_exact(((w as f32 * pc / 100.0) as u32).max(1), ((h as f32 * pc / 100.0) as u32).max(1), image::imageops::FilterType::Lanczos3)
        } else {
            img
        };
        let src_ext = Path::new(p).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let ext = match opts.format.as_str() {
            "jpg" | "png" | "webp" => opts.format.clone(),
            _ => if src_ext == "jpeg" { "jpg".into() } else if matches!(src_ext.as_str(), "png" | "webp") { src_ext } else { "jpg".into() },
        };
        let bytes = encode_as(&img, &ext, if opts.quality == 0 { 80 } else { opts.quality })?;
        let dir = dir_of(p);
        let out = unique_path(&dir, &sanitize(&format!("{} (kecil)", stem_of(p))), &ext);
        fs::write(&out, &bytes).map_err(|e| e.to_string())?;
        before += fsize(p);
        after += bytes.len() as u64;
        files.push(pstr(&out));
        progress(&app, "image_process", i + 1, paths.len());
    }
    let folder = files.first().map(|f| pstr(&dir_of(f))).unwrap_or_default();
    Ok(json!({ "files": files, "folder": folder, "before": before, "after": after }))
}

#[derive(Deserialize, Default)]
pub struct FitOpts {
    max_kb: u64,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
}

#[tauri::command(async)]
pub fn image_fit(app: AppHandle, paths: Vec<String>, opts: FitOpts) -> R<Value> {
    let target = opts.max_kb.max(5) * 1000;
    let mut files = Vec::new();
    let (mut before, mut after) = (0u64, 0u64);
    for (i, p) in paths.iter().enumerate() {
        let mut img = image::open(p).map_err(|e| format!("{}: {e}", base_name(p)))?;
        if let (Some(w), Some(h)) = (opts.width.filter(|v| *v > 0), opts.height.filter(|v| *v > 0)) {
            img = img.resize_to_fill(w, h, image::imageops::FilterType::Lanczos3);
        }
        // turunkan kualitas dulu, lalu ukuran, sampai muat
        let mut best: Option<Vec<u8>> = None;
        let mut reached = false;
        let mut cur = img.clone();
        'outer: for _round in 0..8 {
            for q in [92u8, 85, 78, 70, 60, 50, 40, 30] {
                let b = encode_jpeg(&cur, q)?;
                if best.as_ref().map(|x| b.len() < x.len()).unwrap_or(true) {
                    best = Some(b.clone());
                }
                if b.len() as u64 <= target {
                    best = Some(b);
                    reached = true;
                    break 'outer;
                }
            }
            if opts.width.is_some() && opts.height.is_some() {
                break; // ukuran tepat diminta pengguna: jangan diubah
            }
            let (w, h) = cur.dimensions();
            cur = cur.resize_exact(((w as f32 * 0.85) as u32).max(32), ((h as f32 * 0.85) as u32).max(32), image::imageops::FilterType::Triangle);
        }
        let bytes = best.unwrap_or_default();
        let (w, h) = image::load_from_memory(&bytes).map(|i| i.dimensions()).unwrap_or((0, 0));
        let out = unique_path(&dir_of(p), &sanitize(&format!("{} (pas {} KB)", stem_of(p), opts.max_kb)), "jpg");
        fs::write(&out, &bytes).map_err(|e| e.to_string())?;
        before += fsize(p);
        after += bytes.len() as u64;
        files.push(json!({ "path": pstr(&out), "size": bytes.len(), "w": w, "h": h, "reached": reached }));
        progress(&app, "image_fit", i + 1, paths.len());
    }
    Ok(json!({ "files": files, "before": before, "after": after }))
}

// ---------------------------------------------------------------------------
// PDF → gambar / pratinjau (render lewat Windows.Data.Pdf)
// ---------------------------------------------------------------------------

#[cfg(windows)]
pub fn render_page(path: &str, index: u32, width: u32) -> R<Vec<u8>> {
    use windows::{
        core::HSTRING,
        Data::Pdf::{PdfDocument, PdfPageRenderOptions},
        Storage::{
            StorageFile,
            Streams::{DataReader, InMemoryRandomAccessStream},
        },
    };
    let abs = fs::canonicalize(path).map_err(|e| e.to_string())?;
    let mut s = abs.to_string_lossy().into_owned();
    if let Some(r) = s.strip_prefix(r"\\?\") {
        s = r.to_string();
    }
    let e = |x: windows::core::Error| x.to_string();
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(s)).map_err(e)?.get().map_err(e)?;
    let doc = PdfDocument::LoadFromFileAsync(&file).map_err(e)?.get().map_err(e)?;
    let page = doc.GetPage(index).map_err(e)?;
    let stream = InMemoryRandomAccessStream::new().map_err(e)?;
    let o = PdfPageRenderOptions::new().map_err(e)?;
    o.SetDestinationWidth(width).map_err(e)?;
    page.RenderWithOptionsToStreamAsync(&stream, &o).map_err(e)?.get().map_err(e)?;
    let size = stream.Size().map_err(e)? as u32;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).map_err(e)?).map_err(e)?;
    reader.LoadAsync(size).map_err(e)?.get().map_err(e)?;
    let mut buf = vec![0u8; size as usize];
    reader.ReadBytes(&mut buf).map_err(e)?;
    Ok(buf)
}

#[cfg(not(windows))]
pub fn render_page(_path: &str, _index: u32, _width: u32) -> R<Vec<u8>> {
    Err("Pratinjau PDF hanya tersedia di Windows".into())
}

#[tauri::command(async)]
pub fn pdf_thumbs(path: String, pages: Vec<u32>, width: Option<u32>) -> R<Vec<Value>> {
    let w = width.unwrap_or(150).clamp(40, 600);
    let mut out = Vec::new();
    for p in pages {
        if let Ok(png) = render_page(&path, p, w) {
            out.push(json!({ "page": p, "url": format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)) }));
        }
    }
    Ok(out)
}

#[tauri::command(async)]
pub fn pdf_to_images(app: AppHandle, path: String, pages: Vec<u32>, format: String, dpi: u32) -> R<Value> {
    let width = ((dpi.clamp(72, 400) as f32) * 8.27) as u32; // lebar A4 dalam piksel pada dpi tsb
    let dir = dir_of(&path).join(sanitize(&format!("{} (gambar)", stem_of(&path))));
    let ext = if format == "jpg" || format == "jpeg" { "jpg" } else { "png" };
    let list: Vec<u32> = if pages.is_empty() { (0..load_pdf(&path)?.get_pages().len() as u32).collect() } else { pages };
    let mut files = Vec::new();
    for (i, p) in list.iter().enumerate() {
        let png = render_page(&path, *p, width)?;
        let bytes = if ext == "png" {
            png
        } else {
            // latar putih untuk JPG
            let img = image::load_from_memory(&png).map_err(|e| e.to_string())?;
            let mut bg = image::RgbaImage::from_pixel(img.width(), img.height(), image::Rgba([255, 255, 255, 255]));
            image::imageops::overlay(&mut bg, &img.to_rgba8(), 0, 0);
            encode_jpeg(&DynamicImage::ImageRgba8(bg), 90)?
        };
        let out = unique_path(&dir, &format!("{} - hal {}", sanitize(&stem_of(&path)), p + 1), ext);
        fs::write(&out, bytes).map_err(|e| e.to_string())?;
        files.push(pstr(&out));
        progress(&app, "pdf_to_images", i + 1, list.len());
    }
    Ok(json!({ "files": files, "folder": pstr(&dir), "pages": list.len() }))
}

// ---------------------------------------------------------------------------
// Office → PDF (Word/Excel/PowerPoint bila terpasang; LibreOffice sebagai cadangan)
// ---------------------------------------------------------------------------

fn office_one(src: &str, out: &Path) -> R<()> {
    #[cfg_attr(not(windows), allow(unused_variables))]
    let ext = Path::new(src).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    #[cfg(windows)]
    {
        let esc = |s: &str| s.replace('\'', "''");
        let script = match ext.as_str() {
            "doc" | "docx" | "rtf" | "odt" => format!("$a=New-Object -ComObject Word.Application;$a.Visible=$false;$d=$a.Documents.Open('{}',$false,$true);$d.ExportAsFixedFormat('{}',17);$d.Close($false);$a.Quit()", esc(src), esc(&pstr(out))),
            "xls" | "xlsx" | "csv" | "ods" => format!("$a=New-Object -ComObject Excel.Application;$a.Visible=$false;$a.DisplayAlerts=$false;$d=$a.Workbooks.Open('{}',0,$true);$d.ExportAsFixedFormat(0,'{}');$d.Close($false);$a.Quit()", esc(src), esc(&pstr(out))),
            "ppt" | "pptx" | "odp" => format!("$a=New-Object -ComObject PowerPoint.Application;$d=$a.Presentations.Open('{}',$true,$false,$false);$d.SaveAs('{}',32);$d.Close();$a.Quit()", esc(src), esc(&pstr(out))),
            _ => return Err(format!("Format .{ext} belum didukung")),
        };
        let mut cmd = std::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script]);
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
        if cmd.output().map(|o| o.status.success()).unwrap_or(false) && out.exists() {
            return Ok(());
        }
    }
    let dir = out.parent().unwrap_or(Path::new("."));
    for exe in ["soffice", "libreoffice"] {
        let ok = std::process::Command::new(exe).args(["--headless", "--convert-to", "pdf", "--outdir"]).arg(dir).arg(src).output().map(|o| o.status.success()).unwrap_or(false);
        if ok {
            let made = dir.join(format!("{}.pdf", stem_of(src)));
            if made.exists() {
                if made != out {
                    let _ = fs::rename(&made, out);
                }
                return Ok(());
            }
        }
    }
    Err(format!("Gagal mengubah {} (butuh Microsoft Office atau LibreOffice)", base_name(src)))
}

#[tauri::command(async)]
pub fn office_to_pdf(app: AppHandle, paths: Vec<String>) -> R<Value> {
    let mut files = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        let out = unique_path(&dir_of(p), &sanitize(&stem_of(p)), "pdf");
        office_one(p, &out)?;
        files.push(pstr(&out));
        progress(&app, "office_to_pdf", i + 1, paths.len());
    }
    let folder = files.first().map(|f| pstr(&dir_of(f))).unwrap_or_default();
    Ok(json!({ "files": files, "folder": folder }))
}

// ---------------------------------------------------------------------------
// Kuitansi
// ---------------------------------------------------------------------------

#[derive(Deserialize, Default)]
pub struct ReceiptOpts {
    number: String,
    from: String,
    amount: String,
    words: String,
    purpose: String,
    place_date: String,
    receiver: String,
    #[serde(default)]
    org: String,
    #[serde(default)]
    address: String,
    #[serde(default)]
    signature: Option<String>,
    #[serde(default)]
    stamp_box: bool,
}

fn wrap_lines(s: &str, size: f32, width: f32) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for w in s.split_whitespace() {
        let next = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
        if text_width(&next, size) > width && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            cur = w.to_string();
        } else {
            cur = next;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[tauri::command(async)]
pub fn receipt_pdf(app: AppHandle, opts: ReceiptOpts) -> R<Value> {
    let (pw, ph) = (842.0f32, 400.0f32); // A5 mendatar
    let m = 36.0f32;
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let f1 = helvetica(&mut doc);
    let f2 = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica-Bold", "Encoding" => "WinAnsiEncoding" });
    let mut c = String::new();
    let t = |c: &mut String, f: &str, size: f32, x: f32, y: f32, s: &str| c.push_str(&format!("BT /{f} {size} Tf {x:.1} {y:.1} Td ({}) Tj ET\n", pdf_text(s)));
    c.push_str("0.2 w 0.25 0.25 0.3 RG\n");
    c.push_str(&format!("{m} {m} {} {} re S\n", pw - 2.0 * m, ph - 2.0 * m));
    let mut y = ph - m - 26.0;
    if !opts.org.trim().is_empty() {
        t(&mut c, "F2", 13.0, m + 16.0, y, &opts.org);
        y -= 14.0;
        if !opts.address.trim().is_empty() {
            t(&mut c, "F1", 8.5, m + 16.0, y, &opts.address);
            y -= 10.0;
        }
        y -= 6.0;
    }
    let title = "KUITANSI";
    t(&mut c, "F2", 20.0, (pw - text_width(title, 20.0)) / 2.0, ph - m - 30.0, title);
    t(&mut c, "F1", 10.0, pw - m - 16.0 - text_width(&format!("No. {}", opts.number), 10.0), ph - m - 30.0, &format!("No. {}", opts.number));
    y = y.min(ph - m - 62.0);
    let lx = m + 16.0;
    let vx = lx + 118.0;
    let vw = pw - m - 16.0 - vx;
    let row = |c: &mut String, y: &mut f32, label: &str, val: &str, bold: bool| {
        t(c, "F1", 10.5, lx, *y, label);
        t(c, "F1", 10.5, vx - 10.0, *y, ":");
        let lines = wrap_lines(val, 11.0, vw);
        for (i, l) in lines.iter().enumerate() {
            t(c, if bold { "F2" } else { "F1" }, 11.0, vx, *y - i as f32 * 14.0, l);
        }
        *y -= 14.0 * lines.len().max(1) as f32 + 8.0;
    };
    row(&mut c, &mut y, "Telah terima dari", &opts.from, true);
    row(&mut c, &mut y, "Uang sejumlah", &opts.words, true);
    row(&mut c, &mut y, "Untuk pembayaran", &opts.purpose, false);
    // kotak jumlah uang
    let amt = format!("Rp {}", opts.amount);
    let by = 78.0f32;
    c.push_str(&format!("0.94 0.95 0.97 rg {lx} {by} {} 32 re f 0 0 0 rg\n", text_width(&amt, 16.0) + 28.0));
    t(&mut c, "F2", 16.0, lx + 14.0, by + 10.0, &amt);
    // tempat/tanggal + penerima
    let sx = pw - m - 16.0 - 190.0;
    t(&mut c, "F1", 10.5, sx, 116.0, &opts.place_date);
    t(&mut c, "F1", 10.5, sx, 102.0, "Penerima,");
    if opts.stamp_box {
        c.push_str(&format!("0.5 w 0.6 0.6 0.65 RG {} 62 50 32 re S\n", sx + 4.0));
        t(&mut c, "F1", 6.5, sx + 12.0, 74.0, "Meterai");
    }
    t(&mut c, "F2", 11.0, sx, 50.0, &opts.receiver);
    c.push_str(&format!("0.4 w 0 0 0 RG {sx} 47 m {} 47 l S\n", sx + 180.0));
    let cid = doc.add_object(Stream::new(Dictionary::new(), c.into_bytes()));
    let mut xobj = Dictionary::new();
    let mut sig_cmd = String::new();
    if let Some(sp) = opts.signature.as_deref().filter(|s| !s.is_empty()) {
        if let Ok((oid, iw, ih)) = embed_image_file(&mut doc, sp) {
            let w = 90.0f32;
            let h = (w * ih as f32 / iw as f32).min(46.0);
            let w = if w * ih as f32 / iw as f32 > 46.0 { 46.0 * iw as f32 / ih as f32 } else { w };
            sig_cmd = format!("q {w:.1} 0 0 {h:.1} {:.1} 52 cm /Sig Do Q\n", sx + 30.0);
            xobj.set("Sig", oid);
        }
    }
    let content_ids: Vec<Object> = if sig_cmd.is_empty() {
        vec![cid.into()]
    } else {
        let sid = doc.add_object(Stream::new(Dictionary::new(), sig_cmd.into_bytes()));
        vec![cid.into(), sid.into()]
    };
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), pw.into(), ph.into()],
        "Contents" => content_ids,
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => f1, "F2" => f2 }, "XObject" => xobj },
    });
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page)], "Count" => 1 }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    let dir = app.path().document_dir().map_err(|e| e.to_string())?.join("Slide Bar").join("Kuitansi");
    let name = sanitize(&format!("Kuitansi {} - {}", opts.number.replace('/', "-"), opts.from));
    let file = unique_path(&dir, &name, "pdf");
    save_pdf(&mut doc, &file)?;
    Ok(json!({ "files": [pstr(&file)], "folder": pstr(&dir) }))
}

// ---------------------------------------------------------------------------
// QR
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn qr_matrix(text: String) -> R<Value> {
    use qrcode::{Color, EcLevel, QrCode};
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).map_err(|_| "Teks terlalu panjang untuk kode QR".to_string())?;
    let size = code.width();
    let bits: Vec<u8> = code.to_colors().into_iter().map(|c| (c == Color::Dark) as u8).collect();
    Ok(json!({ "size": size, "bits": bits }))
}

// ---------------------------------------------------------------------------
// Ganti nama, gambar ke papan klip / berkas, cadangan, dialog
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct RenamePair {
    from: String,
    to: String,
}

#[tauri::command(async)]
pub fn rename_files(app: AppHandle, pairs: Vec<RenamePair>) -> R<Value> {
    // cek bentrok dulu supaya tidak setengah jalan
    for p in &pairs {
        if !Path::new(&p.from).exists() {
            return Err(format!("{} tidak ditemukan", base_name(&p.from)));
        }
        if Path::new(&p.to).exists() && !pairs.iter().any(|q| q.from == p.to) {
            return Err(format!("Sudah ada file bernama {}", base_name(&p.to)));
        }
    }
    // dua tahap lewat nama sementara agar tukar-nama (a→b, b→a) aman
    let mut staged = Vec::new();
    for (i, p) in pairs.iter().enumerate() {
        let tmp = dir_of(&p.from).join(format!(".sb-rename-{}-{i}.tmp", std::process::id()));
        fs::rename(&p.from, &tmp).map_err(|e| format!("{}: {e}", base_name(&p.from)))?;
        staged.push(tmp);
    }
    let mut done = Vec::new();
    for (i, p) in pairs.iter().enumerate() {
        fs::rename(&staged[i], &p.to).map_err(|e| format!("{}: {e}", base_name(&p.to)))?;
        done.push(json!({ "from": p.from, "to": p.to }));
        progress(&app, "rename_files", i + 1, pairs.len());
    }
    Ok(json!({ "done": done }))
}

pub fn decode_data_url(url: &str) -> R<Vec<u8>> {
    let b64 = url.split_once(',').map(|x| x.1).ok_or("Data gambar tidak valid")?;
    base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn copy_png(data_url: String) -> R<()> {
    let img = image::load_from_memory(&decode_data_url(&data_url)?).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = img.dimensions();
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    cb.set_image(arboard::ImageData { width: w as usize, height: h as usize, bytes: std::borrow::Cow::Owned(img.into_raw()) }).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_png(app: AppHandle, data_url: String, name: String) -> R<Option<String>> {
    let bytes = decode_data_url(&data_url)?;
    let start = app.path().picture_dir().or_else(|_| app.path().document_dir()).ok();
    let mut d = app.dialog().file().set_title("Simpan gambar").set_file_name(format!("{}.png", sanitize(&name))).add_filter("Gambar PNG", &["png"]);
    if let Some(s) = start {
        d = d.set_directory(s);
    }
    let Some(f) = d.blocking_save_file() else { return Ok(None) };
    let path = f.into_path().map_err(|e| e.to_string())?;
    fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(Some(pstr(&path)))
}

#[tauri::command]
pub async fn backup_export(app: AppHandle, data: String, name: String) -> R<Option<String>> {
    let mut d = app.dialog().file().set_title("Simpan cadangan").set_file_name(sanitize(&name)).add_filter("Cadangan DeckCraft", &["json"]);
    if let Ok(s) = app.path().document_dir() {
        d = d.set_directory(s);
    }
    let Some(f) = d.blocking_save_file() else { return Ok(None) };
    let path = f.into_path().map_err(|e| e.to_string())?;
    fs::write(&path, data).map_err(|e| e.to_string())?;
    Ok(Some(pstr(&path)))
}

#[tauri::command]
pub async fn backup_import(app: AppHandle) -> R<Option<String>> {
    let Some(f) = app.dialog().file().set_title("Pilih file cadangan").add_filter("Cadangan DeckCraft", &["json"]).blocking_pick_file() else { return Ok(None) };
    let path = f.into_path().map_err(|e| e.to_string())?;
    if fsize(&pstr(&path)) > 64 * 1024 * 1024 {
        return Err("File terlalu besar untuk cadangan DeckCraft".into());
    }
    Ok(Some(fs::read_to_string(&path).map_err(|e| e.to_string())?))
}

/// Dialog pilih file untuk alat. `kind`: pdf | image | office | html | any.
#[tauri::command]
pub async fn pick_files(app: AppHandle, kind: String, multiple: Option<bool>, dir: Option<String>) -> Vec<String> {
    let mut d = app.dialog().file();
    d = match kind.as_str() {
        "pdf" => d.set_title("Pilih PDF").add_filter("PDF", &["pdf"]),
        "image" => d.set_title("Pilih gambar").add_filter("Gambar", &["jpg", "jpeg", "png", "webp", "bmp", "gif", "tif", "tiff"]),
        "office" => d.set_title("Pilih dokumen Office").add_filter("Word, Excel, PowerPoint", &["doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "csv"]),
        "html" => d.set_title("Pilih file HTML").add_filter("HTML", &["html", "htm"]),
        _ => d.set_title("Pilih file"),
    };
    if dir.as_deref() == Some("phone") {
        if let Ok(docs) = app.path().document_dir() {
            let p = docs.join("Slide Bar").join("Dari HP");
            if p.exists() {
                d = d.set_directory(p);
            }
        }
    }
    let picked = if multiple.unwrap_or(true) { d.blocking_pick_files() } else { d.blocking_pick_file().map(|f| vec![f]) };
    picked.unwrap_or_default().into_iter().filter_map(|f| f.into_path().ok()).map(|p| pstr(&p)).collect()
}
