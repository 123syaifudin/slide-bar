//! LiteCap: gunting layar, layar penuh, salin teks dari layar (OCR), dan rekam layar.
//!
//! Hemat memori: gambar asli tetap di Rust; tampilan pemilih hanya menerima pratinjau JPEG.
//! Rekaman ditulis ke disk sepotong demi sepotong, jadi video panjang tidak menumpuk di RAM.

use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::Mutex,
};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager, State};

use crate::docs::unique_path;

struct Shot {
    rgba: Vec<u8>,
    w: u32,
    h: u32,
    mode: String,
}

#[derive(Default)]
pub struct Cap {
    shot: Mutex<Option<Shot>>,
    rec: Mutex<Option<(fs::File, PathBuf)>>,
}

fn folder(app: &AppHandle, video: bool) -> PathBuf {
    let p = if video { app.path().video_dir() } else { app.path().picture_dir() };
    let d = p.unwrap_or_else(|_| std::env::temp_dir()).join("DeckCraft");
    let _ = fs::create_dir_all(&d);
    d
}

/// "2026-12-22 20.15.03" dari waktu setempat yang dikirim tampilan (Rust tidak tahu zona waktu).
fn clean_stamp(s: &str) -> String {
    let t: String = s.chars().filter(|c| c.is_ascii_digit() || matches!(c, '-' | '.' | ' ')).take(24).collect();
    if t.trim().is_empty() {
        "Tangkapan".into()
    } else {
        t.trim().into()
    }
}

/// Potong kotak dari gambar RGBA; kotak dijepit ke tepi gambar. `None` bila kosong.
pub fn crop(rgba: &[u8], w: u32, h: u32, x: f64, y: f64, cw: f64, ch: f64) -> Option<(Vec<u8>, u32, u32)> {
    let x0 = x.max(0.0).round() as u32;
    let y0 = y.max(0.0).round() as u32;
    let x1 = ((x + cw).round().max(0.0) as u32).min(w);
    let y1 = ((y + ch).round().max(0.0) as u32).min(h);
    if x1 <= x0 || y1 <= y0 || rgba.len() < (w as usize * h as usize * 4) {
        return None;
    }
    let (nw, nh) = (x1 - x0, y1 - y0);
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for r in y0..y1 {
        let a = (r as usize * w as usize + x0 as usize) * 4;
        out.extend_from_slice(&rgba[a..a + nw as usize * 4]);
    }
    Some((out, nw, nh))
}

/// Mulai menangkap. `mode`: "area" | "full" | "text".
#[tauri::command]
pub async fn cap_start(app: AppHandle, mode: String, stamp: Option<String>) -> Result<Value, String> {
    crate::hide_panel_now(&app);
    crate::hide_search_now(&app);
    crate::hide_settings_now(&app);
    std::thread::sleep(std::time::Duration::from_millis(220)); // tunggu jendela DeckCraft hilang dari layar
    #[cfg(windows)]
    {
        let (rgba, w, h, x, y) = tauri::async_runtime::spawn_blocking(crate::win::capture_cursor_monitor).await.ok().flatten().ok_or("Gagal menangkap layar")?;
        let shot = Shot { rgba, w: w as u32, h: h as u32, mode: mode.clone() };
        if mode == "full" {
            let r = finish(&app, &shot, 0.0, 0.0, w as f64, h as f64, true, true, stamp.as_deref().unwrap_or(""));
            return r;
        }
        *app.state::<Cap>().shot.lock().unwrap_or_else(|e| e.into_inner()) = Some(shot);
        let win = match app.get_webview_window("picker") {
            Some(p) => p,
            None => crate::picker_window(&app)?,
        };
        let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
        let _ = win.set_size(tauri::PhysicalSize::new(w as u32, h as u32));
        crate::mem::shown(&app, "picker");
        let _ = tauri::Emitter::emit_to(&app, "picker", "picker-start", ());
        let _ = win.show();
        let _ = win.set_focus();
        Ok(json!({ "ok": true }))
    }
    #[cfg(not(windows))]
    {
        let _ = (mode, stamp);
        Err("Hanya tersedia di Windows".into())
    }
}

/// Pratinjau untuk jendela pemilih; `null` bila yang diminta adalah pengambil warna.
#[tauri::command(async)]
pub fn cap_data(cap: State<Cap>) -> Option<Value> {
    use base64::Engine;
    let g = cap.shot.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.as_ref()?;
    let mut rgb = Vec::with_capacity(s.w as usize * s.h as usize * 3);
    for p in s.rgba.chunks_exact(4) {
        rgb.extend_from_slice(&p[..3]);
    }
    let mut j = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut j, 88).encode(&rgb, s.w, s.h, image::ExtendedColorType::Rgb8).ok()?;
    Some(json!({ "url": format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(j)), "w": s.w, "h": s.h, "mode": s.mode }))
}

