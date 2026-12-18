#!/usr/bin/env python3
"""Terbitkan alat Shop: Shop/<id>/  ->  katalog/ (bertanda tangan).

Dipakai oleh GitHub Actions "Terbitkan alat Shop" (.github/workflows/terbitkan-alat.yml).

    python Shop/_skrip/terbitkan_katalog.py --cek      # hanya memeriksa (tanpa kunci)
    python Shop/_skrip/terbitkan_katalog.py            # periksa + terbitkan + tanda tangan

Kunci rahasia dibaca dari variabel lingkungan SLIDEBAR_KATALOG_KEY
(isi berkas kunci: baris terakhir = kunci Ed25519 32 byte dalam base64).
Kunci TIDAK pernah ditulis ke berkas atau dicetak.

Aturan singkat:
  - Folder berawalan "_" atau "." di Shop/ tidak diterbitkan.
  - Alat yang sudah terbit dan isinya berubah WAJIB menaikkan "version".
  - Alat resmi lain di katalog/ yang tidak ada di Shop/ dibiarkan apa adanya.
  - "perms" (izin khusus) tidak diambil dari manifest; hanya dipertahankan
    bila sudah ada di katalog (diberikan pengelola).
Butuh: pip install cryptography
"""
import argparse
import base64
import datetime
import hashlib
import json
import mimetypes
import os
import re
import shutil
import sys

KATEGORI = {"Produktivitas", "Bangunan", "Utilitas", "Bahasa", "Keuangan", "Pendidikan",
            "Usaha", "Kantor", "Kreatif", "Game", "Penyimpanan"}
WAJIB = ["id", "name", "short", "subtitle", "kategori", "desc", "version", "min_app", "author", "g", "platform"]
EKSTENSI_ASET = {".png", ".jpg", ".jpeg", ".webp", ".gif", ".svg", ".css", ".js", ".json",
                 ".txt", ".woff", ".woff2", ".ttf", ".otf"}
MIME = {".json": "application/json", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml",
        ".txt": "text/plain", ".woff": "font/woff", ".woff2": "font/woff2", ".ttf": "font/ttf",
        ".otf": "font/otf", ".png": "image/png", ".jpg": "image/jpeg", ".jpeg": "image/jpeg",
        ".webp": "image/webp", ".gif": "image/gif"}
# Pola yang pasti dilarang di index.html (lihat Panduan/membuat-alat.txt bagian 2)
DILARANG = [
    (r"XMLHttpRequest", "XMLHttpRequest"),
    (r"new\s+WebSocket\s*\(", "WebSocket"),
    (r"<iframe", "<iframe>"),
    (r"(?<![\w.$])alert\s*\(", "alert()"),
    (r"(?<![\w.$])confirm\s*\(", "confirm()"),
    (r"(?<![\w.$])prompt\s*\(", "prompt()"),
    (r"<form[\s>]", "<form>"),
    (r"<script[^>]+src\s*=\s*[\"']?https?:", "skrip dari luar (CDN)"),
    (r"<link[^>]+href\s*=\s*[\"']?https?:", "gaya dari luar"),
    (r"@import\s+url\(\s*[\"']?https?:", "@import dari luar"),
    (r"fonts\.googleapis\.com", "Google Fonts"),
]

SHIM_AWAL = "<script>(function(){var A="
SHIM_AKHIR = (";function k(u){u=String(u||'');if(u.indexOf('./')===0)u=u.slice(2);return A[u]?u:null;}"
              "window.SBX_ASET=A;window.asetURL=function(u){var x=k(u);return x?A[x]:u;};"
              "var F=window.fetch;window.fetch=function(u,o){var x=k(typeof u==='string'?u:(u&&u.url));"
              "if(!x)return F?F.apply(this,arguments):Promise.reject(new Error('fetch tidak tersedia'));"
              "var d=A[x],i=d.indexOf(','),m=d.slice(5,d.indexOf(';')),b=atob(d.slice(i+1)),"
              "a=new Uint8Array(b.length);for(var j=0;j<b.length;j++)a[j]=b.charCodeAt(j);"
              "return Promise.resolve(new Response(a,{headers:{'Content-Type':m}}));};})();</script>")

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
galat = []


