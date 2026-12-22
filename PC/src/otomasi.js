"use strict";
/* DeckCraft — Otomasi: "saat ini terjadi, kerjakan itu". Penyusun aturannya (mesinnya di otomasi-inti.js). */
const OtomasiTool = (() => {
  const { Store, invoke, $, el, esc, toast, uid, DEMO, T, timeAgo } = SB;
  const EN = SB.lang() === "en";
  const L = (id, en) => (EN ? en : id);
  const view = () => $('.view[data-view="otomasi"]');
  const list = () => Store.get("automations", []) || [];
  const DAYS = EN ? ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] : ["Sen", "Sel", "Rab", "Kam", "Jum", "Sab", "Min"];
  const base = (p) => String(p || "").split(/[\\/]/).filter(Boolean).pop() || "";
  const WHEN = {
    time: ["⏰", L("Pada jam tertentu", "At a set time")], start: ["🚀", L("DeckCraft dibuka", "DeckCraft starts")], app: ["🪟", L("Aplikasi dibuka", "An app opens")], file: ["📥", L("Ada berkas baru di folder", "A new file in a folder")],
    battery: ["🪫", L("Baterai rendah", "Battery is low")], power: ["🔌", L("Pengisi daya", "Charger")], full: ["🔋", L("Baterai penuh", "Battery is full")], phone: ["📱", L("Berkas masuk dari HP", "Files arrive from the phone")],
  };
  const DO = {
    notify: L("Tampilkan notifikasi", "Show a notification"), open: L("Buka aplikasi, berkas, atau folder", "Open an app, file, or folder"), workspace: L("Buka workspace", "Open a workspace"), move: L("Pindahkan berkas ke folder", "Move the file to a folder"), sort: L("Rapikan berkas menurut jenis", "Sort the file by type"), openfile: L("Buka berkasnya", "Open the file"),
    todo: L("Tambah tugas", "Add a task"), focus: L("Mulai sesi fokus", "Start a focus session"), volume: L("Atur volume", "Set the volume"), media: L("Putar atau jeda musik", "Play or pause music"), theme: L("Ganti tema", "Change the theme"), eco: L("Mode hemat", "Saver mode"), dock: L("Ganti profil Dock", "Change Dock profile"),
  };
  const FILE_ONLY = new Set(["move", "sort", "openfile"]);
  const TPL = [
    ["📥", L("Rapikan Downloads", "Tidy Downloads"), L("Berkas baru langsung masuk subfolder Gambar, Dokumen, Video, dan lainnya", "New files go straight into subfolders by type"), () => ({ when: { type: "file", dir: "", ext: "" }, do: [{ type: "sort", dir: "" }] })],
    ["☀️", L("Mulai kerja", "Start of work"), L("Setiap hari kerja jam 08:00, buka workspace dan mulai fokus", "On weekdays at 08:00, open a workspace and start focusing"), () => ({ when: { type: "time", at: "08:00", days: [1, 2, 3, 4, 5] }, do: [{ type: "workspace", id: "" }, { type: "focus" }] })],
    ["🌙", L("Tema malam", "Evening theme"), L("Jam 18:00 pindah ke tema gelap", "Switch to the dark theme at 18:00"), () => ({ when: { type: "time", at: "18:00", days: [] }, do: [{ type: "theme", value: "dark" }] })],
    ["🪫", L("Hemat baterai", "Save battery"), L("Di bawah 25%, nyalakan Mode hemat dan beri tahu", "Below 25%, turn on Saver mode and tell me"), () => ({ when: { type: "battery", below: 25 }, do: [{ type: "eco", value: "on" }, { type: "notify", text: L("Baterai tinggal {level}%", "Battery at {level}%") }] })],
    ["🔋", L("Cabut pengisi daya", "Unplug the charger"), L("Beri tahu saat baterai penuh", "Tell me when the battery is full"), () => ({ when: { type: "full" }, do: [{ type: "notify", text: L("Baterai penuh, cabut pengisi daya", "Battery full, unplug the charger") }] })],
  ];
  let draft = null;

  const whenText = (w) => {
    if (w.type === "time") return `${w.at} · ${!(w.days || []).length || w.days.length === 7 ? L("setiap hari", "every day") : w.days.slice().sort().map((d) => DAYS[d - 1]).join(", ")}`;
    if (w.type === "app") return `${WHEN.app[1]}: ${w.exe || "…"}`;
    if (w.type === "file") return `${L("Berkas baru di", "New file in")} ${base(w.dir) || "…"}${w.ext ? ` (${w.ext})` : ""}`;
    if (w.type === "battery") return `${L("Baterai", "Battery")} ≤ ${w.below || 20}%`;
    if (w.type === "power") return w.to === "plug" ? L("Pengisi daya dipasang", "Charger plugged in") : L("Pengisi daya dicabut", "Charger unplugged");
    return (WHEN[w.type] || ["", ""])[1];
  };
  const doText = (a) => {
    if (a.type === "open") return `${L("Buka", "Open")} ${base(a.path) || "…"}`;
    if (a.type === "workspace") return `${L("Workspace", "Workspace")} ${((Store.get("workspaces", []) || []).find((w) => w.id === a.id) || {}).name || "…"}`;
    if (a.type === "move") return `${L("Pindahkan ke", "Move to")} ${base(a.dir) || "…"}`;
    if (a.type === "volume") return `Volume ${a.value}%`;
    return DO[a.type] || a.type;
  };

  /** Apa yang masih kurang pada satu aturan ("" = siap dinyalakan). */
  function missing(r) {
    const w = r.when;
    if (!r.do.length) return L("Tambahkan minimal satu tindakan", "Add at least one action");
    if (w.type === "file" && !w.dir) return L("Pilih folder yang diawasi", "Choose the folder to watch");
    if (w.type === "app" && !w.exe) return L("Pilih aplikasinya", "Choose the app");
    if (w.type === "time" && !/^\d\d:\d\d$/.test(w.at || "")) return L("Isi jamnya", "Set the time");
    for (const a of r.do) {
      if (FILE_ONLY.has(a.type) && w.type !== "file") return `“${DO[a.type]}” ${L("hanya untuk pemicu berkas baru", "only works with the new file trigger")}`;
      if (a.type === "open" && !a.path) return L("Pilih apa yang dibuka", "Choose what to open");
      if (a.type === "move" && !a.dir) return L("Pilih folder tujuan", "Choose the destination folder");
      if (a.type === "workspace" && !a.id) return L("Pilih workspace", "Choose a workspace");
      if (a.type === "dock" && !a.id) return L("Pilih profil Dock", "Choose a Dock profile");
      if ((a.type === "notify" || a.type === "todo") && !String(a.text || "").trim()) return L("Isi teksnya", "Write the text");
    }
    return "";
  }

  function render() {
    const v = view();
    if (!v) return;
    draft ? edit(v) : home(v);
  }
  function home(v) {
    v.innerHTML = `<header class="vh"><h1>${L("Otomasi", "Automation")}</h1><span class="vh-meta">${L("Saat ini terjadi, kerjakan itu", "When this happens, do that")}</span></header>`;
    const b = el("div", "tool-body");
    const rs = list();
    if (rs.length) {
      const box = el("div", "up-list");
      for (const r of rs) {
        const c = el("div", "au-card" + (r.on ? "" : " off"), `<span class="au-ic">${(WHEN[r.when.type] || ["⚡"])[0]}</span><button class="au-t"><b data-raw>${esc(r.name)}</b><small data-raw>${esc(whenText(r.when))} → ${esc(r.do.map(doText).join(", "))}</small></button>`);
        c.querySelector(".au-t").addEventListener("click", () => ((draft = structuredClone(r)), render()));
        const sw = el("input", "switch sm");
        sw.type = "checkbox";
        sw.checked = !!r.on;
        sw.setAttribute("aria-label", r.name);
        sw.addEventListener("change", () => {
          const m = sw.checked && missing(r);
          if (m) { sw.checked = false; draft = structuredClone(r); render(); return toast(m); }
          Store.set("automations", list().map((x) => (x.id === r.id ? { ...x, on: sw.checked, since: Date.now() } : x)));
          render();
        });
        c.append(sw);
        box.append(c);
      }
      b.append(box);
    }
    const nb = el("button", "pill-btn primary", L("+ Buat otomasi", "+ New automation"));
    nb.addEventListener("click", () => ((draft = { id: uid(), on: true, isNew: true, name: "", when: { type: "time", at: "08:00", days: [] }, do: [] }), render()));
    b.append(nb, el("div", "sub-head", `<span>${L("Contoh siap pakai", "Ready-made examples")}</span>`));
    const g = el("div", "up-list");
    for (const [ic, n, d, mk] of TPL) {
      const t = el("button", "au-card tpl", `<span class="au-ic">${ic}</span><span class="au-t"><b>${n}</b><small>${d}</small></span>`);
      t.addEventListener("click", () => ((draft = { id: uid(), on: true, isNew: true, name: n, ...mk() }), render()));
      g.append(t);
    }
    b.append(g);
    const log = Store.get("autoLog", []) || [];
    if (log.length) {
      b.append(el("div", "sub-head", `<span>${L("Terakhir berjalan", "Recent runs")}</span>`));
      const l = el("div", "up-list");
      for (const x of log.slice(0, 6)) l.append(el("div", "nt-row", `<span class="nt-ic">${x.err ? "⚠️" : "✅"}</span><span class="nt-t"><b data-raw>${esc(x.name)}</b><small><span data-raw>${esc(x.err ? SB.tr(x.err) : x.file || "")}</span>${x.err || x.file ? " · " : ""}<span>${esc(timeAgo(x.at))}</span></small></span>`));
      b.append(l);
    }
    v.append(b);
  }

  const sel = (opts, val, on) => {
    const s = el("select");
    for (const [k, t] of opts) s.append(new Option(t, k, false, k === val));
    s.addEventListener("change", () => on(s.value));
    return s;
  };
  const inp = (type, val, on, ph) => {
    const i = el("input", "txt");
    i.type = type; i.value = val ?? ""; if (ph) i.placeholder = ph;
    i.addEventListener("input", () => on(i.value));
    return i;
  };
  const pick = (label, val, kind, on) => {
    const b = el("button", "pill-btn", `<span${val ? " data-raw" : ""}>${esc(val ? base(val) : label)}</span>`);
    if (val) b.title = val;
    b.addEventListener("click", async () => {
      const p = (await withDialog(() => invoke("pick_items", { kind }).catch(() => []))) || [];
      if (p.length) { on(p[0].path); render(); }
    });
    return b;
  };

  async function runningApps(box) {
    box.replaceChildren(el("small", "ln-note", L("Memuat…", "Loading…")));
    const d = await invoke("care_apps").catch(() => null);
    const names = [...new Set(((d && d.apps) || []).filter((a) => !a.system && a.exe).map((a) => base(a.exe)))].slice(0, 24);
    box.replaceChildren(...names.map((n) => { const c = el("button", "ai-chip", esc(n)); c.dataset.raw = ""; c.addEventListener("click", () => ((draft.when.exe = n), render())); return c; }));
    if (!names.length) box.textContent = L("Buka aplikasinya dulu, lalu coba lagi.", "Open the app first, then try again.");
  }

  function edit(v) {
    const d = draft, w = d.when;
    v.innerHTML = "";
    const hd = el("header", "vh", `<h1>${d.isNew ? L("Otomasi baru", "New automation") : L("Ubah otomasi", "Edit automation")}</h1>`);
    const b = el("div", "tool-body");
    const nm = inp("text", d.name, (x) => (d.name = x), L("Nama, mis. Rapikan Downloads", "Name, e.g. Tidy Downloads"));
    nm.maxLength = 60;
    b.append(nm, el("div", "sub-head", `<span>${L("Saat", "When")}</span>`));
    const box = el("div", "opts au-e");
    const r1 = el("div", "opt");
    r1.append(sel(Object.entries(WHEN).map(([k, x]) => [k, x[1]]), w.type, (t) => { d.when = { type: t, ...({ time: { at: "08:00", days: [] }, file: { dir: "", ext: "" }, app: { exe: "" }, battery: { below: 20 }, power: { to: "plug" } }[t] || {}) }; render(); }));
    box.append(r1);
    const r2 = el("div", "opt");
    if (w.type === "time") {
      const t = inp("time", w.at, (x) => (w.at = x));
      t.classList.add("short");
      const ds = el("div", "au-days");
      DAYS.forEach((n, i) => { const c = el("button", (w.days || []).includes(i + 1) ? "on" : "", n); c.addEventListener("click", () => { w.days = (w.days || []).includes(i + 1) ? w.days.filter((x) => x !== i + 1) : [...(w.days || []), i + 1]; c.classList.toggle("on"); }); ds.append(c); });
      r2.append(t, ds);
      box.append(r2, el("p", "ln-note", L("Tanpa hari yang dipilih berarti setiap hari.", "No days selected means every day.")));
    } else if (w.type === "file") {
      r2.append(pick(L("Pilih folder…", "Choose folder…"), w.dir, "folder", (p) => (w.dir = p)), inp("text", w.ext, (x) => (w.ext = x), L("Jenis, mis. pdf, jpg (kosong = semua)", "Types, e.g. pdf, jpg (empty = all)")));
      box.append(r2);
    } else if (w.type === "app") {
      const chips = el("div", "au-apps");
      const lb = el("button", "pill-btn", L("Pilih dari yang terbuka", "Choose from open apps"));
      lb.addEventListener("click", () => runningApps(chips));
      r2.append(inp("text", w.exe, (x) => (w.exe = x.trim()), L("Nama program, mis. SketchUp.exe", "Program name, e.g. SketchUp.exe")), lb);
      box.append(r2, chips);
    } else if (w.type === "battery") {
      const n = inp("number", w.below, (x) => (w.below = Math.max(5, Math.min(95, Number(x) || 20))));
      n.classList.add("short"); n.min = 5; n.max = 95;
      r2.append(el("span", "opt-l", L("Turun sampai (%)", "Drops to (%)")), n);
      box.append(r2);
    } else if (w.type === "power") {
      r2.append(sel([["plug", L("Dipasang", "Plugged in")], ["unplug", L("Dicabut", "Unplugged")]], w.to, (x) => (w.to = x)));
      box.append(r2);
    }
    b.append(box, el("div", "sub-head", `<span>${L("Kerjakan", "Do")}</span>`));
    const db = el("div", "opts au-e");
    d.do.forEach((a, i) => {
      const r = el("div", "opt");
      r.append(sel(Object.entries(DO).filter(([k]) => !FILE_ONLY.has(k) || w.type === "file" || k === a.type), a.type, (t) => { d.do[i] = { type: t, ...({ volume: { value: 30 }, media: { value: "toggle" }, theme: { value: "dark" }, eco: { value: "on" } }[t] || {}) }; render(); }));
      if (a.type === "notify" || a.type === "todo") r.append(inp("text", a.text, (x) => (a.text = x), w.type === "file" ? L("Teks, boleh memakai {file}", "Text, may use {file}") : L("Teks", "Text")));
      if (a.type === "open") r.append(pick(L("Aplikasi…", "App…"), a.path, "app", (p) => (a.path = p)), pick(L("Folder…", "Folder…"), "", "folder", (p) => (a.path = p)), pick(L("Berkas…", "File…"), "", "file", (p) => (a.path = p)));
      if (a.type === "move") r.append(pick(L("Folder tujuan…", "Destination…"), a.dir, "folder", (p) => (a.dir = p)));
      if (a.type === "sort") r.append(pick(L("Di folder yang sama", "In the same folder"), a.dir, "folder", (p) => (a.dir = p)));
      if (a.type === "workspace") r.append(sel([["", L("Pilih…", "Choose…")], ...(Store.get("workspaces", []) || []).map((x) => [x.id, x.name])], a.id || "", (x) => (a.id = x)));
      if (a.type === "dock") r.append(sel([["", L("Pilih…", "Choose…")], ...((Store.get("dockProfiles", null) || {}).list || []).map((x) => [x.id, x.name])], a.id || "", (x) => (a.id = x)));
      if (a.type === "volume") { const n = inp("number", a.value, (x) => (a.value = Math.max(0, Math.min(100, Number(x) || 0)))); n.classList.add("short"); r.append(n, el("span", "ln-note", "%")); }
      if (a.type === "media") r.append(sel([["toggle", L("Putar atau jeda", "Play or pause")], ["pause", L("Jeda", "Pause")], ["next", L("Lagu berikutnya", "Next track")]], a.value, (x) => (a.value = x)));
      if (a.type === "theme") r.append(sel([["dark", L("Gelap", "Dark")], ["light", L("Terang", "Light")], ["auto", L("Otomatis", "Automatic")]], a.value, (x) => (a.value = x)));
      if (a.type === "eco") r.append(sel([["on", L("Nyala", "On")], ["auto", L("Otomatis", "Automatic")], ["off", L("Mati", "Off")]], a.value, (x) => (a.value = x)));
      const x = el("button", "ib", "✕");
      x.title = L("Hapus", "Delete");
      x.addEventListener("click", () => (d.do.splice(i, 1), render()));
      r.append(x);
      db.append(r);
    });
    if (d.do.length < 8) {
      const ad = el("button", "hp-link sm", L("+ Tambah tindakan", "+ Add action"));
      ad.addEventListener("click", () => (d.do.push({ type: "notify", text: "" }), render()));
      db.append(ad);
    }
    b.append(db);
    const f = el("div", "au-f");
    const bk = el("button", "pill-btn", L("Batal", "Cancel"));
    bk.addEventListener("click", () => ((draft = null), render()));
    f.append(bk);
    if (!d.isNew) {
      const dl = el("button", "pill-btn", L("Hapus", "Delete"));
      let arm = 0;
      dl.addEventListener("click", () => { if (Date.now() - arm > 4000) { arm = Date.now(); dl.textContent = L("Yakin? Klik lagi", "Sure? Click again"); return; } Store.set("automations", list().filter((x) => x.id !== d.id)); draft = null; render(); });
      const tr = el("button", "pill-btn", L("Coba sekarang", "Try now"));
      tr.addEventListener("click", () => { DEMO ? SB.emitDemo("auto-run", d.id, "main") : T.event.emitTo("main", "auto-run", d.id); toast(L("Dijalankan sekali", "Ran once")); });
      if (w.type !== "file") f.append(tr);
      f.append(dl);
    }
    const sv = el("button", "pill-btn primary", L("Simpan", "Save"));
    sv.addEventListener("click", () => {
      const m = missing(d);
      if (m) return toast(m);
      const out = { id: d.id, on: true, name: (d.name || "").trim() || whenText(d.when), when: d.when, do: d.do, since: Date.now() };
      const l = list();
      Store.set("automations", l.some((x) => x.id === d.id) ? l.map((x) => (x.id === d.id ? out : x)) : [...l, out]);
      draft = null;
      toast(L("Otomasi aktif", "Automation is on"));
      render();
    });
    f.append(sv);
    b.append(f);
    v.append(hd, b);
  }
  return { show: render };
})();
