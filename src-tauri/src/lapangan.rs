//! Catatan Lapangan — foto proyek & PDF laporan progres.
//!
//! * Foto dari laptop/Sambung HP diperkecil (maks 1800 px) dan disimpan di
//!   folder data aplikasi, supaya PDF ringan dan alat tidak perlu membaca file.
//! * Foto dari TeCloud dibaca langsung dari cache TeCloud (bot yang sama).
//! * PDF disusun sendiri (teks Helvetica + gambar JPEG), tanpa pustaka berat.

use crate::tg::{self, Tg};
use base64::Engine;
use lopdf::{dictionary, Document, Object, Stream};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Manager, Runtime, State};

const PW: f32 = 595.28;
const PH: f32 = 841.89;
const M: f32 = 38.0;

fn root<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    if let Some(d) = std::env::var_os("SB_LAP_DIR") {
        return d.into();
    }
    app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir()).join("lapangan")
}

fn data_url(b: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(b))
}

fn jpeg(img: &image::DynamicImage, max: u32, q: u8) -> Option<Vec<u8>> {
    let img = if img.width() > max || img.height() > max { img.thumbnail(max, max) } else { img.clone() };
    let mut out = Cursor::new(vec![]);
    img.to_rgb8().write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q)).ok()?;
    Some(out.into_inner())
}

/// Putar foto sesuai EXIF Orientation (foto HP sering tersimpan miring).
fn orient(b: &[u8], img: image::DynamicImage) -> image::DynamicImage {
    match exif_orientation(b) {
        3 => img.rotate180(),
        6 => img.rotate90(),
        8 => img.rotate270(),
        _ => img,
    }
}

fn exif_orientation(b: &[u8]) -> u16 {
    // cari blok TIFF di APP1 "Exif\0\0"
    let Some(pos) = b.windows(6).take(65536).position(|w| w == b"Exif\0\0") else { return 1 };
    let t = &b[pos + 6..];
    if t.len() < 8 {
        return 1;
    }
    let le = &t[0..2] == b"II";
    let rd16 = |o: usize| -> u16 { if o + 2 > t.len() { 0 } else if le { u16::from_le_bytes([t[o], t[o + 1]]) } else { u16::from_be_bytes([t[o], t[o + 1]]) } };
    let rd32 = |o: usize| -> u32 { if o + 4 > t.len() { 0 } else if le { u32::from_le_bytes([t[o], t[o + 1], t[o + 2], t[o + 3]]) } else { u32::from_be_bytes([t[o], t[o + 1], t[o + 2], t[o + 3]]) } };
    let ifd = rd32(4) as usize;
    let n = rd16(ifd) as usize;
    for i in 0..n.min(64) {
        let e = ifd + 2 + i * 12;
        if rd16(e) == 0x0112 {
            return rd16(e + 8);
        }
    }
    1
}

/// Waktu pengambilan foto (EXIF DateTimeOriginal) → "YYYY-MM-DD HH:MM".
pub fn exif_time(b: &[u8]) -> Option<String> {
    let head = &b[..b.len().min(131072)];
    for i in 0..head.len().saturating_sub(19) {
        let w = &head[i..i + 19];
        let ok = w.iter().enumerate().all(|(k, c)| match k {
            4 | 7 => *c == b':',
            10 => *c == b' ',
            13 | 16 => *c == b':',
            _ => c.is_ascii_digit(),
        });
        if ok && &w[0..2] != b"00" {
            let s = String::from_utf8_lossy(w);
            return Some(format!("{}-{}-{} {}:{}", &s[0..4], &s[5..7], &s[8..10], &s[11..13], &s[14..16]));
        }
    }
    None
}

/// Simpan satu foto (diperkecil) → "cl:<hash>"
pub fn import_bytes(dir: &Path, b: &[u8]) -> Result<(String, String), String> {
    let img = image::load_from_memory(b).map_err(|_| "Bukan gambar yang bisa dibaca".to_string())?;
    let img = orient(b, img);
    let h = format!("{:x}", Sha1::digest(b));
    let h = h[..16].to_string();
    let full = jpeg(&img, 1800, 82).ok_or("Gagal memproses gambar")?;
    let th = jpeg(&img, 360, 74).ok_or("Gagal memproses gambar")?;
    std::fs::create_dir_all(dir.join("foto")).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir.join("thumb")).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("foto").join(format!("{h}.jpg")), full).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("thumb").join(format!("{h}.jpg")), &th).map_err(|e| e.to_string())?;
    Ok((format!("cl:{h}"), data_url(&th)))
}

fn safe_hash(s: &str) -> Option<&str> {
    (s.len() == 16 && s.bytes().all(|c| c.is_ascii_hexdigit())).then_some(s)
}

/* ---------------- Foto untuk PDF ---------------- */

struct Img {
    w: u32,
    h: u32,
    data: Vec<u8>,
}

fn load_img<R: Runtime>(app: &AppHandle<R>, st: &Tg, r: &str, max: u32) -> Option<Img> {
    let raw = if let Some(h) = r.strip_prefix("cl:").and_then(safe_hash) {
        std::fs::read(root(app).join("foto").join(format!("{h}.jpg"))).ok()?
    } else if let Some(m) = r.strip_prefix("tg:").and_then(|x| x.parse::<i64>().ok()) {
        let it = tg::item(app, st, m)?;
        tg::photo_bytes(app, st, &it).ok()?
    } else {
        return None;
    };
    let img = image::load_from_memory(&raw).ok()?;
    let img = orient(&raw, img);
    let data = jpeg(&img, max, 80)?;
    let (w, h) = image::ImageReader::new(Cursor::new(&data)).with_guessed_format().ok()?.into_dimensions().ok()?;
    Some(Img { w, h, data })
}

