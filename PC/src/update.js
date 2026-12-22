"use strict";
/* =========================================================
   DeckCraft — Pembaruan & catatan rilis (panel)
   ========================================================= */

const UpdateTool = (() => {
  const { Store, invoke, listen, esc, $, el, toast, APP_INFO } = SB;
  const REPO_URL = "https://github.com/123syaifudin/slide-bar";
  const view = () => $('.view[data-view="update"]');
  const visible = () => view() && view().classList.contains("on");
  let releases = null;
  let relError = "";
  let tab = "pc";
  let hp = null;
  let hpError = "";
  let qrSvg = "";
  let busy = false;
  let pct = 0;

  const info = () => Store.get("updateInfo", null);
  const fmtDate = (iso) => {
    const d = new Date(iso);
    return isNaN(d) ? "" : d.toLocaleDateString(SB.locale(), { day: "numeric", month: "long", year: "numeric" });
  };
  const fmtMb = (b) => (b / 1e6).toFixed(1).replace(".", SB.DEC) + " MB";
  const ago = (ms) => {
    const m = Math.round((Date.now() - ms) / 6e4);
    return m < 1 ? "baru saja" : m < 60 ? m + " menit lalu" : Math.round(m / 60) + " jam lalu";
  };

  /** Catatan rilis (teks GitHub) → HTML sederhana: judul, poin, tebal. */
  function notesHtml(text) {
    const lines = String(text || "").replace(/\r/g, "").split("\n");
    let out = "";
    let inList = false;
    const inline = (t) => esc(t).replace(/\*\*(.+?)\*\*/g, "<b>$1</b>").replace(/`(.+?)`/g, "<code>$1</code>");
    for (const raw of lines) {
      const l = raw.trim();
      const li = /^([•\-*]|\d+\.)\s+(.*)$/.exec(l);
      if (li) {
        if (!inList) (out += "<ul>"), (inList = true);
        out += `<li>${inline(li[2])}</li>`;
        continue;
      }
      if (inList) (out += "</ul>"), (inList = false);
      if (!l) continue;
      const h = /^#{1,4}\s+(.*)$/.exec(l);
      out += h ? `<h4>${inline(h[1])}</h4>` : `<p>${inline(l)}</p>`;
    }
    if (inList) out += "</ul>";
    return out || '<p class="up-none">Tidak ada catatan.</p>';
  }

  async function check(manual) {
    if (busy) return;
    busy = true;
    render();
    try {
      const r = await invoke("update_check");
      Store.set("updateInfo", { ...r, checkedAt: Date.now() });
      if (manual && !r.available) toast("DeckCraft sudah versi terbaru");
    } catch (e) {
      toast(String(e));
    }
    busy = false;
    render();
  }

  /** Bandingkan "a.b.c": negatif bila a lebih lama dari b. */
  function cmpVer(a, b) {
    const x = String(a).split(".").map(Number), y = String(b).split(".").map(Number);
    for (let i = 0; i < 3; i++) if ((x[i] || 0) !== (y[i] || 0)) return (x[i] || 0) - (y[i] || 0);
    return 0;
  }

  async function loadReleases() {
    try {
      releases = (await invoke("update_releases")) || [];
      relError = "";
    } catch (e) {
      relError = String(e);
    }
    if (visible()) render();
  }

  async function install() {
    const btn = $(".up-go");
    if (btn) (btn.disabled = true), (btn.querySelector(".act-lbl").textContent = "Mengunduh… 0%");
    try {
      await invoke("update_install");
    } catch (e) {
      toast(String(e));
      render();
    }
  }

  async function loadHp() {
    try {
      hp = (await invoke("update_releases_hp")) || [];
      hpError = "";
      const target = (hp[0] && (hp[0].apk || hp[0].url)) || REPO_URL + "/releases";
      const m = await invoke("qr_matrix", { text: target });
      const n = m.size;
      let d = "";
      for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (m.bits[y * n + x]) d += `M${x + 2} ${y + 2}h1v1h-1z`;
      qrSvg = `<svg viewBox="0 0 ${n + 4} ${n + 4}" shape-rendering="crispEdges"><rect width="100%" height="100%" fill="#fff"/><path d="${d}" fill="#000"/></svg>`;
    } catch (e) {
      hpError = String(e);
    }
    if (visible()) render();
  }
  const openGh = (u) => /^https:\/\/github\.com\//.test(u || "") && invoke("open_item", { path: u });

  /** Tab "Versi HP": kenalkan DeckCraft Lite + tautan unduh APK. */
  function renderHp(body) {
    const r = hp && hp[0];
    const hero = el("div", "up-hp");
    hero.innerHTML = `<div class="up-hp-t"><span class="up-hp-ic"><img src="icon.png" alt="" /></span><div><b>DeckCraft Lite</b><span>Aplikasi Android pendamping DeckCraft</span>${
      r ? `<small>Versi ${esc(r.version)}${r.date ? " · " + fmtDate(r.date) : ""}${r.size ? " · " + fmtMb(r.size) : ""}</small>` : hp === null ? '<small><span class="ln-spin"></span> Memuat dari GitHub…</small>' : `<small>${esc(hpError || "Belum ada rilis HP")}</small>`
    }</div></div>
    <ul class="up-hp-f"><li>Kirim foto proyek ke TeCloud, scan dokumen jadi PDF</li><li>To-do, catatan & snippet tersinkron dengan PC</li><li>Shop: alat seperti Hitung Material & game kosakata juga jalan di HP</li><li>Gratis, update langsung dari aplikasi</li></ul>`;
    const row = el("div", "up-hp-act");
    const dl = el("button", "act-btn", `<span class="act-lbl">${r && r.apk ? "Unduh APK" : "Buka halaman rilis"}</span>`);
    dl.addEventListener("click", () => openGh((r && (r.apk || r.url)) || REPO_URL + "/releases"));
    const pg = el("button", "pill-btn", "Halaman rilis ↗");
    pg.addEventListener("click", () => openGh((r && r.url) || REPO_URL + "/releases"));
    row.append(dl, pg);
    hero.append(row);
    body.append(hero);
    if (qrSvg) body.append(el("div", "up-qr", `${qrSvg}<div><b>Scan dari HP</b><span>Arahkan kamera HP ke kode ini untuk langsung mengunduh APK. Setelah terpasang, sambungkan lewat <b>Pengaturan › Cadangan & sinkron › Sambung HP</b>.</span></div>`));
    body.append(el("div", "sub-head", "<span>Catatan pembaruan HP</span>"));
    const list = el("div", "up-list");
    if (hp === null) list.innerHTML = `<div class="ln-empty"><span class="ln-spin"></span> Memuat dari GitHub…</div>`;
    else if (!hp.length) list.innerHTML = `<div class="ln-empty">${esc(hpError || "Belum ada rilis HP.")}</div>`;
    else
      hp.forEach((x, i) => {
        const item = el("div", "up-rel" + (i === 0 ? " open" : ""));
        item.innerHTML = `<button class="up-rh"><span class="up-tag hp">HP ${esc(x.version)}</span><span class="up-rt"><b>${esc(x.name || "DeckCraft Lite " + x.version)}</b><small>${fmtDate(x.date)}</small></span>${i === 0 ? '<span class="up-mine">Terbaru</span>' : ""}<span class="up-chev">›</span></button><div class="up-rb">${notesHtml(x.body)}</div>`;
        item.querySelector(".up-rh").addEventListener("click", () => item.classList.toggle("open"));
        list.append(item);
      });
    body.append(list);
  }

  function render() {
    const v = view();
    if (!v) return;
    const u = info();
    const has = u && u.available;
    v.innerHTML = `<header class="vh"><h1>Pembaruan</h1><span class="vh-meta">DeckCraft · XYZ Institut</span></header>`;
    const seg = el("div", "seg up-seg", `<button data-t="pc" class="${tab === "pc" ? "on" : ""}">DeckCraft PC</button><button data-t="hp" class="${tab === "hp" ? "on" : ""}">Versi HP <i class="up-new">baru</i></button>`);
    seg.querySelectorAll("button").forEach((b) =>
      b.addEventListener("click", () => {
        tab = b.dataset.t;
        if (tab === "hp" && (hp === null || hpError)) loadHp();
        render();
      })
    );
    v.append(seg);
    const body = el("div", "tool-body");
    v.append(body);
    if (tab === "hp") return renderHp(body);

    const card = el("div", "up-card" + (has ? " new" : ""));
    card.innerHTML = `<img src="icon.png" alt="" class="up-logo" /><div class="up-t"><b>DeckCraft ${esc(APP_INFO.version)}</b><span>${
      busy ? '<span class="ln-spin"></span> Memeriksa pembaruan…' : has ? `Versi <b>${esc(u.version)}</b> tersedia${u.size ? " · " + fmtMb(u.size) : ""}` : u ? "✓ Sudah versi terbaru" : "Belum diperiksa"
    }</span>${u && u.checkedAt && !busy ? `<small>Diperiksa ${ago(u.checkedAt)}</small>` : ""}</div>`;
    const again = el("button", "up-again", "Periksa");
    again.title = "Periksa pembaruan sekarang";
    again.disabled = busy;
    again.addEventListener("click", () => check(true));
    card.append(again);
    body.append(card);

    if (has) {
      if (u.notes) body.append(el("div", "up-notes", `<div class="up-nh">Yang baru di ${esc(u.version)}</div>${notesHtml(u.notes)}`));
      const act = el("div", "act");
      const btn = el("button", "act-btn up-go", `<span class="act-lbl">Perbarui ke ${esc(u.version)}</span><i class="act-bar" style="width:${pct}%"></i>`);
      btn.addEventListener("click", install);
      act.append(btn);
      body.append(act);
      body.append(el("p", "ln-note", "Pengaturan dan data Anda tetap aman. DeckCraft akan menutup sebentar lalu terbuka lagi di versi baru."));
    }

    const links = el("div", "up-links");
    const gh = el("button", "pill-btn", "Buka di GitHub ↗");
    gh.addEventListener("click", () => invoke("open_item", { path: REPO_URL }));
    const issue = el("button", "pill-btn", "Laporkan masalah ↗");
    issue.addEventListener("click", () => invoke("open_item", { path: REPO_URL + "/issues/new" }));
    links.append(gh, issue);
    body.append(links);

    body.append(el("div", "sub-head", "<span>Catatan pembaruan</span>"));
    const list = el("div", "up-list");
    if (releases === null) list.innerHTML = `<div class="ln-empty"><span class="ln-spin"></span> Memuat dari GitHub…</div>`;
    else if (!releases.length) list.innerHTML = `<div class="ln-empty">${esc(relError || "Belum ada rilis di GitHub.")}</div>`;
    else
      releases.forEach((r, i) => {
        const tag = String(r.tag || "").replace(/^v/, "");
        const mine = tag === APP_INFO.version;
        const item = el("div", "up-rel" + (i === 0 ? " open" : ""));
        item.innerHTML = `<button class="up-rh"><span class="up-tag">v${esc(tag)}</span><span class="up-rt"><b>${esc(r.name || "DeckCraft " + tag)}</b><small>${fmtDate(r.date)}</small></span>${mine ? '<span class="up-mine">Versi Anda</span>' : ""}<span class="up-chev">›</span></button><div class="up-rb">${notesHtml(r.body)}</div>`;
        item.querySelector(".up-rh").addEventListener("click", () => item.classList.toggle("open"));
        // kembali ke versi lama (jaga-jaga bila versi baru bermasalah atau berat)
        if (r.has_pkg && !mine && /^\d+\.\d+\.\d+$/.test(tag)) {
          const older = cmpVer(tag, APP_INFO.version) < 0;
          const rb = el("button", "pill-btn up-rollback", older ? "Kembali ke versi ini" : "Pasang versi ini");
          let armed = 0;
          rb.addEventListener("click", async (ev) => {
            ev.stopPropagation();
            if (!armed || Date.now() - armed > 6000) {
              armed = Date.now();
              rb.textContent = "Ketuk lagi untuk memasang v" + tag;
              return;
            }
            rb.disabled = true;
            rb.textContent = "Mengunduh…";
            try {
              // supaya DeckCraft tidak langsung menawarkan versi baru lagi setelah kembali
              const latest = (info() || {}).version;
              if (older && latest) SB.patchSettings({ update: { ...(SB.settings().update || {}), skip: latest } });
              await invoke("update_install_version", { version: tag });
            } catch (e) {
              toast(String(e));
              rb.disabled = false;
              armed = 0;
              rb.textContent = older ? "Kembali ke versi ini" : "Pasang versi ini";
            }
          });
          item.querySelector(".up-rb").append(rb);
        }
        list.append(item);
      });
    body.append(list);
    body.append(el("p", "ln-note", "Bila versi baru bermasalah, buka rilis lama lalu ketuk Kembali ke versi ini. Data dan pengaturan tetap aman. Pembaruan otomatis tidak menawarkan versi yang Anda lewati sampai ada versi yang lebih baru."));
  }

  listen("update-progress", (p) => {
    const btn = $(".up-go");
    if (!btn) return;
    if (p.stage === "download" && p.total) {
      pct = Math.round((p.done / p.total) * 100);
      btn.querySelector(".act-bar").style.width = pct + "%";
      btn.querySelector(".act-lbl").textContent = `Mengunduh… ${pct}%`;
    } else if (p.stage === "verified" || p.stage === "install") {
      btn.querySelector(".act-bar").style.width = "100%";
      btn.querySelector(".act-lbl").textContent = "Memasang… DeckCraft akan terbuka lagi";
    }
  });
  Store.on("updateInfo", () => visible() && !busy && render());

  return {
    show() {
      render();
      const u = info();
      if (!u || Date.now() - (u.checkedAt || 0) > 10 * 60e3) check(false);
      if (releases === null || relError) loadReleases();
    },
  };
})();
