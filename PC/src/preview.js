"use strict";
/* DeckCraft — tampilan pratinjau berkas (hasil `preview_file` / `lan_preview`). */
const Preview = (() => {
  const { esc, el, invoke } = SB;
  const cols = (n) => { let s = ""; for (n++; n; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s; return s; };
  function body(v, onPage) {
    const b = el("div", "pvx-body");
    if (v.kind === "image") b.innerHTML = `<img class="pvx-img" src="${v.url}" alt="">`;
    else if (v.kind === "pdf") {
      let n = v.page || 0;
      b.innerHTML = `<img class="pvx-page" src="${v.url}" alt="">`;
      if (v.pages > 1 && onPage) {
        const nav = el("div", "pvx-nav", `<button data-d="-1">‹</button><span>${n + 1} / ${v.pages}</span><button data-d="1">›</button>`);
        nav.addEventListener("click", async (e) => {
          const d = Number(e.target.dataset.d || 0);
          if (!d || n + d < 0 || n + d >= v.pages) return;
          n += d;
          nav.querySelector("span").textContent = `${n + 1} / ${v.pages}`;
          try { b.querySelector("img").src = (await onPage(n)).url; b.scrollTop = 0; } catch (_) {}
        });
        b.append(nav);
      }
    } else if (v.kind === "text") b.append(Object.assign(el("pre", "pvx-text"), { textContent: v.text + (v.cut ? "\n…" : "") }));
    else if (v.kind === "doc") {
      const d = el("div", "pvx-doc");
      for (const p of v.paras) {
        if (p.s === "tr") {
          let t = d.lastElementChild;
          if (!t || t.tagName !== "TABLE") d.append((t = el("table")));
          t.append(el("tr", "", (p.c || []).map((c) => `<td>${esc(c)}</td>`).join("")));
        } else d.append(el({ h1: "h1", h2: "h2", h3: "h3" }[p.s] || "p", p.s === "li" ? "li" : "", esc(p.t).replace(/\n/g, "<br>") || "&nbsp;"));
      }
      b.append(d);
    } else if (v.kind === "sheet") {
      const tabs = el("div", "pvx-tabs");
      const box = el("div", "pvx-sheet");
      const show = (i) => {
        const s = v.sheets[i];
        tabs.querySelectorAll("button").forEach((x, k) => x.classList.toggle("on", k === i));
        const w = Math.max(1, ...s.rows.map((r) => r.length));
        box.innerHTML = `<table><tr><th></th>${Array.from({ length: w }, (_, c) => `<th>${cols(c)}</th>`).join("")}</tr>${s.rows.map((r, k) => `<tr><th>${k + 1}</th>${Array.from({ length: w }, (_, c) => { const x = r[c] || ""; return `<td class="${x && !isNaN(x) ? "n" : ""}">${esc(x)}</td>`; }).join("")}</tr>`).join("")}</table>`;
      };
      v.sheets.forEach((s, i) => { const t = el("button", "", esc(s.name)); t.addEventListener("click", () => show(i)); tabs.append(t); });
      b.append(tabs, box);
      if (v.sheets.length) show(0);
    } else if (v.kind === "slides") b.innerHTML = v.slides.map((s, i) => `<div class="pvx-slide"><i>${i + 1}</i>${s.map((l, k) => (k ? `<p>${esc(l)}</p>` : `<b>${esc(l)}</b>`)).join("")}</div>`).join("");
    else if (v.kind === "list") b.innerHTML = `<div class="pvx-doc"><h3>${v.total} file</h3>${v.names.map((n) => `<p class="li">${esc(n)}</p>`).join("")}</div>`;
    else b.innerHTML = `<div class="pvx-none"><b>Jenis file ini belum bisa dipratinjau</b><span>Unduh lalu buka dengan aplikasinya.</span></div>`;
    return b;
  }
  /** Buka lembar pratinjau. `load(page)` mengembalikan hasil perintah pratinjau. */
  function open(name, load, actions = []) {
    const bg = el("div", "pvx");
    bg.innerHTML = `<div class="pvx-top"><b>${esc(name)}</b></div><div class="pvx-body"><div class="pvx-none"><span class="ln-spin"></span></div></div>`;
    const top = bg.firstChild;
    for (const [label, run] of actions) {
      const x = el("button", "pvx-act", esc(label));
      x.addEventListener("click", () => run(x));
      top.append(x);
    }
    const c = el("button", "pvx-x", "✕");
    c.title = "Tutup (Esc)";
    top.append(c);
    const done = () => (bg.remove(), removeEventListener("keydown", key, true));
    const key = (e) => { if (e.key === "Escape") { e.stopPropagation(); done(); } };
    c.addEventListener("click", done);
    addEventListener("keydown", key, true);
    document.body.append(bg);
    load(0).then((v) => bg.isConnected && bg.lastChild.replaceWith(body(v, load))).catch((e) => bg.isConnected && bg.lastChild.replaceWith(el("div", "pvx-body", `<div class="pvx-none"><b>Tidak bisa dipratinjau</b><span>${esc(String(e))}</span></div>`)));
    return done;
  }
  return { open, file: (path, actions) => open(path.split(/[\\/]/).pop(), (p) => invoke("preview_file", { path, page: p }), actions) };
})();