/* ---------------- Penyusun PDF ---------------- */

fn norm(s: &str) -> String {
    s.replace(['—', '–'], "-").replace('…', "...").replace(['‘', '’'], "'").replace(['“', '”'], "\"").replace('·', "\u{b7}").replace('²', "2").replace('³', "3").replace('×', "x").replace('•', "\u{95}")
}

fn tw(s: &str, size: f32, bold: bool) -> f32 {
    // lebar perkiraan Helvetica
    let w: f32 = s
        .chars()
        .map(|c| match c {
            'i' | 'j' | 'l' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.24,
            'f' | 't' | 'r' | 'I' | ' ' | '(' | ')' | '-' | '/' => 0.31,
            'm' | 'w' | 'M' | 'W' => 0.83,
            c if c.is_ascii_digit() => 0.556,
            c if c.is_uppercase() => 0.68,
            _ => 0.53,
        })
        .sum();
    w * size * if bold { 1.06 } else { 1.0 }
}

fn wrap(s: &str, size: f32, width: f32, bold: bool) -> Vec<String> {
    let mut out = vec![];
    for para in norm(s).split('\n') {
        let mut cur = String::new();
        for w in para.split_whitespace() {
            let next = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
            if tw(&next, size, bold) > width && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
                cur = w.to_string();
            } else {
                cur = next;
            }
        }
        out.push(cur);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

struct Page {
    c: String,
    imgs: Vec<usize>,
}

struct Pdf {
    pages: Vec<Page>,
    imgs: Vec<Img>,
    y: f32,
}

impl Pdf {
    fn new() -> Self {
        Pdf { pages: vec![], imgs: vec![], y: PH - M }
    }
    fn page(&mut self) {
        self.pages.push(Page { c: String::new(), imgs: vec![] });
        self.y = PH - M;
    }
    fn c(&mut self) -> &mut String {
        &mut self.pages.last_mut().unwrap().c
    }
    fn text(&mut self, x: f32, y: f32, size: f32, bold: bool, s: &str) {
        let f = if bold { "FB" } else { "F" };
        let t = crate::docs::pdf_text(&norm(s));
        self.c().push_str(&format!("BT /{f} {size} Tf {x:.1} {y:.1} Td ({t}) Tj ET\n"));
    }
    fn gray(&mut self, g: f32) {
        self.c().push_str(&format!("{g} g\n"));
    }
    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, w: f32) {
        self.c().push_str(&format!("{w} w {x1:.1} {y1:.1} m {x2:.1} {y2:.1} l S\n"));
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, fill: Option<f32>, stroke: bool) {
        if let Some(g) = fill {
            self.c().push_str(&format!("{g} g {x:.1} {y:.1} {w:.1} {h:.1} re f 0 g\n"));
        }
        if stroke {
            self.c().push_str(&format!("0.45 G 0.5 w {x:.1} {y:.1} {w:.1} {h:.1} re S\n"));
        }
    }
    fn image(&mut self, img: Img, x: f32, y: f32, w: f32, h: f32) {
        // muat utuh di kotak, tengah, tanpa terpotong
        let s = (w / img.w as f32).min(h / img.h as f32);
        let (dw, dh) = (img.w as f32 * s, img.h as f32 * s);
        let (dx, dy) = (x + (w - dw) / 2.0, y + (h - dh) / 2.0);
        let idx = self.imgs.len();
        self.imgs.push(img);
        self.pages.last_mut().unwrap().imgs.push(idx);
        self.c().push_str(&format!("q {dw:.2} 0 0 {dh:.2} {dx:.2} {dy:.2} cm /Im{idx} Do Q\n"));
    }
    fn room(&self) -> f32 {
        self.y - (M + 18.0)
    }

    /// Tabel dengan garis; baris pertama = kepala.
    fn table(&mut self, widths: &[f32], rows: &[Vec<String>], head: bool) {
        let cw = PW - 2.0 * M;
        let tot: f32 = widths.iter().sum();
        let ws: Vec<f32> = widths.iter().map(|w| w / tot * cw).collect();
        let fs = 8.0;
        let lh = 10.0;
        for (ri, row) in rows.iter().enumerate() {
            let is_head = head && ri == 0;
            let bold_row = row.first().map(|x| x.starts_with("**")).unwrap_or(false);
            let cells: Vec<Vec<String>> = row.iter().enumerate().map(|(i, t)| wrap(t.trim_start_matches("**"), fs, ws[i] - 8.0, is_head || bold_row)).collect();
            let n = cells.iter().map(|c| c.len()).max().unwrap_or(1) as f32;
            let h = n * lh + 6.0;
            if self.room() < h {
                self.page();
            }
            let mut x = M;
            for (i, lines) in cells.iter().enumerate() {
                self.rect(x, self.y - h, ws[i], h, if is_head { Some(0.93) } else { None }, true);
                for (k, l) in lines.iter().enumerate() {
                    self.gray(0.07);
                    self.text(x + 4.0, self.y - 10.0 - k as f32 * lh, fs, is_head || bold_row, l);
                }
                x += ws[i];
            }
            self.y -= h;
        }
        self.y -= 4.0;
    }

    fn heading(&mut self, s: &str) {
        if self.room() < 60.0 {
            self.page();
        }
        self.y -= 6.0;
        self.gray(0.07);
        self.text(M, self.y - 8.0, 8.5, true, &s.to_uppercase());
        self.y -= 13.0;
    }
}