def gagal(tid, pesan):
    galat.append(f"{tid}: {pesan}")
    print(f"::error title=Alat {tid}::{pesan}")


def semver(s):
    m = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)", str(s))
    return tuple(int(x) for x in m.groups()) if m else None


def catatan(d, versi):
    """Ambil butir catatan bagian '## <versi>' dari CATATAN.md."""
    p = os.path.join(d, "CATATAN.md")
    if not os.path.isfile(p):
        return ""
    baris, ambil = [], False
    for l in open(p, encoding="utf-8").read().splitlines():
        if l.startswith("## "):
            ambil = l[3:].strip().lstrip("v") == versi
            continue
        if ambil and l.strip():
            baris.append(re.sub(r"^\s*[-*]\s*", "", l).strip())
    return "\n".join(baris)


def ikon(d, tid):
    p = os.path.join(d, "icon.svg")
    if not os.path.isfile(p):
        print(f"::warning title=Alat {tid}::icon.svg tidak ada, memakai ikon bawaan")
        return '<rect x="5" y="5" width="14" height="14" rx="3"/>'
    s = open(p, encoding="utf-8").read()
    m = re.search(r"<svg[^>]*>(.*)</svg>", s, re.S)
    if not m:
        gagal(tid, "icon.svg tidak valid")
        return ""
    dalam = m.group(1).strip()
    if re.search(r"<script|\son\w+\s*=|javascript:", dalam, re.I):
        gagal(tid, "icon.svg tidak boleh berisi skrip")
    return dalam


