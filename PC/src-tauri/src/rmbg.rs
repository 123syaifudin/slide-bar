//! AI penghapus latar yang berjalan di laptop, tanpa internet dan tanpa pustaka tambahan.
//!
//! Mesinnya sengaja ditulis sendiri: jaringan U²-Net kecil hanya butuh 7 operasi, jadi tidak perlu
//! membawa ONNX Runtime (±15 MB). Bobotnya (±2,3 MB) diunduh SEKALI saat fitur ini pertama
//! dipakai, dicek sidik jarinya, lalu dimuat hanya selama gambar diproses. Saat tidak dipakai,
//! fitur ini memakan 0 byte RAM.
//!
//! Model: U²-Net (Qin dkk., 2020), lisensi Apache-2.0. Cara membuat berkasnya: PC/skrip/buat_model_latar.py

use std::{fs, path::PathBuf, sync::Mutex};

use image::{imageops::FilterType, DynamicImage, GrayImage, RgbaImage};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

const URL: &str = "https://raw.githubusercontent.com/123syaifudin/slide-bar/HEAD/Model/latar-u2netp.bin";
const SHA: &str = "b2a37d5aa058c27680330b3e0f61ef693b8751047fd46f63ad4878181b8db69c";
const SIDE: usize = 320;

type R<T> = Result<T, String>;

struct Op {
    kind: u8,
    out: usize,
    a: usize,
    b: usize,
    c: usize,
    h: usize,
    w: usize,
    k: usize,
    d: usize,
}

struct Net {
    ops: Vec<Op>,
    n: usize,
    w: Vec<f32>,
}

/// Tensor: saluran × tinggi × lebar.
struct T {
    c: usize,
    h: usize,
    w: usize,
    v: Vec<f32>,
}

/// Angka 16-bit → 32-bit.
fn half(b: u16) -> f32 {
    let (s, e, m) = ((b as u32 >> 15) << 31, (b >> 10) & 31, (b & 1023) as u32);
    match e {
        0 => f32::from_bits(s | 0x3f80_0000) * (m as f32) * 2f32.powi(-24),
        31 => f32::from_bits(s | 0x7f80_0000 | (m << 13)),
        _ => f32::from_bits(s | ((e as u32 + 112) << 23) | (m << 13)),
    }
}

fn parse(b: &[u8]) -> R<Net> {
    let bad = || "Berkas model rusak".to_string();
    if b.len() < 14 || &b[..6] != b"DCNN1\0" {
        return Err(bad());
    }
    let u = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as usize;
    let (nop, n) = (u(6), u(8));
    let nw = u32::from_le_bytes([b[10], b[11], b[12], b[13]]) as usize;
    const S: usize = 15;
    let start = 14 + nop * S;
    if b.len() != start + nw * 2 {
        return Err(bad());
    }
    let ops: Vec<Op> = (0..nop)
        .map(|i| {
            let p = 14 + i * S;
            Op { kind: b[p], out: u(p + 1), a: u(p + 3), b: u(p + 5), c: u(p + 7), h: u(p + 9), w: u(p + 11), k: b[p + 13] as usize, d: b[p + 14] as usize }
        })
        .collect();
    if ops.iter().any(|o| o.out >= n || o.a >= n || o.b >= n) {
        return Err(bad());
    }
    Ok(Net { ops, n, w: b[start..].chunks_exact(2).map(|x| half(u16::from_le_bytes([x[0], x[1]]))).collect() })
}

/// out += Σ k[i]·in[i] untuk satu baris; `rows` = 9 potongan baris (kernel 3×3).
#[inline(always)]
fn row9(out: &mut [f32], r: &[&[f32]; 9], k: &[f32]) {
    let n = out.len();
    let r: [&[f32]; 9] = std::array::from_fn(|i| &r[i][..n]);
    let k: [f32; 9] = std::array::from_fn(|i| k[i]);
    for x in 0..n {
        out[x] += r[0][x] * k[0] + r[1][x] * k[1] + r[2][x] * k[2] + r[3][x] * k[3] + r[4][x] * k[4] + r[5][x] * k[5] + r[6][x] * k[6] + r[7][x] * k[7] + r[8][x] * k[8];
    }
}

