"use strict";
/* Palet perintah (Ctrl+K): buka alat, ganti tema, sinkron, pengaturan — semua dari keyboard. */
(() => {
  const { TOOLS, toolIcon, esc, invoke, Store, patchSettings, toast } = SB;
  let root = null;
  let sel = 0;
  let shown = [];

  const norm = (t) => String(t || "").toLowerCase();
  /** Cocok bila semua kata ada; skor lebih tinggi bila di awal kata. */
  function score(q, label) {
    const l = norm(label);
    let sc = 0;
    for (const w of norm(q).split(/\s+/).filter(Boolean)) {
      const i = l.indexOf(w);
      if (i < 0) return -1;
      sc += i === 0 || l[i - 1] === " " ? 3 : 1;
    }
    return sc;
  }

  function commands() {
    const list = [];
    for (const t of TOOLS) {
      if (t.hidden && t.id !== "update") continue;
      list.push({ label: t.name, hint: "Alat", ic: t, run: () => (t.window ? invoke("open_search") : openTool(t.id, document.body)) });
    }
    const act = (label, hint, run) => list.push({ label, hint, run });
    act("Sinkron sekarang", "Aksi", () => (Store.set("syncRequest", Date.now()), toast("Menyinkronkan…")));
    act("Buka pengaturan", "Aksi", () => invoke("open_settings", { ax: 40, ay: 40 }));
    act("Tema: terang", "Tampilan", () => patchSettings({ theme: "light" }));
    act("Tema: gelap", "Tampilan", () => patchSettings({ theme: "dark" }));
    act("Tema: otomatis", "Tampilan", () => patchSettings({ theme: "auto" }));
    act("Cari file & aplikasi", "Aksi", () => invoke("open_search"));
    act("Buka halaman GitHub", "Tautan", () => invoke("open_item", { path: "https://github.com/123syaifudin/slide-bar" }));
    return list;
  }

  function close() {
    if (root) root.remove();
    root = null;
  }

  function renderList(q) {
    const all = commands();
    shown = (q.trim() ? all.map((c) => [score(q, c.label + " " + (c.hint || "")), c]).filter((x) => x[0] >= 0).sort((a, b) => b[0] - a[0]).map((x) => x[1]) : all).slice(0, 9);
    sel = Math.min(sel, Math.max(0, shown.length - 1));
    const box = root.querySelector(".pal-list");
    box.innerHTML = shown.length ? "" : '<div class="pal-empty">Tidak ada yang cocok</div>';
    shown.forEach((c, i) => {
      const b = document.createElement("button");
      b.className = "pal-i" + (i === sel ? " on" : "");
      b.innerHTML = `<span class="pal-ic">${c.ic ? toolIcon(c.ic, 22) : ""}</span><span class="pal-l">${esc(c.label)}</span><small>${esc(c.hint || "")}</small>`;
      b.addEventListener("click", () => run(c));
      b.addEventListener("mousemove", () => { if (sel !== i) { sel = i; mark(); } });
      box.append(b);
    });
  }
  const mark = () => root && root.querySelectorAll(".pal-i").forEach((b, i) => b.classList.toggle("on", i === sel));
  function run(c) {
    close();
    try { const r = c.run(); if (r && r.catch) r.catch(() => {}); } catch (_) {}
  }

  function open() {
    if (root) return close();
    root = document.createElement("div");
    root.className = "pal";
    root.innerHTML = '<div class="pal-box" role="dialog" aria-label="Palet perintah"><input class="pal-q" placeholder="Ketik perintah atau nama alat…" autocomplete="off" spellcheck="false" /><div class="pal-list"></div><div class="pal-foot">↑↓ pilih · Enter buka · Esc tutup</div></div>';
    document.body.append(root);
    const q = root.querySelector(".pal-q");
    sel = 0;
    renderList("");
    q.focus();
    q.addEventListener("input", () => ((sel = 0), renderList(q.value)));
    q.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown") { e.preventDefault(); sel = Math.min(shown.length - 1, sel + 1); mark(); }
      else if (e.key === "ArrowUp") { e.preventDefault(); sel = Math.max(0, sel - 1); mark(); }
      else if (e.key === "Enter" && shown[sel]) { e.preventDefault(); run(shown[sel]); }
      else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); close(); }
    });
    root.addEventListener("mousedown", (e) => { if (e.target === root) close(); });
  }

  document.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "k") {
      e.preventDefault();
      open();
    }
  });
  window.SBPalette = { open, close, score };

  const css = document.createElement("style");
  css.textContent = `.pal{position:fixed;inset:0;z-index:100;background:rgba(0,0,0,.28);display:flex;align-items:flex-start;justify-content:center;padding:14px 8px;backdrop-filter:blur(2px)}
.pal-box{width:100%;max-width:420px;background:var(--menu-bg,#fff);color:var(--text,#111);border:1px solid var(--stroke,rgba(128,128,128,.3));border-radius:14px;box-shadow:0 18px 50px rgba(0,0,0,.35);overflow:hidden;display:flex;flex-direction:column;max-height:calc(100vh - 28px)}
.pal-q{border:0;outline:0;background:transparent;color:inherit;font:inherit;font-size:14px;padding:12px 14px;border-bottom:1px solid var(--stroke,rgba(128,128,128,.25))}
.pal-list{overflow:auto;padding:5px;display:flex;flex-direction:column;gap:2px}
.pal-i{display:flex;align-items:center;gap:9px;text-align:left;padding:7px 9px;border-radius:9px;background:transparent;color:inherit;font:inherit;font-size:13px;border:0;cursor:pointer}
.pal-i.on{background:rgba(10,132,255,.16)}
.pal-i small{margin-left:auto;opacity:.55;font-size:11px}
.pal-ic{width:22px;height:22px;display:inline-flex}
.pal-l{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.pal-empty,.pal-foot{padding:10px 12px;font-size:11.5px;opacity:.6}`;
  document.head.append(css);
})();
