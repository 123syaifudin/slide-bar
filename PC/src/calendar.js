"use strict";
/* =========================================================
   Kalender lengkap: navigasi bulan/tahun, libur nasional &
   cuti bersama (SKB 3 Menteri), tanggal Hijriah, pasaran Jawa,
   dan tugas per tanggal.
   ========================================================= */

const Cal = (() => {
  /* ---------- Libur nasional & cuti bersama (SKB 3 Menteri) ---------- */
  const L = "libur";
  const C = "cuti";
  const HOLIDAYS = {
    // 2026
    "2026-01-01": [L, "Tahun Baru 2026 Masehi"],
    "2026-01-16": [L, "Isra Mikraj Nabi Muhammad saw."],
    "2026-02-16": [C, "Cuti bersama Tahun Baru Imlek"],
    "2026-02-17": [L, "Tahun Baru Imlek 2577 Kongzili"],
    "2026-03-18": [C, "Cuti bersama Hari Suci Nyepi"],
    "2026-03-19": [L, "Hari Suci Nyepi (Tahun Baru Saka 1948)"],
    "2026-03-20": [C, "Cuti bersama Idulfitri 1447 H"],
    "2026-03-21": [L, "Idulfitri 1447 H"],
    "2026-03-22": [L, "Idulfitri 1447 H"],
    "2026-03-23": [C, "Cuti bersama Idulfitri 1447 H"],
    "2026-03-24": [C, "Cuti bersama Idulfitri 1447 H"],
    "2026-04-03": [L, "Wafat Yesus Kristus"],
    "2026-04-05": [L, "Kebangkitan Yesus Kristus (Paskah)"],
    "2026-05-01": [L, "Hari Buruh Internasional"],
    "2026-05-14": [L, "Kenaikan Yesus Kristus"],
    "2026-05-15": [C, "Cuti bersama Kenaikan Yesus Kristus"],
    "2026-05-27": [L, "Iduladha 1447 H"],
    "2026-05-28": [C, "Cuti bersama Iduladha 1447 H"],
    "2026-05-31": [L, "Hari Raya Waisak 2570 BE"],
    "2026-06-01": [L, "Hari Lahir Pancasila"],
    "2026-06-16": [L, "1 Muharam Tahun Baru Islam 1448 H"],
    "2026-08-17": [L, "Proklamasi Kemerdekaan"],
    "2026-08-25": [L, "Maulid Nabi Muhammad saw."],
    "2026-12-24": [C, "Cuti bersama Natal"],
    "2026-12-25": [L, "Kelahiran Yesus Kristus (Natal)"],
    // 2027
    "2027-01-01": [L, "Tahun Baru 2027 Masehi"],
    "2027-01-05": [L, "Isra Mikraj Nabi Muhammad saw."],
    "2027-02-05": [C, "Cuti bersama Tahun Baru Imlek"],
    "2027-02-06": [L, "Tahun Baru Imlek 2578 Kongzili"],
    "2027-03-08": [L, "Hari Suci Nyepi (Tahun Baru Saka 1949)"],
    "2027-03-09": [C, "Cuti bersama Idulfitri 1448 H"],
    "2027-03-10": [L, "Idulfitri 1448 H"],
    "2027-03-11": [L, "Idulfitri 1448 H"],
    "2027-03-12": [C, "Cuti bersama Idulfitri 1448 H"],
    "2027-03-15": [C, "Cuti bersama Idulfitri 1448 H"],
    "2027-03-25": [C, "Cuti bersama Wafat Yesus Kristus"],
    "2027-03-26": [L, "Wafat Yesus Kristus"],
    "2027-03-28": [L, "Kebangkitan Yesus Kristus (Paskah)"],
    "2027-05-01": [L, "Hari Buruh Internasional"],
    "2027-05-06": [L, "Kenaikan Yesus Kristus"],
    "2027-05-17": [L, "Iduladha 1448 H"],
    "2027-05-18": [C, "Cuti bersama Iduladha 1448 H"],
    "2027-05-19": [C, "Cuti bersama Waisak"],
    "2027-05-20": [L, "Hari Raya Waisak 2571 BE"],
    "2027-06-01": [L, "Hari Lahir Pancasila"],
    "2027-06-06": [L, "1 Muharam Tahun Baru Islam 1449 H"],
    "2027-08-15": [L, "Maulid Nabi Muhammad saw."],
    "2027-08-17": [L, "Proklamasi Kemerdekaan"],
    "2027-12-24": [C, "Cuti bersama Natal"],
    "2027-12-25": [L, "Kelahiran Yesus Kristus (Natal)"],
    "2027-12-26": [L, "Isra Mikraj Nabi Muhammad saw."],
  };
  const KNOWN_YEARS = new Set([2026, 2027]);
  // Tahun lain: hanya libur bertanggal tetap (libur keagamaan berubah tiap tahun)
  const FIXED = { "01-01": "Tahun Baru Masehi", "05-01": "Hari Buruh Internasional", "06-01": "Hari Lahir Pancasila", "08-17": "Proklamasi Kemerdekaan", "12-25": "Kelahiran Yesus Kristus (Natal)" };

  const pad = (n) => String(n).padStart(2, "0");
  const key = (d) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  function holiday(d) {
    const k = key(d);
    const h = HOLIDAYS[k];
    if (h) return { type: h[0], name: h[1] };
    if (!KNOWN_YEARS.has(d.getFullYear())) {
      const f = FIXED[k.slice(5)];
      if (f) return { type: L, name: f };
    }
    return null;
  }

  /* ---------- Pasaran Jawa (17 Agustus 1945 = Jumat Legi) ---------- */
  const PASARAN = ["Legi", "Pahing", "Pon", "Wage", "Kliwon"];
  const ANCHOR = Date.UTC(1945, 7, 17);
  function pasaran(d) {
    const days = Math.round((Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) - ANCHOR) / 864e5);
    return PASARAN[((days % 5) + 5) % 5];
  }

  /* ---------- Hijriah (perkiraan Umm al-Qura; penetapan resmi bisa beda ±1 hari) ---------- */
  const HMONTHS = ["Muharam", "Safar", "Rabiulawal", "Rabiulakhir", "Jumadilawal", "Jumadilakhir", "Rajab", "Syakban", "Ramadan", "Syawal", "Zulkaidah", "Zulhijah"];
  let hfmt = null;
  try {
    hfmt = new Intl.DateTimeFormat("en-u-ca-islamic-umalqura-nu-latn", { day: "numeric", month: "numeric", year: "numeric" });
  } catch (_) {}
  function hijri(d) {
    if (!hfmt) return null;
    const p = Object.fromEntries(hfmt.formatToParts(d).map((x) => [x.type, x.value]));
    const day = Number(p.day);
    const month = Number(p.month);
    const year = Number(String(p.year).replace(/\D/g, ""));
    if (!day || !month) return null;
    return { day, month, year, text: `${day} ${HMONTHS[month - 1]} ${year} H` };
  }

  const MONTHS = ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus", "September", "Oktober", "November", "Desember"].map((x) => (typeof SB !== "undefined" ? SB.tr(x) : x));
  const DAYS = ["Minggu", "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu"].map((x) => (typeof SB !== "undefined" ? SB.tr(x) : x));
  const WD = ["Sen", "Sel", "Rab", "Kam", "Jum", "Sab", "Min"];
  const sameDay = (a, b) => a && b && a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

  function longDate(d) {
    return `${DAYS[d.getDay()]}, ${d.getDate()} ${MONTHS[d.getMonth()]} ${d.getFullYear()}`;
  }
  function subLine(d, opt = {}) {
    const parts = [];
    if (opt.pasaran !== false) parts.push(DAYS[d.getDay()] + " " + pasaran(d));
    const h = opt.hijri !== false ? hijri(d) : null;
    if (h) parts.push(h.text);
    return parts.join(" · ");
  }

  /**
   * Gambar kalender ke `el`.
   * view: { y, m, selected: Date }  ·  opt: { hijri, pasaran, marks(dateKey)→{n, late}, onSelect(d), onChange(view) }
   */
  function render(el, view, opt = {}) {
    const today = new Date();
    const first = new Date(view.y, view.m, 1);
    const lead = (first.getDay() + 6) % 7; // Senin = kolom pertama
    const start = new Date(view.y, view.m, 1 - lead);
    const isCurrent = view.y === today.getFullYear() && view.m === today.getMonth();
    let h = `<div class="cx-head">
      <button class="cx-nav" data-nav="-1" title="Bulan sebelumnya"><svg viewBox="0 0 24 24"><path d="M15 6l-6 6 6 6"/></svg></button>
      <button class="cx-title" title="Pilih bulan & tahun"><b>${MONTHS[view.m]}</b> ${view.y}</button>
      <button class="cx-nav" data-nav="1" title="Bulan berikutnya"><svg viewBox="0 0 24 24"><path d="M9 6l6 6-6 6"/></svg></button>
      <button class="cx-today ${isCurrent && sameDay(view.selected, today) ? "off" : ""}">Hari ini</button>
    </div><div class="cx-grid">`;
    WD.forEach((w, i) => (h += `<span class="cx-wd${i >= 5 ? " wk" : ""}">${w}</span>`));
    for (let i = 0; i < 42; i++) {
      const d = new Date(start.getFullYear(), start.getMonth(), start.getDate() + i);
      const k = key(d);
      const hol = holiday(d);
      const other = d.getMonth() !== view.m;
      const col = i % 7;
      const mk = opt.marks ? opt.marks(k) : null;
      const cls = ["cx-d", other && "other", sameDay(d, today) && "today", sameDay(d, view.selected) && "sel", hol && (hol.type === L ? "hol" : "cuti"), col === 6 && "sun", col === 5 && "sat"].filter(Boolean).join(" ");
      let sub = "";
      if (opt.pasaran !== false) sub += pasaran(d).slice(0, 2);
      if (opt.hijri !== false) {
        const hj = hijri(d);
        if (hj) sub += (sub ? " " : "") + hj.day;
      }
      const title = [longDate(d), subLine(d, opt), hol ? hol.name : ""].filter(Boolean).join("\n");
      h += `<button class="${cls}" data-k="${k}" title="${esc(title)}"><span class="n">${d.getDate()}</span>${sub ? `<span class="s">${sub}</span>` : ""}${mk && mk.n ? `<i class="dot${mk.late ? " late" : ""}"></i>` : ""}</button>`;
    }
    h += `</div>`;
    el.innerHTML = h;

    const go = (y, m) => {
      const nv = { ...view, y, m };
      if (m < 0) Object.assign(nv, { y: y - 1, m: 11 });
      if (m > 11) Object.assign(nv, { y: y + 1, m: 0 });
      el.classList.remove("slide-l", "slide-r");
      void el.offsetWidth;
      el.classList.add(nv.y * 12 + nv.m > view.y * 12 + view.m ? "slide-r" : "slide-l");
      opt.onChange && opt.onChange(nv);
    };
    el.querySelectorAll("[data-nav]").forEach((b) => b.addEventListener("click", () => go(view.y, view.m + Number(b.dataset.nav))));
    el.querySelector(".cx-today").addEventListener("click", () => {
      const t = new Date();
      opt.onChange && opt.onChange({ y: t.getFullYear(), m: t.getMonth(), selected: t });
      opt.onSelect && opt.onSelect(t);
    });
    el.querySelectorAll(".cx-d").forEach((b) =>
      b.addEventListener("click", () => {
        const [y, m, d] = b.dataset.k.split("-").map(Number);
        const date = new Date(y, m - 1, d);
        if (m - 1 !== view.m) opt.onChange && opt.onChange({ ...view, y, m: m - 1, selected: date });
        opt.onSelect && opt.onSelect(date);
      })
    );
    el.querySelector(".cx-head").addEventListener(
      "wheel",
      (e) => {
        e.preventDefault();
        e.stopPropagation();
        go(view.y, view.m + (e.deltaY > 0 ? 1 : -1));
      },
      { passive: false }
    );
    el.querySelector(".cx-title").addEventListener("click", () => openPicker(el, view, opt, go));
  }

  /** Pilih bulan & tahun dengan cepat */
  function openPicker(el, view, opt, go) {
    let y = view.y;
    const p = document.createElement("div");
    p.className = "cx-pick";
    const draw = () => {
      p.innerHTML = `<div class="cp-head"><button data-y="-1">‹</button><b>${y}</b><button data-y="1">›</button></div><div class="cp-grid">${MONTHS.map(
        (m, i) => `<button data-m="${i}" class="${i === view.m && y === view.y ? "on" : ""}">${m.slice(0, 3)}</button>`
      ).join("")}</div>`;
      p.querySelectorAll("[data-y]").forEach((b) =>
        b.addEventListener("click", (e) => {
          e.stopPropagation();
          y += Number(b.dataset.y);
          draw();
        })
      );
      p.querySelectorAll("[data-m]").forEach((b) =>
        b.addEventListener("click", (e) => {
          e.stopPropagation();
          p.remove();
          go(y, Number(b.dataset.m));
        })
      );
    };
    draw();
    el.append(p);
    setTimeout(() => {
      const off = (e) => {
        if (!p.contains(e.target)) {
          p.remove();
          document.removeEventListener("mousedown", off);
        }
      };
      document.addEventListener("mousedown", off);
    });
  }

  /** Tugas yang jatuh pada tanggal tertentu (due atau pengingat). */
  function todosOn(todos, k) {
    return todos.filter((t) => !t.deleted && (t.due === k || (t.remindAt && key(new Date(t.remindAt)) === k)));
  }
  function marksFor(todos) {
    const map = {};
    const now = Date.now();
    for (const t of todos) {
      if (t.deleted || t.done) continue;
      const ks = new Set();
      if (t.due) ks.add(t.due);
      if (t.remindAt) ks.add(key(new Date(t.remindAt)));
      ks.forEach((k) => {
        map[k] = map[k] || { n: 0, late: false };
        map[k].n++;
        if (t.remindAt && t.remindAt < now) map[k].late = true;
      });
    }
    return (k) => map[k];
  }

  return { render, holiday, pasaran, hijri, key, longDate, subLine, todosOn, marksFor, MONTHS, DAYS, HOLIDAYS };
})();

if (typeof module !== "undefined") module.exports = Cal;
