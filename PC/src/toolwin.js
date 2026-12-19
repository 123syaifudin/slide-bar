/* Jendela layar penuh: menjalankan satu alat tambahan seukuran layar. */
(async function () {
  "use strict";
  const { T, Store, settings, applyTheme } = SB;
  await Store.init();
  applyTheme(settings(), false);
  Store.on("settings", () => applyTheme(settings(), false));
  const id = decodeURIComponent(location.hash.slice(1) || new URLSearchParams(location.search).get("id") || "");
  const sec = document.getElementById("sec");
  if (id === "lan") {
    // Berbagi jaringan (alat bawaan) dalam jendela layar penuh
    sec.className = "view lan-view on";
    sec.dataset.view = "lan";
    document.body.classList.add("lan-full");
    document.title = "Berbagi jaringan — DeckCraft";
    LanTool.show();
    if (T && T.webview) {
      T.webview.getCurrentWebview().onDragDropEvent((ev) => {
        if (ev.payload.type === "drop" && (ev.payload.paths || []).length) LanTool.onDrop(ev.payload.paths);
      });
    }
    return;
  }
  sec.dataset.view = "x-" + id;
  const m = (Store.get("exts", {}) || {})[id] || {};
  document.title = (m.name || "Alat") + " — DeckCraft";
  ExtHost.show(id);

  // seret file dari Explorer langsung ke alat (mis. unggah ke TeCloud)
  if (T && T.webview) {
    T.webview.getCurrentWebview().onDragDropEvent((ev) => {
      const p = ev.payload;
      if (!ExtHost.wantsDrop(id)) return;
      if (p.type === "enter" || p.type === "over") ExtHost.drag(id, true);
      else if (p.type === "leave") ExtHost.drag(id, false);
      else if (p.type === "drop") {
        ExtHost.drag(id, false);
        if ((p.paths || []).length) ExtHost.drop(id, p.paths);
      }
    });
  }
})();
