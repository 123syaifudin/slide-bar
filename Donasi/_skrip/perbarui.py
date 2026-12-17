#!/usr/bin/env python3
"""Perbarui Donasi/donatur.json dari API resmi Trakteer.

Dijalankan oleh GitHub Actions (.github/workflows/donatur.yml). Kunci API dibaca dari
variabel lingkungan TRAKTEER_KEY (GitHub Secret) dan tidak pernah ditulis ke file.

Yang disimpan hanya: nama tampilan pendukung, total nominal, berapa kali, dan tanggal.
Email, pesan, dan data lain dari Trakteer TIDAK disimpan.

Uji tanpa internet:  python perbarui.py --contoh contoh.json
"""
import json
import os
import sys
import time
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

DASAR = Path(__file__).resolve().parent.parent
API = "https://api.trakteer.id/v1/public/supports"
ANONIM = {"", "seseorang", "anonim", "anonymous", "someone", "hamba allah", "no name", "-"}


def ambil_semua(kunci):
    """Ambil seluruh riwayat dukungan, halaman demi halaman."""
    semua, hal = [], 1
    while hal <= 200:
        # Hindari parameter limit=50 yang bisa memicu HTTP 422; pakai query minimal
        url = API if hal == 1 else f"{API}?page={hal}"
        req = urllib.request.Request(
            url,
            headers={
                "key": kunci,
                "Accept": "application/json",
                "User-Agent": "SlideBar-Donatur/1.0",
            },
        )
        try:
            with urllib.request.urlopen(req, timeout=30) as r:
                raw = r.read(5_000_000)
                body = json.loads(raw.decode("utf-8"))
        except urllib.error.HTTPError as e:
            detail = ""
            try:
                teks = e.read().decode("utf-8", errors="replace").strip()
                if teks:
                    detail = f" -> {teks[:300]}"
            except Exception:
                pass
            if e.code in (401, 403):
                sys.exit(
                    f"::error::Trakteer menjawab {e.code} (akses ditolak). "
                    f"Periksa Secret TRAKTEER_KEY dari trakteer.id/manage/api-trakteer.{detail}"
                )
            sys.exit(f"::error::Trakteer menjawab HTTP {e.code} pada halaman {hal}{detail}")
        except (urllib.error.URLError, TimeoutError, json.JSONDecodeError, UnicodeDecodeError) as e:
            sys.exit(f"::error::Gagal menghubungi/membaca respons Trakteer ({type(e).__name__}): {e}")
        except Exception as e:
            sys.exit(f"::error::Kesalahan tak terduga ({type(e).__name__}).")

        if not isinstance(body, dict) or body.get("status") != "success":
            msg = str((body or {}).get("message", "gagal")) if isinstance(body, dict) else "respons tidak valid"
            sys.exit(f"::error::Trakteer: {msg[:200]}")

        res = body.get("result") or {}
        data = res.get("data") or []
        if not isinstance(data, list):
            sys.exit("::error::Format data dukungan dari Trakteer tidak sesuai.")
        semua.extend(data)

        pg = (res.get("meta") or {}).get("pagination") or {}
        try:
            total_hal = max(1, int(pg.get("total_page") or 1))
        except (TypeError, ValueError):
            total_hal = 1
        if not data or hal >= total_hal:
            break
        hal += 1
        time.sleep(0.4)
    return semua


def bersih(s, n):
    s = " ".join(str(s or "").split())
    return "".join(c for c in s if c.isprintable())[:n]


def angka(v):
    if isinstance(v, (int, float)):
        return float(v) if v == v and abs(v) != float("inf") else 0.0
    s = str(v or "").strip().replace(" ", "")
    if not s:
        return 0.0
    if "," in s:
        s = s.replace(".", "").replace(",", ".")
    elif "." in s and s.count(".") == 1 and len(s.split(".")[1]) != 3:
        pass
    else:
        s = s.replace(".", "")
    try:
        val = float(s)
        return val if val == val and abs(val) != float("inf") else 0.0
    except ValueError:
        return 0.0


