#!/usr/bin/env python3
"""Perbarui Donasi/donatur.json dari API resmi Trakteer.

Dijalankan oleh GitHub Actions (.github/workflows/donatur.yml). Kunci API dibaca dari
variabel lingkungan TRAKTEER_KEY (GitHub Secret) dan tidak pernah ditulis ke file.

Yang disimpan hanya: nama tampilan pendukung, total nominal, berapa kali, dan tanggal.
Email, pesan, dan data lain dari Trakteer TIDAK disimpan.

Uji tanpa internet:  python perbarui.py --contoh contoh.json
"""
import json, os, sys, time, urllib.request, urllib.error
from datetime import datetime, timezone
from pathlib import Path

DASAR = Path(__file__).resolve().parent.parent
API = "https://api.trakteer.id/v1/public/supports"
ANONIM = {"", "seseorang", "anonim", "anonymous", "someone", "hamba allah", "no name", "-"}


def ambil_semua(kunci):
    """Ambil seluruh riwayat dukungan, halaman demi halaman."""
    semua, hal = [], 1
    while hal <= 200:
        url = f"{API}?limit=50&page={hal}"
        req = urllib.request.Request(url, headers={
            "key": kunci,
            "Accept": "application/json",
            "X-Requested-With": "XMLHttpRequest",
            "User-Agent": "SlideBar-Donatur/1.0",
        })
        try:
            with urllib.request.urlopen(req, timeout=30) as r:
                body = json.loads(r.read(5_000_000))
        except urllib.error.HTTPError as e:
            sys.exit(f"::error::Trakteer menjawab {e.code}. Periksa Secret TRAKTEER_KEY (kunci dari trakteer.id/manage/api-trakteer).")
        except Exception as e:  # jaringan / JSON
            sys.exit(f"::error::Gagal menghubungi Trakteer: {type(e).__name__}")
        if body.get("status") != "success":
            sys.exit(f"::error::Trakteer: {str(body.get('message', 'gagal'))[:200]}")
        res = body.get("result") or {}
        data = res.get("data") or []
        semua += data
        pg = (res.get("meta") or {}).get("pagination") or {}
        if not data or hal >= int(pg.get("total_page") or 1):
            break
        hal += 1
        time.sleep(0.4)
    return semua


def bersih(s, n):
    s = " ".join(str(s or "").split())
    return "".join(c for c in s if c.isprintable())[:n]


def susun(dukungan, profil):
    sembunyi = {bersih(x, 60).lower() for x in profil.get("sembunyikan", [])}
    per = {}
    total = 0
    terbaru = []
    for d in dukungan:
        nama = bersih(d.get("supporter_name"), 40)
        jml = float(d.get("amount") or 0)
        if jml <= 0:
            continue
        tgl = bersih(d.get("updated_at"), 25)
        anon = nama.lower() in ANONIM or nama.lower() in sembunyi
        tampil = "Anonim" if anon else nama
        total += jml
        terbaru.append({"nama": tampil, "total": round(jml), "tanggal": tgl[:10]})
        if anon:
            continue  # tetap dihitung di total, tidak masuk peringkat
        k = nama.lower()
        p = per.setdefault(k, {"nama": nama, "total": 0, "kali": 0, "terakhir": ""})
        p["total"] += jml
        p["kali"] += 1
        if tgl > p["terakhir"]:
            p["terakhir"] = tgl[:10]
    top = sorted(per.values(), key=lambda p: (-p["total"], p["nama"].lower()))[:100]
    for p in top:
        p["total"] = round(p["total"])
    terbaru.sort(key=lambda x: x["tanggal"], reverse=True)
    pf = {k: profil.get(k) for k in ("nama", "peran", "bio", "github", "donasi", "ajakan", "tautan")}
    return {
        "profil": pf,
        "ringkas": {"total": round(total), "donatur": len(per)},
        "top": top,
        "terbaru": terbaru[:10],
    }


def main():
    profil = json.loads((DASAR / "profil.json").read_text(encoding="utf-8"))
    if "--contoh" in sys.argv:
        dukungan = json.loads(Path(sys.argv[sys.argv.index("--contoh") + 1]).read_text(encoding="utf-8"))
    else:
        kunci = os.environ.get("TRAKTEER_KEY", "").strip()
        if not kunci:
            print("::warning::Secret TRAKTEER_KEY belum diisi — hanya profil yang diperbarui.")
            dukungan = None
        else:
            dukungan = ambil_semua(kunci)

    tujuan = DASAR / "donatur.json"
    lama = {}
    if tujuan.exists():
        try:
            lama = json.loads(tujuan.read_text(encoding="utf-8"))
        except ValueError:
            lama = {}

    if dukungan is None:  # tanpa kunci: pertahankan angka lama, perbarui profil saja
        baru = susun([], profil)
        for k in ("ringkas", "top", "terbaru"):
            if k in lama:
                baru[k] = lama[k]
    else:
        baru = susun(dukungan, profil)

    # Waktu hanya berubah bila isinya berubah, supaya tidak ada commit kosong tiap jadwal.
    sama = {k: v for k, v in lama.items() if k != "diperbarui"} == baru
    baru["diperbarui"] = lama.get("diperbarui") if sama and lama.get("diperbarui") else datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    tujuan.write_text(json.dumps(baru, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print(f"Donatur: {baru['ringkas']['donatur']} · total Rp{baru['ringkas']['total']:,}".replace(",", "."), "(tidak berubah)" if sama else "(diperbarui)")


if __name__ == "__main__":
    main()
