#!/usr/bin/env python3
"""Susun katalog Toko Alat bertanda tangan dari folder alat-sumber/.

Pemakaian (dari folder utama proyek):
    python tools/make_catalog.py <kunci-rahasia.key>

Setiap alat ada di alat-sumber/<id>/ berisi:
    manifest.json  — id, name, short, subtitle, kategori, desc, version, min_app, author, g, svg, notes
    shots/         — opsional: tangkapan layar (png/jpg/webp) untuk halaman detail Shop
    index.html     — isi alat (satu file, CSS & JS di dalamnya)

Hasil di folder alat/ (unggah folder ini ke GitHub apa adanya):
    alat/katalog.json
    alat/katalog.json.sig
    alat/<id>/<id>-<versi>.html

Butuh: pip install cryptography
JANGAN unggah kunci rahasia ke GitHub atau membagikannya ke siapa pun.
"""
import base64
import datetime
import hashlib
import json
import os
import re
import shutil
import sys

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "alat-sumber")
OUT = os.path.join(ROOT, "alat")


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        sys.exit(1)
    lines = [l.strip() for l in open(sys.argv[1], encoding="utf-8") if l.strip()]
    key = Ed25519PrivateKey.from_private_bytes(base64.b64decode(lines[-1]))
    out = sys.argv[2] if len(sys.argv) > 2 else OUT
    os.makedirs(out, exist_ok=True)
    tools = []
    for tid in sorted(os.listdir(SRC)):
        d = os.path.join(SRC, tid)
        if not os.path.isdir(d) or tid.startswith("_"):
            continue
        m = json.load(open(os.path.join(d, "manifest.json"), encoding="utf-8"))
        assert m["id"] == tid and re.fullmatch(r"[a-z0-9-]{1,48}", tid) and not tid.startswith("dev-"), f"id salah: {tid}"
        html = open(os.path.join(d, "index.html"), "rb").read()
        fname = f"{tid}/{tid}-{m['version']}.html"
        os.makedirs(os.path.join(out, tid), exist_ok=True)
        with open(os.path.join(out, fname), "wb") as f:
            f.write(html)
        m.update({"file": fname, "sha256": hashlib.sha256(html).hexdigest(), "size": len(html)})
        # tangkapan layar untuk halaman detail Shop: alat-sumber/<id>/shots/*.png|jpg|webp
        shots = []
        sd = os.path.join(d, "shots")
        if os.path.isdir(sd):
            os.makedirs(os.path.join(out, tid, "shots"), exist_ok=True)
            for sn in sorted(os.listdir(sd)):
                if not re.search(r"\.(png|jpe?g|webp)$", sn, re.I):
                    continue
                b = open(os.path.join(sd, sn), "rb").read()
                assert len(b) <= 3 * 1024 * 1024, f"gambar terlalu besar: {sn}"
                rel = f"{tid}/shots/{sn}"
                with open(os.path.join(out, rel), "wb") as f:
                    f.write(b)
                shots.append({"file": rel, "sha256": hashlib.sha256(b).hexdigest()})
        if shots:
            m["shots"] = shots
        tools.append(m)
        print(f"  {m['name']} {m['version']}  ({len(html) // 1024} KB)")
    cat = {
        "schema": 1,
        "updated": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "tools": tools,
    }
    body = json.dumps(cat, ensure_ascii=False, indent=2).encode("utf-8")
    with open(os.path.join(out, "katalog.json"), "wb") as f:
        f.write(body)
    sig = base64.b64encode(key.sign(b"slidebar-katalog|" + body)).decode()
    with open(os.path.join(out, "katalog.json.sig"), "w", encoding="utf-8") as f:
        f.write(sig)
    print("Selesai:", out)


if __name__ == "__main__":
    main()