#[inline(always)]
fn conv_plane(out: &mut [f32], inp: &T, pad: &[f32], pw: usize, k: &[f32], bias: f32, ks: usize, d: usize) {
    out.fill(bias);
    let (h, w) = (inp.h, inp.w);
    if ks == 1 {
        for (ic, kk) in k.iter().enumerate() {
            for (o, i) in out.iter_mut().zip(&inp.v[ic * h * w..(ic + 1) * h * w]) {
                *o += i * kk;
            }
        }
        return;
    }
    let ph = h + 2 * d;
    for ic in 0..inp.c {
        let p = &pad[ic * ph * pw..(ic + 1) * ph * pw];
        let kk = &k[ic * 9..ic * 9 + 9];
        for y in 0..h {
            let rows: [&[f32]; 9] = std::array::from_fn(|i| &p[(y + (i / 3) * d) * pw + (i % 3) * d..][..w]);
            row9(&mut out[y * w..(y + 1) * w], &rows, kk);
        }
    }
}

/// Seperti `row9`, 8 piksel sekaligus.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn row9_avx2(out: &mut [f32], r: &[&[f32]; 9], k: &[f32]) {
    use std::arch::x86_64::*;
    let n = out.len();
    debug_assert!(k.len() == 9 && r.iter().all(|r| r.len() == n));
    let ks: [__m256; 9] = std::array::from_fn(|i| _mm256_set1_ps(k[i]));
    let mut x = 0;
    while x + 8 <= n {
        let mut a = _mm256_loadu_ps(out.as_ptr().add(x));
        let mut i = 0;
        while i < 9 {
            a = _mm256_fmadd_ps(_mm256_loadu_ps(r[i].as_ptr().add(x)), ks[i], a);
            i += 1;
        }
        _mm256_storeu_ps(out.as_mut_ptr().add(x), a);
        x += 8;
    }
    while x < n {
        for i in 0..9 {
            out[x] += r[i][x] * k[i];
        }
        x += 1;
    }
}

/// Versi AVX2+FMA dari fungsi yang sama (laptop sejak ±2013); selain itu dipakai versi biasa.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn conv_plane_avx2(out: &mut [f32], inp: &T, pad: &[f32], pw: usize, k: &[f32], bias: f32, ks: usize, d: usize) {
    if ks == 1 {
        return conv_plane(out, inp, pad, pw, k, bias, ks, d);
    }
    out.fill(bias);
    let (h, w) = (inp.h, inp.w);
    let ph = h + 2 * d;
    for ic in 0..inp.c {
        let p = &pad[ic * ph * pw..(ic + 1) * ph * pw];
        for y in 0..h {
            let rows: [&[f32]; 9] = std::array::from_fn(|i| &p[(y + (i / 3) * d) * pw + (i % 3) * d..][..w]);
            row9_avx2(&mut out[y * w..(y + 1) * w], &rows, &k[ic * 9..ic * 9 + 9]);
        }
    }
}

