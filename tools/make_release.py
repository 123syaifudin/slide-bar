#!/usr/bin/env python3
"""Buat latest.json bertanda tangan untuk rilis Slide Bar di GitHub.

Pemakaian:
    python make_release.py <installer.exe> <versi> <kunci-rahasia.key> [catatan.txt]

Hasil: latest.json di folder yang sama dengan installer. Unggah KEDUA file
(installer + latest.json) ke rilis GitHub bertag v<versi>.

Butuh: pip install cryptography
JANGAN unggah kunci rahasia ke GitHub atau membagikannya ke siapa pun.
"""
import base64
import datetime
import hashlib
import json
import os
import sys

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

REPO = "123syaifudin/slide-bar"


def main():
    if len(sys.argv) < 4:
        print(__doc__)
        sys.exit(1)
    installer, version, key_path = sys.argv[1], sys.argv[2].lstrip("v"), sys.argv[3]
    notes = open(sys.argv[4], encoding="utf-8").read().strip() if len(sys.argv) > 4 else ""
    lines = [l.strip() for l in open(key_path, encoding="utf-8") if l.strip()]
    key = Ed25519PrivateKey.from_private_bytes(base64.b64decode(lines[-1]))
    data = open(installer, "rb").read()
    sha = hashlib.sha256(data).hexdigest()
    msg = f"slidebar-update|{version}|{sha}".encode()
    sig = base64.b64encode(key.sign(msg)).decode()
    name = os.path.basename(installer)
    latest = {
        "version": version,
        "notes": notes,
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "url": f"https://github.com/{REPO}/releases/download/v{version}/{name}",
        "size": len(data),
        "sha256": sha,
        "signature": sig,
    }
    out = os.path.join(os.path.dirname(os.path.abspath(installer)), "latest.json")
    with open(out, "w", encoding="utf-8") as f:
        json.dump(latest, f, ensure_ascii=False, indent=2)
    print("Selesai:", out)
    print("Tag rilis GitHub:", "v" + version)
    print("Unggah:", name, "dan latest.json")


if __name__ == "__main__":
    main()
