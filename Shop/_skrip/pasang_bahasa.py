#!/usr/bin/env python3
"""Tanam kamus Inggris ke alat Shop.

    python Shop/_skrip/pasang_bahasa.py              # semua alat yang punya bahasa/en.json
    python Shop/_skrip/pasang_bahasa.py kasku-pro    # satu alat

Kamusnya di Shop/<id>/bahasa/en.json: {"teks Indonesia": "English"}. Jalankan setiap kali kamus
berubah, lalu naikkan "version" di manifest.json. Berkas index.html tetap berdiri sendiri.
"""
import json
import os
import re
import sys

DI = os.path.dirname(os.path.abspath(__file__))
SHOP = os.path.dirname(DI)
BLOK = re.compile(r'\n?<script id="sb-bahasa">.*?</script>', re.S)


def main():
    mesin = open(os.path.join(DI, "bahasa.js"), encoding="utf-8").read()
    mesin = re.sub(r"/\*.*?\*/", "", mesin, flags=re.S)
    mesin = "\n".join(l.strip() for l in mesin.splitlines() if l.strip())
    for tid in sys.argv[1:] or sorted(os.listdir(SHOP)):
        kamus, html = (os.path.join(SHOP, tid, p) for p in ("bahasa/en.json", "index.html"))
        if not os.path.isfile(kamus) or not os.path.isfile(html):
            continue
        d = json.load(open(kamus, encoding="utf-8"))
        data = json.dumps(d, ensure_ascii=False, separators=(",", ":")).replace("<", "\\u003c")
        s = BLOK.sub("", open(html, encoding="utf-8").read())
        blok = f'\n<script id="sb-bahasa">{mesin}({data});</script>'
        i = s.index("<head>") + 6
        open(html, "w", encoding="utf-8").write(s[:i] + blok + s[i:])
        print(f"{tid}: {len(d)} teks")


if __name__ == "__main__":
    main()
