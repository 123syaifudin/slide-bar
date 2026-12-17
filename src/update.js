"use strict";
/* =========================================================
   Slide Bar — Pembaruan & catatan rilis (panel)
   ========================================================= */

const UpdateTool = (() => {
  const { Store, invoke, listen, esc, $, el, toast, APP_INFO } = SB;
  const REPO_URL = "https://github.com/123syaifudin/slide-bar";
  const view = () => $('.view[data-view="update"]');
  const visible = () => view() && view().classList.contains("on");
  let releases = null;
  let relError = "";
  let busy = false;
  let pct = 0;

  const info = () => Store.get("updateInfo", null);
  const fmtDate = (iso) => {
    const d = new Date(iso);
    return isNaN(d) ? "" : d.toLocaleDateString("id-ID", { day: "numeric", month: "long", year: "numeric" });
  };
  const fmtMb = (b) => (b / 1e6).toFixed(1).replace(".", ",") + " MB";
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
      if (manual && !r.available) toast("Slide Bar sudah versi terbaru");
    } catch (e) {
      toast(String(e));
    }
    busy = false;
    render();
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

  function render() {
    const v = view();
    if (!v) return;
    const u = info();
    const has = u && u.available;
    v.innerHTML = `<header class="vh"><h1>Pembaruan</h1><span class="vh-meta">Slide Bar · XYZ Institut</span></header>`;
    const body = el("div", "tool-body");
    v.append(body);

    const card = el("div", "up-card" + (has ? " new" : ""));
    card.innerHTML = `<img src="icon.png" alt="" class="up-logo" /><div class="up-t"><b>Slide Bar ${esc(APP_INFO.version)}</b><span>${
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
      body.append(el("p", "ln-note", "Pengaturan dan data Anda tetap aman. Slide Bar akan menutup sebentar lalu terbuka lagi di versi baru."));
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
        item.innerHTML = `<button class="up-rh"><span class="up-tag">v${esc(tag)}</span><span class="up-rt"><b>${esc(r.name || "Slide Bar " + tag)}</b><small>${fmtDate(r.date)}</small></span>${mine ? '<span class="up-mine">Versi Anda</span>' : ""}<span class="up-chev">›</span></button><div class="up-rb">${notesHtml(r.body)}</div>`;
        item.querySelector(".up-rh").addEventListener("click", () => item.classList.toggle("open"));
        list.append(item);
      });
    body.append(list);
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
      btn.querySelector(".act-lbl").textContent = "Memasang… Slide Bar akan terbuka lagi";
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
