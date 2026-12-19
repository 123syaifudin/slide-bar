#!/usr/bin/env python3
"""Buat latest.json bertanda tangan untuk rilis PC DeckCraft / Slide Bar.

Pemakaian:
  python PC/skrip/make_release.py Slide-Bar-Setup-0.17.0.exe 0.17.0 slidebar-update-private.key catatan.txt

- installer : berkas installer hasil build
- versi     : mis. 0.17.0 (tanpa "v")
- kunci     : kunci privat Ed25519 milikmu (base64 32 byte seed, base64 64 byte, berkas 32 byte mentah, atau PEM)
- catatan   : (opsional) berkas teks catatan rilis

Pesan yang ditandatangani SAMA PERSIS dengan update.rs:  slidebar-update|<versi>|<sha256 huruf kecil>
Kunci privat tidak pernah dikirim ke mana pun; skrip ini berjalan di komputermu.
"""
import base64, datetime, hashlib, json, os, sys

try:
    from cryptography.hazmat.primitives import serialization
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
except ImportError:
    sys.exit("Pasang dulu:  pip install cryptography")

REPO = "123syaifudin/slide-bar"


def load_key(path):
    raw = open(path, "rb").read()
    if b"BEGIN" in raw:
        return serialization.load_pem_private_key(raw, password=None)
    txt = raw.strip()
    try:
        b = base64.b64decode(txt, validate=True)
    except Exception:
        b = raw
    if len(b) in (32, 64):
        return Ed25519PrivateKey.from_private_bytes(b[:32])
    sys.exit("Format kunci tidak dikenali (butuh Ed25519 32/64 byte atau PEM)")


def main():
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    installer, version, keyfile = sys.argv[1], sys.argv[2].lstrip("v"), sys.argv[3]
    notes = open(sys.argv[4], encoding="utf-8").read().strip() if len(sys.argv) > 4 else ""
    h = hashlib.sha256()
    with open(installer, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    sha = h.hexdigest()
    key = load_key(keyfile)
    sig = base64.b64encode(key.sign(f"slidebar-update|{version}|{sha}".encode())).decode()
    pub = base64.b64encode(key.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)).decode()
    out = {
        "version": version,
        "url": f"https://github.com/{REPO}/releases/download/v{version}/{os.path.basename(installer)}",
        "sha256": sha,
        "signature": sig,
        "notes": notes,
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    }
    json.dump(out, open("latest.json", "w", encoding="utf-8"), ensure_ascii=False, indent=2)
    print(f"latest.json dibuat. Kunci publik penanda tangan: {pub}")
    print("Pastikan sama dengan PUBLIC_KEY di PC/src-tauri/src/update.rs, kalau beda, aplikasi akan MENOLAK update.")


main()
