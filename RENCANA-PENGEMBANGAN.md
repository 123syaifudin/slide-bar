# Rencana pengembangan DeckCraft

Status per 22 Des 2026 (0.25.0 PC / 0.10.0 HP). Tanda: ✅ selesai, 🟡 sebagian, ⬜ belum.

## P0 — Stabilitas dan keamanan
| Item | Status | Catatan |
|---|---|---|
| CSP aplikasi PC | ✅ | Aktif sejak 0.25.0 (sebelumnya masih `null`, catatan lama di sini keliru). Jendela tanpa alat Shop juga menolak skrip sisipan. Bila UI kosong setelah update, kembalikan ke `null` sementara dan laporkan. |
| Validasi panjang unggahan HP dan LAN | ✅ | Tulis maksimal sepanjang Content-Length, batas unggahan bersamaan, file sebagian dihapus. |
| Batas koneksi server HP (24) dan LAN (32) | ✅ | |
| Penanganan panic Rust (Mutex dan unwrap runtime) | ✅ | Tes dan kode uji tetap memakai unwrap. |
| `Cargo.lock` PC dan HP | ✅ | Pertahankan di repo. |
| Kembali ke versi lama | ✅ PC | Panel Pembaruan → rilis lama → "Kembali ke versi ini". Tanda tangan tetap diperiksa. HP: Android menolak turun versi tanpa mencopot aplikasi lama (data aman di PC). |
| Workflow: gagal bila `WebView2Loader.dll` tidak ada | 🟡 | Patch siap di `opsional/PATCH-rilis-pc-dll.md`; workflow sendiri tidak diubah. |
| Pairing dan autentikasi LAN (kunci per perangkat) | ✅ | Noise XX sejak 0.23.0. DeckCraft lama tetap dilayani sampai sakelarnya dimatikan. |
| Token Sambung HP | ✅ | 0.25.0: kunci 256-bit hanya ada di QR, semua isi ChaCha20-Poly1305, rekaman tidak bisa dikirim ulang. Batas: penyerang yang bisa mengganti lalu lintas (bukan hanya mengintip) masih bisa mengubah halamannya. |
| Token Google dan bot di laptop | ✅ | 0.25.0: DPAPI di `secrets.dat`, pindah otomatis dari `secrets.json`. |
| Audit jembatan ekstensi (`exthost.js`) | 🟡 | Sumber pesan dicek, izin per fitur ada, pengingat dibatasi 200 per alat. Perlu audit penuh. |
| Tes otomatis (JS dan integrasi) | 🟡 | Tes Rust ada (PC 71, HP 18). Belum ada tes JS. |

## 0.23.0 (tahap 0.19 sampai 0.23 digabung)
| Item | Status | Catatan |
|---|---|---|
| Inti Rust hemat memori, thread berbasis kejadian, cache berbatas | ✅ kode | Angka memori nyata perlu diukur di Windows. |
| Dua bahasa Indonesia/English (aplikasi, tray, installer) | ✅ PC | Sejak 0.24.0 juga HP dan alat Shop, kecuali Kosakata Harian dan Tembak Huruf (pelajaran bahasa Inggris untuk penutur Indonesia). |
| Notifikasi Windows, pintasan yang bisa diubah, laporan diagnostik | ✅ kode | [Uji] di Windows. |
| Berbagi gaya Telegram + enkripsi + pratinjau | ✅ kode | [Uji] dua PC. |
| Izin internet per alat, simpan/ambil berkas, kembali ke versi alat sebelumnya | ✅ | |
| LiteCap dan penghapus latar | ✅ kode | [Uji] di Windows. |
| Penampil Dokumen HP | ✅ | HP 0.9.0. Sejak 0.10.0 juga membuka berkas dari WhatsApp/Files (`HP/android/`). [Uji] di HP asli. |
| Ulasan Shop | ✅ | Tanpa server: satu ulasan = satu Issue berjudul `[ulasan] <id> ★N`. Sembunyikan ulasan buruk dengan menutup Issue sebagai "not planned". |
| Otomasi dan Asisten AI | ✅ | 0.24.0 |
| Galeri Repo, Pemotong STA, ClearCut | ✅ | Dibuat dari nol di 0.24.0 |
| Sharding JSON Telegram | ⬜ | Memutus aplikasi lama; perlu keputusan. |

## Perbaikan bug dari daftar 12 poin
Bar di atas taskbar, dock hilang, lag, tombol "+" Alat, notifikasi, pemilih jadwal To-do, UI Catatan gaya Keep, bot Telegram: sudah diubah, perlu uji di Windows. Belum tuntas: memori 400 MB (butuh data Task Manager), ikon rusak lain (butuh screenshot), ikon Tabler di dalam isi alat dan HP, desain ulang HP.

## P1 — Penyempurnaan sistem
Sudah ada sebelumnya: Backup dan Restore (Telegram dan file), monitor memori, Diagnostik bot. Baru: tombol Salin laporan diagnostik di Pengaturan.
Sync Engine 2.0 (antrean offline, pemulihan, riwayat), Device Manager, Backup dan Restore, Performance Manager (RAM per modul), logging dan diagnostik.

Sudah dikerjakan di 0.18.0: **Pusat notifikasi** (riwayat 60 pemberitahuan, hanya di perangkat ini), **Manajer perangkat** (HP tersambung, laptop LAN, putuskan semua HP), pemangkasan memori otomatis saat DeckCraft didiamkan, dan ikon Tabler menggantikan emoji di antarmuka. Keduanya tidak terpasang di bilah secara bawaan; buka lewat tombol "+" di Alat.

## P2 — Ekosistem
Shop 2.0 (rating, profil pengembang), Version Manager untuk ekstensi (rollback), Plugin Permission Manager, Plugin SDK, Theme Studio.

## P3 — Inovasi
Automation Engine, Notification Center, Smart Search, Workspace (Kerja/Kuliah/Santai/Gaming), clipboard lintas perangkat, notifikasi HP ke PC, kontrol media dari HP, asisten AI.

## Aplikasi HP
Koneksi ulang otomatis, transfer banyak file, sinkron clipboard dua arah, notifikasi HP ke PC, status baterai, kontrol media PC, pengelolaan perangkat tepercaya.

## Arsitektur (bertahap, API lama dipertahankan)
Window, Storage, Sync, Network, Security, File, Event, dan Diagnostic engine di inti Rust.

## 0.25.0
| Item | Status | Catatan |
|---|---|---|
| Indeks Telegram dipecah dan dipadatkan | ✅ | Mulai 200 KB. Lihat `indeks.rs`. |
| Alat Shop berjalan di latar (PC) | ✅ | `api.background`, `api.notify`. Maksimal 3 alat, 12 jam, ±900 MB. Android mematikan alat saat ditutup. |
| Uji alat di HP, folder `Shop/_template-alat` | ✅ | |
| Hitung Material di folder `Shop/` + English | ✅ | Sumber dipulihkan dari `katalog/`; hasil hitungan sama dengan 1.0.0. |
| Tes otomatis sebelum installer dibangun | 🟡 | Siap di zip Opsional; menunggu izin mengubah `rilis-pc.yml`. |