fn conv(inp: &T, oc: usize, ks: usize, d: usize, w: &[f32], bias: &[f32]) -> T {
    let (h, wd) = (inp.h, inp.w);
    // salinan bertepi nol supaya baris dalam tidak perlu pemeriksaan batas
    let pw = wd + 2 * d;
    let mut pad = Vec::new();
    if ks == 3 {
        let ph = h + 2 * d;
        pad = vec![0f32; inp.c * ph * pw];
        for c in 0..inp.c {
            for y in 0..h {
                let to = (c * ph + y + d) * pw + d;
                pad[to..to + wd].copy_from_slice(&inp.v[(c * h + y) * wd..][..wd]);
            }
        }
    }
    let mut v = vec![0f32; oc * h * wd];
    let kn = inp.c * ks * ks;
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 8);
    let per = oc.div_ceil(threads);
    #[cfg(target_arch = "x86_64")]
    let fast = is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma");
    std::thread::scope(|s| {
        for (ti, chunk) in v.chunks_mut(per * h * wd).enumerate() {
            let pad = &pad;
            s.spawn(move || {
                for (j, out) in chunk.chunks_mut(h * wd).enumerate() {
                    let o = ti * per + j;
                    let k = &w[o * kn..(o + 1) * kn];
                    #[cfg(target_arch = "x86_64")]
                    if fast {
                        // aman: dukungan AVX2 dan FMA sudah dipastikan di atas
                        unsafe { conv_plane_avx2(out, inp, pad, pw, k, bias[o], ks, d) };
                        continue;
                    }
                    conv_plane(out, inp, pad, pw, k, bias[o], ks, d);
                }
            });
        }
    });
    T { c: oc, h, w: wd, v }
}

fn pool(i: &T, h: usize, w: usize) -> T {
    let mut v = Vec::with_capacity(i.c * h * w);
    for c in 0..i.c {
        let p = &i.v[c * i.h * i.w..];
        for y in 0..h {
            for x in 0..w {
                let (y0, x0) = (y * 2, x * 2);
                let (y1, x1) = ((y0 + 1).min(i.h - 1), (x0 + 1).min(i.w - 1));
                v.push(p[y0 * i.w + x0].max(p[y0 * i.w + x1]).max(p[y1 * i.w + x0]).max(p[y1 * i.w + x1]));
            }
        }
    }
    T { c: i.c, h, w, v }
}

fn resize(i: &T, h: usize, w: usize) -> T {
    let axis = |n: usize, src: usize| -> Vec<(usize, usize, f32)> {
        let s = src as f32 / n as f32;
        (0..n)
            .map(|x| {
                let f = if n > 1 { ((x as f32 + 0.5) * s - 0.5).clamp(0.0, (src - 1) as f32) } else { 0.0 };
                let a = f as usize;
                (a, (a + 1).min(src - 1), f - a as f32)
            })
            .collect()
    };
    let (ys, xs) = (axis(h, i.h), axis(w, i.w));
    let mut v = Vec::with_capacity(i.c * h * w);
    for c in 0..i.c {
        let p = &i.v[c * i.h * i.w..];
        for &(y0, y1, fy) in &ys {
            let (r0, r1) = (&p[y0 * i.w..][..i.w], &p[y1 * i.w..][..i.w]);
            for &(x0, x1, fx) in &xs {
                let a = r0[x0] + (r0[x1] - r0[x0]) * fx;
                let b = r1[x0] + (r1[x1] - r1[x0]) * fx;
                v.push(a + (b - a) * fy);
            }
        }
    }
    T { c: i.c, h, w, v }
}

