"use strict";
/* DeckCraft — mesin Otomasi. Hidup di bilah (index.html). Aturan: Store "automations"
   [{ id, on, name, when: { type, … }, do: [{ type, … }] }]. Pengawas folder & aplikasi ada di auto.rs. */
const Otomasi = (() => {
  const { Store, invoke, listen, settings, patchSettings, Timer, uid } = SB;
  const rules = () => (Store.get("automations", []) || []).filter((r) => r && r.on && r.when && Array.isArray(r.do));
  const made = new Map(); // berkas hasil otomasi sendiri: jangan memicu aturan lain berputar-putar
  const later = (ms) => new Promise((r) => setTimeout(r, ms));
  const day = (d) => `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`;
  const fill = (s, x) => String(s || "").replace(/\{(\w+)\}/g, (m, k) => (k in x ? x[k] : m));

  async function act(a, x) {
    switch (a.type) {
      case "notify": return showBanner({ src: "auto", icon: "⚡", title: fill(a.text, x) || "Otomasi", sub: x.rule, close: ["Tutup"] });
      case "open": return invoke("open_item", { path: a.path });
      case "workspace": {
        const w = (Store.get("workspaces", []) || []).find((w) => w.id === a.id);
        if (!w) throw "Workspace tidak ditemukan";
        for (const p of w.paths) { await invoke("open_item", { path: p.path }).catch(() => {}); await later(350); }
        return;
      }
      case "todo": {
        const now = Date.now();
        return Store.set("todos", [{ id: uid(), text: fill(a.text, x).slice(0, 300), done: false, createdAt: now, updatedAt: now }, ...Store.get("todos", [])]);
      }
      case "theme": return patchSettings({ theme: a.value });
      case "eco": return patchSettings({ eco: a.value });
      case "focus": { const t = Timer.get(); if (t.running) return; Timer.setMode("focus"); return Timer.start(); }
      case "volume": return invoke("volume_set", { level: Math.max(0, Math.min(100, Number(a.value) || 0)) / 100, mute: Number(a.value) === 0 });
      case "media": return invoke("media_control", { action: a.value });
      case "dock": {
        const p = structuredClone(Store.get("dockProfiles", null));
        if (!p || !p.list.some((q) => q.id === a.id)) throw "Profil Dock tidak ditemukan";
        p.active = a.id;
        return Store.set("dockProfiles", p);
      }
      case "move":
      case "sort": {
        if (!x.path) return;
        const to = await invoke("auto_move", { path: x.path, to: a.dir || x.dir, byType: a.type === "sort" });
        made.set(to.toLowerCase(), Date.now());
        x.path = to; // langkah berikutnya memakai lokasi barunya
        return;
      }
      case "openfile": return x.path && invoke("open_item", { path: x.path });
    }
  }
  async function run(r, x = {}) {
    const ctx = { ...x, rule: r.name, file: x.path ? x.path.split(/[\\/]/).pop() : "" };
    let err = "";
    for (const a of r.do.slice(0, 8)) {
      try { await act(a, ctx); } catch (e) { err = String((e && e.message) || e); break; }
    }
    const log = [{ id: r.id, name: r.name, at: Date.now(), file: ctx.file, err }, ...(Store.get("autoLog", []) || [])].slice(0, 30);
    Store.set("autoLog", log);
    if (err) showBanner({ src: "auto", icon: "⚠️", title: "Otomasi gagal: " + r.name, sub: err, close: ["Tutup"] });
  }
  const fire = (type, test, x) => rules().filter((r) => r.when.type === type && (!test || test(r.when))).forEach((r) => run(r, x));

  /** Jam: dijalankan sekali pada hari itu, juga bila laptop baru bangun sampai 15 menit setelahnya. */
  function clock(now = new Date()) {
    const list = rules().filter((r) => r.when.type === "time" && /^\d\d:\d\d$/.test(r.when.at || ""));
    if (!list.length) return;
    const last = { ...(Store.get("autoRun", {}) || {}) };
    let ch = false;
    for (const r of list) {
      const [h, m] = r.when.at.split(":").map(Number);
      const at = new Date(now.getFullYear(), now.getMonth(), now.getDate(), h, m).getTime();
      const wd = now.getDay() || 7;
      const key = day(now) + " " + r.when.at;
      if ((r.when.days || []).length && !r.when.days.includes(wd)) continue;
      if (now.getTime() < at || now.getTime() - at > 15 * 60e3 || last[r.id] === key || (r.since || 0) > at) continue;
      last[r.id] = key;
      ch = true;
      run(r);
    }
    if (ch) Store.set("autoRun", last);
  }
  let bat = null;
  /** Baterai: sekali tiap kali melewati batas, bukan terus-menerus. */
  function battery(b) {
    if (!b) return;
    const p = bat;
    bat = b;
    if (!p) return;
    fire("battery", (w) => { const n = Number(w.below) || 20; return !b.ac && !b.charging && b.level <= n && (p.level > n || p.ac || p.charging); }, { level: Math.round(b.level) });
    if (b.ac !== p.ac) fire("power", (w) => (w.to === "plug") === !!b.ac, { level: Math.round(b.level) });
    if (b.ac && b.level >= 100 && p.level < 100) fire("full");
  }
  function event(e) {
    if (e.type === "app") return fire("app", (w) => String(w.exe || "").toLowerCase() === e.exe, { app: e.exe });
    if (e.type !== "file") return;
    const k = String(e.path).toLowerCase();
    for (const [p, t] of made) if (Date.now() - t > 120e3) made.delete(p);
    if (made.has(k)) return;
    const ext = k.split(".").pop();
    // satu berkas = aturan pertama yang cocok saja yang boleh memindahkannya
    const hit = rules().find((r) => r.when.type === "file" && r.when.dir === e.dir && (!String(r.when.ext || "").trim() || String(r.when.ext).toLowerCase().split(/[\s,;.]+/).filter(Boolean).includes(ext)));
    if (hit) run(hit, { path: e.path, dir: e.dir });
  }
  function start() {
    listen("auto-event", event);
    listen("auto-run", (id) => { const r = (Store.get("automations", []) || []).find((r) => r.id === id); if (r) run(r); });
    setInterval(clock, 20e3);
    clock();
    setTimeout(() => fire("start"), 4000);
    listen("phone-batch", () => fire("phone"));
  }
  return { start, battery, _clock: clock, _event: event, _run: run };
})();
