"use strict";
/* =========================================================
   DeckCraft — Shop (Toko Alat) bergaya App Store
   Alat resmi tambahan dari GitHub (bertanda tangan XYZ Institut).
   Panel lebar: sidebar (Temukan, kategori, Terpasang, Pembaruan,
   Pengembang) + isi, dan halaman detail tiap alat.
   ========================================================= */

const TokoTool = (() => {
  const { Store, invoke, esc, $, el, toast, toolIcon, IconStore } = SB;
  let cat = null;
  let err = "";
  let busy = new Set();
  let keepOpen = () => {};
  let page = { name: "discover" };
  let q = "";
  const shotCache = new Map();

  const view = () => $('.view[data-view="store"]');
  const visible = () => view() && view().classList.contains("on");
  const exts = () => Store.get("exts", {}) || {};
  const fmtSize = (b) => (b >= 1e6 ? (b / 1e6).toFixed(1).replace(".", SB.DEC) + " MB" : Math.max(1, Math.round((b || 0) / 1e3)) + " KB");
  const plain = (x) => String(x || "").replace(/[<>&"]/g, "");
  // alat khusus HP (platform tanpa "pc") tidak ditampilkan di PC
  const tools = () => ((cat && cat.tools) || []).filter((t) => !Array.isArray(t.platform) || t.platform.includes("pc"));
  const gOf = (t) => (Array.isArray(t.g) && t.g.every((x) => /^#[0-9a-f]{3,8}$/i.test(x)) ? t.g.slice(0, 2) : ["#8e8e93", "#636366"]);
  const icon = (t, size) => toolIcon({ id: t.id, g: gOf(t), svg: SB.cleanSvg(t.svg) }, size);

  const CAT_ORDER = ["Produktivitas", "Bangunan", "Penyimpanan", "Utilitas", "Bahasa"];
  const CAT_ICON = {
    Produktivitas: '<path d="M4 7.5h16v11a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z"/><path d="M9 7.5V5.5a1.5 1.5 0 0 1 1.5-1.5h3A1.5 1.5 0 0 1 15 5.5v2M4 12.5h16"/>',
    Bangunan: '<path d="M3.5 20.5h17M5.5 20.5V9l6.5-5 6.5 5v11.5"/><path d="M9.5 20.5v-6h5v6"/>',
    Utilitas: '<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>',
    Penyimpanan: '<path d="M7 18.5a4.5 4.5 0 0 1-.6-9 6 6 0 0 1 11.4 1.6A3.8 3.8 0 0 1 17.5 18.5z"/>',
    Bahasa: '<path d="M4 5.5h9M8.5 3.5v2M6 5.5c0 4 3 7 6.5 8M11 5.5c0 4-3.5 8-7 9.5"/><path d="M12.5 20.5l4-9 4 9M14 17.5h5"/>',
    Game: '<path d="M7.5 8.5h9a4.5 4.5 0 0 1 4.3 5.8l-.9 3a2.3 2.3 0 0 1-3.9.9L14 16H10l-2 2.2a2.3 2.3 0 0 1-3.9-.9l-.9-3A4.5 4.5 0 0 1 7.5 8.5z"/><path d="M8 11v3M6.5 12.5h3M15.5 12h.01M17.5 13.5h.01"/>',
    _: '<rect x="4" y="4" width="7" height="7" rx="2"/><rect x="13" y="4" width="7" height="7" rx="2"/><rect x="4" y="13" width="7" height="7" rx="2"/><rect x="13" y="13" width="7" height="7" rx="2"/>',
  };
  const NAV_ICON = {
    discover: '<path d="M12 3.5l2.5 5.3 5.8.7-4.3 4 1.1 5.7L12 16.4 6.9 19.2 8 13.5 3.7 9.5l5.8-.7z"/>',
    installed: '<path d="M12 4v11M7.5 10.5L12 15l4.5-4.5M5 19.5h14"/>',
    updates: '<path d="M20 11a8 8 0 1 0-2.3 5.7M20 5v6h-6"/>',
    dev: '<path d="M9 3.5h6M10 3.5v6l-5 8.5a2 2 0 0 0 1.8 3h10.4a2 2 0 0 0 1.8-3l-5-8.5v-6"/><path d="M7.5 15h9"/>',
  };
  const svg = (p) => `<svg viewBox="0 0 24 24">${p}</svg>`;

  async function load(force) {
    err = "";
    try {
      cat = await invoke("ext_catalog", { force: !!force });
      Store.set("shopUpdates", tools().filter((t) => t.update).length);
    } catch (e) {
      err = String(e);
    }
  }

  function cats() {
    const set = [...new Set(tools().map((t) => t.kategori || "Lainnya"))];
    return set.sort((a, b) => (CAT_ORDER.indexOf(a) + 1 || 99) - (CAT_ORDER.indexOf(b) + 1 || 99) || a.localeCompare(b));
  }

  /* ---------- Tombol ala App Store ---------- */
  function getBtn(t, big) {
    const inst = exts()[t.id];
    const b = el("button", "as2-get" + (big ? " lg" : ""));
    if (busy.has(t.id)) {
      b.classList.add("busy");
      b.innerHTML = '<span class="as2-ring"></span>';
      b.title = "Memasang…";
      return b;
    }
    if (!t.compatible && !inst) {
      b.disabled = true;
      b.textContent = "Perlu update";
      b.title = `Butuh DeckCraft ${plain(t.min_app)} atau lebih baru`;
      return b;
    }
    if (inst && t.update) {
      b.textContent = "Perbarui";
      b.addEventListener("click", (e) => (e.stopPropagation(), install(t.id)));
    } else if (inst) {
      b.textContent = "Buka";
      b.addEventListener("click", (e) => (e.stopPropagation(), window.dispatchEvent(new CustomEvent("open-tool", { detail: "x-" + t.id }))));
    } else {
      b.textContent = "Dapatkan";
      b.addEventListener("click", (e) => (e.stopPropagation(), install(t.id)));
    }
    return b;
  }

  async function install(id) {
    busy.add(id);
    render();
    try {
      const m = await invoke("ext_install", { id });
      toast(`${plain(m.name)} terpasang — ikonnya ada di deretan alat`);
      await load(false);
    } catch (e) {
      toast(String(e));
    }
    busy.delete(id);
    render();
  }

  function go(p) {
    page = p;
    render();
    const m = view() && view().querySelector(".as2-main");
    if (m) m.scrollTop = 0;
  }

  /* ---------- Baris alat (daftar) ---------- */
  function row(t, opts = {}) {
    const r = el("div", "as2-row");
    r.tabIndex = 0;
    r.innerHTML = `<span class="as2-ic">${icon(t, opts.size || 52)}</span><span class="as2-rt"><b>${esc(plain(t.name))}</b><small>${esc(plain(opts.sub || t.subtitle || t.kategori || ""))}</small>${opts.extra || ""}</span>`;
    r.append(getBtn(t));
    r.addEventListener("click", () => go({ name: "detail", id: t.id, from: page }));
    r.addEventListener("keydown", (e) => e.key === "Enter" && r.click());
    return r;
  }

  function grid(list, opts) {
    const g = el("div", "as2-grid");
    list.forEach((t) => g.append(row(t, opts)));
    return g;
  }

  /* ---------- Halaman ---------- */
  function heroFor(list) {
    // pilihan: alat yang ditandai "featured", atau yang paling baru diperbarui
    return list.find((t) => t.featured) || [...list].sort((a, b) => String(b.version).localeCompare(String(a.version)))[0];
  }

  function pageDiscover(main) {
    main.append(el("h2", "as2-h1", "Temukan"));
    const list = tools();
    if (!list.length) return main.append(el("div", "as2-empty", "Belum ada alat di katalog."));
    const notInst = list.filter((t) => !exts()[t.id]);
    const h = heroFor(notInst.length ? notInst : list);
    const [c1, c2] = gOf(h);
    const hero = el("div", "as2-hero");
    hero.style.setProperty("--h1", c1);
    hero.style.setProperty("--h2", c2);
    hero.innerHTML = `<div class="as2-hero-art">${svg(SB.cleanSvg(h.svg))}</div>
      <div class="as2-hero-txt"><span class="as2-eyebrow">${exts()[h.id] ? "ALAT ANDA" : "ALAT PILIHAN"}</span><b>${esc(plain(h.name))}</b><p>${esc(plain(h.subtitle || h.desc))}</p></div>`;
    const hb = el("div", "as2-hero-act");
    hb.innerHTML = `<span class="as2-ic">${icon(h, 56)}</span>`;
    const btn = getBtn(h, true);
    btn.classList.add("light");
    hb.append(btn);
    hero.append(hb);
    hero.addEventListener("click", () => go({ name: "detail", id: h.id, from: page }));
    main.append(hero);

    const sec = (title, items, link) => {
      if (!items.length) return;
      const hd = el("div", "as2-sec", `<span>${esc(title)}</span>`);
      if (link) {
        const a = el("button", "as2-link", "Lihat semua");
        a.addEventListener("click", () => go(link));
        hd.append(a);
      }
      main.append(hd, grid(items));
    };
    const upd = list.filter((t) => t.update);
    if (upd.length) sec("Pembaruan tersedia", upd, { name: "updates" });
    sec("Alat terbaru", list.slice().reverse().slice(0, 6));
    for (const c of cats()) sec(c, list.filter((t) => (t.kategori || "Lainnya") === c), { name: "cat", cat: c });
  }

  function pageCat(main, c) {
    main.append(el("div", "as2-pagehead", `<span class="as2-cbig">${svg(CAT_ICON[c] || CAT_ICON._)}</span><div><h2 class="as2-h1">${esc(c)}</h2><small>${tools().filter((t) => (t.kategori || "Lainnya") === c).length} alat</small></div>`));
    main.append(grid(tools().filter((t) => (t.kategori || "Lainnya") === c)));
  }

  function pageInstalled(main) {
    main.append(el("h2", "as2-h1", "Terpasang"));
    const inst = exts();
    const list = tools().filter((t) => inst[t.id]);
    if (!list.length) return main.append(el("div", "as2-empty", "Belum ada alat tambahan yang terpasang. Buka <b>Temukan</b> untuk memasang."));
    const g = el("div", "as2-grid");
    for (const t of list) {
      const r = row(t, { sub: `Versi ${plain(inst[t.id].version)} · ${plain(t.kategori || "")}` });
      const rm = el("button", "ib as2-rm", svg('<path d="M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12"/>'));
      rm.title = "Hapus alat (data tetap disimpan)";
      rm.addEventListener("click", async (e) => {
        e.stopPropagation();
        if (rm.dataset.sure !== "1") {
          rm.dataset.sure = "1";
          rm.classList.add("sure");
          rm.title = "Klik sekali lagi untuk menghapus";
          toast("Klik ikon hapus sekali lagi untuk menghapus " + plain(t.name));
          setTimeout(() => (rm.dataset.sure = "", rm.classList.remove("sure")), 3000);
          return;
        }
        await invoke("ext_remove", { id: t.id, wipe: false });
        toast(`${plain(t.name)} dihapus — data proyeknya tetap disimpan`);
      });
      r.append(rm);
      g.append(r);
    }
    main.append(g);
  }

  function pageUpdates(main) {
    const upd = tools().filter((t) => t.update);
    const hd = el("div", "as2-pagehead", `<div><h2 class="as2-h1">Pembaruan</h2><small>${upd.length ? `${upd.length} pembaruan tersedia` : "Semua alat sudah versi terbaru"}</small></div>`);
    if (upd.length > 1) {
      const all = el("button", "as2-get", "Perbarui semua");
      all.addEventListener("click", async () => {
        for (const t of upd) await install(t.id);
      });
      hd.append(all);
    }
    main.append(hd);
    if (!upd.length) {
      main.append(el("div", "as2-empty", "✓ Alat diperbarui otomatis di latar. Anda tidak perlu melakukan apa pun."));
      return;
    }
    for (const t of upd) {
      const card = el("div", "as2-upd");
      card.append(row(t, { sub: `Versi ${plain(exts()[t.id].version)} → ${plain(t.version)}` }));
      if (t.notes) card.append(el("p", "as2-notes", esc(plain(t.notes))));
      main.append(card);
    }
  }

  function pageSearch(main) {
    const needle = q.trim().toLowerCase();
    const list = tools().filter((t) => [t.name, t.subtitle, t.desc, t.kategori, t.author].join(" ").toLowerCase().includes(needle));
    main.append(el("h2", "as2-h1", `Hasil untuk “${esc(q.trim())}”`));
    if (!list.length) return main.append(el("div", "as2-empty", "Tidak ada alat yang cocok. Coba kata lain."));
    main.append(grid(list));
  }

  function privacy(t) {
    const p = Array.isArray(t.perms) ? t.perms : [];
    const items = [];
    if (p.includes("aset")) items.push(["download", "Mengunduh file dari GitHub resmi DeckCraft", "Setiap file dicek keasliannya. Skrip tidak pernah dijalankan otomatis."]);
    if (p.includes("lapangan")) items.push(["doc", "Foto proyek & PDF laporan", "Membaca foto yang Anda pilih sendiri atau dari folder proyek di TeCloud, lalu menyimpan PDF laporan ke Dokumen › Slide Bar › Catatan Lapangan. Tidak bisa membaca file lain."]);
    if (p.includes("telegram")) items.push(["globe", "Terhubung ke Telegram lewat bot milik Anda", "Hanya menghubungi api.telegram.org. Token bot disimpan terenkripsi di laptop ini dan tidak bisa dibaca alat. Alat hanya membaca file yang Anda pilih atau seret sendiri."]);
    if (p.includes("translate")) items.push(["globe", "Mengirim teks ke layanan penerjemah MyMemory", "Hanya teks yang Anda minta diterjemahkan. Tidak ada data lain yang dikirim."]);
    const net = (Array.isArray(t.net) ? t.net : []).filter((x) => typeof x === "string").map(plain);
    if (net.length) items.push(["globe", "Memakai internet (ditanyakan dulu)", `Hanya ke: ${esc(net.join(", "))}. Alat lain dan alamat lain tetap tertutup.`]);
    items.push(["lock", "Berjalan di ruang tertutup", p.length || net.length ? "Selain izin di atas, alat tidak bisa membaca file Anda atau mengakses internet." : "Tidak bisa membaca file Anda dan tidak mengakses internet."]);
    items.push(["shield", "Ditandatangani resmi", `Diperiksa dan ditandatangani ${esc(plain(t.author || "XYZ Institut"))}.`]);
    const ic = {
      download: '<path d="M12 4v11M7.5 10.5L12 15l4.5-4.5M5 19.5h14"/>',
      globe: '<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.5 2.5 3.5 5.5 3.5 8.5s-1 6-3.5 8.5c-2.5-2.5-3.5-5.5-3.5-8.5s1-6 3.5-8.5z"/>',
      doc: '<path d="M7 3.5h7l4.5 4.5v11a1.5 1.5 0 0 1-1.5 1.5H7A1.5 1.5 0 0 1 5.5 19V5A1.5 1.5 0 0 1 7 3.5z"/><path d="M14 3.5V8h4.5M9 13h6M9 16.5h6"/>',
      lock: '<rect x="5" y="10.5" width="14" height="10" rx="2"/><path d="M8 10.5V8a4 4 0 0 1 8 0v2.5"/>',
      shield: '<path d="M12 3.5l7 3v5c0 4.5-3 7.8-7 9-4-1.2-7-4.5-7-9v-5z"/><path d="M9 12l2 2 4-4"/>',
    };
    return items.map(([k, a, b]) => `<div class="as2-priv"><span>${svg(ic[k])}</span><div><b>${a}</b><small>${b}</small></div></div>`).join("");
  }

  /* ---------- Ulasan tanpa server ----------
     Satu ulasan = satu Issue di repo dengan judul "[ulasan] <id-alat> ★N". Dikirim pengguna dari akun
     GitHub-nya sendiri; aplikasi hanya membaca daftar terbuka itu (cache 6 jam). Ulasan terakhir per
     akun yang dihitung. Pengelola menyembunyikan ulasan dengan menutup Issue sebagai "not planned". */
  const REPO = "123syaifudin/slide-bar";
  let ulas = null, ulasP = null;
  function parseUlasan(list) {
    const out = {};
    const seen = new Set();
    for (const i of Array.isArray(list) ? list : []) {
      const m = /^\[ulasan\]\s+([a-z0-9-]{1,48})\s+★\s*([1-5])\s*$/i.exec(String(i.title || ""));
      if (!m || i.pull_request || i.state_reason === "not_planned" || !i.user) continue;
      const k = m[1].toLowerCase() + "|" + i.user.login;
      if (seen.has(k)) continue; // daftar terbaru dulu
      seen.add(k);
      (out[m[1].toLowerCase()] ||= []).push({ n: Number(m[2]), by: String(i.user.login).slice(0, 40), at: Date.parse(i.created_at) || 0, text: String(i.body || "").replace(/<!--[\s\S]*?-->/g, "").trim().slice(0, 600) });
    }
    return out;
  }
  function loadUlasan(force) {
    if (ulas && !force) return Promise.resolve(ulas);
    return (ulasP ||= (async () => {
      let c = null;
      try { c = JSON.parse(localStorage.getItem("sb_ulasan") || "null"); } catch (_) {}
      if (c && !force && Date.now() - c.at < 6 * 3600e3) return (ulas = c.data);
      try {
        let all = [];
        for (let p = 1; p <= 5; p++) {
          const r = await fetch(`https://api.github.com/repos/${REPO}/issues?state=all&per_page=100&sort=created&direction=desc&page=${p}`, { headers: { Accept: "application/vnd.github+json" } });
          if (!r.ok) throw 0;
          const l = await r.json();
          all = all.concat(l);
          if (l.length < 100) break;
        }
        ulas = parseUlasan(all);
        try { localStorage.setItem("sb_ulasan", JSON.stringify({ at: Date.now(), data: ulas })); } catch (_) {}
      } catch (_) { ulas = (c && c.data) || {}; }
      return ulas;
    })().finally(() => (ulasP = null)));
  }
  const rata = (l) => (l && l.length ? l.reduce((a, x) => a + x.n, 0) / l.length : 0);
  const bintang = (n) => `<span class="ul-st" aria-hidden="true"><i style="width:${(Math.max(0, Math.min(5, n)) / 5) * 100}%">★★★★★</i>★★★★★</span>`;
  function boxUlasan(main, t) {
    const head = el("div", "as2-sec", "<span>Ulasan</span>");
    const box = el("div", "ul-box");
    main.append(head, box);
    const draw = () => {
      const l = (ulas && ulas[t.id]) || [];
      box.innerHTML = "";
      const top = el("div", "ul-top");
      const n = (x) => l.filter((r) => r.n === x).length;
      top.innerHTML = l.length
        ? `<div class="ul-big"><b data-raw>${rata(l).toFixed(1).replace(".", SB.DEC)}</b>${bintang(rata(l))}<small>${l.length} ulasan</small></div><div class="ul-bars">${[5, 4, 3, 2, 1].map((x) => `<div><small data-raw>${x}</small><i><em style="width:${(n(x) / l.length) * 100}%"></em></i></div>`).join("")}</div>`
        : `<p class="as2-desc">Belum ada ulasan. Jadilah yang pertama.</p>`;
      box.append(top);
      const ask = el("div", "ul-ask", "<span>Beri nilai</span>");
      for (let i = 1; i <= 5; i++) {
        const b = el("button", "", "★");
        b.title = i + " / 5";
        b.addEventListener("mouseenter", () => ask.querySelectorAll("button").forEach((x, j) => x.classList.toggle("on", j < i)));
        b.addEventListener("click", () => {
          const u = `https://github.com/${REPO}/issues/new?title=${encodeURIComponent(`[ulasan] ${t.id} ★${i}`)}&body=${encodeURIComponent(SB.lang() === "en" ? "<!-- Write your review here (optional), then press Create. Do not change the title. -->\n" : "<!-- Tulis ulasan Anda di sini (boleh kosong), lalu tekan Create. Jangan ubah judulnya. -->\n")}`;
          invoke("open_url", { url: u }).catch((e) => toast(String(e)));
          localStorage.removeItem("sb_ulasan");
        });
        ask.append(b);
      }
      ask.addEventListener("mouseleave", () => ask.querySelectorAll("button").forEach((x) => x.classList.remove("on")));
      ask.append(el("small", "", "Dikirim lewat akun GitHub Anda dan bisa dilihat semua orang."));
      box.append(ask);
      for (const r of l.filter((x) => x.text).slice(0, 6)) box.append(el("div", "ul-r", `<div>${bintang(r.n)}<b data-raw>${esc(r.by)}</b><small>${esc(SB.timeAgo(r.at))}</small></div><p data-raw>${esc(r.text)}</p>`));
    };
    draw();
    loadUlasan().then(() => box.isConnected && draw());
  }

  function pageDetail(main, id) {
    const t = tools().find((x) => x.id === id);
    if (!t) return go({ name: "discover" });
    const inst = exts()[t.id];
    const back = el("button", "as2-back", `${svg('<path d="M15 5l-7 7 7 7"/>')}${esc(backLabel(page.from))}`);
    back.addEventListener("click", () => go(page.from || { name: "discover" }));
    main.append(back);
    const head = el("div", "as2-dhead");
    head.innerHTML = `<span class="as2-ic">${icon(t, 96)}</span><div class="as2-dt"><h2>${esc(plain(t.name))}</h2><p>${esc(plain(t.subtitle || ""))}</p><small>${esc(plain(t.author || "XYZ Institut"))}</small></div>`;
    const act = el("div", "as2-dact");
    act.append(getBtn(t, true));
    if (inst && t.update) {
      const op = el("button", "as2-link", "Buka versi sekarang");
      op.addEventListener("click", () => window.dispatchEvent(new CustomEvent("open-tool", { detail: "x-" + t.id })));
      act.append(op);
    }
    head.append(act);
    main.append(head);
    const net = (t.perms || []).length || (t.net || []).length ? "Perlu" : "Tidak perlu";
    if (inst) {
      const more = el("div", "as2-more");
      const grant = ((Store.get("netGrants", {}) || {})[t.id] || []).length;
      if (inst.prev && inst.prev.version) {
        const rb = el("button", "pill-btn", `Kembali ke versi ${plain(inst.prev.version)}`);
        rb.title = "Pakai versi sebelum pembaruan terakhir. Data tidak berubah.";
        rb.addEventListener("click", async () => {
          try {
            const m = await invoke("ext_rollback", { id: t.id });
            toast(`Kembali ke versi ${plain(m.version)}`);
          } catch (e) { toast(String(e)); }
        });
        more.append(rb);
      }
      if (grant) {
        const rv = el("button", "pill-btn", "Cabut izin internet");
        rv.addEventListener("click", () => {
          const g = { ...(Store.get("netGrants", {}) || {}) };
          delete g[t.id];
          Store.set("netGrants", g);
          toast("Izin internet dicabut");
          render();
        });
        more.append(rv);
      }
      if (more.children.length) main.append(more);
    }
    main.append(el("div", "as2-strip", [
      ["VERSI", plain(t.version), inst ? `terpasang ${plain(inst.version)}` : "terbaru"],
      ["KATEGORI", svg(CAT_ICON[t.kategori] || CAT_ICON._), plain(t.kategori || "Lainnya")],
      ["UKURAN", fmtSize(t.size), "satu file"],
      ["INTERNET", net, net === "Perlu" ? "untuk fungsi utamanya" : "berjalan offline"],
      ["PERANGKAT", Array.isArray(t.platform) && t.platform.includes("hp") ? "PC & HP" : "PC", Array.isArray(t.platform) && t.platform.includes("hp") ? "data tersinkron ke DeckCraft Lite" : "khusus laptop"],
    ].map(([a, b, c]) => `<div><small>${a}</small><b>${b}</b><span>${esc(c)}</span></div>`).join("")));
    if (Array.isArray(t.shots) && t.shots.length) {
      const sc = el("div", "as2-shots");
      for (const s of t.shots) {
        const fr = el("div", "as2-shot");
        sc.append(fr);
        const key = t.id + "/" + s.file;
        const put = (u) => {
          const im = new Image();
          im.src = u;
          im.alt = "";
          im.addEventListener("click", () => zoom(u));
          fr.replaceChildren(im);
        };
        if (shotCache.has(key)) put(shotCache.get(key));
        else invoke("ext_shot", { id: t.id, file: s.file }).then((u) => (shotCache.set(key, u), put(u))).catch(() => fr.classList.add("fail"));
      }
      main.append(sc);
    }
    main.append(el("div", "as2-sec", "<span>Tentang alat ini</span>"), el("p", "as2-desc", esc(plain(t.desc))));
    if (t.notes) main.append(el("div", "as2-sec", `<span>Yang baru</span><small>Versi ${esc(plain(t.version))}</small>`), el("p", "as2-desc", esc(plain(t.notes))));
    if (!t.dev) boxUlasan(main, t);
    main.append(el("div", "as2-sec", "<span>Privasi & izin</span>"), el("div", "as2-privs", privacy(t)));
    main.append(el("div", "as2-sec", "<span>Informasi</span>"));
    main.append(el("div", "as2-info", [
      ["Pembuat", plain(t.author || "XYZ Institut")],
      ["Kategori", plain(t.kategori || "Lainnya")],
      ["Versi", plain(t.version)],
      ["Ukuran", fmtSize(t.size)],
      ["Butuh DeckCraft", plain(t.min_app || "-") + " atau lebih baru"],
      ["Tampilan", t.wide ? "Panel lebar" : "Panel biasa"],
    ].map(([a, b]) => `<div><span>${esc(a)}</span><b>${esc(b)}</b></div>`).join("")));
  }

  function zoom(u) {
    const z = el("div", "as2-zoom");
    z.innerHTML = `<img src="${esc(u)}" alt="">`;
    z.addEventListener("click", () => z.remove());
    view().append(z);
  }

  function backLabel(p) {
    if (!p) return "Temukan";
    return { discover: "Temukan", installed: "Terpasang", updates: "Pembaruan", search: "Hasil pencarian", cat: p.cat, dev: "Pengembang" }[p.name] || "Kembali";
  }

  /* ---------- Kerangka: sidebar + isi ---------- */
  function render() {
    const v = view();
    if (!v) return;
    const keepQ = document.activeElement && document.activeElement.id === "as2-q";
    const oldMain = v.querySelector(".as2-main");
    const scroll = oldMain ? oldMain.scrollTop : 0;
    const wrap = el("div", "as2");
    const side = el("aside", "as2-side");
    const sb = el("label", "as2-search", `${svg('<circle cx="11" cy="11" r="6.5"/><path d="M16 16l4 4"/>')}<input id="as2-q" placeholder="Cari alat" value="${esc(q)}">`);
    side.append(sb);
    const nav = (key, label, ico, badge) => {
      const on = page.name === key.name && (key.name !== "cat" || page.cat === key.cat);
      const b = el("button", "as2-nav" + (on ? " on" : ""), `<span class="as2-ni">${svg(ico)}</span><span>${esc(label)}</span>${badge ? `<i>${badge}</i>` : ""}`);
      b.addEventListener("click", () => ((q = ""), go(key)));
      side.append(b);
    };
    nav({ name: "discover" }, "Temukan", NAV_ICON.discover);
    if (cat) {
      side.append(el("div", "as2-navh", "Kategori"));
      for (const c of cats()) nav({ name: "cat", cat: c }, c, CAT_ICON[c] || CAT_ICON._);
    }
    side.append(el("div", "as2-navh", "Milik Anda"));
    const instN = tools().filter((t) => exts()[t.id]).length;
    nav({ name: "installed" }, "Terpasang", NAV_ICON.installed, instN ? `<em>${instN}</em>` : "");
    const updN = tools().filter((t) => t.update).length;
    nav({ name: "updates" }, "Pembaruan", NAV_ICON.updates, updN ? String(updN) : "");
    nav({ name: "dev" }, "Pengembang", NAV_ICON.dev);
    side.append(el("div", "as2-foot", "Semua alat dibuat & ditandatangani XYZ Institut, dan diperbarui otomatis."));

    const main = el("main", "as2-main");
    if (err && !cat) {
      const box = el("div", "as2-err", `<b>Shop belum bisa dibuka</b><p>${esc(err)}</p>`);
      const again = el("button", "as2-get", "Coba lagi");
      again.addEventListener("click", async () => (await load(true), render()));
      box.append(again);
      main.append(box);
    } else if (!cat) {
      main.append(el("div", "as2-loading", '<span class="ext-spin"></span>Memuat Shop…'));
    } else if (q.trim()) pageSearch(main);
    else if (page.name === "detail") pageDetail(main, page.id);
    else if (page.name === "cat") pageCat(main, page.cat);
    else if (page.name === "installed") pageInstalled(main);
    else if (page.name === "updates") pageUpdates(main);
    else if (page.name === "dev") {
      main.append(el("h2", "as2-h1", "Pengembang"));
      const rf = el("button", "pill-btn", "Segarkan ikon");
      rf.title = "Unduh ulang semua ikon dari folder Icon/ di GitHub";
      rf.addEventListener("click", () => {
        IconStore.clear();
        document.querySelectorAll("[data-ic]").forEach((n) => IconStore.want(n.dataset.ic));
        toast("Ikon dimuat ulang dari folder Icon/");
        render();
      });
      main.append(rf);
      /* Manajer paket ikon: sumber ikon bisa diganti (mis. fork sendiri); kosong = folder Icon/ resmi.
         Ikon yang tidak ditemukan otomatis memakai ikon Tabler bawaan aplikasi. */
      const mg = el("div", "as2-card");
      mg.innerHTML = '<div class="as2-sub">Paket ikon</div><div class="muted small">Sumber ikon (URL folder, berakhir dengan /). Kosongkan untuk memakai folder <b>Icon/</b> resmi. Bila file ikon tidak ada, dipakai ikon Tabler bawaan.</div>';
      const inp = el("input", "as2-input");
      inp.placeholder = "https://raw.githubusercontent.com/…/Icon/";
      try { inp.value = localStorage.getItem("sb_icon_base") || ""; } catch (_) {}
      const sv = el("button", "pill-btn", "Terapkan");
      const rs = el("button", "pill-btn", "Kembalikan bawaan");
      const apply = (v) => {
        try { v ? localStorage.setItem("sb_icon_base", v) : localStorage.removeItem("sb_icon_base"); } catch (_) {}
        IconStore.clear();
        document.querySelectorAll("[data-ic]").forEach((n) => IconStore.want(n.dataset.ic));
        toast(v ? "Sumber ikon diganti" : "Memakai folder Icon/ resmi");
        render();
      };
      sv.addEventListener("click", () => {
        let v = inp.value.trim();
        if (v && !/^https:\/\/(raw\.githubusercontent\.com|cdn\.jsdelivr\.net|[a-z0-9-]+\.github\.io)\//i.test(v)) return toast("Pakai alamat raw.githubusercontent.com, github.io, atau cdn.jsdelivr.net");
        if (v && !v.endsWith("/")) v += "/";
        apply(v);
      });
      rs.addEventListener("click", () => apply(""));
      mg.append(inp, sv, rs);
      main.append(mg);
      renderDev(main, exts());
    } else pageDiscover(main);
    wrap.append(side, main);
    v.replaceChildren(wrap);
    main.scrollTop = scroll;
    const qi = $("#as2-q");
    qi.addEventListener("input", () => {
      q = qi.value;
      render();
    });
    if (keepQ) {
      qi.focus();
      qi.setSelectionRange(q.length, q.length);
    }
  }

  /* ---------------- Mode pengembang ---------------- */
  const checks = new Map(); // id → hasil pemeriksaan otomatis

  function lint(src, meta) {
    const out = [];
    const bad = (t) => out.push({ ok: false, t });
    if (/(src|href)\s*=\s*["']?(https?:)?\/\//i.test(src) || /@import|url\(\s*["']?https?:/i.test(src)) bad("Memuat file dari internet (CDN/font/gambar URL) — akan diblokir. Tulis langsung di file.");
    if (/\bfetch\s*\(|XMLHttpRequest|new\s+WebSocket|EventSource|sendBeacon/.test(src)) bad("Memakai koneksi internet (fetch/XHR/WebSocket) — diblokir di DeckCraft.");
    if (/(^|[^.\w])(alert|confirm|prompt)\s*\(/.test(src)) bad("Memakai alert/confirm/prompt — tidak muncul di DeckCraft. Pakai sheet() dari template.");
    if (/localStorage\.(get|set)Item\(\s*(?!["']dev:)/.test(src) || /indexedDB|sessionStorage/.test(src)) bad("Menyimpan data di localStorage/indexedDB — tidak permanen. Pakai api.set / api.get.");
    if (/<form[\s>]/i.test(src)) bad("Memakai <form> — kirim formulir diblokir. Pakai tombol biasa.");
    if (/<iframe[\s>]/i.test(src)) bad("Memakai <iframe> — diblokir.");
    if (!/var\(--tx\)/.test(src)) bad("Tidak memakai warna template (var(--tx) dst.) — mode gelap kemungkinan salah.");
    if (!/\bSBX\b/.test(src)) bad("Tidak memakai SBX — data tidak akan tersimpan di DeckCraft.");
    if (/\binnerHTML\s*=/.test(src) && !/\besc\s*\(/.test(src)) bad("Memakai innerHTML tanpa esc() — teks dari pengguna wajib di-escape.");
    if (!meta.has_manifest) bad("Belum ada manifest.json di folder yang sama (nama, ikon, versi).");
    if ((meta.size || src.length) > 1048576) bad(`Ukuran ${Math.round((meta.size || src.length) / 1024)} KB — maksimal ±1 MB.`);
    if (!out.length) out.push({ ok: true, t: "Tidak ada masalah yang terdeteksi. Coba juga di lebar panel berbeda & mode gelap." });
    return out;
  }

  async function check(id) {
    const meta = exts()[id] || {};
    try {
      const src = await invoke("ext_source", { id });
      checks.set(id, lint(src, meta));
    } catch (e) {
      checks.set(id, [{ ok: false, t: String(e) }]);
    }
    if (visible()) render();
  }

  async function addDev() {
    let paths = [];
    try {
      keepOpen(true);
      paths = (await invoke("pick_files", { kind: "html", multiple: false })) || [];
    } catch (_) {
    } finally {
      setTimeout(() => keepOpen(false), 400);
    }
    if (!paths.length) return;
    try {
      const m = await invoke("ext_dev_add", { path: paths[0] });
      toast(`${plain(m.name)} siap dicoba — ada di deretan alat`);
      await check(m.id);
    } catch (e) {
      toast(String(e));
    }
  }

  function renderDev(body, inst) {
    const devs = Object.values(inst).filter((m) => m && m.dev);
    const box = el("div", "tk-devbox");
    box.innerHTML = `<b>🧪 Coba alat buatan sendiri</b><p>Pilih file <b>index.html</b> alat Anda (manifest.json di folder yang sama ikut dibaca). Alat hanya berjalan di laptop ini, diberi label <b>belum diperiksa</b>, dan memakai ruang tertutup yang sama seperti alat resmi — jadi hasilnya sama persis dengan setelah diterbitkan.</p>`;
    const add = el("button", "pill-btn primary", "Coba alat dari file…");
    add.addEventListener("click", addDev);
    box.append(add);
    if (devs.length) {
      const list = el("div", "tk-list");
      for (const m of devs) {
        const c = el("div", "tk-card");
        const g = Array.isArray(m.g) && m.g.every((x) => /^#[0-9a-f]{3,8}$/i.test(x)) ? m.g.slice(0, 2) : ["#a1a1a6", "#636366"];
        const ic = el("div", "tk-ic");
        ic.innerHTML = toolIcon({ id: m.id, g, svg: SB.cleanSvg(m.svg) }, 46);
        const b = el("div", "tk-body");
        b.innerHTML = `<div class="tk-top"><b>${esc(plain(m.name))}</b><span class="tk-ver">${esc(plain(m.version))}</span><span class="tk-dev">BELUM DIPERIKSA</span></div><span class="tk-path" title="${esc(plain(m.dev_path))}">${esc(plain(m.dev_path))}</span>`;
        const acts = el("div", "tk-acts");
        const open = el("button", "pill-btn primary", "Buka");
        open.addEventListener("click", () => window.dispatchEvent(new CustomEvent("open-tool", { detail: "x-" + m.id })));
        const re = el("button", "pill-btn", "Muat ulang");
        re.title = "Baca ulang file setelah Anda mengubahnya";
        re.addEventListener("click", async () => {
          await ExtHost.reload(m.id);
          check(m.id);
        });
        const rm = el("button", "ib tk-rm", '<svg viewBox="0 0 24 24"><path d="M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12"/></svg>');
        rm.title = "Lepas dari DeckCraft (file Anda tidak dihapus)";
        rm.addEventListener("click", async () => {
          await invoke("ext_remove", { id: m.id, wipe: true });
          checks.delete(m.id);
          toast("Alat uji coba dilepas — file Anda tetap ada");
        });
        acts.append(open, re, rm);
        c.append(ic, b, acts);
        const res = checks.get(m.id);
        if (!res) check(m.id);
        else {
          const ck = el("div", "tk-checks");
          ck.innerHTML = `<b style="font-size:11px">Pemeriksaan otomatis</b>` + res.map((r) => `<span class="${r.ok ? "ok" : "bad"}">${r.ok ? "✓" : "⚠"} ${esc(r.t)}</span>`).join("");
          c.append(ck);
        }
        list.append(c);
      }
      box.append(list);
    }
    box.append(el("p", "", 'Panduan, template, dan prompt AI: <b>PANDUAN-MEMBUAT-ALAT.txt</b> di repo GitHub DeckCraft.'));
    body.append(box);
  }


  Store.on("exts", () => visible() && load(false).then(render));

  return {
    setKeepOpen: (fn) => (keepOpen = fn),
    async show() {
      render();
      await load(false);
      render();
    },
  };
})();
