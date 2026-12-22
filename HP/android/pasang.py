#!/usr/bin/env python3
"""Pasang bagian Android milik DeckCraft ke proyek hasil `cargo tauri android init`.

Dijalankan oleh .github/workflows/lite-android.yml. Aman dijalankan berulang.
Pakai: python3 HP/android/pasang.py [folder gen/android]
"""
import pathlib
import re
import sys
import xml.dom.minidom

SINI = pathlib.Path(__file__).resolve().parent
GEN = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else SINI.parent / "src-tauri/gen/android"
UTAMA = GEN / "app/src/main"
TANDA = "<!-- DeckCraft: buka berkas -->"

# Jenis yang bisa dibuka Penampil Dokumen: muncul di "Buka dengan".
BUKA = [
    "application/pdf", "text/csv", "text/comma-separated-values", "text/plain",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "application/vnd.ms-excel",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
]
# Lembar "Bagikan": menerima apa saja, karena bisa diteruskan ke TeCloud.
FILTER = f"""
            {TANDA}
            <intent-filter android:label="DeckCraft">
                <action android:name="android.intent.action.VIEW" />
                <category android:name="android.intent.category.DEFAULT" />
                <category android:name="android.intent.category.BROWSABLE" />
                <data android:scheme="content" />
""" + "".join(f'                <data android:mimeType="{m}" />\n' for m in BUKA) + """            </intent-filter>
            <intent-filter android:label="DeckCraft">
                <action android:name="android.intent.action.SEND" />
                <action android:name="android.intent.action.SEND_MULTIPLE" />
                <category android:name="android.intent.category.DEFAULT" />
                <data android:mimeType="*/*" />
            </intent-filter>
"""


def gagal(pesan):
    sys.exit(f"::error::{pesan}")


m = UTAMA / "AndroidManifest.xml"
if not m.is_file():
    gagal(f"{m} tidak ada. Jalankan `cargo tauri android init` dulu.")
s = m.read_text(encoding="utf-8")
if TANDA not in s:
    a = re.search(r'<activity\b[^>]*android:name="\.MainActivity"[^>]*>', s)
    if not a:
        gagal("MainActivity tidak ditemukan di AndroidManifest.xml")
    akhir = s.index("</activity>", a.end())
    s = s[:akhir].rstrip() + "\n" + FILTER + "        " + s[akhir:]
    xml.dom.minidom.parseString(s)
    m.write_text(s, encoding="utf-8")

kt = list((UTAMA / "java").rglob("MainActivity.kt"))
if len(kt) != 1:
    gagal(f"MainActivity.kt ditemukan {len(kt)} buah, seharusnya 1")
paket = re.search(r"^package .+$", kt[0].read_text(encoding="utf-8"), re.M).group(0)
isi = (SINI / "MainActivity.kt").read_text(encoding="utf-8")
if paket not in isi:
    gagal(f"Nama paket berbeda: proyek memakai `{paket}`")
kt[0].write_text(isi, encoding="utf-8")
print("Buka berkas dari aplikasi lain: terpasang")