fn s(v: &Value) -> String {
    match v {
        Value::String(x) => x.clone(),
        Value::Null => String::new(),
        Value::Number(n) => n.to_string(),
        x => x.to_string(),
    }
}

fn kop<R: Runtime>(p: &mut Pdf, app: &AppHandle<R>, st: &Tg, proj: &Value, small: Option<&str>, logo: &mut Option<Option<Img>>) {
    let top = p.y;
    let mut x = M;
    if logo.is_none() {
        *logo = Some(proj["logo"].as_str().and_then(|r| load_img(app, st, r, 300)));
    }
    if let Some(Some(l)) = logo.as_ref() {
        let img = Img { w: l.w, h: l.h, data: l.data.clone() };
        p.image(img, M, top - 38.0, 38.0, 38.0);
        x = M + 46.0;
    }
    let company = s(&proj["company"]);
    let company = if company.is_empty() { s(&proj["pel"]) } else { company };
    p.gray(0.07);
    p.text(x, top - 14.0, 13.0, true, &company.to_uppercase());
    let sub = small.map(String::from).unwrap_or_else(|| s(&proj["addr"]));
    p.gray(0.35);
    p.text(x, top - 27.0, 7.5, false, &sub);
    p.y = top - 44.0;
    p.c().push_str("0 G\n");
    p.line(M, p.y, PW - M, p.y, 1.6);
    p.y -= 16.0;
}

fn title(p: &mut Pdf, t: &str) {
    let w = tw(t, 11.5, true);
    p.gray(0.07);
    p.text((PW - w) / 2.0, p.y - 4.0, 11.5, true, t);
    p.y -= 18.0;
}

fn info(p: &mut Pdf, rows: &[(String, String)]) {
    let half = rows.len().div_ceil(2);
    let col = (PW - 2.0 * M) / 2.0;
    for i in 0..half {
        for (c, r) in [rows.get(i), rows.get(i + half)].iter().enumerate() {
            if let Some((k, v)) = r {
                let x = M + c as f32 * col;
                p.gray(0.3);
                p.text(x, p.y - 8.0, 8.0, false, k);
                p.gray(0.07);
                for (j, l) in wrap(&format!(": {v}"), 8.0, col - 72.0, false).iter().take(2).enumerate() {
                    p.text(x + 62.0, p.y - 8.0 - j as f32 * 10.0, 8.0, k == "Kemajuan" && j == 0, l);
                }
            }
        }
        p.y -= 12.0;
    }
    p.y -= 6.0;
}

fn signature(p: &mut Pdf, proj: &Value) {
    if p.room() < 82.0 {
        p.page();
    }
    p.y -= 14.0;
    let col = (PW - 2.0 * M) / 2.0;
    let who = [
        ("Dibuat oleh,", s(&proj["signerRole"]), s(&proj["signer"])),
        ("Diperiksa oleh,", s(&proj["checkerRole"]), s(&proj["checker"])),
    ];
    for (i, (a, role, name)) in who.iter().enumerate() {
        let cx = M + col * i as f32 + col / 2.0;
        let role = if role.is_empty() { if i == 0 { "Pelaksana".to_string() } else { "Pengawas".to_string() } } else { role.clone() };
        let name = if name.is_empty() { ".............................".to_string() } else { name.clone() };
        p.gray(0.07);
        p.text(cx - tw(a, 8.0, false) / 2.0, p.y - 8.0, 8.0, false, a);
        p.text(cx - tw(&role, 8.0, false) / 2.0, p.y - 18.0, 8.0, false, &role);
        let nw = tw(&name, 8.5, true);
        p.text(cx - nw / 2.0, p.y - 66.0, 8.5, true, &name);
        p.c().push_str("0 G\n");
        p.line(cx - nw / 2.0, p.y - 68.0, cx + nw / 2.0, p.y - 68.0, 0.5);
    }
    p.y -= 76.0;
}

#[allow(clippy::too_many_arguments)]
fn grid<R: Runtime>(p: &mut Pdf, app: &AppHandle<R>, st: &Tg, chunk: &[Value], cols: usize, rws_per: usize, start: usize, reserve: f32) {
    let gap = 10.0;
    let cw = (PW - 2.0 * M - gap * (cols as f32 - 1.0)) / cols as f32;
    let avail = p.room() - reserve;
    let cap_h = 36.0;
    // tinggi sel mengikuti foto 4:3, tidak melar memenuhi halaman
    let ch = ((avail - gap * (rws_per as f32 - 1.0)) / rws_per as f32).min((cw - 8.0) * 0.75 + cap_h + 8.0);
    for (k, ph) in chunk.iter().enumerate() {
        let (col, row) = (k % cols, k / cols);
        let x = M + col as f32 * (cw + gap);
        let ytop = p.y - row as f32 * (ch + gap);
        let img_h = ch - cap_h - 8.0;
        p.rect(x, ytop - ch, cw, ch, None, true);
        let r = s(&ph["ref"]);
        match load_img(app, st, &r, 1400) {
            Some(img) => p.image(img, x + 4.0, ytop - 4.0 - img_h, cw - 8.0, img_h),
            None => {
                p.rect(x + 4.0, ytop - 4.0 - img_h, cw - 8.0, img_h, Some(0.94), false);
                p.gray(0.5);
                p.text(x + 10.0, ytop - img_h / 2.0, 8.0, false, "Foto tidak tersedia (lebih dari 20 MB atau terhapus)");
            }
        }
        let label = format!("Foto {}. ", start + k + 1);
        let cap = s(&ph["cap"]);
        let lines = wrap(&format!("{label}{cap}"), 7.8, cw - 10.0, false);
        let cy = ytop - 4.0 - img_h - 10.0;
        p.gray(0.07);
        if let Some(first) = lines.first() {
            p.text(x + 5.0, cy, 7.8, true, &label);
            p.text(x + 5.0 + tw(&label, 7.8, true), cy, 7.8, false, first.strip_prefix(&label).unwrap_or(first));
        }
        let mut meta = vec![];
        if let Some(d) = ph["date"].as_str().filter(|d| !d.is_empty()) {
            meta.push(short_tgl(d));
        }
        let t = s(&ph["time"]);
        if !t.is_empty() {
            meta.push(format!("{t} WIB"));
        }
        if ph["pc"].as_f64().is_some() {
            meta.push(format!("kemajuan {}", pc(&ph["pc"])));
        }
        if let Some(l2) = lines.get(1) {
            p.gray(0.07);
            p.text(x + 5.0, cy - 9.5, 7.8, false, &if lines.len() > 2 { format!("{l2}...") } else { l2.clone() });
        }
        p.gray(0.4);
        p.text(x + 5.0, cy - 20.0, 7.0, false, &meta.join(" \u{b7} "));
    }
    let used_rows = chunk.len().div_ceil(cols) as f32;
    p.y -= used_rows * (ch + gap);
}

