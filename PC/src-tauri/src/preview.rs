//! Pratinjau isi berkas tanpa membuka aplikasinya: gambar, PDF, teks, Word, Excel, PowerPoint, ZIP.
//! Hanya isi yang diperlukan yang dibaca, dengan batas ukuran, dan tidak ada yang tersimpan di RAM
//! setelah hasilnya dikirim ke tampilan.

use std::{
    fs,
    io::{Read, Seek},
};

use base64::Engine;
use serde_json::{json, Value};

type R<T> = Result<T, String>;
const PART_MAX: u64 = 24 << 20;

#[tauri::command(async)]
pub fn preview_file(path: String, page: Option<u32>) -> R<Value> {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    let size = fs::metadata(&path).map_err(|_| "File tidak ditemukan".to_string())?.len();
    let mut v = match ext.as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "tif" | "tiff" => {
            if size > 60 << 20 {
                return Err("Gambar terlalu besar untuk dipratinjau".into());
            }
            let img = crate::lapangan::decode(&fs::read(&path).map_err(|e| e.to_string())?)?;
            let (w, h) = (img.width(), img.height());
            let img = if w.max(h) > 1600 { img.resize(1600, 1600, image::imageops::FilterType::Triangle) } else { img };
            json!({ "kind": "image", "w": w, "h": h, "url": format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(crate::docs::encode_jpeg(&img, 84)?)) })
        }
        "pdf" => {
            let n = lopdf::Document::load(&path).map(|d| d.get_pages().len()).unwrap_or(1);
            let png = crate::docs::render_page(&path, page.unwrap_or(0).min(n.saturating_sub(1) as u32), 900)?;
            json!({ "kind": "pdf", "pages": n, "url": format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)) })
        }
        "docx" => json!({ "kind": "doc", "paras": docx(&mut open(&path)?)? }),
        "xlsx" | "xlsm" => json!({ "kind": "sheet", "sheets": xlsx(&mut open(&path)?)? }),
        "pptx" => json!({ "kind": "slides", "slides": pptx(&mut open(&path)?)? }),
        "zip" => {
            let z = open(&path)?;
            let names: Vec<&str> = z.file_names().take(300).collect();
            json!({ "kind": "list", "total": z.len(), "names": names })
        }
        "txt" | "md" | "csv" | "tsv" | "log" | "json" | "xml" | "html" | "htm" | "css" | "js" | "ts" | "py" | "rs" | "ini" | "yml" | "yaml" | "toml" | "bat" | "ps1" | "sql" | "kml" | "gpx" | "srt" => {
            let mut b = Vec::new();
            fs::File::open(&path).map_err(|e| e.to_string())?.take(300_000).read_to_end(&mut b).map_err(|e| e.to_string())?;
            json!({ "kind": "text", "text": String::from_utf8_lossy(&b), "cut": size > 300_000 })
        }
        _ => json!({ "kind": "none" }),
    };
    v["size"] = json!(size);
    v["name"] = json!(path.rsplit(['/', '\\']).next().unwrap_or(""));
    Ok(v)
}

type Zip = zip::ZipArchive<fs::File>;

fn open(path: &str) -> R<Zip> {
    zip::ZipArchive::new(fs::File::open(path).map_err(|e| e.to_string())?).map_err(|_| "Dokumen rusak atau terkunci kata sandi".into())
}

fn part<T: Read + Seek>(z: &mut zip::ZipArchive<T>, name: &str) -> R<String> {
    let f = z.by_name(name).map_err(|_| "Dokumen rusak atau terkunci kata sandi".to_string())?;
    let mut b = Vec::new();
    f.take(PART_MAX).read_to_end(&mut b).map_err(|e| e.to_string())?; // batas: cegah "zip bomb"
    Ok(String::from_utf8_lossy(&b).into_owned())
}

// ------------------------------------------------------------------ pembaca XML mini

enum X<'a> {
    /// nama tag (tanpa awalan), atribut mentah, menutup sendiri?
    Open(&'a str, &'a str, bool),
    Close(&'a str),
    Text(&'a str),
}

/// Telusuri XML satu lintasan tanpa membangun pohon.
fn scan<'a>(s: &'a str, mut f: impl FnMut(X<'a>)) {
    let mut at = 0;
    let local = |n: &'a str| n.rsplit(':').next().unwrap_or(n);
    while let Some(i) = s[at..].find('<') {
        if i > 0 {
            f(X::Text(&s[at..at + i]));
        }
        let st = at + i + 1;
        let Some(e) = s[st..].find('>') else { return };
        let tag = &s[st..st + e];
        at = st + e + 1;
        if let Some(n) = tag.strip_prefix('/') {
            f(X::Close(local(n.trim())));
        } else if !tag.starts_with(['?', '!']) {
            let own = tag.ends_with('/');
            let t = tag.trim_end_matches('/');
            let (n, a) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
            f(X::Open(local(n), a, own));
        }
    }
}

fn attr<'a>(a: &'a str, name: &str) -> Option<&'a str> {
    let k = format!("{name}=\"");
    let i = a.match_indices(&k).find(|(i, _)| *i == 0 || matches!(a.as_bytes()[i - 1], b' ' | b':' | b'\n' | b'\t'))?.0 + k.len();
    a[i..].split('"').next()
}

