"use strict";
/* Template uraian pekerjaan konstruksi — muncul sebagai saran saat mengetik.
   Pekerjaan yang belum ada otomatis ditambahkan ke daftar pribadi. */
const WORK_TEMPLATES = {
  "Persiapan": [
    "Pembersihan lahan", "Pengukuran dan pemasangan bowplank", "Pemasangan papan nama proyek", "Pembuatan direksi keet / gudang",
    "Mobilisasi alat dan material", "Demobilisasi", "Pembongkaran bangunan lama", "Pembuatan pagar sementara", "Pengadaan air kerja dan listrik kerja",
    "Uitzet / pematokan", "Pembersihan akhir lokasi",
  ],
  "Tanah": [
    "Galian tanah pondasi", "Galian tanah sloof", "Galian tanah saluran", "Urugan pasir bawah pondasi", "Urugan pasir bawah lantai",
    "Urugan tanah kembali", "Urugan tanah peninggian lantai", "Urugan sirtu", "Pemadatan tanah", "Buang tanah hasil galian",
  ],
  "Pondasi": [
    "Lantai kerja beton", "Aanstamping batu kosong", "Pasangan pondasi batu kali", "Pembesian footplat", "Bekisting footplat",
    "Pengecoran footplat", "Pemancangan tiang pancang / minipile", "Pengeboran bore pile", "Pengecoran bore pile", "Pembesian pile cap",
    "Pengecoran pile cap", "Pembesian sloof", "Bekisting sloof", "Pengecoran sloof",
  ],
  "Struktur beton": [
    "Pembesian kolom", "Bekisting kolom", "Pengecoran kolom", "Pembesian balok", "Bekisting balok", "Pengecoran balok",
    "Pembesian plat lantai", "Bekisting plat lantai", "Pengecoran plat lantai", "Pembesian ring balok", "Pengecoran ring balok",
    "Pembesian tangga", "Pengecoran tangga", "Pembongkaran bekisting", "Perawatan beton (curing)", "Pengecoran kolom praktis",
    "Pengecoran balok latei", "Pemasangan scaffolding",
  ],
  "Dinding": [
    "Pasangan bata merah", "Pasangan bata ringan (hebel)", "Pasangan batako", "Plesteran dinding", "Acian dinding",
    "Plesteran trasram", "Pasangan roster", "Pasangan dinding partisi gypsum", "Pasangan GRC / kalsiboard",
  ],
  "Atap": [
    "Pemasangan rangka atap baja ringan", "Pemasangan rangka atap kayu", "Pemasangan reng", "Pemasangan penutup atap genteng",
    "Pemasangan penutup atap spandek", "Pemasangan genteng metal", "Pemasangan nok / bubungan", "Pemasangan talang",
    "Pemasangan lisplang", "Pemasangan aluminium foil", "Pemasangan kanopi",
  ],
  "Kusen, pintu & jendela": [
    "Pemasangan kusen pintu", "Pemasangan kusen jendela", "Pemasangan daun pintu", "Pemasangan daun jendela", "Pemasangan kusen aluminium",
    "Pemasangan kaca", "Pemasangan kunci dan engsel", "Pemasangan teralis", "Pemasangan rolling door", "Pemasangan pintu besi / harmonika",
  ],
  "Plafon": [
    "Pemasangan rangka plafon hollow", "Pemasangan plafon gypsum", "Pemasangan plafon GRC", "Pemasangan plafon PVC",
    "Pemasangan list plafon", "Kompon dan finishing plafon",
  ],
  "Lantai": [
    "Pemasangan keramik lantai", "Pemasangan granit lantai", "Pemasangan keramik dinding KM/WC", "Pemasangan plint",
    "Screeding lantai", "Pemasangan lantai vinyl / SPC", "Pemasangan homogenous tile", "Pengecoran lantai rabat",
  ],
  "Sanitasi & plumbing": [
    "Pemasangan closet", "Pemasangan wastafel", "Pemasangan floor drain", "Pemasangan kran air", "Instalasi pipa air bersih",
    "Instalasi pipa air kotor", "Pembuatan septictank", "Pembuatan sumur resapan", "Pemasangan tandon air", "Pemasangan pompa air",
    "Pembuatan bak kontrol",
  ],
  "Listrik": [
    "Instalasi titik lampu", "Instalasi stop kontak", "Instalasi saklar", "Pemasangan panel listrik / MCB", "Penarikan kabel",
    "Pemasangan armatur lampu", "Pemasangan penangkal petir", "Instalasi AC",
  ],
  "Pengecatan & finishing": [
    "Pengecatan dinding interior", "Pengecatan dinding eksterior", "Pengecatan plafon", "Pengecatan kusen dan pintu",
    "Pengecatan besi / meni", "Plamir dinding", "Pelapisan waterproofing", "Pemasangan wallpaper", "Pembersihan akhir",
  ],
  "Paving": [
    "Pembentukan badan jalan / grading", "Urugan sirtu lapis pondasi", "Pemadatan lapis pondasi dengan stamper", "Pemadatan dengan vibro roller",
    "Hamparan pasir alas paving", "Pemasangan paving block", "Pemasangan paving block K-300 tebal 6 cm", "Pemasangan paving block K-300 tebal 8 cm",
    "Pemasangan kanstin / kansteen", "Pengecoran kanstin", "Pengisian pasir nat paving", "Pemadatan paving dengan plate compactor",
    "Pemotongan paving tepi", "Pemasangan grass block",
  ],
  "Saluran & U-ditch": [
    "Galian tanah saluran", "Lantai kerja saluran", "Pemasangan U-ditch precast", "Pemasangan U-ditch 30x30", "Pemasangan U-ditch 40x40",
    "Pemasangan U-ditch 50x50", "Pemasangan U-ditch 60x60", "Pemasangan cover U-ditch", "Pemasangan box culvert", "Pasangan batu kali saluran",
    "Plesteran saluran", "Pengecoran saluran beton", "Pemasangan gorong-gorong / buis beton", "Pemasangan grill / tutup saluran",
    "Urugan kembali samping saluran", "Normalisasi saluran",
  ],
  "Jalan": [
    "Pengecoran rabat beton", "Pengecoran jalan beton K-250", "Pemasangan wiremesh", "Pemasangan dowel dan tie bar", "Pemotongan sambungan beton (cutting)",
    "Lapis pondasi agregat kelas A", "Lapis pondasi agregat kelas B", "Prime coat", "Tack coat", "Penghamparan aspal hotmix AC-WC",
    "Penghamparan aspal AC-BC", "Lapen (lapis penetrasi)", "Pemadatan aspal tandem roller", "Pengecatan marka jalan", "Pemasangan rambu",
  ],
  "Talud & plengsengan": [
    "Galian tanah talud", "Pasangan batu kali talud", "Pasangan plengsengan", "Plesteran talud", "Siaran talud", "Pemasangan pipa suling-suling",
    "Pengecoran dinding penahan tanah", "Pemasangan bronjong", "Pembesian dinding penahan tanah",
  ],
  "Pagar & lain-lain": [
    "Pasangan pagar bata", "Pemasangan pagar BRC", "Pemasangan pagar besi", "Pemasangan pintu gerbang", "Pembuatan pos jaga",
    "Pembuatan taman / landscape", "Penanaman rumput", "Pemasangan lampu jalan / PJU", "Pembuatan tiang bendera",
  ],
};
