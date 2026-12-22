"use strict";
/* DeckCraft — LiteCap: gunting layar, layar penuh, salin teks dari layar, rekam layar. */
const CapTool = (() => {
  const { Store, invoke, $, el, esc, toast, settings } = SB;
  const view = () => $('.view[data-view="cap"]');
  const stamp = () => { const d = new Date(), p = (n) => String(n).padStart(2, "0"); return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}.${p(d.getMinutes())}.${p(d.getSeconds())}`; };
  const S = (p) => `<svg viewBox="0 0 24 24" width="26" height="26" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${p}</svg>`;
  const ACT = [
    ["area", "Gunting area", "Pilih bagian layar, langsung tersalin", '<path d="M4 8V6a2 2 0 0 1 2-2h2M16 4h2a2 2 0 0 1 2 2v2M20 16v2a2 2 0 0 1-2 2h-2M8 20H6a2 2 0 0 1-2-2v-2"/><path d="M9 12h6M12 9v6"/>', "cap"],
    ["full", "Layar penuh", "Seluruh monitor tempat kursor berada", '<rect x="3" y="4.5" width="18" height="12" rx="2"/><path d="M9 20h6M12 16.5V20"/>'],
    ["text", "Salin teks dari layar", "Teks di gambar, video, atau PDF pindaian jadi bisa ditempel", '<path d="M5 7V5h14v2M12 5v14M9.5 19h5"/>', "text"],
    ["rec", "Rekam layar", "Video dengan suara, disimpan ke folder Video", '<rect x="3" y="6.5" width="12.5" height="11" rx="2.5"/><path d="M15.5 10.5l5-3v9l-5-3"/>'],
  ];
  const DEF = { cap: "ctrl+alt+g", text: "ctrl+alt+t" };
  const combo = (k) => { const v = settings().keys[k] ?? DEF[k]; return v ? v.split("+").map((x) => x[0].toUpperCase() + x.slice(1)).join(" + ") : ""; };

  async function run(mode) {
    try {
      if (mode === "rec") return await invoke("rec_open");
      const r = await invoke("cap_start", { mode, stamp: stamp() });
      if (r && r.path) Store.set("capResult", { ...r, at: Date.now() });
    } catch (e) {
      toast(String(e));
      Store.set("capResult", { error: String(e), at: Date.now() });
    }
  }
  function render() {
    const v = view();
    if (!v) return;
    v.innerHTML = `<header class="vh"><h1>LiteCap</h1><span class="vh-meta">Tangkap & rekam layar</span></header>`;
    const b = el("div", "tool-body");
    const g = el("div", "cap-grid");
    for (const [m, t, d, ic, k] of ACT) {
      const x = el("button", "cap-card", `${S(ic)}<b>${t}</b><small>${d}</small>${k && combo(k) ? `<kbd data-raw>${esc(combo(k))}</kbd>` : ""}`);
      x.addEventListener("click", () => run(m));
      g.append(x);
    }
    b.append(g, el("p", "ln-note", "Gambar disimpan ke folder Gambar › DeckCraft dan otomatis tersalin. Semua diproses di laptop ini."));
    v.append(b);
  }
  return { show: render };
})();
