//! Laporan PDF umum untuk alat yang berjalan di HP (SBX.pdf).
//! Tata letak sama persis dengan Slide Bar PC (PC/src-tauri/src/ext.rs → report_pdf),
//! hanya bagian merakit file yang ditulis ulang tanpa lopdf supaya aplikasi HP tetap ringan.

use serde_json::Value;

/* ---------------- Laporan PDF umum (A4) ---------------- */

fn norm(s: &str) -> String {
    s.replace(['—', '–'], "-").replace('…', "...").replace('≈', "~").replace(['‘', '’'], "'").replace(['“', '”'], "\"").replace('·', "\u{b7}").replace('≥', ">=").replace('≤', "<=").replace('Ø', "\u{d8}").replace('•', "\u{95}").replace('²', "2").replace('³', "3")
}

fn wrap(s: &str, size: f32, width: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in s.split('\n') {
        let mut cur = String::new();
        for w in para.split_whitespace() {
            let next = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
            if text_width(&next, size) > width && !cur.is_empty() {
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

struct Pages {
    list: Vec<String>,
    c: String,
    y: f32,
}

const PW: f32 = 595.28;
const PH: f32 = 841.89;
const M: f32 = 42.0;

impl Pages {
    fn txt(&mut self, font: &str, size: f32, x: f32, y: f32, s: &str) {
        self.c.push_str(&format!("BT /{font} {size} Tf {x:.1} {y:.1} Td ({}) Tj ET\n", pdf_text(&norm(s))));
    }
    fn color(&mut self, r: f32, g: f32, b: f32) {
        self.c.push_str(&format!("{r} {g} {b} rg\n"));
    }
    fn new_page(&mut self) {
        if !self.c.is_empty() {
            self.list.push(std::mem::take(&mut self.c));
        }
        self.y = PH - M;
    }
    fn need(&mut self, h: f32) -> bool {
        if self.y - h < M + 24.0 {
            self.new_page();
            true
        } else {
            false
        }
    }
}

/// Susun PDF dari struktur sederhana:
/// `{title, subtitle, meta:[[k,v]], sections:[{title, note, head:[..], rows:[[..]], align:["l","r"], widths:[..]}], notes:[..], footer}`
pub fn report_pdf(doc: &Value) -> Result<Vec<u8>, String> {
    let s = |v: &Value| v.as_str().map(String::from).unwrap_or_else(|| if v.is_null() { String::new() } else { v.to_string() });
    let mut p = Pages { list: vec![], c: String::new(), y: PH - M };
    let cw = PW - 2.0 * M;

    // Kop
    let title = s(&doc["title"]);
    p.color(0.11, 0.11, 0.12);
    p.txt("FB", 18.0, M, p.y - 14.0, &title);
    p.y -= 32.0;
    if let Some(sub) = doc["subtitle"].as_str().filter(|x| !x.is_empty()) {
        p.color(0.25, 0.25, 0.28);
        p.txt("F", 11.5, M, p.y, sub);
        p.y -= 18.0;
    }
    let meta: Vec<(String, String)> = doc["meta"].as_array().into_iter().flatten().filter_map(|r| Some((s(r.get(0)?), s(r.get(1)?)))).collect();
    for chunk in meta.chunks(2) {
        for (i, (k, v)) in chunk.iter().enumerate() {
            let x = M + i as f32 * cw / 2.0;
            p.color(0.45, 0.45, 0.5);
            p.txt("F", 8.5, x, p.y, k);
            p.color(0.11, 0.11, 0.12);
            p.txt("FB", 9.5, x + 80.0, p.y, v);
        }
        p.y -= 14.0;
    }
    p.y -= 4.0;
    p.c.push_str(&format!("0.85 0.85 0.88 RG 1 w {M} {:.1} m {:.1} {:.1} l S\n", p.y, PW - M, p.y));
    p.y -= 18.0;

    for sec in doc["sections"].as_array().into_iter().flatten() {
        let head: Vec<String> = sec["head"].as_array().into_iter().flatten().map(s).collect();
        let ncol = head.len().max(1);
        let rows: Vec<Vec<String>> = sec["rows"].as_array().into_iter().flatten().map(|r| r.as_array().into_iter().flatten().map(s).chain(std::iter::repeat(String::new())).take(ncol).collect()).collect();
        let mut widths: Vec<f32> = sec["widths"].as_array().into_iter().flatten().filter_map(|w| w.as_f64().map(|x| x as f32)).collect();
        if widths.len() != ncol {
            widths = vec![1.0; ncol];
        }
        let tw: f32 = widths.iter().sum();
        let widths: Vec<f32> = widths.iter().map(|w| w / tw * cw).collect();
        let align: Vec<String> = (0..ncol).map(|i| sec["align"][i].as_str().unwrap_or("l").to_string()).collect();
        let fs = 9.0;
        let lh = 11.5;

        let note_lines = sec["note"].as_str().map(|n| wrap(n, 8.5, cw)).unwrap_or_default();
        p.need(30.0 + note_lines.len() as f32 * 11.0 + 40.0);
        let st = s(&sec["title"]);
        if !st.is_empty() {
            p.color(0.04, 0.42, 0.85);
            p.txt("FB", 11.5, M, p.y, &st);
            p.y -= 15.0;
        }
        for l in &note_lines {
            p.color(0.4, 0.4, 0.45);
            p.txt("F", 8.5, M, p.y, l);
            p.y -= 11.0;
        }
        p.y -= 3.0;

        let draw_head = |p: &mut Pages| {
            let h = 18.0;
            p.c.push_str(&format!("0.93 0.94 0.96 rg {M} {:.1} {cw:.1} {h} re f\n", p.y - h + 4.0));
            let mut x = M;
            for (i, hd) in head.iter().enumerate() {
                p.color(0.3, 0.3, 0.35);
                let tx = if align[i] == "r" { x + widths[i] - 6.0 - text_width(&norm(hd), 8.5) } else { x + 6.0 };
                p.txt("FB", 8.5, tx, p.y - 8.5, hd);
                x += widths[i];
            }
            p.y -= h + 2.0;
        };
        if !head.is_empty() {
            draw_head(&mut p);
        }
        for (ri, row) in rows.iter().enumerate() {
            let cells: Vec<Vec<String>> = row.iter().enumerate().map(|(i, t)| wrap(&norm(t), fs, widths[i] - 12.0)).collect();
            let nl = cells.iter().map(|c| c.len()).max().unwrap_or(1) as f32;
            let h = nl * lh + 6.0;
            if p.need(h) && !head.is_empty() {
                draw_head(&mut p);
            }
            if ri % 2 == 1 {
                p.c.push_str(&format!("0.975 0.978 0.985 rg {M} {:.1} {cw:.1} {h:.1} re f\n", p.y - h + 4.0));
            }
            let bold = row.first().map(|x| x.starts_with("**")).unwrap_or(false);
            let mut x = M;
            for (i, lines) in cells.iter().enumerate() {
                for (k, l) in lines.iter().enumerate() {
                    let l = l.trim_start_matches("**");
                    p.color(0.11, 0.11, 0.12);
                    let font = if bold || (i == 1 && align[i] == "r") { "FB" } else { "F" };
                    let tx = if align[i] == "r" { x + widths[i] - 6.0 - text_width(l, fs) } else { x + 6.0 };
                    p.txt(font, fs, tx, p.y - 7.0 - k as f32 * lh, l);
                }
                x += widths[i];
            }
            p.y -= h;
            p.c.push_str(&format!("0.9 0.9 0.92 RG 0.4 w {M} {:.1} m {:.1} {:.1} l S\n", p.y + 4.0, PW - M, p.y + 4.0));
        }
        p.y -= 16.0;
    }

    let notes: Vec<String> = doc["notes"].as_array().into_iter().flatten().map(s).collect();
    if !notes.is_empty() {
        p.need(40.0);
        p.color(0.3, 0.3, 0.35);
        p.txt("FB", 9.5, M, p.y, "Catatan");
        p.y -= 13.0;
        for n in &notes {
            for (k, l) in wrap(&norm(n), 8.5, cw - 12.0).iter().enumerate() {
                p.need(11.0);
                p.color(0.4, 0.4, 0.45);
                p.txt("F", 8.5, M + if k == 0 { 0.0 } else { 10.0 }, p.y, &if k == 0 { format!("\u{95} {l}") } else { l.clone() });
                p.y -= 11.0;
            }
        }
    }
    p.new_page();

    // Rakit dokumen + kaki halaman
    let footer = norm(&s(&doc["footer"]));
    let total = p.list.len();
    // Rakit dokumen (penulis PDF sederhana, tanpa pustaka tambahan)
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offs: Vec<usize> = vec![0];
    let obj = |out: &mut Vec<u8>, offs: &mut Vec<usize>, body: &[u8]| {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", offs.len() - 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    // 1 katalog, 2 induk halaman, 3 font, 4 font tebal, lalu per halaman: halaman + isi
    obj(&mut out, &mut offs, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: Vec<String> = (0..total).map(|i| format!("{} 0 R", 5 + i * 2)).collect();
    obj(&mut out, &mut offs, format!("<< /Type /Pages /Count {total} /Kids [{}] >>", kids.join(" ")).as_bytes());
    obj(&mut out, &mut offs, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
    obj(&mut out, &mut offs, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>");
    for (i, body) in p.list.into_iter().enumerate() {
        let mut c = body;
        let pg = format!("Halaman {} dari {}", i + 1, total);
        c.push_str(&format!("0.55 0.55 0.6 rg BT /F 7.5 Tf {M} 26 Td ({}) Tj ET\n", pdf_text(&footer)));
        c.push_str(&format!("BT /F 7.5 Tf {:.1} 26 Td ({}) Tj ET\n", PW - M - text_width(&pg, 7.5), pdf_text(&pg)));
        obj(&mut out, &mut offs, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PW} {PH}] /Resources << /Font << /F 3 0 R /FB 4 0 R >> >> /Contents {} 0 R >>", 6 + i * 2).as_bytes());
        let mut s = format!("<< /Length {} >>\nstream\n", c.len()).into_bytes();
        s.extend_from_slice(c.as_bytes());
        s.extend_from_slice(b"\nendstream");
        obj(&mut out, &mut offs, &s);
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offs.len()).as_bytes());
    for o in &offs[1..] {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offs.len()).as_bytes());
    Ok(out)
}

fn pdf_text(s: &str) -> String {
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

fn text_width(s: &str, size: f32) -> f32 {
    s.chars().map(|c| if c.is_ascii_digit() { 0.556 } else if c == ' ' { 0.278 } else if c.is_uppercase() { 0.68 } else { 0.52 }).sum::<f32>() * size
}
