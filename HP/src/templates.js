"use strict";
/* Saran uraian pekerjaan untuk laporan kunjungan (Catatan Lapangan di HP).
   Dipakai app.js → workPool(): { kategori: [uraian, ...] }.
   Mau menambah? Cukup tambahkan teks di daftar; atau ketik sendiri di laporan — pekerjaan baru
   otomatis diingat ("Tambahan Anda"). */
const WORK_TEMPLATES = {
  Persiapan: ["Pembersihan lokasi", "Pengukuran dan pemasangan bowplank", "Pemasangan papan nama proyek", "Mobilisasi alat dan material", "Pembuatan direksi keet dan gudang", "Pemasangan pagar pengaman proyek", "Pemasangan rambu K3", "Pengadaan air dan listrik kerja"],
  Tanah: ["Galian tanah pondasi", "Galian tanah saluran", "Urugan tanah kembali", "Urugan pasir bawah pondasi", "Urugan pasir bawah lantai", "Pemadatan tanah", "Pembuangan sisa galian", "Pengurugan tanah dengan tanah datang"],
  Pondasi: ["Pemasangan aanstamping batu kali", "Pemasangan pondasi batu kali", "Pemasangan lantai kerja", "Pembesian pondasi footplate", "Pengecoran footplate", "Pembuatan sloof", "Pembesian sloof", "Pengecoran sloof", "Pemasangan bekisting sloof"],
  Beton: ["Pembesian kolom", "Pemasangan bekisting kolom", "Pengecoran kolom", "Pembesian balok", "Pemasangan bekisting balok", "Pengecoran balok", "Pembesian plat lantai", "Pengecoran plat lantai", "Pembongkaran bekisting", "Perawatan beton (curing)", "Pembuatan ring balok", "Pengecoran ring balok", "Pembuatan kolom praktis", "Pengecoran rabat beton"],
  Dinding: ["Pemasangan bata merah", "Pemasangan bata ringan", "Pemasangan batako", "Plesteran dinding", "Plesteran trasram", "Acian dinding", "Pemasangan kusen pintu", "Pemasangan kusen jendela", "Pemasangan angkur dinding", "Pekerjaan roster"],
  Lantai: ["Pemasangan keramik lantai", "Pemasangan keramik dinding kamar mandi", "Pemasangan granit", "Pemasangan plint keramik", "Screed lantai", "Pengecoran lantai kerja", "Pemasangan paving block", "Pemasangan kanstin", "Pembuatan perkerasan beton"],
  Atap: ["Pemasangan kuda-kuda baja ringan", "Pemasangan kuda-kuda kayu", "Pemasangan gording", "Pemasangan reng dan usuk", "Pemasangan genteng", "Pemasangan atap spandek", "Pemasangan nok atap", "Pemasangan listplank", "Pemasangan talang", "Pemasangan plafon gypsum", "Pemasangan plafon PVC", "Pemasangan rangka plafon hollow", "Perbaikan atap bocor"],
  Pengecatan: ["Pengecatan dinding dalam", "Pengecatan dinding luar", "Pengecatan plafon", "Pengecatan kusen dan pintu", "Pemasangan cat dasar (plamir)", "Pengecatan pagar", "Pengecatan lantai kerja"],
  "Pintu & jendela": ["Pemasangan daun pintu", "Pemasangan daun jendela", "Pemasangan kaca", "Pemasangan kunci dan engsel", "Pemasangan teralis jendela", "Pemasangan rolling door"],
  "Mekanikal & elektrikal": ["Instalasi pipa air bersih", "Instalasi pipa air kotor", "Pemasangan kloset", "Pemasangan wastafel", "Pemasangan kran air", "Pemasangan septic tank", "Pembuatan sumur resapan", "Instalasi listrik (kabel dan saklar)", "Pemasangan stop kontak", "Pemasangan lampu", "Pemasangan panel listrik", "Pemasangan grounding"],
  "Jalan & saluran": ["Pembersihan dan perataan badan jalan", "Pemasangan lapis pondasi agregat", "Pengecoran rigid beton jalan", "Pemasangan wiremesh", "Pemasangan paving block jalan", "Pembuatan saluran U-ditch", "Pemasangan U-ditch precast", "Pemasangan penutup saluran (cover)", "Pemasangan gorong-gorong", "Pembuatan bahu jalan", "Pengaspalan (hotmix)", "Pemasangan marka jalan", "Pemasangan rambu lalu lintas"],
  "Taman & lingkungan": ["Penanaman pohon", "Penanaman rumput", "Pembuatan taman", "Pemasangan pagar tembok", "Pemasangan pagar BRC", "Pemasangan gapura", "Pembersihan akhir lokasi"],
  Pembongkaran: ["Pembongkaran atap lama", "Pembongkaran plafon lama", "Pembongkaran dinding", "Pembongkaran lantai", "Pembongkaran kusen lama", "Pengangkutan puing"],
  Penyelesaian: ["Pemeriksaan hasil pekerjaan (punch list)", "Perbaikan pekerjaan yang kurang", "Pembersihan akhir", "Serah terima pekerjaan (PHO)", "Dokumentasi akhir (foto 100%)"],
};

/* Template catatan: {tanggal} diganti hari ini. Menambah? Tambahkan satu entri di daftar. */
const NOTE_TEMPLATES = [
  { n: "Rapat", t: "RAPAT — {tanggal}\nPeserta:\n\nAgenda:\n1. \n\nKeputusan:\n- \n\nTindak lanjut (siapa • apa • kapan):\n- " },
  { n: "Laporan harian", t: "LAPORAN HARIAN — {tanggal}\nCuaca:\nTenaga kerja:\n\nPekerjaan hari ini:\n- \n\nMaterial masuk:\n- \n\nKendala:\n- \n\nRencana besok:\n- " },
  { n: "Checklist K3", t: "CHECKLIST K3 — {tanggal}\n[ ] Helm & sepatu pengaman dipakai\n[ ] Rompi & sarung tangan tersedia\n[ ] Area kerja rapi dan bersih\n[ ] Perancah / tangga aman\n[ ] Kabel listrik tidak terkelupas\n[ ] P3K tersedia\n[ ] Rambu K3 terpasang\nCatatan: " },
  { n: "Berita acara singkat", t: "BERITA ACARA — {tanggal}\nPekerjaan:\nLokasi:\nPihak yang hadir:\n\nHasil pemeriksaan:\n- \n\nKesimpulan:\n" },
  { n: "Daftar belanja material", t: "BELANJA MATERIAL — {tanggal}\n- Semen: \n- Pasir: \n- Besi: \n- Cat: \n\nToko / harga:\n" },
  { n: "Ide / rencana", t: "IDE — {tanggal}\nMasalah:\n\nIde:\n\nLangkah pertama:\n" },
];
const fillTpl = (t) => t.replace(/\{tanggal\}/g, new Date().toLocaleDateString("id-ID", { weekday: "long", day: "numeric", month: "long", year: "numeric" }));