def bangun(tid, d, lama):
    """Kembalikan (entri_katalog, {path_relatif_di_katalog: bytes}) atau None bila ada galat."""
    n0 = len(galat)
    if not re.fullmatch(r"[a-z0-9-]{1,48}", tid) or tid.startswith("dev-"):
        gagal(tid, "nama folder harus huruf kecil/angka/minus (maks 48) dan tidak diawali 'dev-'")
    try:
        m = json.load(open(os.path.join(d, "manifest.json"), encoding="utf-8"))
    except Exception as e:
        gagal(tid, f"manifest.json tidak terbaca: {e}")
        return None
    for k in WAJIB:
        if k not in m or m[k] in ("", None, []):
            gagal(tid, f"manifest.json kurang kolom '{k}'")
    if galat[n0:]:
        return None
    if m["id"] != tid:
        gagal(tid, f"id di manifest ('{m['id']}') harus sama dengan nama folder")
    if len(str(m["short"])) > 12:
        gagal(tid, "'short' maksimal 12 huruf")
    if m["kategori"] not in KATEGORI:
        gagal(tid, f"kategori '{m['kategori']}' tidak dikenal ({', '.join(sorted(KATEGORI))})")
    if not semver(m["version"]):
        gagal(tid, f"version '{m['version']}' harus berbentuk 1.0.0")
    if not semver(m["min_app"]):
        gagal(tid, f"min_app '{m['min_app']}' harus berbentuk 0.16.1")
    if not (isinstance(m["g"], list) and len(m["g"]) == 2 and all(re.fullmatch(r"#[0-9a-fA-F]{6}", str(c)) for c in m["g"])):
        gagal(tid, "'g' harus 2 warna hex, mis. [\"#38bdf8\",\"#6366f1\"]")
    if not (isinstance(m["platform"], list) and m["platform"] and set(m["platform"]) <= {"pc", "hp"}):
        gagal(tid, "'platform' harus berisi \"pc\" dan/atau \"hp\"")
    if "wide" in m and not isinstance(m["wide"], bool):
        gagal(tid, "'wide' harus true/false")
    pi = os.path.join(d, "index.html")
    if not os.path.isfile(pi):
        gagal(tid, "index.html tidak ada")
        return None
    html = open(pi, "rb").read()
    if len(html) > 1_300_000:
        gagal(tid, f"index.html terlalu besar ({len(html) // 1024} KB, maks ±1 MB); pindahkan data ke aset/")
    teks = html.decode("utf-8", "replace")
    if "<head>" not in teks:
        gagal(tid, "index.html harus memuat tag <head>")
    for pola, nama in DILARANG:
        if re.search(pola, teks, re.I):
            gagal(tid, f"index.html memakai {nama} (dilarang oleh aturan Shop)")
    if galat[n0:]:
        return None

    # aset/
    aset, total = {}, 0
    da = os.path.join(d, "aset")
    if os.path.isdir(da):
        for dp, _, fs in os.walk(da):
            for fn in sorted(fs):
                p = os.path.join(dp, fn)
                rel = "aset/" + os.path.relpath(p, da).replace(os.sep, "/")
                ext = os.path.splitext(fn)[1].lower()
                b = open(p, "rb").read()
                total += len(b)
                if ext not in EKSTENSI_ASET:
                    gagal(tid, f"jenis aset tidak diizinkan: {rel}")
                elif len(b) > 8 * 1024 * 1024:
                    gagal(tid, f"aset terlalu besar (maks 8 MB): {rel}")
                else:
                    mime = MIME.get(ext) or mimetypes.guess_type(fn)[0] or "application/octet-stream"
                    aset[rel] = f"data:{mime};base64," + base64.b64encode(b).decode()
        if total > 16 * 1024 * 1024:
            gagal(tid, "total aset melebihi 16 MB")
    if aset:
        shim = SHIM_AWAL + json.dumps(aset, ensure_ascii=False) + SHIM_AKHIR
        html = teks.replace("<head>", "<head>" + shim, 1).encode("utf-8")

    # tangkapan layar
    shots, berkas = [], {}
    ds = os.path.join(d, "shots")
    if os.path.isdir(ds):
        for sn in sorted(os.listdir(ds)):
            if not re.search(r"\.(png|jpe?g|webp)$", sn, re.I):
                continue
            b = open(os.path.join(ds, sn), "rb").read()
            if len(b) > 3 * 1024 * 1024:
                gagal(tid, f"gambar terlalu besar (maks 3 MB): shots/{sn}")
                continue
            rel = f"{tid}/shots/{sn}"
            berkas[rel] = b
            shots.append({"file": rel, "sha256": hashlib.sha256(b).hexdigest()})

    sha = hashlib.sha256(html).hexdigest()
    # aturan versi terhadap katalog yang sudah terbit
    if lama:
        v0, v1 = semver(lama["version"]), semver(m["version"])
        if v0 and v1:
            if v1 < v0:
                gagal(tid, f"version {m['version']} lebih kecil dari yang sudah terbit ({lama['version']})")
            elif v1 == v0 and lama.get("sha256") != sha:
                gagal(tid, f"isi alat berubah tetapi version masih {m['version']} — naikkan version di manifest.json")
    if galat[n0:]:
        return None

    fname = f"{tid}/{tid}-{m['version']}.html"
    berkas[fname] = html
    e = {k: m[k] for k in m if k not in ("perms", "svg", "notes", "file", "sha256", "size", "shots")}
    if lama and lama.get("perms"):
        e["perms"] = lama["perms"]
    e["svg"] = ikon(d, tid)
    cat = catatan(d, m["version"])
    if cat:
        e["notes"] = cat
    else:
        print(f"::warning title=Alat {tid}::CATATAN.md belum punya bagian '## {m['version']}'")
    e.update({"file": fname, "sha256": sha, "size": len(html)})
    if shots:
        e["shots"] = shots
    if galat[n0:]:
        return None
    return e, berkas


