"use strict";
/* Template catatan: {tanggal} diganti hari ini. Menambah? Tambahkan satu entri di daftar. */
const NOTE_TEMPLATES = [
  { n: "Rapat", t: "RAPAT — {tanggal}\nPeserta:\n\nAgenda:\n1. \n\nKeputusan:\n- \n\nTindak lanjut (siapa • apa • kapan):\n- " },
  { n: "Laporan harian", t: "LAPORAN HARIAN — {tanggal}\nCuaca:\nTenaga kerja:\n\nPekerjaan hari ini:\n- \n\nMaterial masuk:\n- \n\nKendala:\n- \n\nRencana besok:\n- " },
  { n: "Checklist K3", t: "CHECKLIST K3 — {tanggal}\n[ ] Helm & sepatu pengaman dipakai\n[ ] Rompi & sarung tangan tersedia\n[ ] Area kerja rapi dan bersih\n[ ] Perancah / tangga aman\n[ ] Kabel listrik tidak terkelupas\n[ ] P3K tersedia\n[ ] Rambu K3 terpasang\nCatatan: " },
  { n: "Berita acara singkat", t: "BERITA ACARA — {tanggal}\nPekerjaan:\nLokasi:\nPihak yang hadir:\n\nHasil pemeriksaan:\n- \n\nKesimpulan:\n" },
  { n: "Daftar belanja material", t: "BELANJA MATERIAL — {tanggal}\n- Semen: \n- Pasir: \n- Besi: \n- Cat: \n\nToko / harga:\n" },
  { n: "Ide / rencana", t: "IDE — {tanggal}\nMasalah:\n\nIde:\n\nLangkah pertama:\n" },
];
const fillTpl = (t) => t.replace(/\{tanggal\}/g, new Date().toLocaleDateString(SB.locale(), { weekday: "long", day: "numeric", month: "long", year: "numeric" }));

/* Tombol template di widget Catatan (bar) */
(() => {
  const note = document.getElementById("note");
  const bar = document.querySelector("#w-note .note-btns");
  if (!note || !bar) return;
  const b = document.createElement("button");
  b.id = "note-tpl";
  b.title = "Sisipkan template catatan";
  b.innerHTML = '<svg viewBox="0 0 24 24"><path d="M14 3v4a1 1 0 0 0 1 1h4"/><path d="M17 21H7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h7l5 5v11a2 2 0 0 1-2 2z"/><path d="M12 11v6M9 14h6"/></svg>';
  bar.prepend(b);
  b.addEventListener("click", (e) => {
    e.stopPropagation();
    const ctx = document.getElementById("ctx");
    ctx.replaceChildren();
    for (const t of NOTE_TEMPLATES) {
      const it = document.createElement("button");
      it.textContent = t.n;
      it.addEventListener("click", () => {
        note.value = (note.value ? note.value.replace(/\s+$/, "") + "\n\n" : "") + fillTpl(t.t);
        note.dispatchEvent(new Event("input", { bubbles: true }));
        note.focus();
        ctx.classList.remove("on");
      });
      ctx.append(it);
    }
    const r = b.getBoundingClientRect();
    ctx.style.left = Math.max(8, Math.min(r.left, innerWidth - 210)) + "px";
    ctx.style.top = r.bottom + 4 + "px";
    ctx.classList.add("on");
  });
})();
