"use strict";
/* =========================================================
   DeckCraft — Pusat notifikasi
   Riwayat pemberitahuan (LAN, HP, pembaruan, pengingat, Fokus, LiteCap),
   supaya yang terlewat tidak hilang. Setelannya ada di Pengaturan.
   ========================================================= */

const NotifTool = (() => {
  const { Store, esc, $, el, timeAgo, invoke } = SB;
  const view = () => $('.view[data-view="notif"]');
  const KEY = "notifLog";
  const SRC = { lan: "Berbagi", hp: "HP", ingat: "Pengingat", fokus: "Fokus", update: "Pembaruan", shop: "Shop", cap: "LiteCap" };
  let only = "";

  function render() {
    const v = view();
    if (!v) return;
    const log = Store.get(KEY, []);
    const have = Object.keys(SRC).filter((k) => log.some((n) => n.src === k));
    if (only && !have.includes(only)) only = "";
    const list = log.filter((n) => !only || n.src === only);
    v.innerHTML = `<header class="vh"><h1>Pusat notifikasi</h1><span class="vh-meta">${log.length} terakhir</span></header>`;
    const body = el("div", "tool-body");
    const bar = el("div", "chips");
    if (have.length > 1)
      for (const k of ["", ...have]) {
        const c = el("button", "chip" + (only === k ? " on" : ""), k ? SRC[k] : "Semua");
        c.addEventListener("click", () => ((only = k), render()));
        bar.append(c);
      }
    if (bar.children.length) body.append(bar);
    const acts = el("div", "nt-acts");
    if (log.length) {
      const clr = el("button", "pill-btn", "Hapus semua");
      clr.addEventListener("click", () => (Store.set(KEY, []), render()));
      acts.append(clr);
    }
    const st = el("button", "pill-btn", "Atur notifikasi…");
    st.addEventListener("click", () => {
      invoke("open_settings", {}).catch(() => {});
      if (SB.T && SB.T.event) setTimeout(() => SB.T.event.emitTo("settings", "settings-goto", "notif").catch(() => {}), 700);
    });
    acts.append(st);
    body.append(acts);
    const box = el("div", "up-list");
    if (!list.length) box.innerHTML = '<div class="ln-empty">Belum ada notifikasi. Pemberitahuan dari LAN, HP, pembaruan, dan pengingat akan tersimpan di sini.</div>';
    for (const n of list) box.append(el("div", "nt-row", `<span class="nt-ic">${esc(n.icon || "🔔")}</span><span class="nt-t"><b>${esc(n.title || "")}</b>${n.sub ? `<small>${esc(n.sub)}</small>` : ""}</span><span class="nt-at">${esc(timeAgo(n.at))}</span>`));
    body.append(box);
    v.append(body);
  }

  Store.on(KEY, () => view() && view().classList.contains("on") && render());
  return { show: render };
})();
