"use strict";
/* =========================================================
   DeckCraft — Sambung HP ↔ Laptop
   HP memindai QR → halaman web di browser HP (tanpa aplikasi).
   Kirim foto/file dua arah dan teks bersama lewat Wi-Fi yang sama.
   ========================================================= */

const PhoneTool = (() => {
  const { Store, invoke, listen, esc, $, el, toast, DEMO } = SB;

  let info = null;
  let keepOpen = () => {};
  let pollT = 0;
  let qrUrl = "";
  const live = new Map(); // u → {name, done, total, device, ok, failed}
  const picked = new Set(); // path gambar yang dipilih untuk dijadikan PDF
  const thumbs = new Map();

  const IMG = /\.(jpe?g|png|webp|bmp|gif|tiff?|heic)$/i;
  const fmtBytes = (b) => (b >= 1e9 ? (b / 1e9).toFixed(1).replace(".", SB.DEC) + " GB" : b >= 1e6 ? (b / 1e6).toFixed(1).replace(".", SB.DEC) + " MB" : Math.max(1, Math.round((b || 0) / 1e3)) + " KB");
  const ago = (ms) => {
    const s = Math.round((Date.now() - ms) / 1000);
    if (s < 60) return "baru saja";
    if (s < 3600) return Math.round(s / 60) + " menit lalu";
    const d = new Date(ms);
    const today = new Date().toDateString() === d.toDateString();
    return (today ? "" : d.toLocaleDateString(SB.locale(), { day: "numeric", month: "short" }) + " ") + d.toLocaleTimeString(SB.locale(), { hour: "2-digit", minute: "2-digit" });
  };
  const ext = (n) => (n.includes(".") ? n.split(".").pop().slice(0, 4).toUpperCase() : "FILE");
  const cfg = () => Store.get("phone", {}) || {};
  const setCfg = (patch) => Store.set("phone", { ...cfg(), ...patch });
  const view = () => $('.view[data-view="phone"]');
  const visible = () => view() && view().classList.contains("on");

  function setKeepOpen(fn) {
    keepOpen = fn;
  }
  async function withDialog(fn) {
    keepOpen(true);
    try {
      return await fn();
    } finally {
      setTimeout(() => keepOpen(false), 400);
    }
  }

  async function refresh() {
    try {
      info = await invoke("phone_info");
    } catch (_) {}
  }

  function iconFor(name, path) {
    const kind = IMG.test(name) ? "image" : /\.pdf$/i.test(name) ? "pdf" : /\.(mp4|mov|3gp|mkv|avi)$/i.test(name) ? "video" : "";
    const ic = el("span", "hp-ic " + kind, esc(ext(name)));
    if (kind === "image" && path) {
      const set = (url) => {
        if (!url) return;
        thumbs.set(path, url);
        ic.textContent = "";
        const im = new Image();
        im.src = url;
        ic.append(im);
      };
      if (thumbs.has(path)) set(thumbs.get(path));
      else invoke("file_thumb", { path, size: 80 }).then(set).catch(() => {});
    }
    return ic;
  }

  /* ---------------- Kode QR ---------------- */

  async function drawQr(canvas, text) {
    const ctx = canvas.getContext("2d");
    const S = canvas.width;
    ctx.fillStyle = "#fff";
    ctx.fillRect(0, 0, S, S);
    if (!text) {
      ctx.fillStyle = "#8e8e93";
      ctx.font = "600 20px Segoe UI, sans-serif";
      ctx.textAlign = "center";
      ctx.fillText("Tidak tersambung ke Wi-Fi", S / 2, S / 2 + 6);
      return;
    }
    let m;
    try {
      m = await invoke("qr_matrix", { text });
    } catch (_) {
      return;
    }
    const n = m.size;
    const quiet = 2;
    const cell = Math.floor(S / (n + quiet * 2));
    const off = Math.floor((S - cell * n) / 2);
    ctx.fillStyle = "#1d1d1f";
    for (let y = 0; y < n; y++)
      for (let x = 0; x < n; x++) {
        if (!m.bits[y * n + x]) continue;
        // titik membulat ala Apple, kecuali penanda sudut
        const finder = (x < 7 && y < 7) || (x >= n - 7 && y < 7) || (x < 7 && y >= n - 7);
        if (finder) ctx.fillRect(off + x * cell, off + y * cell, cell, cell);
        else {
          ctx.beginPath();
          ctx.roundRect(off + x * cell + 0.5, off + y * cell + 0.5, cell - 1, cell - 1, cell * 0.38);
          ctx.fill();
        }
      }
  }

  /* ---------------- Tampilan ---------------- */

  function render() {
    const v = view();
    if (!v) return;
    const c = cfg();
    const on = !!(info && info.enabled);
    v.innerHTML = `<header class="vh"><h1>Sambung HP</h1><span class="vh-meta">${on ? "Wi-Fi yang sama" : "Nonaktif"}</span></header>`;
    const body = el("div", "tool-body");
    v.append(body);

    if (!on) {
      body.innerHTML = `<div class="hp-hero">
          <div class="hp-art"><span class="hp-phone"><i></i></span><span class="hp-waves"><i></i><i></i><i></i></span><span class="hp-lap"></span></div>
          <b>Kirim foto & file antara HP dan laptop</b>
          <p>Pindai kode QR dengan kamera HP, lalu semuanya berjalan di browser HP — <b>tanpa memasang aplikasi</b>, tanpa kabel, tanpa internet, sampai 2 GB per file.</p>
        </div>
        <div class="hp-feats">
          <span><i>📷</i>Foto & video dari HP langsung masuk laptop, kualitas asli</span>
          <span><i>💻</i>Kirim file dari laptop ke HP</span>
          <span><i>📋</i>Teks bersama: salin di HP, tempel di laptop</span>
          <span><i>📄</i>Foto dokumen langsung jadi PDF</span>
        </div>`;
      const go = el("button", "act-btn", '<span class="act-lbl">Aktifkan Sambung HP</span>');
      go.addEventListener("click", async () => {
        go.classList.add("busy");
        setCfg({ enabled: true });
        await new Promise((r) => setTimeout(r, 500));
        await refresh();
        if (info && info.enabled && !info.listening) {
          try {
            info = await invoke("phone_config");
          } catch (e) {
            toast(String(e));
          }
        }
        render();
      });
      body.append(go);
      body.append(el("p", "ln-note", "🔒 Hanya HP yang memindai kode QR ini yang bisa tersambung, dan semua kiriman terenkripsi. Bila Windows menanyakan izin jaringan, pilih <b>Izinkan</b>."));
      return;
    }

    /* — Kartu QR — */
    const card = el("div", "hp-card");
    const cv = el("canvas", "hp-qr");
    cv.width = cv.height = 360;
    const side = el("div", "hp-side");
    const devs = (info && info.devices) || [];
    side.innerHTML = `
      <div class="hp-steps">
        <span><b>1</b>Sambungkan HP ke Wi-Fi yang sama</span>
        <span><b>2</b>Buka kamera HP, arahkan ke kode QR</span>
        <span><b>3</b>Ketuk tautan yang muncul</span>
      </div>
      <div class="hp-devs">${
        devs.length
          ? devs.map((d) => `<span class="hp-dev on"><i></i>${esc(d.name)} tersambung</span>`).join("")
          : `<span class="hp-dev"><i></i>Menunggu HP…</span>`
      }</div>`;
    card.append(cv, side);
    body.append(card);
    const url = (info && info.url) || "";
    if (url !== qrUrl || !cv.dataset.drawn) {
      qrUrl = url;
      drawQr(cv, url);
      cv.dataset.drawn = "1";
    }
    const urlRow = el("div", "hp-url");
    urlRow.innerHTML = `<code>${esc(url ? url.replace(/#.*/, "") : "Tidak ada jaringan")}</code>`;
    const copyB = el("button", "pill-btn", "Salin tautan");
    copyB.title = "Kirim tautan ini ke HP (mis. lewat WhatsApp ke diri sendiri)";
    copyB.addEventListener("click", () => url && invoke("copy_text", { text: url }).then(() => toast("Tautan disalin — kode rahasia ikut di dalamnya")));
    const reset = el("button", "pill-btn", "Ganti kode");
    reset.title = "Semua HP yang tersambung harus memindai ulang";
    reset.addEventListener("click", async () => {
      info = await invoke("phone_reset");
      qrUrl = "";
      toast("Kode baru dibuat — HP lama terputus");
      render();
    });
    urlRow.append(copyB, reset);
    body.append(urlRow);
    if (!url) body.append(el("p", "ln-note warn", "⚠️ Laptop belum tersambung ke Wi-Fi / jaringan. Sambungkan dulu, lalu buka ulang alat ini."));

    /* — Sedang diterima — */
    const running = [...live.values()].filter((x) => !x.ok && !x.failed);
    if (running.length) {
      const box = el("div", "flist");
      for (const x of running) {
        const r = el("div", "fl-row");
        r.append(iconFor(x.name));
        const pct = x.total ? Math.round((100 * x.done) / x.total) : 0;
        r.append(el("span", "fl-t", `<b data-raw>${esc(x.name)}</b><small>Menerima dari ${esc(x.device)} · ${fmtBytes(x.done)} / ${fmtBytes(x.total)}</small><span class="hp-bar"><i style="width:${pct}%"></i></span>`));
        box.append(r);
      }
      body.append(el("div", "sub-head", "<span>Sedang diterima</span>"), box);
    }

    /* — Kirim ke HP — */
    const sh = el("div", "sub-head", "<span>Kirim ke HP</span>");
    const pick = el("button", "hp-link", "＋ Pilih file…");
    pick.addEventListener("click", async () => {
      const paths = (await withDialog(() => invoke("pick_files", { kind: "any", multiple: true }))) || [];
      if (paths.length) offer(paths);
    });
    sh.append(pick);
    body.append(sh);
    const out = (info && info.outbox) || [];
    const ob = el("div", "flist");
    if (!out.length) ob.append(el("div", "ln-empty", "Seret file ke panel ini atau klik <b>Pilih file</b>. File akan muncul di halaman HP untuk diunduh."));
    for (const f of out) {
      const r = el("div", "fl-row");
      r.append(iconFor(f.name, f.path));
      r.append(el("span", "fl-t", `<b data-raw>${esc(f.name)}</b><small>${fmtBytes(f.size)} · siap diunduh di HP</small>`));
      const rm = el("button", "ib", '<svg viewBox="0 0 24 24"><path d="M7 7l10 10M17 7L7 17"/></svg>');
      rm.title = "Batalkan";
      rm.addEventListener("click", async () => {
        info.outbox = await invoke("phone_unoffer", { id: f.id });
        render();
      });
      const a = el("span", "fl-a");
      a.append(rm);
      r.append(a);
      ob.append(r);
    }
    body.append(ob);

    /* — Teks bersama — */
    body.append(el("div", "sub-head", "<span>Teks bersama</span>"));
    const tbox = el("div", "opts hp-text");
    const ta = el("textarea", "txt");
    ta.placeholder = "Ketik atau tempel teks untuk dikirim ke HP (link, alamat, nomor rekening, kode Wi-Fi…)";
    ta.value = Store.get("phoneDraft", "") || "";
    ta.addEventListener("input", () => Store.set("phoneDraft", ta.value));
    const sendT = el("button", "pill-btn primary", "Kirim ke HP");
    sendT.addEventListener("click", async () => {
      if (!ta.value.trim()) return toast("Tulis teksnya dulu");
      await invoke("phone_clip", { text: ta.value });
      toast(devs.length ? "Terkirim — muncul di HP dalam 2 detik" : "Siap — akan tampil saat HP membuka halaman");
      ta.value = "";
      Store.set("phoneDraft", "");
    });
    const tb = el("div", "hp-tbar");
    const last = Store.get("phoneClipLast", null);
    tb.append(el("small", "", last ? `Terakhir dari ${esc(last.device)} · ${ago(last.at)}` : "Teks dari HP otomatis tersalin di sini"));
    tb.append(sendT);
    tbox.append(ta, tb);
    if (last && last.text) {
      const lb = el("div", "hp-last");
      lb.append(el("span", "", esc(last.text.length > 240 ? last.text.slice(0, 240) + "…" : last.text)));
      const cp = el("button", "pill-btn", "Salin");
      cp.addEventListener("click", () => invoke("copy_text", { text: last.text }).then(() => toast("Disalin")));
      lb.append(cp);
      tbox.append(lb);
    }
    const ac = el("label", "opt");
    ac.innerHTML = `<span class="opt-l">Salin otomatis ke clipboard<small>Teks dari HP langsung bisa di-Ctrl+V</small></span>`;
    const sw = el("input", "switch sm");
    sw.type = "checkbox";
    sw.checked = c.autoclip !== false;
    sw.addEventListener("change", () => setCfg({ autoclip: sw.checked }));
    ac.append(sw);
    tbox.append(ac);
    body.append(tbox);

    /* — Diterima dari HP — */
    const inbox = (Store.get("phoneInbox", []) || []).slice(0, 40);
    const ih = el("div", "sub-head", `<span>Diterima dari HP</span>`);
    const folderB = el("button", "hp-link", "Buka folder");
    folderB.addEventListener("click", () => info && invoke("open_item", { path: info.folder }));
    ih.append(folderB);
    body.append(ih);
    const imgs = inbox.filter((f) => IMG.test(f.name) && !/\.heic$/i.test(f.name));
    for (const p of [...picked]) if (!inbox.some((f) => f.path === p)) picked.delete(p);
    if (imgs.length) {
      const bar = el("div", "hp-pdfbar");
      bar.append(el("small", "", picked.size ? `${picked.size} foto dipilih` : "Pilih foto dokumen untuk dijadikan satu PDF"));
      const allB = el("button", "pill-btn", picked.size === imgs.length ? "Batal pilih" : "Pilih semua foto");
      allB.addEventListener("click", () => {
        if (picked.size === imgs.length) picked.clear();
        else imgs.forEach((f) => picked.add(f.path));
        render();
      });
      const pdfB = el("button", "pill-btn primary", "Jadikan PDF");
      pdfB.disabled = !picked.size;
      pdfB.addEventListener("click", () => makePdf([...inbox].reverse().filter((f) => picked.has(f.path)).map((f) => f.path)));
      bar.append(allB, pdfB);
      body.append(bar);
    }
    const ib = el("div", "flist");
    if (!inbox.length) ib.append(el("div", "ln-empty", "Belum ada. Di HP, ketuk <b>Foto & video</b> atau <b>Dokumen & file</b>."));
    for (const f of inbox) {
      const r = el("div", "fl-row hp-in");
      const isImg = IMG.test(f.name) && !/\.heic$/i.test(f.name);
      if (isImg) {
        const ck = el("input", "hp-ck");
        ck.type = "checkbox";
        ck.checked = picked.has(f.path);
        ck.title = "Pilih untuk dijadikan PDF";
        ck.addEventListener("change", () => (ck.checked ? picked.add(f.path) : picked.delete(f.path), render()));
        r.append(ck);
      }
      r.append(iconFor(f.name, f.path));
      r.append(el("span", "fl-t", `<b data-raw>${esc(f.name)}</b><small>${fmtBytes(f.size)} · ${esc(f.device || "HP")} · ${ago(f.at)}</small>`));
      const a = el("span", "fl-a");
      const open = el("button", "ib", '<svg viewBox="0 0 24 24"><path d="M14 4h6v6M20 4l-9 9M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/></svg>');
      open.title = "Buka";
      open.addEventListener("click", () => invoke("open_item", { path: f.path }).catch(() => toast("File sudah dipindah atau dihapus")));
      const rev = el("button", "ib", '<svg viewBox="0 0 24 24"><path d="M3.5 7.5A2 2 0 0 1 5.5 5.5h4l2 2.5h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/></svg>');
      rev.title = "Tampilkan di folder";
      rev.addEventListener("click", () => invoke("reveal_item", { path: f.path }).catch(() => {}));
      a.append(open, rev);
      r.append(a);
      ib.append(r);
    }
    body.append(ib);
    if (inbox.length) {
      const clr = el("button", "hp-link sm", "Bersihkan daftar (file tetap ada)");
      clr.addEventListener("click", () => (Store.set("phoneInbox", []), picked.clear()));
      body.append(clr);
    }

    /* — Pengaturan kecil — */
    body.append(el("div", "sub-head", "<span>Pengaturan</span>"));
    const opts = el("div", "opts");
    const fr = el("div", "opt");
    fr.innerHTML = `<span class="opt-l">Simpan file dari HP di<small title="${esc((info && info.folder) || "")}">${esc(shortPath((info && info.folder) || ""))}</small></span>`;
    const chg = el("button", "pill-btn", "Ganti…");
    chg.addEventListener("click", async () => {
      const p = (await withDialog(() => invoke("pick_items", { kind: "folder" }))) || [];
      if (p.length) setCfg({ folder: p[0].path });
    });
    fr.append(chg);
    opts.append(fr);
    const rm = el("label", "opt");
    rm.innerHTML = `<span class="opt-l">Remote dari HP<small>HP yang tersambung bisa mengatur musik, volume, dan slide presentasi</small></span>`;
    const rs = el("input", "switch sm");
    rs.type = "checkbox";
    rs.checked = !!cfg().remote;
    rs.addEventListener("change", () => setCfg({ remote: rs.checked }));
    rm.append(rs);
    opts.append(rm);
    const off = el("div", "opt");
    off.innerHTML = `<span class="opt-l">Matikan Sambung HP<small>HP tidak bisa tersambung sampai dinyalakan lagi</small></span>`;
    const offB = el("button", "pill-btn", "Matikan");
    offB.addEventListener("click", async () => {
      setCfg({ enabled: false });
      setTimeout(async () => (await refresh(), render()), 300);
    });
    off.append(offB);
    opts.append(off);
    body.append(opts);
    body.append(el("p", "ln-note", "Tidak bisa tersambung? Pastikan HP & laptop di Wi-Fi yang sama, dan jaringan Wi-Fi di Windows diatur sebagai <b>Pribadi (Private)</b>. Wi-Fi umum/tamu biasanya memblokir sambungan antar perangkat."));
  }

  function shortPath(p) {
    const parts = p.split(/[\\/]/).filter(Boolean);
    return parts.length > 3 ? "…\\" + parts.slice(-3).join("\\") : p;
  }

  async function offer(paths) {
    if (!info || !info.enabled) return toast("Aktifkan Sambung HP dulu");
    info.outbox = await invoke("phone_offer", { paths });
    toast(paths.length === 1 ? "Siap diunduh di HP" : paths.length + " file siap diunduh di HP");
    render();
  }

  async function makePdf(paths) {
    if (!paths.length) return;
    toast("Membuat PDF…");
    try {
      const r = await invoke("images_to_pdf", { paths, opts: { paper: "A4", orientation: "auto", margin_mm: 8, name: "Scan dari HP " + new Date().toLocaleDateString(SB.locale()).replace(/\//g, "-") } });
      picked.clear();
      render();
      const f = r && r.files && r.files[0];
      if (f) {
        toast(`PDF jadi (${r.pages} halaman) — dibuka`);
        invoke("open_item", { path: f }).catch(() => {});
      }
    } catch (e) {
      toast(String(e));
    }
  }

  /* ---------------- Peristiwa ---------------- */

  listen("phone-progress", (p) => {
    live.set(p.u, p);
    if (p.ok || p.failed) setTimeout(() => (live.delete(p.u), visible() && render()), p.failed ? 4000 : 300);
    if (visible()) render();
  });
  listen("phone-device", () => visible() && refresh().then(render));
  Store.on("phoneInbox", () => visible() && render());
  Store.on("phoneClipLast", () => visible() && render());
  Store.on("phone", (_, origin) => visible() && refresh().then(render));

  function startPoll() {
    clearInterval(pollT);
    pollT = setInterval(async () => {
      if (!visible()) return clearInterval(pollT);
      const before = JSON.stringify([info && info.devices, info && info.url]);
      await refresh();
      if (JSON.stringify([info && info.devices, info && info.url]) !== before && !document.activeElement.matches("textarea,input")) render();
    }, 3000);
  }

  return {
    async show() {
      await refresh();
      if (Store.get("phoneUnread", 0)) Store.set("phoneUnread", 0);
      render();
      startPoll();
    },
    onDrop(paths) {
      offer(paths);
    },
    setKeepOpen,
  };
})();
