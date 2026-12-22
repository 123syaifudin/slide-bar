"use strict";
/* =========================================================
   DeckCraft — Pencarian cepat (Ctrl+Alt+Spasi)
   ========================================================= */

const { Store, invoke, listen, settings, applyTheme, uid, esc, $, el, toast, TOOLS, toolIcon, Timer, parseReminder, fmtRemind, DEMO, T } = SB;

const sp = $("#sp");
const q = $("#q");
const resBox = $("#res");
let results = [];
let sel = 0;
let sources = { apps: [], recent: [] };
let sourcesAt = 0;
let closing = false;
let hideTimer = 0;
let openedAt = 0;
let hadFocus = false; // tutup saat kehilangan fokus HANYA bila jendela sempat fokus
const iconCache = new Map();

/* ---------------- Buka / tutup ---------------- */

function show() {
  clearTimeout(hideTimer);
  closing = false;
  openedAt = Date.now();
  hadFocus = document.hasFocus();
  sp.classList.remove("out", "in");
  void sp.offsetWidth;
  sp.classList.add("in");
  q.value = "";
  update();
  setTimeout(() => q.focus(), 30);
  if (Date.now() - sourcesAt > 60e3) loadSources();
}
function close() {
  if (closing || DEMO) return;
  closing = true;
  sp.classList.remove("in");
  sp.classList.add("out");
  hideTimer = setTimeout(() => invoke("hide_search"), 130);
}
listen("search-open", show);
listen("search-close", close);
if (!DEMO)
  T.window.getCurrentWindow().onFocusChanged(({ payload: focused }) => {
    if (focused) {
      hadFocus = true;
      if (!closing) setTimeout(() => q.focus(), 0);
      return;
    }
    // Abaikan "blur" sesaat setelah dibuka (Windows kadang memindah fokus sebentar)
    if (hadFocus && Date.now() - openedAt > 350) close();
  });
document.addEventListener("mousedown", (e) => {
  if (!sp.contains(e.target)) close();
});

async function loadSources() {
  try {
    sources = (await invoke("search_sources")) || sources;
    sourcesAt = Date.now();
    update();
  } catch (_) {}
}

/* ---------------- Pencocokan ---------------- */

function score(query, text) {
  const t = text.toLowerCase();
  if (!query) return 1;
  if (t === query) return 100;
  if (t.startsWith(query)) return 85;
  if (new RegExp("(^|[\\s\\-_.()/])" + query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).test(t)) return 65;
  if (t.includes(query)) return 45;
  // huruf berurutan: "vsc" → "Visual Studio Code"
  let i = 0;
  for (const c of t) if (c === query[i]) i++;
  return i === query.length && query.length > 1 ? 15 : 0;
}
function mark(text, query) {
  const i = query ? text.toLowerCase().indexOf(query) : -1;
  if (i < 0) return esc(text);
  return esc(text.slice(0, i)) + "<mark>" + esc(text.slice(i, i + query.length)) + "</mark>" + esc(text.slice(i + query.length));
}
const tool = (id) => TOOLS.find((t) => t.id === id);
const bonus = (s) => (s > 0 ? s + 5 : 0); // item yang disematkan sedikit didahulukan

/* ---------------- Aksi ---------------- */

function openPath(path) {
  invoke("open_item", { path }).catch(() => toast("Tidak bisa dibuka"));
  close();
}
function openTool(id) {
  invoke("open_panel", { tool: id, ax: 0, ay: 240 }).catch(() => {});
  if (DEMO) return;
}
async function copy(text, label) {
  await invoke("copy_text", { text }).catch(() => {});
  toast(label || "Disalin");
  setTimeout(close, 450);
}

/* ---------------- Susun hasil ---------------- */