#[allow(clippy::too_many_arguments)]
fn finish(app: &AppHandle, s: &Shot, x: f64, y: f64, w: f64, h: f64, copy: bool, save: bool, stamp: &str) -> Result<Value, String> {
    let (px, cw, ch) = crop(&s.rgba, s.w, s.h, x, y, w, h).ok_or("Area kosong")?;
    if s.mode == "text" {
        #[cfg(windows)]
        {
            let t = crate::win::ocr(&px, cw, ch)?;
            if t.trim().is_empty() {
                return Err("Tidak ada teks yang terbaca di area itu".into());
            }
            arboard::Clipboard::new().and_then(|mut c| c.set_text(t.clone())).map_err(|e| e.to_string())?;
            return Ok(json!({ "text": t }));
        }
        #[cfg(not(windows))]
        return Err("Hanya tersedia di Windows".into());
    }
    let mut path = Value::Null;
    if save {
        let out = unique_path(&folder(app, false), &clean_stamp(stamp), "png");
        let png = crate::encode_png_fast(&px, cw, ch).ok_or("Gagal memproses gambar")?;
        fs::write(&out, png).map_err(|e| format!("Gagal menyimpan: {e}"))?;
        path = json!(out.to_string_lossy());
    }
    if copy {
        arboard::Clipboard::new().and_then(|mut c| c.set_image(arboard::ImageData { width: cw as usize, height: ch as usize, bytes: px.into() })).map_err(|e| e.to_string())?;
    }
    Ok(json!({ "path": path, "w": cw, "h": ch, "copied": copy }))
}

/// Area sudah dipilih (piksel gambar asli).
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub fn cap_done(app: AppHandle, cap: State<Cap>, x: f64, y: f64, w: f64, h: f64, copy: bool, save: bool, stamp: String) -> Result<Value, String> {
    let s = cap.shot.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or("Tangkapan sudah kedaluwarsa")?;
    cap_close(&app);
    finish(&app, &s, x, y, w, h, copy, save, &stamp)
}

fn cap_close(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("picker") {
        let _ = w.hide();
        crate::mem::hidden(app, "picker", Some(std::time::Duration::from_secs(2)));
    }
}

#[tauri::command]
pub fn cap_cancel(app: AppHandle, cap: State<Cap>) {
    cap.shot.lock().unwrap_or_else(|e| e.into_inner()).take();
    cap_close(&app);
}

// ------------------------------------------------------------------ rekam layar

/// Bilah rekam kecil yang selalu di atas dan bisa digeser.
#[tauri::command]
pub async fn rec_open(app: AppHandle) -> Result<(), String> {
    crate::hide_panel_now(&app);
    if let Some(w) = app.get_webview_window("rec") {
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    tauri::WebviewWindowBuilder::new(&app, "rec", tauri::WebviewUrl::App("rec.html".into()))
        .title("LiteCap")
        .inner_size(430.0, 92.0)
        .decorations(false)
        .transparent(true)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .shadow(false)
        .center()
        .additional_browser_args(crate::mem::BROWSER_ARGS)
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn rec_close(app: AppHandle) {
    if let Some(w) = app.get_webview_window("rec") {
        let _ = w.destroy();
    }
}

#[tauri::command(async)]
pub fn rec_begin(app: AppHandle, cap: State<Cap>, stamp: String, ext: String) -> Result<String, String> {
    let ext = if ext == "mp4" { "mp4" } else { "webm" };
    let p = unique_path(&folder(&app, true), &clean_stamp(&stamp), ext);
    let f = fs::File::create(&p).map_err(|e| format!("Gagal menyimpan: {e}"))?;
    let s = p.to_string_lossy().into_owned();
    *cap.rec.lock().unwrap_or_else(|e| e.into_inner()) = Some((f, p));
    Ok(s)
}

/// Satu potong video (byte mentah, tanpa base64).
#[tauri::command(async)]
pub fn rec_chunk(cap: State<Cap>, request: tauri::ipc::Request) -> Result<(), String> {
    let tauri::ipc::InvokeBody::Raw(b) = request.body() else { return Err("Data rekaman tidak valid".into()) };
    let mut g = cap.rec.lock().unwrap_or_else(|e| e.into_inner());
    let (f, _) = g.as_mut().ok_or("Tidak sedang merekam")?;
    f.write_all(b).map_err(|e| format!("Gagal menyimpan: {e}"))
}

#[tauri::command(async)]
pub fn rec_end(cap: State<Cap>, discard: bool) -> Result<Value, String> {
    let (mut f, p) = cap.rec.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or("Tidak sedang merekam")?;
    let _ = f.flush();
    let n = f.metadata().map(|m| m.len()).unwrap_or(0);
    drop(f);
    if discard || n == 0 {
        let _ = fs::remove_file(&p);
        return Ok(Value::Null);
    }
    Ok(json!({ "path": p.to_string_lossy(), "size": n }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn potong_area() {
        let (w, h) = (10u32, 6u32);
        let img: Vec<u8> = (0..w * h).flat_map(|i| [(i % w) as u8, (i / w) as u8, 0, 255]).collect();
        let (p, a, b) = crop(&img, w, h, 2.0, 1.0, 3.0, 2.0).unwrap();
        assert_eq!((a, b, p.len()), (3, 2, 24));
        assert_eq!((&p[0..2], &p[20..22]), (&[2u8, 1][..], &[4u8, 2][..]));
        assert_eq!(crop(&img, w, h, -5.0, -5.0, 100.0, 100.0).unwrap().1, 10);
        assert!(crop(&img, w, h, 20.0, 0.0, 5.0, 5.0).is_none());
        assert_eq!(clean_stamp("2026-12-22 20.15.03<>"), "2026-12-22 20.15.03");
    }
}