fn unesc(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(e) = rest.find(';').filter(|e| *e < 12) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        match &rest[1..e] {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            n => {
                let c = n.strip_prefix("#x").map(|h| u32::from_str_radix(h, 16)).or_else(|| n.strip_prefix('#').map(|d| d.parse()));
                out.extend(c.and_then(|c| c.ok()).and_then(char::from_u32));
            }
        }
        rest = &rest[e + 1..];
    }
    out.push_str(rest);
    out
}

/// Paragraf Word: `{t: teks, s: "h1".."h3" | "li" | "tr" | ""}`.
fn docx(z: &mut Zip) -> R<Vec<Value>> {
    let x = part(z, "word/document.xml")?;
    let mut out: Vec<Value> = Vec::new();
    let (mut t, mut style, mut on) = (String::new(), "", false);
    let (mut row, mut in_tbl): (Vec<String>, u32) = (Vec::new(), 0);
    let mut cell = String::new();
    scan(&x, |e| match e {
        X::Open("t", _, false) => on = true,
        X::Close("t") => on = false,
        X::Text(s) if on => t.push_str(&unesc(s)),
        X::Open("tab", _, true) => t.push('\t'),
        X::Open("br", _, _) => t.push('\n'),
        X::Open("pStyle", a, _) => {
            let v = attr(a, "val").unwrap_or("").to_lowercase();
            style = if v.starts_with("heading1") || v.starts_with("title") || v.starts_with("judul1") {
                "h1"
            } else if v.starts_with("heading2") || v.starts_with("judul2") {
                "h2"
            } else if v.starts_with("heading") || v.starts_with("judul") {
                "h3"
            } else {
                style
            };
        }
        X::Open("numPr", _, _) if style.is_empty() => style = "li",
        X::Open("tbl", _, _) => in_tbl += 1,
        X::Close("tbl") => in_tbl = in_tbl.saturating_sub(1),
        X::Close("p") => {
            let s = std::mem::take(&mut t);
            if in_tbl > 0 {
                if !cell.is_empty() && !s.is_empty() {
                    cell.push('\n');
                }
                cell.push_str(&s);
            } else if out.len() < 1500 {
                out.push(json!({ "t": s, "s": style }));
            }
            style = "";
        }
        X::Close("tc") => row.push(std::mem::take(&mut cell)),
        X::Close("tr") => {
            if out.len() < 1500 {
                out.push(json!({ "s": "tr", "c": row }));
            }
            row.clear();
        }
        _ => {}
    });
    Ok(out)
}

/// "BC12" → indeks kolom 54.
fn col(r: &str) -> usize {
    r.bytes().take_while(|b| b.is_ascii_alphabetic()).fold(0, |a, b| a * 26 + (b.to_ascii_uppercase() - b'A') as usize + 1).saturating_sub(1)
}