fn run(net: &Net, input: T) -> R<T> {
    let bad = || "Berkas model rusak".to_string();
    // tensor dilepas segera setelah pemakaian terakhirnya
    let mut last = vec![0usize; net.n];
    for (i, o) in net.ops.iter().enumerate() {
        last[o.a] = i;
        if matches!(o.kind, 5 | 6) {
            last[o.b] = i;
        }
    }
    let mut t: Vec<Option<T>> = (0..net.n).map(|_| None).collect();
    t[0] = Some(input);
    let mut at = 0;
    let mut out = 0;
    for (i, o) in net.ops.iter().enumerate() {
        let a = t[o.a].as_ref().ok_or_else(bad)?;
        let r = match o.kind {
            1 => {
                let n = o.c * a.c * o.k * o.k;
                let w = net.w.get(at..at + n).ok_or_else(bad)?;
                let b = net.w.get(at + n..at + n + o.c).ok_or_else(bad)?;
                at += n + o.c;
                conv(a, o.c, o.k, o.d, w, b)
            }
            2 | 7 => {
                // hasil sebelumnya tidak dipakai lagi: ubah di tempat, tanpa menambah memori
                let mut x = if last[o.a] == i { t[o.a].take().ok_or_else(bad)? } else { T { c: a.c, h: a.h, w: a.w, v: a.v.clone() } };
                if o.kind == 2 {
                    x.v.iter_mut().for_each(|v| *v = v.max(0.0));
                } else {
                    x.v.iter_mut().for_each(|v| *v = 1.0 / (1.0 + (-*v).exp()));
                }
                x
            }
            3 => pool(a, o.h, o.w),
            4 => resize(a, o.h, o.w),
            5 => {
                let b = t[o.b].as_ref().ok_or_else(bad)?;
                let mut v = Vec::with_capacity(a.v.len() + b.v.len());
                v.extend_from_slice(&a.v);
                v.extend_from_slice(&b.v);
                T { c: a.c + b.c, h: a.h, w: a.w, v }
            }
            6 => {
                let b = t[o.b].as_ref().ok_or_else(bad)?;
                T { c: a.c, h: a.h, w: a.w, v: a.v.iter().zip(&b.v).map(|(x, y)| x + y).collect() }
            }
            _ => return Err(bad()),
        };
        if (r.c, r.h, r.w) != (o.c, o.h, o.w) {
            return Err(bad());
        }
        for x in [o.a, o.b] {
            if last[x] == i {
                t[x] = None;
            }
        }
        t[o.out] = Some(r);
        out = o.out;
    }
    t[out].take().ok_or_else(bad)
}

/// Topeng (0–255) seukuran gambar asli.
fn mask(net: &Net, img: &DynamicImage) -> R<GrayImage> {
    let s = img.resize_exact(SIDE as u32, SIDE as u32, FilterType::Triangle).to_rgb8();
    let max = s.as_raw().iter().copied().max().unwrap_or(1).max(1) as f32;
    let (mean, std) = ([0.485f32, 0.456, 0.406], [0.229f32, 0.224, 0.225]);
    let mut v = vec![0f32; 3 * SIDE * SIDE];
    for (i, p) in s.pixels().enumerate() {
        for c in 0..3 {
            v[c * SIDE * SIDE + i] = (p[c] as f32 / max - mean[c]) / std[c];
        }
    }
    let o = run(net, T { c: 3, h: SIDE, w: SIDE, v })?;
    let (lo, hi) = o.v.iter().fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
    let k = 255.0 / (hi - lo).max(1e-6);
    let small = GrayImage::from_raw(SIDE as u32, SIDE as u32, o.v.iter().map(|x| ((x - lo) * k) as u8).collect()).ok_or("Gagal memproses gambar")?;
    Ok(image::imageops::resize(&small, img.width(), img.height(), FilterType::CatmullRom))
}

/// Terapkan topeng dan bersihkan sisa warna latar di tepi objek.
fn apply(img: &DynamicImage, m: &GrayImage) -> RgbaImage {
    let mut out = img.to_rgba8();
    for (p, a) in out.pixels_mut().zip(m.pixels()) {
        // kontras halus: yang hampir hilang jadi hilang, yang hampir utuh jadi utuh
        let a = ((a[0] as f32 - 13.0) * 255.0 / 229.0).clamp(0.0, 255.0);
        p[3] = (a * p[3] as f32 / 255.0) as u8;
    }
    out
}

fn path(app: &AppHandle) -> R<PathBuf> {
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("model").join("latar.bin"))
}

/// Sudah terpasang?
#[tauri::command]
pub fn rmbg_status(app: AppHandle) -> Value {
    json!({ "ready": path(&app).is_ok_and(|p| p.exists()), "size": 2_300_000 })
}