function build(raw) {
  const query = raw.trim().toLowerCase();
  const out = [];
  const push = (group, items, max) => {
    items.sort((a, b) => b.s - a.s);
    items.slice(0, max).forEach((it, i) => out.push({ ...it, group: i === 0 ? group : null }));
  };

  // Tambah tugas: "+ Kirim RAB jam 3 sore"
  if (raw.trim().startsWith("+") && raw.trim().length > 1) {
    const p = parseReminder(raw.trim().slice(1).trim());
    out.push({
      group: "Tugas baru",
      icon: toolIcon(tool("todo"), 28),
      t1: esc(p.text),
      t2: p.at ? "🔔 Pengingat " + esc(fmtRemind(p.at)) : "Tambahkan ke To-do",
      hint: "Enter untuk menambah",
      run: () => {
        const list = Store.get("todos", []);
        list.unshift({ id: uid(), text: p.text, done: false, ...(p.at ? { remindAt: p.at } : {}), createdAt: Date.now(), updatedAt: Date.now() });
        Store.set("todos", list);
        toast("Tugas ditambahkan" + (p.at ? " · " + fmtRemind(p.at) : ""));
        setTimeout(close, 500);
      },
    });
    return out;
  }

  // Kalkulator
  const c = query && /[\d]/.test(query) ? Calc.run(raw) : null;
  if (c && c.ok && !/^\d+$/.test(raw.trim())) {
    const txt = c.kind === "calc" ? Calc.fmt(c.value) : c.text;
    out.push({ group: "Hasil hitung", calc: true, icon: toolIcon(tool("calc"), 28), t1: "= " + esc(c.text), t2: esc(raw.trim()) + (c.kind === "calc" && Math.abs(c.value) >= 1000 ? " · " + Calc.rupiah(c.value) : ""), hint: "Enter untuk menyalin", run: () => copy(txt, "Hasil disalin") });
  }

  // Perintah
  const cmds = [
    { k: "kalkulator hitung calculator", t: "Kalkulator", tool: "calc" },
    { k: "clipboard salin riwayat", t: "Riwayat clipboard", tool: "clip" },
    { k: "to-do todo tugas", t: "To-do", tool: "todo" },
    { k: "fokus pomodoro timer", t: "Timer fokus", tool: "focus" },
    { k: "workspace ruang kerja", t: "Workspace", tool: "work" },
    { k: "warna color picker ambil", t: "Ambil warna dari layar", tool: "color", run: () => (close(), setTimeout(() => invoke("pick_color").catch(() => {}), 200)) },
    { k: "musik music volume lagu", t: "Musik & volume", tool: "music" },
    { k: "mulai fokus 25 menit start", t: `Mulai fokus ${settings().pomodoro.focus} menit`, tool: "focus", run: () => (Timer.setMode("focus"), Timer.start(), toast("Fokus dimulai"), setTimeout(close, 500)) },
    { k: "developer pembuat profil donasi donatur dukung traktir trakteer misterx", t: "Developer & donatur", tool: "dev" },
    { k: "pengaturan settings setelan", t: "Pengaturan DeckCraft", icon: "⚙️", run: () => (invoke("open_settings"), close()) },
    { k: "sembunyikan hide bar", t: "Sembunyikan / tampilkan bar", icon: "↔️", run: () => (invoke("hide_bar"), close()) },
  ];
  if (query)
    push(
      "Perintah",
      cmds
        .map((m) => ({ s: Math.max(score(query, m.t), score(query, m.k)), icon: m.tool ? toolIcon(tool(m.tool), 28) : m.icon, t1: mark(m.t, query), t2: "DeckCraft", hint: "Enter", run: m.run || (() => (openTool(m.tool), close())) }))
        .filter((m) => m.s >= 45),
      3
    );

  // Aplikasi: sematan + Start Menu
  const pinned = Store.get("items", []);
  const seen = new Set();
  const apps = [];
  for (const it of pinned.filter((i) => i.kind === "app")) {
    seen.add(it.name.toLowerCase());
    apps.push({ s: bonus(score(query, it.name)), path: it.path, t1: mark(it.name, query), t2: "Disematkan", run: () => openPath(it.path) });
  }
  for (const a of sources.apps || []) {
    if (seen.has(a.name.toLowerCase())) continue;
    apps.push({ s: score(query, a.name), path: a.path, t1: mark(a.name, query), t2: "Aplikasi", run: () => openPath(a.path) });
  }
  push("Aplikasi", apps.filter((a) => a.s > 0), query ? 6 : 5);

  // File & folder: sematan + baru dibuka
  const files = [];
  for (const it of pinned.filter((i) => i.kind !== "app"))
    files.push({ s: bonus(score(query, it.name)), path: it.path, folder: it.kind === "folder", t1: mark(it.name, query), t2: it.kind === "folder" ? "Folder disematkan" : "File disematkan", run: () => openPath(it.path) });
  for (const r of sources.recent || []) files.push({ s: score(query, r.name) + (query ? 0 : 2), path: r.path, t1: mark(r.name, query), t2: "Dibuka " + SB.timeAgo(r.at), run: () => openPath(r.path) });
  push(query ? "File & folder" : "Terbaru", files.filter((f) => f.s > 0), query ? 6 : 5);

  if (query) {
    // Workspace
    push(
      "Workspace",
      Store.get("workspaces", [])
        .map((w) => ({ s: score(query, w.name), icon: w.emoji || "📁", t1: mark(w.name, query), t2: `${w.paths.length} item · buka semua`, hint: "Enter", run: () => openWorkspace(w) }))
        .filter((w) => w.s > 0),
      3
    );
    // Tugas
    push(
      "Tugas",
      Store.get("todos", [])
        .filter((t) => !t.deleted && !t.done)
        .map((t) => ({ s: score(query, t.text), icon: toolIcon(tool("todo"), 28), t1: mark(t.text, query), t2: t.remindAt ? "🔔 " + esc(fmtRemind(t.remindAt)) : "Belum selesai", hint: "Enter untuk centang", run: () => doneTodo(t.id) }))
        .filter((t) => t.s >= 15),
      4
    );
    // Clipboard
    const clips = [...Store.get("snippets", []).filter((x) => !x.deleted).map((x) => ({ ...x, pin: true })), ...Store.get("clipHistory", [])];
    push(
      "Clipboard",
      clips
        .map((x) => ({ s: x.text.toLowerCase().includes(query) ? (x.pin ? 50 : 40) : 0, icon: toolIcon(tool("clip"), 28), t1: mark(x.text.replace(/\s+/g, " ").slice(0, 120), query), t2: x.pin ? "📌 Disematkan" : SB.timeAgo(x.at), hint: "Enter untuk menyalin", run: () => copy(x.text) }))
        .filter((x) => x.s > 0),
      4
    );
  }
  return out;
}

