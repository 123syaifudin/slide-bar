## DeckCraft 0.25.2

**Perbaikan di 0.25.2**
- Satu alat saja yang terbuka: membuka alat lain langsung menutup yang lama.
- Bilah, panel, dan alat berjalan terpisah, jadi satu alat yang macet tidak ikut mematikan bilah.
- Panel yang tidak menanggapi dibuat ulang sendiri. Aplikasi yang berhenti total dimulai ulang sendiri.
- Asisten AI: tiga langkah saja (pilih layanan, tempel kunci, mengobrol). Modelnya dipilihkan otomatis.

**Perbaikan di 0.25.1**
- Asisten AI tidak lagi membuat seluruh aplikasi macet saat layanan AI lambat atau tidak menjawab.
- Tombol Hentikan langsung bekerja, dan "Muat model" tidak bisa tertekan berkali-kali.
- Tampilan lebih ringan setelah laptop lama didiamkan.

Versi ini juga memuat semua isi 0.24.0, yang tidak pernah dirilis terpisah.

**Baru**
- **Asisten AI**: ringkas, perbaiki, terjemahkan, atau tanya tentang clipboard, teks di layar, dan gambar. Pakai model di laptop (Ollama, LM Studio) atau kunci API Anda sendiri. Kunci dienkripsi di laptop.
- **Otomasi**: "saat ini terjadi, kerjakan itu". Contohnya merapikan Downloads otomatis, membuka workspace jam 08:00, atau menyalakan Mode hemat saat baterai rendah.
- **Remote dari HP**: atur musik, volume, dan slide presentasi dari halaman Sambung HP. Kiriman yang putus dicoba lagi sendiri.
- **Ulasan di Shop**, lewat akun GitHub Anda.
- **Alat baru**: ClearCut (hapus latar foto dan pas foto), Pemotong STA (KML/KMZ ke AutoCAD, Excel, Google Maps), Galeri Repo, Logo Hub, MarketPulse.
- **LiteCap**: gunting layar (Ctrl+Alt+G), salin teks dari layar (Ctrl+Alt+T), dan rekam layar.
- **Berbagi di jaringan**: obrolan, grup, foto profil, pratinjau file, dan sambungan terenkripsi.
- **Bahasa Indonesia dan English**, termasuk alat Shop.
- Notifikasi Windows asli dan pintasan keyboard yang bisa diubah.

**Lebih aman**
- Token Google dan bot Telegram kini dienkripsi di laptop. Token lama dipindahkan otomatis.
- **Sambung HP terenkripsi**: foto, teks, dan perintah remote tidak bisa diintip orang di WiFi yang sama. Pindai ulang kode QR sekali setelah memperbarui.
- Tampilan aplikasi menolak skrip dan alamat internet yang tidak dikenal.

**Alat Shop**
- Alat boleh **tetap berjalan setelah panel ditutup** bila Anda izinkan, misalnya untuk timer dan hitungan panjang. Bisa dihentikan kapan saja.
- **Hitung Material** kini berbahasa Inggris juga.

**Lebih ringan**
- Sinkron Telegram yang besar dipecah: perubahan kecil hanya mengirim bagian yang berubah. Perbarui PC dan HP bersamaan.
- Jendela yang ditutup dilepas dari memori, dan inti aplikasi menunggu kejadian dari Windows, tidak lagi memeriksa terus-menerus.
- Cache foto berbatas dan Mode hemat, otomatis saat baterai 25% ke bawah.

**Perbaikan**
- Clipboard tidak merekam salinan yang ditandai rahasia oleh pengelola kata sandi.
- Versi HP di menu Pembaruan kembali muncul.
- Posisi pengambil warna di layar kedua dan mode gelap di beberapa alat Shop.

Perbarui semua komputer yang memakai Berbagi agar sambungannya terenkripsi.

---

**New**
- **AI assistant**: summarise, fix, translate, or ask about your clipboard, on-screen text, and images. Use a model on your PC (Ollama, LM Studio) or your own API key, encrypted on your PC.
- **Automation**: tidy Downloads, open a workspace at 08:00, or turn on Saver mode when the battery is low.
- **Remote from phone**: control music, volume, and slides. Interrupted uploads retry by themselves.
- **Shop reviews** through your GitHub account.
- **New tools**: ClearCut (background removal and ID photos), Station Cutter (KML/KMZ to AutoCAD, Excel, Google Maps), Repo Gallery, Logo Hub, MarketPulse.
- **LiteCap**: screen snip (Ctrl+Alt+G), copy text from the screen (Ctrl+Alt+T), and screen recording.
- **Network sharing**: chats, groups, profile photos, previews, and encrypted connections.
- **English and Indonesian**, including Shop tools.
- Native Windows notifications and customisable shortcuts.

**Safer**
- Google and Telegram bot tokens are now encrypted on your PC. Existing tokens are moved automatically.
- **Encrypted phone link**: people on the same Wi-Fi cannot read your photos, text, or remote commands. Scan the QR code once more after updating.
- The app interface refuses unknown scripts and internet addresses.

**Shop tools**
- Tools may **keep running after the panel closes** if you allow it, for example timers and long calculations. Stop them any time.
- **Material Calculator** is now available in English.

**Lighter**
- Large Telegram syncs are split, so a small change sends only the part that changed. Update PC and phone together.
- Closed windows are released from memory, and the core waits for Windows events instead of checking constantly.
- A bounded photo cache and Saver mode, automatic at 25% battery or less.

**Fixed**
- Clipboard history skips text marked private by password managers.
- Phone versions show again in Updates.
- Colour picker position on a second screen, and dark mode in some Shop tools.

Update every computer that uses Sharing so its connections are encrypted.
