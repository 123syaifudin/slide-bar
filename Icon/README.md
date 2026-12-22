# Folder Ikon Slide Bar

**Satu tempat untuk semua ikon.** Slide Bar PC, Slide Bar Lite (HP), dan Shop mengambil ikon alat dari folder ini.
Mau mengganti ikon sebuah alat? Cukup **unggah PNG dengan nama yang sama** ke folder ini. Tidak perlu membangun ulang aplikasi.

## Aturan gambar
- Format **PNG** dengan **latar transparan** (tanpa kotak warna). Aplikasi menampilkannya apa adanya, jadi desain aslinya terlihat penuh.
- Persegi, disarankan **512 × 512 px** (minimal 160 px). Beri sedikit ruang kosong di tepi supaya tidak terpotong.
- Nama file = **id alat** + `.png`, huruf kecil. Contoh: `calc.png`, `tetris-retro.png`.
- SVG juga diterima (`calc.svg`) bila tidak ada PNG-nya.
- Kalau file tidak ada, aplikasi memakai ikon garis bawaan, jadi aman diisi sedikit demi sedikit.

## Kapan ikon berubah?
Aplikasi memeriksa folder ini sekitar tiap 6 jam, lalu menyimpan salinannya di perangkat (jadi tetap tampil tanpa internet).
Mau langsung terlihat? Di PC: Shop › Mode pengembang › **Segarkan ikon**. Di HP: Pengaturan › **Segarkan ikon**.

## Nama file alat bawaan
| File | Alat |
|---|---|
| `search.png` | Cari (Ctrl+Alt+Spasi) |
| `store.png` | Shop · Toko Alat |
| `dev.png` | Developer & donatur |
| `calc.png` | Kalkulator |
| `clip.png` | Clipboard |
| `todo.png` | To-do |
| `focus.png` | Fokus |
| `work.png` | Workspace |
| `color.png` | Ambil warna |
| `music.png` | Musik & volume |
| `calendar.png` | Kalender |
| `pdf.png` | Alat PDF |
| `image.png` | Alat gambar |
| `rename.png` | Ganti nama massal |
| `qr.png` | Pembuat QR |
| `lan.png` | Berbagi di jaringan |
| `phone.png` | Sambung HP |
| `care.png` | Perawatan laptop |
| `receipt.png` | Kuitansi & Terbilang |

## Nama file alat Shop (id folder di `Shop/`)
| File | Alat |
|---|---|
| `aset.png` | Aset |
| `catatan-lapangan.png` | Catatan Lapangan |
| `hitung-material.png` | Hitung Material |
| `kosakata-harian.png` | Kosakata Harian |
| `math-space-shooter.png` | Math Space Shooter |
| `riko-rubah.png` | Riko Rubah |
| `tecloud.png` | TeCloud |
| `tembak-huruf.png` | Tembak Huruf |
| `terjemahan.png` | Terjemahan |
| `tetris-retro.png` | Tetris Retro |
| `ular-matematika.png` | Ular Matematika |

Alat baru dari Shop otomatis memakai `Icon/<id-alat>.png`. Cukup tambahkan filenya.

## Nama lain yang ikut memakai folder ini
`home.png`, `notes.png`, `scan.png`, `send.png`, `tools.png`, `gallery.png`, `shop.png` (menu di aplikasi HP).

## Foto profil Berbagi (`Icon/profil/`)
Taruh gambar persegi (PNG/JPG/WebP, saran 256×256, di bawah 200 KB) di `Icon/profil/`, lalu daftarkan namanya di `Icon/profil/daftar.json`, misalnya `["rubah.png", "panda.png"]`. Daftar ini tampil di Berbagi › Profil saya.

Ikon LiteCap memakai nama `cap.png`.
