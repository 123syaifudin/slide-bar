"use strict";
/* =========================================================
   DeckCraft — Developer: profil pembuat & daftar top donatur
   Data: Donasi/donatur.json di GitHub (diperbarui otomatis dari Trakteer
   oleh GitHub Actions). Semua teks dari luar di-escape sebelum tampil.
   ========================================================= */

const DevTool = (() => {
  const { invoke, esc, $, el, toast } = SB;
  const view = () => $('.view[data-view="dev"]');

  /** Profil cadangan bila data belum pernah termuat (mis. pertama kali & offline). */
  const FALLBACK = {
    profil: {
      nama: "Misterx",
      peran: "Pengembang DeckCraft · XYZ Institut",
      bio: "Orang yang senang terus belajar dan berkembang.",
      github: "123syaifudin",
      donasi: "",
      ajakan: "",
      tautan: [
        { label: "GitHub", url: "https://github.com/123syaifudin" },
        { label: "Website", url: "https://www.misterx.web.id" },
      ],
    },
    top: [],
    terbaru: [],
    total: 0,
    donatur: 0,
    diperbarui: "",
  };

  let data = null;
  let err = "";
  let busy = false;
  let showAll = false;

  const rp = (n) => "Rp" + Math.round(Number(n) || 0).toLocaleString(SB.locale());
  const BULAN = ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des"].map((x) => (typeof SB !== "undefined" ? SB.tr(x) : x));
  function tgl(s) {
    const d = new Date(s);
    if (!s || isNaN(d)) return "";
    return `${d.getDate()} ${BULAN[d.getMonth()]} ${d.getFullYear()}`;
  }
  function lalu(s) {
    const d = new Date(s);
    if (!s || isNaN(d)) return "";
    const m = Math.round((Date.now() - d) / 6e4);
    if (m < 2) return "baru saja";
    if (m < 60) return `${m} menit lalu`;
    if (m < 1440) return `${Math.round(m / 60)} jam lalu`;
    return tgl(s);
  }
  const initials = (n) => (String(n || "?").trim().split(/\s+/).slice(0, 2).map((w) => w[0]).join("") || "?").toUpperCase();
  /** Hanya tautan https yang dibuka (pengecekan kedua setelah Rust). */
  const open = (u) => /^https:\/\/[^\s"<>\\]+$/.test(u || "") && invoke("open_item", { path: u }).catch((e) => toast(String(e)));

  async function load(force) {
    if (busy) return;
    busy = true;
    err = "";
    render();
    try {
      data = await invoke("dev_info", { force: !!force });
    } catch (e) {
      err = String(e);
    }
    busy = false;
    render();
    if (force && !err && !(data && data.offline)) toast("Daftar donatur diperbarui");
  }

  function show() {
    if (!data && !busy) load(false);
    else render();
  }

  function avatar(p) {
    const box = el("div", "dv-av");
    box.textContent = initials(p.nama);
    if (p.github) {
      const img = new Image();
      img.alt = "";
      img.referrerPolicy = "no-referrer";
      img.onload = () => box.replaceChildren(img);
      img.src = `https://github.com/${encodeURIComponent(p.github)}.png?size=160`;
    }
    return box;
  }

  function render() {
    const v = view();
    if (!v) return;
    const d = data || FALLBACK;
    const p = d.profil || FALLBACK.profil;
    v.replaceChildren();
    v.append(el("header", "vh", `<h1>Developer</h1><span class="vh-meta">Profil & donatur</span>`));
    const body = el("div", "tool-body dv");
    v.append(body);

    /* Profil */
    const card = el("div", "dv-card dv-prof");
    card.append(avatar(p));
    const info = el("div", "dv-info", `<b>${esc(p.nama || "Developer")}</b>${p.peran ? `<span>${esc(p.peran)}</span>` : ""}`);
    card.append(info);
    body.append(card);
    if (p.bio) body.append(el("p", "dv-bio", esc(p.bio)));
    const links = (p.tautan || []).filter((l) => l && l.url);
    if (links.length) {
      const row = el("div", "dv-links");
      for (const l of links) {
        const b = el("button", "pill-btn", `${esc(l.label)} ↗`);
        b.title = l.url;
        b.addEventListener("click", () => open(l.url));
        row.append(b);
      }
      body.append(row);
    }

    /* Ajakan donasi */
    const don = el("div", "dv-card dv-don");
    don.innerHTML = `<div class="dv-don-t"><span class="dv-heart">♥</span><b>Dukung DeckCraft</b></div>
      <p>${esc(p.ajakan || "DeckCraft gratis. Dukunganmu membantu pengembangan terus berjalan.")}</p>`;
    const go = el("button", "dv-go", p.donasi ? "Traktir lewat Trakteer ↗" : "Halaman donasi segera hadir");
    go.disabled = !p.donasi;
    go.addEventListener("click", () => open(p.donasi));
    don.append(go);
    body.append(don);

    /* Ringkasan */
    body.append(
      el("div", "dv-stats", `<div><b>${rp(d.total)}</b><span>terkumpul</span></div><div><b>${(Number(d.donatur) || 0).toLocaleString(SB.locale())}</b><span>donatur</span></div>`)
    );

    /* Top donatur */
    const head = el("div", "sub-head", `<span>Top donatur</span>`);
    const ref = el("button", "link", busy ? "Memuat…" : "Muat ulang");
    ref.disabled = busy;
    ref.addEventListener("click", () => load(true));
    head.append(ref);
    body.append(head);

    const list = el("div", "dv-list");
    const top = d.top || [];
    if (!data && busy) list.innerHTML = `<div class="ln-empty"><span class="ln-spin"></span> Memuat dari GitHub…</div>`;
    else if (!top.length) list.innerHTML = `<div class="dv-empty">${err ? esc(err) : "Belum ada donatur. Jadilah yang pertama!"}</div>`;
    else {
      const shown = showAll ? top : top.slice(0, 10);
      shown.forEach((x, i) => {
        const r = el("div", "dv-row" + (i < 3 ? ` dv-r${i + 1}` : ""));
        const kali = Number(x.kali) || 0;
        r.innerHTML = `<span class="dv-rank">${i + 1}</span><span class="dv-name"><b>${esc(x.nama)}</b>${kali > 1 ? `<small>${kali}× dukungan</small>` : ""}</span><span class="dv-amt">${rp(x.total)}</span>`;
        list.append(r);
      });
      if (top.length > 10) {
        const more = el("button", "dv-more", showAll ? "Tampilkan lebih sedikit" : `Lihat semua (${top.length})`);
        more.addEventListener("click", () => ((showAll = !showAll), render()));
        list.append(more);
      }
    }
    body.append(list);

    /* Dukungan terbaru */
    const baru = d.terbaru || [];
    if (baru.length) {
      body.append(el("div", "sub-head", "<span>Dukungan terbaru</span>"));
      const l2 = el("div", "dv-list");
      for (const x of baru.slice(0, 5)) l2.append(el("div", "dv-row dv-new", `<span class="dv-name"><b>${esc(x.nama)}</b><small>${esc(tgl(x.tanggal))}</small></span><span class="dv-amt">${rp(x.total)}</span>`));
      body.append(l2);
    }

    /* Keterangan */
    let note = "Diperbarui otomatis dari Trakteer.";
    if (d.diperbarui) note += ` Perubahan terakhir ${lalu(d.diperbarui)}.`;
    if (data && data.offline) note = "Sedang offline — menampilkan data terakhir. " + note;
    else if (err && data) note = esc(err);
    body.append(el("p", "ln-note dv-note", note));
  }

  return { show, load };
})();