/// "2026-12-17" → "17 Desember 2026"
fn short_tgl(d: &str) -> String {
    let t = tanggal(d);
    t.split_once(", ").map(|x| x.1.to_string()).unwrap_or(t)
}

/// Halaman sampul pembatas tiap tahap kemajuan.
#[allow(clippy::too_many_arguments)]
fn cover<R: Runtime>(p: &mut Pdf, app: &AppHandle<R>, st: &Tg, proj: &Value, logo: &mut Option<Option<Img>>, pname: &str, tgl: &str, k: Option<f64>, list: &[Value]) {
    p.page();
    kop(p, app, st, proj, Some(&format!("{pname} \u{b7} {tgl}")), logo);
    let cx = PW / 2.0;
    let center = |p: &mut Pdf, y: f32, size: f32, bold: bool, t: &str| {
        let w = tw(t, size, bold);
        p.text(cx - w / 2.0, y, size, bold, t);
    };
    let mut y = PH * 0.6;
    p.gray(0.35);
    center(p, y + 44.0, 12.0, true, if k.is_some() { "DOKUMENTASI KEMAJUAN FISIK" } else { "DOKUMENTASI LAINNYA" });
    // garis oranye
    p.c().push_str(&format!("1 0.55 0 rg {:.1} {:.1} 120 4 re f 0 g\n", cx - 60.0, y + 30.0));
    p.gray(0.07);
    match k {
        Some(v) => center(p, y - 50.0, 84.0, true, &tg::pc_label(v)),
        None => center(p, y - 20.0, 28.0, true, "Tanpa tahap"),
    }
    y -= 90.0;
    let first = list.iter().map(|x| s(&x["cap"])).find(|c| !c.is_empty()).unwrap_or_default();
    if !first.is_empty() {
        for l in wrap(&first, 13.0, PW - 2.0 * M - 80.0, false).iter().take(3) {
            center(p, y, 13.0, false, l);
            y -= 18.0;
        }
    }
    let mut dates: Vec<String> = list.iter().filter_map(|x| x["date"].as_str().map(String::from)).filter(|d| !d.is_empty()).collect();
    dates.sort();
    let when = match (dates.first(), dates.last()) {
        (Some(a), Some(b)) if a != b => format!("{} - {}", short_tgl(a), short_tgl(b)),
        (Some(a), _) => short_tgl(a),
        _ => tgl.split_once(", ").map(|x| x.1.to_string()).unwrap_or_else(|| tgl.to_string()),
    };
    p.gray(0.4);
    center(p, y - 8.0, 10.0, false, &format!("{} foto \u{b7} {when}", list.len()));
    p.gray(0.07);
    center(p, M + 60.0, 11.0, true, pname);
    p.y = M + 18.0;
}

const HARI: [&str; 7] = ["Minggu", "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu"];
const BULAN: [&str; 12] = ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus", "September", "Oktober", "November", "Desember"];

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn ymd(s: &str) -> Option<(i64, i64, i64)> {
    let mut it = s.split('-').map(|x| x.parse::<i64>().ok());
    Some((it.next()??, it.next()??, it.next()??))
}

/// "2026-12-17" → "Kamis, 17 Desember 2026"
pub fn tanggal(s: &str) -> String {
    match ymd(s) {
        Some((y, m, d)) if (1..=12).contains(&m) => {
            let wd = (days_from_civil(y, m, d) + 4).rem_euclid(7) as usize;
            format!("{}, {} {} {}", HARI[wd], d, BULAN[(m - 1) as usize], y)
        }
        _ => s.to_string(),
    }
}

fn day_no(start: &str, date: &str) -> Option<i64> {
    let (a, b) = (ymd(start)?, ymd(date)?);
    Some(days_from_civil(b.0, b.1, b.2) - days_from_civil(a.0, a.1, a.2) + 1)
}

fn pc(v: &Value) -> String {
    v.as_f64().map(|x| tg::pc_label(x)).unwrap_or_default()
}

