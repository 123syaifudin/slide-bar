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
| `win.rs`, `dockwin.rs` | **Win32 saja**: appbar, ikon/thumbnail, media, volume, DWM, hook shell | ya, sejak 0.23.0 lewat target `x86_64-pc-windows-gnu` |

Sejak 0.23.0 kode khusus Windows diperiksa kompilernya dari Linux (`PC/skrip/cek-windows.sh`). Perilakunya tetap harus dicoba di Windows.

Yang belum pernah dijalankan nyata (hanya dikompilasi dan diuji unit): semua panggilan jaringan (Telegram, Google,
MyMemory, GitHub), PowerShell/registry di Windows, dan perilaku jendela dock/bilah.

## Catatan desain

- Sinkron Telegram: indeks `tecloud-index.json` di-pin bot di grup. Kolom `sb.u` memuat data sinkron per unit
  (yang terbaru menang, tanda hapus dipangkas setelah 30 hari). Indeks hanya diunduh ulang bila `file_unique_id`-nya
  berubah. HP membaca/menulis JSON yang sama langsung, tanpa menunggu PC.
- Progres alat/game ikut ke Telegram hanya bila `sync.cats.alat` tidak dimatikan di Pengaturan.
- Berbagi jaringan memakai kunci per perangkat (Noise XX) sejak 0.23.0. Sambungan dari DeckCraft lama tetap tanpa enkripsi dan identitasnya bisa dipalsukan; matikan lewat "Layani DeckCraft versi lama".

| `paircode.rs` | Kode sambung pendek (LAN, 10 menit) | `cargo test` lulus (2 uji) |
| `crypt.rs` | Enkripsi opsional data sinkron (sama di HP) | `cargo test` lulus (1 uji) |

## Modul baru 0.23.0

| Modul | Isi |
|---|---|
| `mem.rs` | Target memori WebView2 rendah saat jendela tidak aktif, laporan memori per proses |
| `cache.rs` | Cache memori berbatas byte + cache disk 300 MB dengan pembersihan otomatis |
| `notify.rs` | Notifikasi Windows asli (toast) |
| `net.rs` | Internet untuk alat Shop: daftar alamat per alat + izin pengguna |
| `cap.rs` | LiteCap: gunting layar, OCR, rekam layar |
| `lansec.rs` | Enkripsi Berbagi (Noise XX, kunci per perangkat, kode keamanan 12 angka) |
| `preview.rs` | Pratinjau gambar, PDF, Word, Excel, PowerPoint, teks, ZIP |
| `rmbg.rs` | Penghapus latar U²-Netp, dihitung di laptop |
| `diag.rs` | Catatan galat dan laporan diagnostik |
| `ai.rs` | Asisten AI: layanan milik pengguna, kunci terenkripsi DPAPI, jawaban mengalir (0.24.0) |
| `auto.rs` | Otomasi: pengawas folder dan aplikasi, pemindah berkas (0.24.0) |
