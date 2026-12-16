# Aset Slide Bar

Semua isi folder ini tampil otomatis di alat **Aset** pada Slide Bar.

## Cara menambah aset

1. **Kategori = folder.** Buat folder baru di dalam `aset/`, misalnya `aset/Template Excel/`. Kategori langsung muncul.
2. **Aset = file di dalam folder kategori.** Unggah file apa saja: `.bat`, `.skill`, `.docx`, `.xlsx`, `.pdf`, `.zip`, font, dll.
3. **Aset berupa folder** (mis. skill yang berisi beberapa file): buat sub-folder di dalam kategori, misalnya `aset/Skill Claude/rab-helper/…`. Pengguna mengunduhnya sebagai satu folder utuh.
4. Selesai — tidak perlu menjalankan skrip apa pun. Daftar di Slide Bar diperbarui paling lambat ±10 menit (atau tekan tombol ⟳ di alat Aset).

## Keterangan (opsional)

Tambahkan `_info.json` di folder kategori:

```json
{
  "nama": "Skrip Windows",
  "ikon": "⚙️",
  "deskripsi": "Keterangan kategori",
  "urutan": 1,
  "file": { "nama-file.bat": "Keterangan singkat aset" },
  "judul": { "nama-file.bat": "Judul yang lebih rapi" }
}
```

- `urutan` kecil tampil lebih dulu. Tanpa `_info.json`, judul diambil dari nama file.
- Nama yang diawali `_` atau `.` disembunyikan (mis. `_draft/`, `.gitkeep`).
- Ukuran maksimal per file 200 MB (GitHub lewat web: 25 MB per file).

## Keamanan

- Setiap unduhan dicek sidik jarinya (git SHA-1) agar sama persis dengan file di repo ini.
- Skrip (`.bat`, `.cmd`, `.ps1`, `.vbs`, `.reg`, `.exe`, …) diberi label **SKRIP**, bisa dilihat isinya sebelum diunduh, dan **tidak pernah dijalankan otomatis**.
- Karena siapa pun yang bisa mengubah repo ini bisa mengubah aset, aktifkan **2FA** di akun GitHub dan periksa setiap Pull Request yang menyentuh folder `aset/`.
