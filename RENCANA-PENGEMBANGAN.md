# Rencana pengembangan DeckCraft

Status per 19 Des 2026 (rilis 0.18.0 PC / 0.8.0 HP). Tanda: ✅ selesai, 🟡 sebagian, ⬜ belum.

## P0 — Stabilitas dan keamanan
| Item | Status | Catatan |
|---|---|---|
| CSP aplikasi PC | ✅ | `tauri.conf.json`. Bila UI kosong setelah update, kembalikan ke `null` sementara dan laporkan. |
| Validasi panjang unggahan HP dan LAN | ✅ | Tulis maksimal sepanjang Content-Length, batas unggahan bersamaan, file sebagian dihapus. |
| Batas koneksi server HP (24) dan LAN (32) | ✅ | |
| Penanganan panic Rust (Mutex dan unwrap runtime) | ✅ | Tes dan kode uji tetap memakai unwrap. |
| `Cargo.lock` PC dan HP | ✅ | Pertahankan di repo. |
| Kembali ke versi lama | ✅ PC | Panel Pembaruan → rilis lama → "Kembali ke versi ini". Tanda tangan tetap diperiksa. HP: Android menolak turun versi tanpa mencopot aplikasi lama (data aman di PC). |
| Workflow: gagal bila `WebView2Loader.dll` tidak ada | 🟡 | Patch siap di `opsional/PATCH-rilis-pc-dll.md`; workflow sendiri tidak diubah. |
| Pairing dan autentikasi LAN (kunci per perangkat, HMAC) | ⬜ | Mengubah protokol; perlu masa transisi agar pairing lama tidak putus. |
| Token Sambung HP | 🟡 | Sudah ada tombol reset token; ditambah penguncian IP setelah 8 kode salah per menit. Token sekali pakai dan masa berlaku sesi belum (mengubah protokol). |
| Audit jembatan ekstensi (`exthost.js`) | 🟡 | Sumber pesan dicek, izin per fitur ada, pengingat dibatasi 200 per alat. Perlu audit penuh. |
| Tes otomatis (JS dan integrasi) | 🟡 | Tes Rust ada (32). Belum ada tes JS. |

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