/// Susun PDF dari data alat.
/// `{project:{…}, fmt:{on:[…], per}, title?, reports:[{date, prog, prevProg, wx, crew, tasks, mats, tools, note, photos:[{ref,cap,time,pc}]}]}`
pub fn build_pdf<R: Runtime>(app: &AppHandle<R>, st: &Tg, a: &Value) -> Result<Vec<u8>, String> {
    let proj = &a["project"];
    let on: Vec<String> = a["fmt"]["on"].as_array().map(|v| v.iter().map(s).collect()).unwrap_or_else(|| ["prog", "wx", "crew", "task", "mat", "tool", "note", "foto", "sig"].iter().map(|x| x.to_string()).collect());
    let has = |k: &str| on.iter().any(|x| x == k);
    let per = a["fmt"]["per"].as_u64().unwrap_or(4).clamp(1, 6) as usize;
    let doc_title = a["title"].as_str().unwrap_or("LAPORAN PROGRES PEKERJAAN").to_string();
    let reports = a["reports"].as_array().cloned().unwrap_or_default();
    if reports.is_empty() {
        return Err("Belum ada laporan untuk dicetak".into());
    }
    let mut p = Pdf::new();
    let mut logo: Option<Option<Img>> = None;
    let pname = s(&proj["name"]);

    for r in &reports {
        let date = s(&r["date"]);
        let tgl = tanggal(&date);
        // ---- halaman isian
        let mut sections: Vec<(String, Vec<f32>, Vec<Vec<String>>, bool)> = vec![];
        if has("wx") {
            let w: Vec<String> = (0..3).map(|i| s(&r["wx"][i])).collect();
            if w.iter().any(|x| !x.is_empty()) {
                sections.push(("Cuaca".into(), vec![1.0, 1.0, 1.0], vec![vec!["Pagi".into(), "Siang".into(), "Sore".into()], w], true));
            }
        }
        if has("crew") {
            let crew: Vec<(String, i64)> = r["crew"].as_array().into_iter().flatten().filter_map(|x| Some((s(x.get(0)?), x.get(1)?.as_i64().unwrap_or(0)))).filter(|(n, q)| !n.is_empty() && *q > 0).collect();
            if !crew.is_empty() {
                let total: i64 = crew.iter().map(|c| c.1).sum();
                let cells: Vec<(String, String)> = crew.iter().map(|(n, q)| (n.clone(), q.to_string())).collect();
                let half = cells.len().div_ceil(2);
                let mut rows = vec![vec!["Jenis pekerja".into(), "Orang".into(), "Jenis pekerja".into(), "Orang".into()]];
                for i in 0..half {
                    let a = &cells[i];
                    let b = cells.get(i + half).cloned().unwrap_or_default();
                    rows.push(vec![a.0.clone(), a.1.clone(), b.0, b.1]);
                }
                rows.push(vec!["**Jumlah tenaga kerja".into(), total.to_string(), String::new(), String::new()]);
                sections.push(("Tenaga kerja".into(), vec![3.0, 0.8, 3.0, 0.8], rows, true));
            }
        }
        if has("task") {
            let tasks: Vec<Vec<String>> = r["tasks"].as_array().into_iter().flatten().enumerate().map(|(i, t)| vec![(i + 1).to_string(), s(&t[0]), s(&t[1])]).filter(|x| !x[1].is_empty()).collect();
            if !tasks.is_empty() {
                let mut rows = vec![vec!["No".into(), "Uraian pekerjaan".into(), "Foto".into()]];
                rows.extend(tasks);
                sections.push(("Uraian pekerjaan".into(), vec![0.45, 8.0, 1.4], rows, true));
            }
        }
        let pairs = |k: &str| -> Vec<(String, String)> { r[k].as_array().into_iter().flatten().filter_map(|x| Some((s(x.get(0)?), s(x.get(1)?)))).filter(|(n, _)| !n.is_empty()).collect() };
        let (mats, tools) = (if has("mat") { pairs("mats") } else { vec![] }, if has("tool") { pairs("tools") } else { vec![] });
        if !mats.is_empty() || !tools.is_empty() {
            let (t, mut head, w) = match (mats.is_empty(), tools.is_empty()) {
                (false, false) => ("Material masuk & alat", vec!["Material", "Volume", "Alat", "Jumlah"], vec![3.0, 1.2, 3.0, 1.0]),
                (false, true) => ("Material masuk", vec!["Material", "Volume"], vec![5.0, 1.5]),
                _ => ("Alat", vec!["Alat", "Jumlah"], vec![5.0, 1.5]),
            };
            let mut rows = vec![head.drain(..).map(String::from).collect::<Vec<_>>()];
            for i in 0..mats.len().max(tools.len()) {
                let mut row = vec![];
                if !mats.is_empty() {
                    let m = mats.get(i).cloned().unwrap_or_default();
                    row.extend([m.0, m.1]);
                }
                if !tools.is_empty() {
                    let m = tools.get(i).cloned().unwrap_or_default();
                    row.extend([m.0, m.1]);
                }
                rows.push(row);
            }
            sections.push((t.into(), w, rows, true));
        }
        if has("note") {
            let n = s(&r["note"]);
            if !n.trim().is_empty() {
                sections.push(("Kendala & catatan".into(), vec![1.0], vec![vec![n]], false));
            }
        }

        let mut rows: Vec<(String, String)> = vec![("Proyek".into(), pname.clone()), ("Lokasi".into(), s(&proj["loc"]))];
        if !s(&proj["owner"]).is_empty() {
            rows.push(("Pemilik".into(), s(&proj["owner"])));
        }
        rows.push(("Tanggal".into(), tgl.clone()));
        if let (Some(n), Some(d)) = (day_no(&s(&proj["mulai"]), &date), proj["durasi"].as_i64()) {
            if n > 0 {
                rows.push(("Hari ke".into(), format!("{n} dari {d} hari")));
            }
        }
        if has("prog") && r["prog"].as_f64().is_some() {
            let prev = r["prevProg"].as_f64().map(|x| format!(" (laporan lalu {})", tg::pc_label(x))).unwrap_or_default();
            rows.push(("Kemajuan".into(), format!("{}{prev}", pc(&r["prog"]))));
        }

        let photos: Vec<Value> = if has("foto") { r["photos"].as_array().cloned().unwrap_or_default() } else { vec![] };
        let sig_on = has("sig");

        p.page();
        kop(&mut p, app, st, proj, None, &mut logo);
        title(&mut p, &doc_title);
        info(&mut p, &rows);
        let letters = "ABCDEFGH";
        for (i, (t, w, rws, head)) in sections.iter().enumerate() {
            p.heading(&format!("{}. {t}", &letters[i..i + 1]));
            p.table(w, rws, *head);
        }
        let photo_first = sections.is_empty();

        // ---- kelompokkan foto per persen kemajuan (0% → 100%), tiap tahap diberi sampul
        let split = a["fmt"]["split"].as_bool() != Some(false);
        let with_pc = photos.iter().any(|x| x["pc"].as_f64().is_some());
        let mut groups: Vec<(Option<f64>, Vec<Value>)> = vec![];
        if split && with_pc {
            for ph in &photos {
                let k = ph["pc"].as_f64();
                match groups.iter_mut().find(|g| g.0 == k) {
                    Some(g) => g.1.push(ph.clone()),
                    None => groups.push((k, vec![ph.clone()])),
                }
            }
            groups.sort_by(|x, y| match (x.0, y.0) {
                (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal),
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(_), None) => std::cmp::Ordering::Less,
                _ => std::cmp::Ordering::Equal,
            });
        } else if !photos.is_empty() {
            groups.push((None, photos.clone()));
        }
        let covers = split && with_pc;
        if covers {
            p.heading("Daftar tahap kemajuan fisik");
            let mut rws = vec![vec!["Tahap".to_string(), "Uraian".to_string(), "Foto".to_string()]];
            for (k, list) in &groups {
                let first = list.iter().map(|x| s(&x["cap"])).find(|c| !c.is_empty()).unwrap_or_default();
                rws.push(vec![k.map(tg::pc_label).unwrap_or_else(|| "Lainnya".into()), first, format!("{} foto", list.len())]);
            }
            p.table(&[1.2, 7.0, 1.4], &rws, true);
        }
        if sig_on && (!photo_first || covers) {
            signature(&mut p, proj);
        }

        // ---- lampiran foto
        let (cols, rws_per) = match per {
            1 => (1, 1),
            2 => (1, 2),
            3 | 4 => (2, 2),
            _ => (2, 3),
        };
        let per = cols * rws_per;
        let mut no = 0usize;
        let ng = groups.len();
        for (gi, (k, list)) in groups.iter().enumerate() {
            if covers {
                cover(&mut p, app, st, proj, &mut logo, &pname, &tgl, *k, list);
            }
            let chunks: Vec<&[Value]> = list.chunks(per).collect();
            for (ci, chunk) in chunks.iter().enumerate() {
                let last = gi + 1 == ng && ci + 1 == chunks.len();
                let inline = photo_first && !covers && gi == 0 && ci == 0;
                if inline {
                    p.heading("Dokumentasi foto");
                } else {
                    p.page();
                    kop(&mut p, app, st, proj, Some(&format!("{pname} \u{b7} {tgl}")), &mut logo);
                    let t = match k {
                        Some(v) if covers => format!("LAMPIRAN FOTO \u{b7} KEMAJUAN {}", tg::pc_label(*v)),
                        None if covers => "LAMPIRAN FOTO \u{b7} DOKUMENTASI LAINNYA".to_string(),
                        _ => "LAMPIRAN FOTO DOKUMENTASI".to_string(),
                    };
                    title(&mut p, &t);
                }
                let reserve = if photo_first && !covers && sig_on && last { 92.0 } else { 0.0 };
                grid(&mut p, app, st, chunk, cols, rws_per, no, reserve);
                no += chunk.len();
                if reserve > 0.0 {
                    p.y = M + 18.0 + reserve;
                    signature(&mut p, proj);
                }
            }
        }
        if photo_first && photos.is_empty() && sig_on {
            signature(&mut p, proj);
        }
    }

    // ---- rakit
    let total = p.pages.len();
    let mut d = Document::with_version("1.5");
    let f = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let fb = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica-Bold", "Encoding" => "WinAnsiEncoding" });
    let img_ids: Vec<_> = std::mem::take(&mut p.imgs)
        .into_iter()
        .map(|im| {
            d.add_object(Stream::new(
                dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => im.w as i64, "Height" => im.h as i64, "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8, "Filter" => "DCTDecode" },
                im.data,
            ))
        })
        .collect();
    let pages_id = d.new_object_id();
    let mut kids = vec![];
    for (i, pg) in p.pages.into_iter().enumerate() {
        let mut c = pg.c;
        let left = "Catatan Lapangan \u{b7} Slide Bar";
        let right = format!("Hal. {} / {}", i + 1, total);
        c.push_str(&format!("0.5 g BT /F 7 Tf {M} 22 Td ({}) Tj ET\n", crate::docs::pdf_text(left)));
        c.push_str(&format!("BT /F 7 Tf {:.1} 22 Td ({}) Tj ET\n", PW - M - tw(&right, 7.0, false), crate::docs::pdf_text(&right)));
        let content = d.add_object(Stream::new(dictionary! {}, c.into_bytes()));
        let mut xo = lopdf::Dictionary::new();
        for idx in pg.imgs {
            xo.set(format!("Im{idx}"), img_ids[idx]);
        }
        let page = d.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), Object::Real(PW as f64), Object::Real(PH as f64)],
            "Contents" => content,
            "Resources" => dictionary! { "Font" => dictionary! { "F" => f, "FB" => fb }, "XObject" => xo },
        });
        kids.push(Object::Reference(page));
    }
    let count = kids.len() as i64;
    d.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }));
    let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    d.trailer.set("Root", catalog);
    d.compress();
    let mut out = Vec::new();
    d.save_to(&mut out).map_err(|e| format!("Gagal membuat PDF: {e}"))?;
    Ok(out)
}

