"use strict";
/* =========================================================
   DeckCraft — pemilih tanggal & jam bawaan (tanpa popup sistem)
   Pemilih bawaan browser (input datetime-local) membuka jendela
   popup tersendiri dan membuat panel tertutup sebelum jadwal
   sempat dipilih. Pemilih ini digambar di dalam panel.
   ========================================================= */

const SchedulePicker = (() => {
  const BULAN = ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus", "September", "Oktober", "November", "Desember"].map((x) => (typeof SB !== "undefined" ? SB.tr(x) : x));
  const HARI = ["Sen", "Sel", "Rab", "Kam", "Jum", "Sab", "Min"].map((x) => (typeof SB !== "undefined" ? SB.tr(x) : x));
  const pad = (n) => String(n).padStart(2, "0");

  /** Gabungkan tanggal (tengah malam) dengan jam & menit. */
  function compose(day, h, m) {
    return new Date(day.getFullYear(), day.getMonth(), day.getDate(), h, m, 0, 0).getTime();
  }
  /** Tanggal pertama pada kisi bulan (Senin pekan pertama). */
  function gridStart(year, month) {
    const first = new Date(year, month, 1);
    const lead = (first.getDay() + 6) % 7;
    return new Date(year, month, 1 - lead);
  }

  /**
   * Pasang pemilih di `host`. `value` = waktu awal (ms) atau 0.
   * `onPick(ms)` dipanggil saat "Simpan"; tanggal yang sudah lewat ditolak.
   */
  function mount(host, { value = 0, onPick, onCancel, now = () => Date.now() } = {}) {
    const start = new Date(value || now() + 3600e3);
    let day = new Date(start.getFullYear(), start.getMonth(), start.getDate());
    let h = start.getHours();
    let m = Math.round(start.getMinutes() / 5) * 5;
    if (m === 60) (m = 0), (h = (h + 1) % 24);
    let view = new Date(day.getFullYear(), day.getMonth(), 1);

    const root = document.createElement("div");
    root.className = "sp";
    host.replaceChildren(root);

    function draw() {
      const today = new Date(now());
      const todayMid = new Date(today.getFullYear(), today.getMonth(), today.getDate()).getTime();
      const g = gridStart(view.getFullYear(), view.getMonth());
      let cells = "";
      for (let i = 0; i < 42; i++) {
        const d = new Date(g.getFullYear(), g.getMonth(), g.getDate() + i);
        const mid = d.getTime();
        const cls = ["sp-d"];
        if (d.getMonth() !== view.getMonth()) cls.push("out");
        if (mid === todayMid) cls.push("today");
        if (mid === day.getTime()) cls.push("sel");
        const past = mid < todayMid;
        if (past) cls.push("past");
        cells += `<button type="button" class="${cls.join(" ")}" data-t="${mid}" ${past ? "disabled" : ""}>${d.getDate()}</button>`;
      }
      const label = `${day.getDate()} ${BULAN[day.getMonth()]} ${day.getFullYear()}, ${pad(h)}${typeof SB !== "undefined" && SB.DEC === "." ? ":" : "."}${pad(m)}`;
      root.innerHTML = `
        <div class="sp-nav">
          <button type="button" class="sp-n" data-nav="-1" aria-label="Bulan sebelumnya">‹</button>
          <b>${BULAN[view.getMonth()]} ${view.getFullYear()}</b>
          <button type="button" class="sp-n" data-nav="1" aria-label="Bulan berikutnya">›</button>
        </div>
        <div class="sp-wk">${HARI.map((x) => `<span>${x}</span>`).join("")}</div>
        <div class="sp-grid">${cells}</div>
        <div class="sp-time">
          <span>Jam</span>
          <div class="sp-step"><button type="button" data-h="-1" aria-label="Kurangi jam">−</button><output>${pad(h)}</output><button type="button" data-h="1" aria-label="Tambah jam">+</button></div>
          <span>:</span>
          <div class="sp-step"><button type="button" data-m="-5" aria-label="Kurangi menit">−</button><output>${pad(m)}</output><button type="button" data-m="5" aria-label="Tambah menit">+</button></div>
        </div>
        <div class="sp-foot"><span class="sp-sum">${label}</span><button type="button" class="sp-cancel">Batal</button><button type="button" class="sp-ok">Simpan</button></div>`;
    }

    root.addEventListener("click", (e) => {
      const b = e.target.closest("button");
      if (!b) return;
      e.stopPropagation();
      if (b.dataset.nav) {
        view = new Date(view.getFullYear(), view.getMonth() + Number(b.dataset.nav), 1);
      } else if (b.dataset.t) {
        day = new Date(Number(b.dataset.t));
        if (day.getMonth() !== view.getMonth()) view = new Date(day.getFullYear(), day.getMonth(), 1);
      } else if (b.dataset.h) {
        h = (h + Number(b.dataset.h) + 24) % 24;
      } else if (b.dataset.m) {
        m += Number(b.dataset.m);
        if (m >= 60) (m -= 60), (h = (h + 1) % 24);
        if (m < 0) (m += 60), (h = (h + 23) % 24);
      } else if (b.classList.contains("sp-cancel")) {
        return onCancel && onCancel();
      } else if (b.classList.contains("sp-ok")) {
        const at = compose(day, h, m);
        if (at <= now()) {
          const sum = root.querySelector(".sp-sum");
          sum.textContent = "Pilih waktu yang akan datang";
          sum.classList.add("bad");
          return;
        }
        return onPick && onPick(at);
      }
      draw();
    });
    draw();
    return root;
  }

  return { mount, compose, gridStart };
})();
if (typeof module !== "undefined") module.exports = SchedulePicker;
