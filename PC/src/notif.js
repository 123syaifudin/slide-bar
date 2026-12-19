"use strict";
/* =========================================================
   DeckCraft — Pusat notifikasi
   Riwayat pemberitahuan yang tampil di bilah (LAN, HP, pembaruan, pengingat, Pomodoro),
   supaya yang terlewat tidak hilang.
   ========================================================= */

const NotifTool = (() => {
  const { Store, esc, $, el, timeAgo } = SB;
  const view = () => $('.view[data-view="notif"]');
  const KEY = "notifLog";

  function render() {
    const v = view();
    if (!v) return;
    const log = Store.get(KEY, []);
    v.innerHTML = `<header class="vh"><h1>Pusat notifikasi</h1><span class="vh-meta">${log.length} terakhir</span></header>`;
    const body = el("div", "tool-body");
    if (log.length) {
      const clr = el("button", "pill-btn", "Hapus semua");
      clr.addEventListener("click", () => (Store.set(KEY, []), render()));
      body.append(clr);
    }
    const list = el("div", "up-list");
    if (!log.length) list.innerHTML = '<div class="ln-empty">Belum ada notifikasi. Pemberitahuan dari LAN, HP, pembaruan, dan pengingat akan tersimpan di sini.</div>';
    for (const n of log) {
      const row = el("div", "nt-row", `<span class="nt-ic">${esc(n.icon || "🔔")}</span><span class="nt-t"><b>${esc(n.title || "")}</b>${n.sub ? `<small>${esc(n.sub)}</small>` : ""}</span><span class="nt-at">${esc(timeAgo(n.at))}</span>`);
      list.append(row);
    }
    body.append(list);
    v.append(body);
  }

  Store.on(KEY, () => view() && view().classList.contains("on") && render());
  return { show: render };
})();
