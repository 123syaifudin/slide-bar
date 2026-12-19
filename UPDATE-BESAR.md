# Update besar — catatan perubahan

## Sudah dikerjakan
- **Folder Icon/** (poin 2, 14): PC (bar panel, Shop) dan HP mengambil ikon dari `Icon/<id>.png` (PNG tanpa latar, SVG sebagai cadangan). Ganti ikon = unggah file ke folder itu. Tombol "Segarkan ikon": PC › Shop › Pengembang, HP › Pengaturan.
- **Header panel alat PC** (9, 10): deretan ikon diganti header ringkas (nama alat + pengganti alat + tutup). Lencana angka merah di ikon alat (To-do otomatis, Shop = jumlah pembaruan). Alat lain: `SBBadge.set("id", jumlah)`.
- **Layar penuh semua alat Shop** (15, 16): tombol layar penuh di header untuk setiap alat Shop; batasan `wide` dicabut.
- **Alat Catatan baru** `Shop/catatan` (1, 16): folder/kategori, sematan, cari, salin JSON, responsif, tersinkron PC↔HP.
- **Panel keluar layar** (11): ukuran panel kini dipaskan ke layar (maks. 92% tinggi).
- **Bar berkedip** (4): `bar_layer_watch` hanya menata z-order saat jendela depan berganti.
- **HP**: pintasan beranda bisa diatur (12b), ikon dari Icon/, pratinjau & ekspor PDF laporan (5), sinkron lebih cepat (7), label "offline" tidak lagi menyesatkan (8), opsi simpan progres alat ke Telegram + peringatan (3b), cache indeks (13).

## Beratnya JSON Telegram (13)
HP tidak mengunduh ulang indeks bila `file_unique_id` pin tidak berubah. Saran lanjutan (perlu sisi PC `store.rs`): pisahkan dokumen sinkron dari indeks galeri, kompres gzip, dan simpan data besar (foto, riwayat panjang) sebagai file Telegram terpisah.

## Belum bisa (file tidak ada di zip)
Berbagi jaringan/grup (`lan.js`), widget CPU/RAM dan widget Catatan bar, pengaturan sinkron PC, `styles.css`, `sync.js` HP. Unggah file itu untuk diselesaikan.


## Pembaruan terakhir (frontend PC dipulihkan dari 0.16.2)
- Berbagi jaringan: pengirim yang sudah diizinkan diterima otomatis (bisa dicabut), **grup jaringan** (anggota saling kirim file/pesan tanpa izin ulang), tombol layar penuh (jendela `tool_window id=lan`).
- Pengaturan › Telegram: sakelar **opsional** "Simpan progres game & alat di Telegram saya" dengan peringatan data tersimpan mandiri.
- Catatan: tombol folder & layar penuh di widget catatan bar; alat Shop "Catatan" (folder, pin, cari).
- Header panel baru (pengganti deretan ikon), lencana angka notifikasi (`api.badge(n)` untuk alat Shop), semua alat Shop bisa layar penuh.
- CPU/RAM & popup responsif di layar kecil; bar tidak berkedip (`bar_layer_watch`).
- Ikon terpusat di folder `Icon/` (PC, Shop, HP).
- HP: pintasan beranda bisa diatur, pratinjau & ekspor PDF laporan, sinkron lebih cepat, cache indeks.
- Belum ada di repo: modul Rust PC, lihat `PC/src-tauri/MODUL-RUST-HILANG.md`. Perubahan `main.rs` hanya dicek sintaksnya, belum dikompilasi.

## Pembaruan: modul Rust PC disusun ulang (lengkap)

Semua modul Rust yang hilang dari zip kini ada di `PC/src-tauri/src` (lihat `PC/src-tauri/STATUS-MODUL-RUST.md`).
Seluruh proyek dikompilasi dengan `cargo check` dan 20 uji unit lulus di Linux. Dua berkas khusus Windows
(`win.rs`, `dockwin.rs`) hanya dikompilasi di Windows, jadi belum terperiksa. `.github/workflows`, `katalog/`,
dan semua secret tidak diubah.

## Status 39 poin (jujur)

**Sudah dikerjakan (kode ada, diperiksa sejauh bisa di Linux):** 1, 2, 3 (izin sekali, grup, layar penuh), 4, 5, 6, 7, 8, 9, 10, 11, 12,
13 (sebagian: cache + hanya unit berubah), 14, 15, 17 (sebagian), 18, 21 (sebagian), 24, 25 (sebagian), 36 (tangkapan layar semua alat Shop),
37 (pencipta XYZ Institut, tombol Telegram/Discord dengan tautan kosong di `APP_INFO.links`, tombol ⊖ dan + pada ikon alat),
README bergambar, 38 (rebranding tampilan jadi DeckCraft; nama repo, exe, folder data, dan identifier tidak diubah agar pembaruan otomatis tetap jalan), 39.

**Belum dikerjakan:** 19 (kode pendek pengganti QR), 20 (mini-app overlay HP), 22–23 (Tabler Icons + override), 26–35 (antrean offline & resolver konflik,
diagnostik bot, peran grup, snapshot, enkripsi, manajer ikon, Ctrl+K, mode hemat data, template, wizard migrasi bot).


## Pembaruan lanjutan (poin 19, 20, 22–23, 26–35)

| Poin | Status | Keterangan |
|---|---|---|
| 19 Kode pendek | Selesai | `paircode.rs` (PC) + `lite_pair` menerima kode (HP). Berlaku 10 menit, sekali pakai, tutup setelah 5 salah tebak. Mengandaikan HP dan PC di Wi-Fi yang sama dan awalan IP sama (dua angka pertama). |
| 20 Mini-app HP | Selesai | Alat Shop tampil sebagai overlay layar penuh, bilah tab disembunyikan, tombol kembali Android menutupnya. |
| 22–23 Tabler Icons | Selesai | Ikon bawaan PC dan HP kini Tabler; `Icon/tabler/` berisi bundel terpilih + lisensi MIT. Folder `Icon/` tetap menimpa; tanpa file = Tabler. |
| 26 Antrean & konflik | Selesai | Perubahan yang belum terkirim dihitung dari selisih terhadap bayangan (antrean offline); konflik dua perangkat disimpan 30 hari dan bisa dipulihkan. |
| 27 Diagnostik bot | Selesai | Bot, webhook, grup, izin sematkan, sinkron terakhir, ukuran data, cadangan. |
| 28 Peran & masa berlaku grup | Selesai | Anggota/Tamu (tamu tetap ditanya) dan masa berlaku 1/7/30 hari; diterapkan juga di sisi Rust (`lan.rs`). |
| 29 Snapshot bergulir | Selesai | 5 terbaru + terbaru tiap hari selama 7 hari. |
| 30 Enkripsi opsional | Selesai | AES-256-GCM, PBKDF2 100 ribu putaran. `at`/`h` tetap terbaca untuk penggabungan. Data terkunci tidak pernah digabung (mencegah data hilang). Lupa kata sandi = tidak bisa dibuka. |
| 31 Manajer paket ikon | Selesai | Shop › Pengembang › Paket ikon (ganti sumber, kembalikan bawaan). |
| 32 Ctrl+K | Selesai | `palette.js` di bar. |
| 33 Mode hemat data HP | Selesai | Normal / Hemat / Manual; mengikuti Penghemat Data Android. |
| 34 Template | Selesai | Template catatan di PC dan HP (daftar uraian pekerjaan laporan sudah ada sebelumnya). |
| 35 Wizard pindah bot | Selesai | Memindahkan data sinkron ke bot baru; foto/dokumen TeCloud tetap di grup lama. |

Masih sebagian: **13** (JSON berat hanya diringankan lewat cache dan hanya mengirim unit berubah; belum ada sharding/kompresi karena akan memutus aplikasi lama), **21** (paritas alat lapangan HP), **25** (tidak ada failover otomatis antar-bot; pindah bot manual lewat wizard), **17** (bug bash terus berjalan).
Belum teruji di perangkat nyata: seluruh jaringan (Telegram, LAN), `win.rs`, `dockwin.rs`.

### Putaran terakhir
- **21 Paritas HP:** proyek Catatan Lapangan kini bisa dibuat langsung dari HP (beranda › Proyek baru) dan tersinkron ke PC.
- **17 Bug bash:** linter `no-undef` di seluruh JS PC dan HP (tidak ada rujukan yang hilang), uji muat semua halaman (8 halaman, nol galat), `cargo test` PC 25 dan HP 10 lulus.
- **13 dan 25** sengaja belum diubah: kompresi/sharding JSON dan failover bot otomatis akan memutus aplikasi lama atau menyimpan token kedua; menunggu keputusan pemilik.

### Versi dan kompatibilitas
- Versi dinaikkan agar pengguna lama menerima pembaruan otomatis: **PC 0.17.0**, **HP (Lite) 0.7.0**. Nama exe, folder pasang, identifier dan nama repo tidak berubah.
- Format indeks Telegram tidak berubah. Fitur baru (enkripsi, peran grup, kode pendek) bersifat opsional/aditif, jadi aplikasi lama tetap bisa sinkron dengan yang baru. Satu pengecualian: **enkripsi** baru boleh diaktifkan setelah semua perangkat diperbarui.
- 25 (failover bot): diputuskan tetap manual lewat wizard Pindah bot.

### Rilis PC
- `PC/skrip/make_release.py` (dibuat ulang): membuat `latest.json` bertanda tangan Ed25519 dengan pesan yang sama persis seperti `update.rs`. Diuji dengan kunci sementara.
- `PC/packaging/rilis-pc.workflow.yml`: templat workflow pembangun installer Windows tanpa secret. Tidak aktif sampai disalin ke `.github/workflows/`. Belum pernah dijalankan.
