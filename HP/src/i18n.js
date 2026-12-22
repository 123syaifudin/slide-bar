"use strict";
/* =========================================================
   DeckCraft — bahasa antarmuka

   Sumber kebenaran tetap teks Indonesia di kode. Bila bahasa lain dipilih, berkas ini
   menerjemahkan apa yang TAMPIL memakai kamus `lang/<kode>.js` (hanya dimuat saat dibutuhkan,
   jadi pengguna berbahasa Indonesia tidak menanggung memorinya sama sekali).

   - Kunci kamus = teks Indonesia persis; "{}" = bagian yang berubah-ubah (angka, nama).
   - Teks milik pengguna (nama file, catatan, pesan) ditandai `data-raw` dan tidak pernah diubah.
   - Menambah bahasa: salin `lang/en.js`, terjemahkan sisi kanannya, daftarkan di SB.LANGS.
   ========================================================= */
(() => {
  const D = window.SB_LANG || {};
  const norm = (s) => s.replace(/\s+/g, " ").trim();
  const exact = new Map();
  const pats = []; // pola "{}", dikelompokkan menurut kata pertamanya agar cepat
  const escRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  for (const [k, v] of Object.entries(D)) {
    if (!k.includes("{}")) { exact.set(k, v); continue; }
    pats.push({ k, v, re: null, head: k.split("{}")[0], tail: k.slice(k.lastIndexOf("{}") + 2), n: k.replace(/\{\}/g, "").length });
  }
  pats.sort((a, b) => b.n - a.n); // pola paling spesifik dicoba dulu
  const memo = new Map();

  const EDGE = /^([^\p{L}\p{N}"“(@]*)([\s\S]*?)([\s:…·✓›.!]*)$/u;
  function look(t, deep) {
    const hit = exact.get(t);
    if (hit !== undefined) return hit;
    // "Teks." atau "✓ Teks" didahulukan dari pola pendek seperti "{} dari {}"
    const q = t.match(EDGE);
    if (q && (q[1] || q[3]) && exact.has(q[2])) return q[1] + exact.get(q[2]) + q[3];
    if (memo.has(t)) return memo.get(t);
    let out = null;
    if (t.length < 600) {
      for (const p of pats) {
        if (!t.startsWith(p.head) || !t.endsWith(p.tail) || t.length < p.n || (p.n < 9 && t.length > 60)) continue;
        p.re ||= new RegExp("^" + p.k.split("{}").map(escRe).join("([\\s\\S]*?)") + "$");
        const m = t.match(p.re);
        if (!m) continue;
        let i = 1;
        // isi yang ikut berubah diterjemahkan juga bila ada di kamus (mis. nama hari atau status)
        out = p.v.replace(/\{(\d?)\}/g, (_, n) => { const x = m[n ? Number(n) : i++] || ""; return deep ? x : (look(norm(x), true) ?? x); });
        break;
      }
    }
    if (memo.size > 600) memo.clear();
    memo.set(t, out);
    return out;
  }
  /** Terjemahkan satu teks; dikembalikan apa adanya bila tidak ada di kamus. */
  function tr(s) {
    if (typeof s !== "string" || !s) return s;
    const t = norm(s);
    if (!t) return s;
    let r = look(t);
    if (r == null) {
      // ikon atau tanda baca di depan/belakang ("✓ Terkirim", "Simpan…")
      const m = t.match(/^([^\p{L}\p{N}"“(@]*)([\s\S]*?)([\s:…·✓›.!]*)$/u);
      if (m && (m[1] || m[3])) { const c = look(m[2]); if (c != null) r = m[1] + c + m[3]; }
    }
    return r == null ? s : s.match(/^\s*/)[0] + r + s.match(/\s*$/)[0];
  }

  const SKIP = "[data-raw],script,style,textarea,iframe,[contenteditable=true],svg,.pvx-body";
  const ATTR = ["title", "placeholder", "aria-label", "alt"];
  const skip = (n) => n && n.closest && n.closest(SKIP);
  function text(n) {
    const v = n.nodeValue;
    if (!v || !/\p{L}{2}/u.test(v)) return;
    const r = tr(v);
    if (r !== v) n.nodeValue = r;
  }
  function attrs(e) {
    for (const a of ATTR) { const v = e.getAttribute(a); if (v) { const r = tr(v); if (r !== v) e.setAttribute(a, r); } }
  }
  function walk(root) {
    if (root.nodeType === 3) return void (!skip(root.parentElement) && text(root));
    if (root.nodeType !== 1) return;
    // atribut tetap diterjemahkan untuk <textarea> (placeholder), tidak untuk data-raw
    if (root.closest("[data-raw]")) return;
    if (root.hasAttribute("title") || root.hasAttribute("placeholder") || root.hasAttribute("aria-label")) attrs(root);
    if (skip(root)) return;
    for (const e of root.querySelectorAll("[title],[placeholder],[aria-label]")) if (!e.closest("[data-raw]")) attrs(e);
    const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const list = [];
    while (w.nextNode()) list.push(w.currentNode);
    for (const n of list) if (!skip(n.parentElement)) text(n);
  }
  const mo = new MutationObserver((ms) => {
    for (const m of ms) {
      if (m.type === "characterData") walk(m.target);
      else if (m.type === "attributes") { if (!m.target.closest("[data-raw]")) attrs(m.target); }
      else m.addedNodes.forEach(walk);
    }
  });
  const start = () => { walk(document.body); mo.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ATTR }); };
  document.body ? start() : addEventListener("DOMContentLoaded", start);
  document.documentElement.lang = window.SB_LANG_ID || "en";
  window.SB_TR = tr;
})();
