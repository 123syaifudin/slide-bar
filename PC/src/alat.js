"use strict";
/* =========================================================
   DeckCraft — Semua alat (panel dari tombol + di bilah)
   Ketuk alat untuk membukanya; tombol di sudut memasang atau
   mencopotnya dari bilah.
   ========================================================= */

const AlatTool = (() => {
  const { invoke, esc, $, el, toolOrder, toolIcon, settings, patchSettings } = SB;
  const view = () => $('.view[data-view="alat"]');
  let q = "";

  const PLUS = '<svg viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg>';
  const CHECK = '<svg viewBox="0 0 24 24"><path d="M5 12l5 5L20 7"/></svg>';

  function setOn(id, on) {
    const arr = toolOrder().map((t) => ({ id: t.id, on: t.id === id ? on : t.on }));
    patchSettings({ tools: arr });
  }

  function open(t) {
    if (t.window) return invoke("open_search").catch(() => {});
    window.dispatchEvent(new CustomEvent("alat-open", { detail: t.id }));
  }

  function render() {
    const v = view();
    if (!v) return;
    const all = toolOrder().filter((t) => t.id !== "alat");
    const onCount = all.filter((t) => t.on).length;
    v.innerHTML = `<header class="vh"><h1>Semua alat</h1><span class="vh-meta">${onCount} di bilah · ${all.length} alat</span></header>`;
    const body = el("div", "tool-body alat-body");
    const search = el("input", "alat-q");
    search.type = "search";
    search.placeholder = "Cari alat…";
    search.value = q;
    search.setAttribute("aria-label", "Cari alat");
    body.append(search);
    body.append(el("p", "alat-tip", "Ketuk alat untuk membukanya. Tombol di sudutnya memasang atau mencopot alat dari bilah."));
    const grid = el("div", "alat-grid");
    body.append(grid);
    v.append(body);

    const draw = () => {
      grid.replaceChildren();
      const key = q.trim().toLowerCase();
      const list = all.filter((t) => !key || (t.name + " " + (t.short || "")).toLowerCase().includes(key));
      if (!list.length) grid.append(el("p", "alat-empty", "Tidak ada alat yang cocok."));
      for (const t of list) {
        const card = el("div", "alat-card" + (t.on ? " on" : ""));
        const main = el("button", "alat-open", `${toolIcon(t, 46)}<span class="alat-name">${esc(t.short || t.name)}</span>`);
        main.title = "Buka " + t.name;
        main.addEventListener("click", () => open(t));
        const pin = el("button", "alat-pin" + (t.on ? " on" : ""), t.on ? CHECK : PLUS);
        pin.title = t.on ? "Copot dari bilah" : "Pasang di bilah";
        pin.setAttribute("aria-pressed", t.on ? "true" : "false");
        pin.addEventListener("click", (e) => {
          e.stopPropagation();
          setOn(t.id, !t.on);
        });
        card.append(main, pin);
        grid.append(card);
      }
    };
    search.addEventListener("input", () => {
      q = search.value;
      draw();
    });
    draw();
  }

  return { show: render };
})();
