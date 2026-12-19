# Status modul Rust PC (disusun ulang untuk 0.16.2+)

Berkas Rust asli yang terunggah hanya `main.rs`, `ext.rs`, `update.rs`, `donasi.rs`. Modul lain disusun ulang
dari kontrak yang terbaca di `main.rs`, frontend (`PC/src`), dan format indeks Telegram milik Slide Bar Lite.

| Modul | Isi | Diperiksa kompiler di Linux |
|---|---|---|
| `store.rs` | state.json + secrets.json (token tak pernah ke UI) | ya |
| `docs.rs` | PDF/gambar: gabung, pisah, atur, kompres, stempel, OCR-free tools | ya |
| `mem.rs`, `clip.rs` | hemat RAM jendela tersembunyi, riwayat clipboard | ya |
| `lan.rs` | Berbagi jaringan (HTTP 47821 + UDP 47820), izin sekali, grup | ya |
| `phone.rs` | Sambung HP lewat Wi-Fi (47822) | ya |
| `google.rs` | Masuk Google (PKCE, Client ID milik pengguna), Drive appData | ya |
| `translate.rs` | Terjemahan (MyMemory) | ya |
| `aset.rs` | Pustaka Aset dari folder `aset/` di repo GitHub | ya |
| `care.rs` | Perawatan PC: cache, file besar/kembar, startup, aplikasi | ya (bagian PowerShell/registry hanya jalan di Windows) |
| `tg.rs` | TeCloud + sinkron data via bot Telegram (format sama dengan HP) | ya |
| `lapangan.rs` | Catatan Lapangan: impor foto, EXIF, laporan PDF | ya |
| `dock.rs` | Dock melayang (jendela, pemantau tepi layar, tumpukan, Recycle Bin) | ya |
| `win.rs`, `dockwin.rs` | **Win32 saja**: appbar, ikon/thumbnail, media, volume, DWM, hook shell | **belum** (hanya dikompilasi di Windows) |

`win.rs` dan `dockwin.rs` memakai crate `windows` 0.61 dan hanya dikompilasi di Windows, jadi belum bisa diperiksa di
lingkungan penyusunan ini. Bila build pertama di GitHub Actions gagal, galatnya hampir pasti ada di dua berkas itu
(tanda tangan API kecil) dan perbaikannya ringkas.

Yang belum pernah dijalankan nyata (hanya dikompilasi dan diuji unit): semua panggilan jaringan (Telegram, Google,
MyMemory, GitHub), PowerShell/registry di Windows, dan perilaku jendela dock/bilah.

## Catatan desain

- Sinkron Telegram: indeks `tecloud-index.json` di-pin bot di grup. Kolom `sb.u` memuat data sinkron per unit
  (yang terbaru menang, tanda hapus dipangkas setelah 30 hari). Indeks hanya diunduh ulang bila `file_unique_id`-nya
  berubah. HP membaca/menulis JSON yang sama langsung, tanpa menunggu PC.
- Progres alat/game ikut ke Telegram hanya bila `sync.cats.alat` tidak dimatikan di Pengaturan.
- Identitas peer di Berbagi jaringan bisa dipalsukan oleh perangkat lain di jaringan yang sama; pakai di jaringan tepercaya.

| `paircode.rs` | Kode sambung pendek (LAN, 10 menit) | `cargo test` lulus (2 uji) |
| `crypt.rs` | Enkripsi opsional data sinkron (sama di HP) | `cargo test` lulus (1 uji) |
