# Slide Bar Lite (aplikasi HP)

Aplikasi Android pendamping Slide Bar. Dibangun dengan Tauri 2 + Rust, kode tampilan di `lite/src`,
inti Rust di `lite/src-tauri/src/lib.rs`.

## Cara kerja
- Tersambung lewat **bot Telegram yang sama** dengan TeCloud & sinkron di PC (scan QR dari PC).
- Data sinkron ada di berkas indeks TeCloud yang di-pin bot (kolom `sb`), digabung per unit — sama persis dengan PC
  (`lite/src/sync.js` adalah salinan `src/sync.js`, disalin otomatis saat build).
- HP **tidak** memanggil `getUpdates`, jadi tidak berebut pesan dengan PC. Foto/berkas yang dikirim HP
  dititipkan di kolom `inbox` indeks, lalu TeCloud di PC memasukkannya ke galeri.

## Membangun APK (otomatis di GitHub)
1. Sekali saja, isi **Settings › Secrets and variables › Actions** di repo:
   - `LITE_KEYSTORE_B64` — isi `slidebar-lite.jks` dalam base64
   - `LITE_KEYSTORE_PASS` — kata sandi keystore
   - `LITE_KEY_ALIAS` — `slidebarlite`
   File keystore **jangan** diunggah ke repo (sudah dikecualikan `.gitignore`). Simpan cadangannya:
   tanpa kunci yang sama, versi baru tidak bisa memperbarui aplikasi yang sudah terpasang.
2. Naikkan versi di `lite/src-tauri/tauri.conf.json`, `lite/src-tauri/Cargo.toml`, dan `VERSION` di `lite/src/app.js`.
3. Buat tag `lite-vX.Y.Z` (mis. lewat Releases › Draft a new release › tag baru `lite-v0.1.0`).
   Workflow **Slide Bar Lite (Android)** membangun & menandatangani APK, lalu menaruhnya di rilis tersebut.

## Mencoba tampilan di komputer
Buka `lite/src/index.html` lewat server lokal (mode demo, tanpa Telegram).