fn xlsx(z: &mut Zip) -> R<Vec<Value>> {
    let mut shared: Vec<String> = Vec::new();
    if let Ok(x) = part(z, "xl/sharedStrings.xml") {
        let (mut cur, mut on, mut skip) = (String::new(), false, false);
        scan(&x, |e| match e {
            X::Open("si", _, own) => {
                cur.clear();
                if own {
                    shared.push(String::new());
                }
            }
            X::Open("rPh", _, false) => skip = true,
            X::Close("rPh") => skip = false,
            X::Open("t", _, false) => on = true,
            X::Close("t") => on = false,
            X::Text(s) if on && !skip => cur.push_str(&unesc(s)),
            X::Close("si") => shared.push(std::mem::take(&mut cur)),
            _ => {}
        });
    }
    let mut names = Vec::new();
    if let Ok(x) = part(z, "xl/workbook.xml") {
        scan(&x, |e| {
            if let X::Open("sheet", a, _) = e {
                names.push(unesc(attr(a, "name").unwrap_or("Sheet")));
            }
        });
    }
    let mut out = Vec::new();
    for (i, n) in names.iter().enumerate().take(8) {
        let Ok(x) = part(z, &format!("xl/worksheets/sheet{}.xml", i + 1)) else { continue };
        let mut rows: Vec<Vec<String>> = Vec::new();
        let (mut c, mut ty, mut on, mut val) = (0usize, "", false, String::new());
        let mut more = false;
        scan(&x, |e| match e {
            X::Open("row", _, _) => {
                if rows.len() < 300 {
                    rows.push(Vec::new());
                } else {
                    more = true;
                }
                c = 0;
            }
            X::Open("c", a, _) => {
                c = attr(a, "r").map(col).unwrap_or(c);
                ty = attr(a, "t").unwrap_or("");
                val.clear();
            }
            X::Open("v" | "t", _, false) => on = true,
            X::Close("v" | "t") => on = false,
            X::Text(s) if on => val.push_str(&unesc(s)),
            X::Close("c") => {
                if !more && c < 40 {
                    let s = if ty == "s" { val.parse::<usize>().ok().and_then(|i| shared.get(i).cloned()).unwrap_or_default() } else { std::mem::take(&mut val) };
                    if let Some(r) = rows.last_mut() {
                        r.resize(c, String::new());
                        r.push(s);
                    }
                }
                c += 1;
            }
            _ => {}
        });
        while rows.last().is_some_and(|r| r.iter().all(|c| c.is_empty())) {
            rows.pop();
        }
        out.push(json!({ "name": n, "rows": rows, "cut": more }));
    }
    Ok(out)
}

fn pptx(z: &mut Zip) -> R<Vec<Vec<String>>> {
    let mut n: Vec<u32> = z.file_names().filter_map(|f| f.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?.parse().ok()).collect();
    n.sort_unstable();
    let mut out = Vec::new();
    for i in n.into_iter().take(100) {
        let x = part(z, &format!("ppt/slides/slide{i}.xml"))?;
        let (mut l, mut t, mut on) = (Vec::new(), String::new(), false);
        scan(&x, |e| match e {
            X::Open("t", _, false) => on = true,
            X::Close("t") => on = false,
            X::Text(s) if on => t.push_str(&unesc(s)),
            X::Close("p") if !t.trim().is_empty() => l.push(std::mem::take(&mut t)),
            _ => {}
        });
        out.push(l);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn mk(name: &str, parts: &[(&str, &str)]) -> String {
        let p = std::env::temp_dir().join(name);
        let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
        for (n, c) in parts {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(c.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn word_excel_ppt() {
        let d = mk("dc-a.docx", &[("word/document.xml", r#"<?xml version="1.0"?><w:document><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Judul &amp; isi</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">Halo </w:t></w:r><w:r><w:t>dunia</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#)]);
        let v = preview_file(d, None).unwrap();
        assert_eq!(v["paras"][0], json!({ "t": "Judul & isi", "s": "h1" }));
        assert_eq!(v["paras"][1]["t"], "Halo dunia");
        assert_eq!(v["paras"][2]["c"], json!(["A", "B"]));
        let x = mk("dc-b.xlsx", &[("xl/sharedStrings.xml", "<sst><si><t>Nama</t></si><si><r><t>Se</t></r><r><t>men</t></r></si></sst>"), ("xl/workbook.xml", r#"<workbook><sheets><sheet name="RAB" sheetId="1" r:id="rId1"/></sheets></workbook>"#), ("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1"><v>12.5</v></c></row><row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2" t="inlineStr"><is><t>sak</t></is></c></row></sheetData></worksheet>"#)]);
        let v = preview_file(x, None).unwrap();
        assert_eq!(v["sheets"][0]["rows"], json!([["Nama", "", "12.5"], ["Semen", "sak"]]));
        let p = mk("dc-c.pptx", &[("ppt/slides/slide2.xml", "<p:sld><a:p><a:r><a:t>Dua</a:t></a:r></a:p></p:sld>"), ("ppt/slides/slide1.xml", "<p:sld><a:p><a:r><a:t>Satu</a:t></a:r></a:p></p:sld>")]);
        assert_eq!(preview_file(p, None).unwrap()["slides"], json!([["Satu"], ["Dua"]]));
    }

    #[test]
    fn tidak_dikenal_dan_rusak() {
        let p = std::env::temp_dir().join("dc-x.docx");
        fs::write(&p, "bukan zip").unwrap();
        assert!(preview_file(p.to_string_lossy().into_owned(), None).is_err());
        let p = std::env::temp_dir().join("dc-x.bin");
        fs::write(&p, "x").unwrap();
        assert_eq!(preview_file(p.to_string_lossy().into_owned(), None).unwrap()["kind"], "none");
        assert_eq!((col("A1"), col("Z9"), col("AA3"), col("BC12")), (0, 25, 26, 54));
        assert_eq!(unesc("a &amp;&#x41;&#66; & b"), "a &AB & b");
    }
}