async function openWorkspace(w) {
  close();
  for (const p of w.paths) {
    await invoke("open_item", { path: p.path }).catch(() => {});
    await new Promise((r) => setTimeout(r, 350));
  }
}
function doneTodo(id) {
  const list = Store.get("todos", []);
  const t = list.find((x) => x.id === id);
  if (t) Object.assign(t, { done: true, doneAt: Date.now(), updatedAt: Date.now() });
  Store.set("todos", list);
  toast("Tugas selesai ✓");
  update();
}

/* ---------------- Tampilkan ---------------- */

const FOLDER_ICO = '<svg viewBox="0 0 32 32"><path d="M3 8.5A2.5 2.5 0 0 1 5.5 6h6.2c.7 0 1.3.3 1.8.8L15 8.3h11.5A2.5 2.5 0 0 1 29 10.8V24a2.5 2.5 0 0 1-2.5 2.5h-21A2.5 2.5 0 0 1 3 24z" fill="#3a9bf4"/></svg>';
const FILE_ICO = '<svg viewBox="0 0 32 32"><path d="M8 3.5h11l7 7v17a1.5 1.5 0 0 1-1.5 1.5h-16A1.5 1.5 0 0 1 7 27.5V5A1.5 1.5 0 0 1 8 3.5z" fill="#fff" stroke="#aeaeb2"/></svg>';

function update() {
  results = build(q.value);
  sel = 0;
  render();
}

function render() {
  resBox.replaceChildren();
  if (!results.length) {
    if (q.value.trim()) resBox.append(el("div", "none", `Tidak ada hasil untuk “${esc(q.value.trim())}”. Awali dengan + untuk menambahkannya sebagai tugas.`));
    return;
  }
  results.forEach((r, i) => {
    if (r.group) resBox.append(el("div", "grp", esc(r.group)));
    const b = el("button", "it" + (r.calc ? " calc" : "") + (i === sel ? " sel" : ""));
    b.tabIndex = -1;
    const ico = el("span", "ico");
    if (r.icon) ico.innerHTML = r.icon;
    else if (r.path) {
      ico.innerHTML = r.folder ? FOLDER_ICO : FILE_ICO;
      if (!r.folder) loadIcon(r.path, ico);
    }
    b.append(ico, el("span", "tt", `<div class="t1">${r.t1}</div>${r.t2 ? `<div class="t2">${r.t2}</div>` : ""}`), el("span", "hint", r.hint || "Enter"));
    b.addEventListener("mousemove", () => {
      if (sel !== i) {
        sel = i;
        mark2();
      }
    });
    b.addEventListener("click", () => r.run());
    resBox.append(b);
  });
}
function mark2() {
  [...resBox.querySelectorAll(".it")].forEach((n, i) => n.classList.toggle("sel", i === sel));
  const cur = resBox.querySelectorAll(".it")[sel];
  if (cur) cur.scrollIntoView({ block: "nearest" });
}
function loadIcon(path, node) {
  const apply = (u) => {
    if (!u) return;
    const img = new Image();
    img.src = u;
    img.onload = () => node.replaceChildren(img);
  };
  if (iconCache.has(path)) return apply(iconCache.get(path));
  invoke("file_icon", { path })
    .then((u) => {
      if (u) iconCache.set(path, u);
      apply(u);
    })
    .catch(() => {});
}

q.addEventListener("input", update);
q.addEventListener("keydown", (e) => {
  if (e.key === "ArrowDown" || (e.key === "Tab" && !e.shiftKey)) {
    e.preventDefault();
    sel = Math.min(results.length - 1, sel + 1);
    mark2();
  } else if (e.key === "ArrowUp" || (e.key === "Tab" && e.shiftKey)) {
    e.preventDefault();
    sel = Math.max(0, sel - 1);
    mark2();
  } else if (e.key === "Enter") {
    e.preventDefault();
    if (results[sel]) results[sel].run();
  } else if (e.key === "Escape") {
    if (q.value) {
      q.value = "";
      update();
    } else close();
  }
});
document.addEventListener("contextmenu", (e) => e.target !== q && e.preventDefault());

(async function start() {
  await Store.init();
  await Store.load("clipHistory");
  applyTheme(settings(), false);
  Store.on("settings", () => applyTheme(settings(), false));
  Store.on(["todos", "items", "clipHistory", "snippets", "workspaces"], () => !closing && update());
  show();
  loadSources();
})();
