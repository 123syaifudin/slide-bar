#!/usr/bin/env bash
# Periksa kode khusus Windows (win.rs, dockwin.rs, notify.rs, cap.rs, dst.) dari Linux/macOS/WSL.
# Hanya memeriksa kompilasi; perilaku nyata tetap harus dicoba di Windows.
#
# Kebutuhan: rustup, dan mingw-w64 (Debian/Ubuntu: sudo apt install mingw-w64)
# Pemakaian:  bash PC/skrip/cek-windows.sh
set -euo pipefail
cd "$(dirname "$0")/../src-tauri"
T=x86_64-pc-windows-gnu
rustup target list --installed | grep -qx "$T" || rustup target add "$T"
cargo check --target "$T"
echo "Kode Windows lolos pemeriksaan kompilasi."
