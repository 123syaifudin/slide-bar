# Model AI

`latar-u2netp.bin` — penghapus latar gambar, dipakai DeckCraft PC (`PC/src-tauri/src/rmbg.rs`).

- Asal: **U²-Net kecil (u2netp)** oleh Xuebin Qin dkk., "U²-Net: Going Deeper with Nested U-Structure for Salient Object Detection" (2020), https://github.com/xuebinqin/U-2-Net, lisensi **Apache License 2.0** (https://www.apache.org/licenses/LICENSE-2.0).
- Diubah: bobot disimpan 16-bit dan grafnya disederhanakan dengan `PC/skrip/buat_model_latar.py`.
- Aplikasi mengunduhnya **sekali**, saat fitur AI pertama dipakai, lalu memeriksa SHA-256-nya. Jangan mengganti berkas ini tanpa mengganti `SHA` di `rmbg.rs`.