/* ---------------- Pintu untuk alat (izin "lapangan") ---------------- */

#[tauri::command(async)]
pub fn lap(app: AppHandle, tgs: State<'_, Arc<Tg>>, cmd: String, args: Option<Value>) -> Result<Value, String> {
    run(&app, tgs.inner().clone(), &cmd, args.unwrap_or(Value::Null))
}

pub fn run<R: Runtime>(app: &AppHandle<R>, st: Arc<Tg>, cmd: &str, a: Value) -> Result<Value, String> {
    match cmd {
        "tg_status" => Ok(tg::ready(app, &st)),
        "tg_folders" => Ok(json!(tg::folder_summary(app, &st))),
        "tg_items" => {
            let folder = a["folder"].as_str().unwrap_or("").trim().to_string();
            if folder.is_empty() {
                return Ok(json!([]));
            }
            let mut v: Vec<Value> = tg::photos_in(app, &st, &folder)
                .into_iter()
                .map(|i| json!({ "ref": format!("tg:{}", i.m), "date": i.d * 1000, "cap": i.cap, "pc": i.pc, "from": i.from, "name": i.n, "ex": if i.ex == "-" { String::new() } else { i.ex.clone() } }))
                .collect();
            v.sort_by_key(|x| x["date"].as_i64().unwrap_or(0));
            Ok(json!(v))
        }
        "thumbs" => {
            let refs: Vec<String> = a["refs"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).take(40).collect()).unwrap_or_default();
            let out = std::sync::Mutex::new(serde_json::Map::new());
            let next = std::sync::atomic::AtomicUsize::new(0);
            std::thread::scope(|sc| {
                for _ in 0..4 {
                    sc.spawn(|| loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let Some(r) = refs.get(i) else { break };
                        let url = if let Some(h) = r.strip_prefix("cl:").and_then(safe_hash) {
                            std::fs::read(root(app).join("thumb").join(format!("{h}.jpg"))).ok().map(|b| data_url(&b))
                        } else if let Some(m) = r.strip_prefix("tg:").and_then(|x| x.parse::<i64>().ok()) {
                            tg::item(app, &st, m).and_then(|it| tg::thumb_of(app, &st, &it))
                        } else {
                            None
                        };
                        if let Some(u) = url {
                            out.lock().unwrap().insert(r.clone(), json!(u));
                        }
                    });
                }
            });
            Ok(Value::Object(out.into_inner().unwrap()))
        }
        "view" => {
            // foto ukuran penuh untuk penampil (maks 2000 px)
            let r = a["ref"].as_str().unwrap_or("");
            let img = load_img(app, &st, r, 2000).ok_or("Foto tidak tersedia (lebih dari 20 MB atau terhapus)")?;
            Ok(json!(data_url(&img.data)))
        }
        "import" => {
            // path hanya datang dari jendela pilih file Windows (lewat host)
            let paths: Vec<String> = a["paths"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).take(200).collect()).unwrap_or_default();
            let dir = root(app);
            let mut ok = vec![];
            let mut fail = vec![];
            for p in paths {
                let path = Path::new(&p);
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let r = (|| -> Result<Value, String> {
                    let meta = std::fs::metadata(path).map_err(|_| "File tidak ditemukan".to_string())?;
                    if meta.len() > 60 * 1024 * 1024 {
                        return Err("Lebih dari 60 MB".into());
                    }
                    let b = std::fs::read(path).map_err(|e| e.to_string())?;
                    let (r, thumb) = import_bytes(&dir, &b)?;
                    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64);
                    Ok(json!({ "ref": r, "thumb": thumb, "name": name, "exif": exif_time(&b), "mtime": mtime }))
                })();
                match r {
                    Ok(v) => ok.push(v),
                    Err(e) => fail.push(json!({ "name": name, "error": e })),
                }
            }
            Ok(json!({ "photos": ok, "failed": fail }))
        }
        "pdf" => {
            let bytes = build_pdf(app, &st, &a)?;
            let proj = crate::docs::sanitize(&s(&a["project"]["name"]));
            let proj = if proj.is_empty() { "Proyek".to_string() } else { proj.chars().take(60).collect() };
            let dir = std::env::var_os("SB_LAP_OUT").map(PathBuf::from).unwrap_or_else(|| app.path().document_dir().unwrap_or_else(|_| std::env::temp_dir()).join("Slide Bar").join("Catatan Lapangan")).join(&proj);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let file = crate::docs::sanitize(a["file"].as_str().unwrap_or("Laporan Progres"));
            let file: String = file.chars().take(90).collect();
            let out = crate::docs::unique_path(&dir, &file, "pdf");
            std::fs::write(&out, bytes).map_err(|e| format!("Gagal menyimpan PDF: {e}"))?;
            Ok(json!(out.to_string_lossy()))
        }
        _ => Err("Perintah Catatan Lapangan tidak dikenal".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_exif() {
        assert_eq!(tanggal("2026-12-17"), "Kamis, 17 Desember 2026");
        assert_eq!(tanggal("2026-08-04"), "Selasa, 4 Agustus 2026");
        assert_eq!(day_no("2026-08-04", "2026-12-17"), Some(136));
        let mut b = b"\xff\xd8 xxx Exif\0\0 ....2026:12:17 08:12:55\0".to_vec();
        b.extend_from_slice(&[0; 10]);
        assert_eq!(exif_time(&b).as_deref(), Some("2026-12-17 08:12"));
        assert_eq!(exif_time(b"0000:00:00 00:00:00"), None);
    }

    #[test]
    fn pdf_with_photos() {
        let dir = std::env::temp_dir().join(format!("sb-lap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("SB_LAP_DIR", &dir);
        std::env::set_var("SB_LAP_OUT", dir.join("out"));
        let app = tauri::test::mock_app();
        let h = app.handle().clone();
        let st = Arc::new(Tg::default());
        // impor 5 foto (salah satunya potret) + 1 file rusak
        let mut paths = vec![];
        for i in 0..5u32 {
            let (w, hh) = if i == 2 { (300, 500) } else { (640, 480) };
            let p = dir.join(format!("f{i}.jpg"));
            std::fs::create_dir_all(&dir).unwrap();
            image::RgbImage::from_fn(w, hh, |x, y| image::Rgb([(x % 255) as u8, (y % 255) as u8, (i * 40) as u8])).save(&p).unwrap();
            paths.push(p.to_string_lossy().to_string());
        }
        std::fs::write(dir.join("rusak.jpg"), b"bukan gambar").unwrap();
        paths.push(dir.join("rusak.jpg").to_string_lossy().to_string());
        let r = run(&h, st.clone(), "import", json!({ "paths": paths })).unwrap();
        assert_eq!(r["photos"].as_array().unwrap().len(), 5);
        assert_eq!(r["failed"].as_array().unwrap().len(), 1);
        let refs: Vec<String> = r["photos"].as_array().unwrap().iter().map(|p| p["ref"].as_str().unwrap().to_string()).collect();
        let th = run(&h, st.clone(), "thumbs", json!({ "refs": refs })).unwrap();
        assert_eq!(th.as_object().unwrap().len(), 5);
        assert!(run(&h, st.clone(), "thumbs", json!({ "refs": ["cl:../../etc", "tg:x"] })).unwrap().as_object().unwrap().is_empty());

        let photos: Vec<Value> = refs.iter().enumerate().map(|(i, r)| json!({ "ref": r, "cap": format!("Pengecoran kolom lantai 2 as B-{i} dengan keterangan yang cukup panjang supaya terbungkus"), "time": "08.12", "pc": if i < 2 { json!(45) } else { Value::Null } })).collect();
        let project = json!({ "name": "Ruko Sukun 2 Lantai", "loc": "Jl. Sukun Raya 12, Malang", "owner": "Bpk. Hendra", "company": "CV Karya Mandiri", "addr": "Jl. Ijen 45 Malang", "mulai": "2026-08-04", "durasi": 150, "signer": "Ahmad S. S.", "logo": refs[0] });
        let report = json!({ "date": "2026-12-17", "prog": 45, "prevProg": 44, "wx": ["Cerah", "Berawan", "Hujan"], "crew": [["Mandor", 1], ["Tukang batu", 4], ["Kosong", 0]], "tasks": [["Pengecoran kolom lantai 2", "No. 1"], ["Bekisting balok as C", ""]], "mats": [["Besi beton D13", "120 btg"]], "tools": [["Molen", "1"], ["Vibrator", "1"]], "note": "Hujan pukul 15.00–16.30 — pengecoran ditunda.", "photos": photos });
        // dengan sampul: halaman isi + (sampul 45% + 1 hal foto) + (sampul lainnya + 1 hal foto)
        for (on, per, split, want_pages) in [(json!(null), 4, true, 5), (json!(["prog", "foto", "sig"]), 4, true, 5), (json!(["prog", "foto"]), 6, false, 1), (json!(["prog", "foto"]), 4, false, 2), (json!(["wx", "note", "sig"]), 4, true, 1)] {
            let fmt = if on.is_null() { json!({ "per": per, "split": split }) } else { json!({ "on": on, "per": per, "split": split }) };
            let b = build_pdf(&h, &st, &json!({ "project": project, "fmt": fmt, "reports": [report] })).unwrap();
            let doc = Document::load_mem(&b).unwrap();
            assert_eq!(doc.get_pages().len(), want_pages, "format {on} per {per} split {split}");
        }
        // rekap 2 laporan → disimpan ke file
        let out = run(&h, st.clone(), "pdf", json!({ "project": project, "file": "Rekap Minggu 51", "reports": [report, report] })).unwrap();
        let path = out.as_str().unwrap();
        assert!(path.ends_with("Rekap Minggu 51.pdf"));
        let doc = Document::load(path).unwrap();
        assert_eq!(doc.get_pages().len(), 10);
        std::fs::copy(path, std::env::temp_dir().join("contoh-laporan-progres.pdf")).unwrap();
        assert!(run(&h, st.clone(), "pdf", json!({ "project": project, "reports": [] })).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