/// Unduh model sekali (±2,3 MB) dan periksa sidik jarinya.
#[tauri::command(async)]
pub fn rmbg_install(app: AppHandle) -> R<()> {
    let p = path(&app)?;
    if p.exists() {
        return Ok(());
    }
    let r = crate::update::agent().get(URL).call().map_err(|_| "Model AI belum bisa diunduh. Periksa internet lalu coba lagi.".to_string())?;
    let mut b = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(r.into_reader(), 16 << 20), &mut b).map_err(|_| "Unduhan terputus".to_string())?;
    if crate::ext::sha256_hex(&b) != SHA {
        return Err("Model AI tidak cocok sidik jarinya — dibatalkan demi keamanan".into());
    }
    if let Some(d) = p.parent() {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = p.with_extension("tmp");
    fs::write(&tmp, b).and_then(|_| fs::rename(&tmp, &p)).map_err(|e| e.to_string())
}

/// Hapus latar dari gambar (data URL) → PNG transparan (data URL). Satu gambar pada satu waktu.
#[tauri::command(async)]
pub fn rmbg_run(app: AppHandle, data_url: String) -> R<String> {
    use base64::Engine;
    static ONE: Mutex<()> = Mutex::new(());
    let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let p = path(&app)?;
    let raw = fs::read(&p).map_err(|_| "MODEL: Model AI belum terpasang".to_string())?;
    if crate::ext::sha256_hex(&raw) != SHA {
        let _ = fs::remove_file(&p);
        return Err("MODEL: Model AI belum terpasang".into());
    }
    let net = parse(&raw)?;
    drop(raw);
    let mut img = crate::lapangan::decode(&crate::docs::decode_data_url(&data_url)?)?;
    drop(data_url);
    if img.width().max(img.height()) > 4096 {
        img = img.resize(4096, 4096, FilterType::Triangle);
    }
    let m = mask(&net, &img)?;
    drop(net);
    let out = apply(&img, &m);
    let png = crate::encode_png_fast(out.as_raw(), out.width(), out.height()).ok_or("Gagal memproses gambar")?;
    Ok(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net() -> Net {
        let b = fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Model/latar-u2netp.bin")).unwrap();
        assert_eq!(crate::ext::sha256_hex(&b), SHA, "sidik jari di rmbg.rs harus sama dengan Model/latar-u2netp.bin");
        parse(&b).unwrap()
    }

    #[test]
    fn angka_setengah() {
        assert_eq!((half(0x3c00), half(0xc000), half(0), half(0x3555)), (1.0, -2.0, 0.0, 0.333_251_95));
        assert!(half(0x0001) > 5.9e-8 && half(0x0001) < 6.0e-8);
        assert!(parse(b"rusak").is_err());
    }

    #[test]
    fn objek_dipisah_dari_latar() {
        // lingkaran oranye di tengah latar kebiruan
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_fn(480, 360, |x, y| {
            let d = ((x as f32 - 240.0).powi(2) + (y as f32 - 180.0).powi(2)).sqrt();
            if d < 100.0 { image::Rgb([235, 120 + (d as u8) / 3, 40]) } else { image::Rgb([150, 170 + (y / 12) as u8, 200]) }
        }));
        let t = std::time::Instant::now();
        let m = mask(&net(), &img).unwrap();
        println!("{:?}", t.elapsed());
        assert!(m.get_pixel(240, 180)[0] > 200, "tengah objek: {}", m.get_pixel(240, 180)[0]);
        assert!(m.get_pixel(10, 10)[0] < 40 && m.get_pixel(470, 350)[0] < 40);
        let o = apply(&img, &m);
        assert!(o.get_pixel(240, 180)[3] > 200 && o.get_pixel(10, 10)[3] < 40);
    }

    /// Bandingkan dengan ONNX Runtime: SB_NN_DIR berisi in.f32 dan out.f32.
    #[test]
    fn sama_dengan_onnxruntime() {
        let Ok(d) = std::env::var("SB_NN_DIR") else { return };
        let rd = |n: &str| fs::read(format!("{d}/{n}")).unwrap().chunks_exact(4).map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]])).collect::<Vec<_>>();
        let o = run(&net(), T { c: 3, h: SIDE, w: SIDE, v: rd("in.f32") }).unwrap();
        let e = rd("out.f32").iter().zip(&o.v).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        println!("selisih terbesar {e}");
        assert!(e < 0.002);
    }
}