def baca_kunci():
    teks = os.environ.get("SLIDEBAR_KATALOG_KEY", "")
    baris = [l.strip() for l in teks.splitlines() if l.strip()]
    if not baris:
        sys.exit("::error::Secret SLIDEBAR_KATALOG_KEY kosong / belum dibuat (Settings › Secrets and variables › Actions).")
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    try:
        return Ed25519PrivateKey.from_private_bytes(base64.b64decode(baris[-1]))
    except Exception:
        sys.exit("::error::SLIDEBAR_KATALOG_KEY bukan kunci Ed25519 base64 yang sah (baris terakhir harus kuncinya).")


def kunci_publik_aplikasi():
    hasil = []
    for rel, nama in (("PC/src-tauri/src/ext.rs", "CATALOG_KEY"), ("PC/src-tauri/src/update.rs", "PUBLIC_KEY")):
        p = os.path.join(ROOT, rel)
        if os.path.isfile(p):
            m = re.search(nama + r'\s*:\s*&str\s*=\s*"([^"]+)"', open(p, encoding="utf-8").read())
            if m:
                hasil.append(m.group(1))
    return hasil


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cek", action="store_true", help="hanya periksa, tidak menulis apa pun")
    a = ap.parse_args()
    shop, out = os.path.join(ROOT, "Shop"), os.path.join(ROOT, "katalog")
    pk = os.path.join(out, "katalog.json")
    lama_tools = json.load(open(pk, encoding="utf-8"))["tools"] if os.path.isfile(pk) else []
    lama = {t["id"]: t for t in lama_tools}

    baru, semua_berkas = {}, {}
    for tid in sorted(os.listdir(shop)):
        d = os.path.join(shop, tid)
        if not os.path.isdir(d) or tid.startswith(("_", ".")):
            continue
        r = bangun(tid, d, lama.get(tid))
        if r:
            baru[tid], semua_berkas[tid] = r
            print(f"  OK  {r[0]['name']} {r[0]['version']} ({r[0]['size'] // 1024} KB)")
    if galat:
        print("\nGAGAL — perbaiki dulu:\n  " + "\n  ".join(galat))
        sys.exit(1)

    gabung = {t["id"]: t for t in lama_tools}
    gabung.update(baru)
    tools = [gabung[k] for k in sorted(gabung)]
    if tools == lama_tools:
        print("Katalog sudah mutakhir, tidak ada yang perlu diterbitkan.")
        return
    ubah = [k for k in baru if lama.get(k) != baru[k]]
    print("Akan diterbitkan:", ", ".join(f"{k} {baru[k]['version']}" for k in ubah))
    if a.cek:
        print("Mode --cek: semua alat lolos pemeriksaan, tidak ada yang ditulis.")
        return

    key = baca_kunci()
    pub = base64.b64encode(key.public_key().public_bytes_raw()).decode()
    sah = kunci_publik_aplikasi()
    if sah and pub not in sah:
        sys.exit("::error::SLIDEBAR_KATALOG_KEY bukan pasangan kunci publik yang tertanam di aplikasi; "
                 "aplikasi akan menolak katalog ini. Gunakan kunci katalog yang benar.")

    for tid, berkas in semua_berkas.items():
        dst = os.path.join(out, tid)
        # bersihkan versi/tangkapan lama milik alat ini lalu tulis ulang
        if os.path.isdir(dst):
            shutil.rmtree(dst)
        for rel, b in berkas.items():
            p = os.path.join(out, rel)
            os.makedirs(os.path.dirname(p), exist_ok=True)
            open(p, "wb").write(b)
    cat = {"schema": 1, "updated": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
           "tools": tools}
    body = json.dumps(cat, ensure_ascii=False, indent=2).encode("utf-8")
    open(pk, "wb").write(body)
    sig = base64.b64encode(key.sign(b"slidebar-katalog|" + body)).decode()
    open(os.path.join(out, "katalog.json.sig"), "w", encoding="utf-8").write(sig)
    print("Selesai: katalog diperbarui dan ditandatangani.")


if __name__ == "__main__":
    main()