def susun(dukungan, profil):
    sembunyi = {bersih(x, 60).lower() for x in (profil.get("sembunyikan") or [])}
    per = {}
    total = 0.0
    terbaru_raw = []

    for d in dukungan or []:
        if not isinstance(d, dict):
            continue
        nama = bersih(d.get("supporter_name"), 40)
        jml = angka(d.get("amount"))
        if jml <= 0:
            continue

        tgl_penuh = bersih(d.get("updated_at") or d.get("created_at"), 30)
        tgl = tgl_penuh[:10]
        anon = nama.lower() in ANONIM or nama.lower() in sembunyi
        tampil = "Anonim" if anon else nama

        total += jml
        terbaru_raw.append({
            "_sort": tgl_penuh,
            "nama": tampil,
            "total": round(jml),
            "tanggal": tgl,
        })

        if anon:
            continue  # tetap dihitung di total, tidak masuk peringkat

        k = nama.lower()
        p = per.setdefault(k, {"nama": nama, "total": 0.0, "kali": 0, "terakhir": "", "_terakhir_full": ""})
        p["total"] += jml
        p["kali"] += 1
        if tgl_penuh > p["_terakhir_full"]:
            p["_terakhir_full"] = tgl_penuh
            p["terakhir"] = tgl

    top = sorted(per.values(), key=lambda p: (-p["total"], p["nama"].lower()))[:100]
    for p in top:
        p["total"] = round(p["total"])
        p.pop("_terakhir_full", None)

    terbaru_raw.sort(key=lambda x: x["_sort"], reverse=True)
    terbaru = [
        {"nama": x["nama"], "total": x["total"], "tanggal": x["tanggal"]}
        for x in terbaru_raw[:10]
    ]

    pf = {k: profil.get(k) for k in ("nama", "peran", "bio", "github", "donasi", "ajakan", "tautan")}
    return {
        "profil": pf,
        "ringkas": {"total": round(total), "donatur": len(per)},
        "top": top,
        "terbaru": terbaru,
    }


def muat_json(path, fallback):
    if not path.exists():
        return fallback
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (ValueError, OSError):
        return fallback


def main():
    profil = muat_json(DASAR / "profil.json", {})
    if not isinstance(profil, dict):
        profil = {}

    if "--contoh" in sys.argv:
        idx = sys.argv.index("--contoh")
        if idx + 1 >= len(sys.argv):
            sys.exit("::error::Argumen --contoh membutuhkan path file JSON.")
        contoh_path = Path(sys.argv[idx + 1])
        dukungan = json.loads(contoh_path.read_text(encoding="utf-8"))
    else:
        kunci = os.environ.get("TRAKTEER_KEY", "").strip()
        if not kunci:
            print("::warning::Secret TRAKTEER_KEY belum diisi — hanya profil yang diperbarui.")
            dukungan = None
        else:
            dukungan = ambil_semua(kunci)

    tujuan = DASAR / "donatur.json"
    lama = muat_json(tujuan, {})
    if not isinstance(lama, dict):
        lama = {}

    if dukungan is None:
        baru = susun([], profil)
        for k in ("ringkas", "top", "terbaru"):
            if k in lama:
                baru[k] = lama[k]
    else:
        baru = susun(dukungan, profil)

    sama = {k: v for k, v in lama.items() if k != "diperbarui"} == baru
    baru["diperbarui"] = (
        lama.get("diperbarui")
        if sama and lama.get("diperbarui")
        else datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    )

    tujuan.parent.mkdir(parents=True, exist_ok=True)
    tujuan.write_text(json.dumps(baru, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    total_rp = f"{baru['ringkas']['total']:,}".replace(",", ".")
    status_label = "(tidak berubah)" if sama else "(diperbarui)"
    print(f"Donatur: {baru['ringkas']['donatur']} · total Rp{total_rp} {status_label}")


if __name__ == "__main__":
    main()
