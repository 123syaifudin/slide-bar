"use strict";
/* =========================================================
   DeckCraft — Dock melayang ala Mac
   Ikon membesar saat disentuh mouse, aplikasi yang terbuka,
   pratinjau jendela, tumpukan folder, Recycle Bin, profil.
   ========================================================= */

const { Store, invoke, listen, settings, applyTheme, uid, esc, $, $$, el, DEMO, T } = SB;

const stage = $("#stage");
const bar = $("#bar");
const pop = $("#pop");
const label = $("#label");

let cfg = settings().dock;
let atTop = false;
let wins = [];
let shown = false;
let popKind = null;
let popKey = null;
let lastLayout = "";
let baseW = 0;
const exeMap = new Map(); // path sematan → path .exe (huruf kecil)
const ICON = new Map();
const iconWait = new Set();
const bounceUntil = new Map(); // key → waktu selesai memantul
const attention = new Map(); // key → hwnd yang minta perhatian
let model = { apps: [], mins: [] };

const base = (p) => String(p).split(/[\\/]/).pop();
const stem = (p) => base(p).replace(/\.[^.]+$/, "").toLowerCase();
const later = (ms) => new Promise((r) => setTimeout(r, ms));

/* ---------------- Profil Dock ---------------- */

function profiles() {
  const p = Store.get("dockProfiles", null);
  if (p && Array.isArray(p.list) && p.list.length) return p;
  return { active: "p1", list: [{ id: "p1", name: "Utama", apps: [], stacks: [], from: "", to: "" }] };
}
function curProf() {
  const p = profiles();
  return p.list.find((x) => x.id === p.active) || p.list[0];
}
function updateProf(fn) {
  const p = structuredClone(profiles());
  const c = p.list.find((x) => x.id === p.active) || p.list[0];
  c.apps ||= [];
  c.stacks ||= [];
  fn(c, p);
  Store.set("dockProfiles", p);
}
function setActiveProfile(id) {
  const p = structuredClone(profiles());
  if (!p.list.some((x) => x.id === id) || p.active === id) return;
  p.active = id;
  Store.set("dockProfiles", p);
}

/* Ganti profil otomatis menurut jam (mis. "Kerja" 08.00–16.00) */
let lastRule = null;
function checkProfileRules() {
  const p = profiles();
  const now = new Date();
  const m = now.getHours() * 60 + now.getMinutes();
  const toMin = (s) => {
    const x = /^(\d{1,2})[.:](\d{2})$/.exec(String(s || "").trim());
    return x ? Number(x[1]) * 60 + Number(x[2]) : null;
  };
  const hit = p.list.find((x) => {
    const a = toMin(x.from);
    const b = toMin(x.to);
    if (a == null || b == null) return false;
    return a <= b ? m >= a && m < b : m >= a || m < b;
  });
  const id = hit ? hit.id : null;
  if (id !== lastRule) {
    lastRule = id;
    if (id) setActiveProfile(id);
  }
}

/* ---------------- Model: sematan + jendela terbuka ---------------- */

function appName(w) {
  const parts = w.title.split(/\s[-–—|]\s/);
  const last = parts[parts.length - 1].trim();
  if (parts.length > 1 && last.length <= 28) return last;
  const s = stem(w.exe);
  return s ? s.charAt(0).toUpperCase() + s.slice(1) : w.title;
}

function buildModel() {
  const c = curProf();
  const pinned = (c.apps || []).map((a) => ({ type: "app", key: "p:" + a.path.toLowerCase(), path: a.path, icon: a.path, name: a.name, exe: (exeMap.get(a.path) || "").toLowerCase(), pinned: true, wins: [] }));
  const byExe = new Map();
  pinned.forEach((p) => p.exe && byExe.set(p.exe, p));
  const extra = [];
  for (const w of wins) {
    const ex = (w.exe || "").toLowerCase();
    if (!ex) continue;
    let it = byExe.get(ex) || pinned.find((p) => !p.exe && stem(p.path) === stem(ex));
    if (!it && cfg.running) {
      it = { type: "app", key: "r:" + ex, path: w.exe, icon: w.exe, name: appName(w), exe: ex, pinned: false, wins: [] };
      byExe.set(ex, it);
      extra.push(it);
    }
    if (it) it.wins.push(w);
  }
  model = { apps: [...pinned, ...extra], mins: cfg.minimized ? wins.filter((w) => w.min) : [], stacks: c.stacks || [] };
}

/* ---------------- Ikon ---------------- */

function iconHtml(path, name, kind) {
  if (ICON.get(path)) return `<img src="${ICON.get(path)}" data-icon="${esc(path)}" alt="" />`;
  loadIcon(path, kind);
  const letter = kind === "folder" ? "📁" : esc((name || "?").trim().charAt(0).toUpperCase());
  return `<span class="ph" data-icon="${esc(path)}"${kind === "folder" ? ' style="background:linear-gradient(145deg,#5ac8fa,#0a84ff)"' : ""}>${letter}</span>`;
}
function loadIcon(path, kind) {
  if (iconWait.has(path)) return;
  iconWait.add(path);
  invoke("file_icon", { path })
    .then((url) => {
      if (!url) return;
      ICON.set(path, url);
      $$("[data-icon]").forEach((n) => {
        if (n.dataset.icon !== path) return;
        const img = new Image();
        img.src = url;
        img.alt = "";
        img.dataset.icon = path;
        n.replaceWith(img);
      });
    })
    .catch(() => {})
    .finally(() => setTimeout(() => iconWait.delete(path), kind === "folder" ? 60000 : 8000));
}

const BIN_SVG = (full) =>
  `<svg viewBox="0 0 64 64"><defs><linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#f4f4f6"/><stop offset="1" stop-color="#c9c9ce"/></linearGradient></defs><path d="M14 18h36l-3.2 38a4 4 0 0 1-4 3.6H21.2a4 4 0 0 1-4-3.6z" fill="url(#bg)" stroke="#9a9aa0" stroke-width="1.4"/><path d="M24 25v27M32 25v27M40 25v27" stroke="#a7a7ad" stroke-width="2" stroke-linecap="round"/>${full ? '<path d="M18 18c2-6 6-9 9-7 2-5 8-6 11-2 3-3 9-1 9 4 2 0 4 2 4 5z" fill="#fff" stroke="#b5b5bb" stroke-width="1.2"/><path d="M24 13l6 5M38 11l-3 7" stroke="#8fc3ff" stroke-width="2"/>' : ""}<rect x="11" y="15" width="42" height="5" rx="2.5" fill="#dcdce0" stroke="#9a9aa0" stroke-width="1.2"/></svg>`;

/* ---------------- Gambar Dock ---------------- */

let binCount = 0;

function render() {
  buildModel();
  const now = Date.now();
  const apps = $("#s-apps");
  const run = $("#s-run");
  apps.replaceChildren();
  run.replaceChildren();
  model.apps.forEach((m, i) => {
    const n = el("div", "it app" + (m.wins.some((w) => w.active) ? " active" : "") + ((bounceUntil.get(m.key) || 0) > now ? " bounce" : "") + (attention.has(m.key) ? " attention" : ""));
    n.dataset.key = m.key;
    if (m.pinned) n.dataset.pinned = "1";
    n.innerHTML = `<div class="ic">${iconHtml(m.icon, m.name, "app")}</div>${m.wins.length ? '<i class="dot"></i>' : ""}`;
    // seperti Mac: aplikasi yang disematkan di kiri, aplikasi lain yang sedang terbuka setelah garis pemisah
    (m.pinned ? apps : run).append(n);
  });
  if (!model.apps.length) apps.append(el("div", "empty-tip", "Klik + untuk menambah aplikasi"));
  const add = el("div", "it add" + (model.apps.some((m) => m.pinned) ? " quiet" : ""), '<div class="ic"><svg viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg></div>');
  add.dataset.key = "add";
  apps.append(add);

  const mins = $("#s-min");
  mins.replaceChildren();
  for (const w of model.mins) {
    const n = el("div", "it minwin");
    n.dataset.key = "m:" + w.hwnd;
    n.innerHTML = `<div class="ic">${iconHtml(w.exe, appName(w), "app")}</div>`;
    mins.append(n);
  }

  const st = $("#s-stack");
  st.replaceChildren();
  for (const s of model.stacks) {
    const n = el("div", "it stack");
    n.dataset.key = "s:" + s.path;
    n.innerHTML = `<div class="ic">${iconHtml(s.path, s.name, "folder")}</div>`;
    st.append(n);
  }
  if (cfg.bin) {
    const n = el("div", "it bin");
    n.dataset.key = "bin";
    n.innerHTML = `<div class="ic">${BIN_SVG(binCount > 0)}</div>`;
    st.append(n);
  }

  renderProfileButton();
  renderWidgets();
  markSeps();
  // urutan muncul: dari tengah ke luar
  const its = $$(".it", bar);
  const mid = (its.length - 1) / 2;
  its.forEach((n, i) => n.style.setProperty("--d", Math.round(Math.abs(i - mid))));
  requestAnimationFrame(() => {
    if (!bases) baseW = bar.offsetWidth;
    relayout();
  });
}

/* Garis pemisah tipis di antara kelompok (aplikasi | diminimalkan | folder | widget) */
function markSeps() {
  // kelompok: [aplikasi] | [baru dibuka] | [jendela diminimalkan + folder + sampah] | [widget]
  let seen = false;
  for (const ids of [["s-apps"], ["s-run"], ["s-min", "s-stack"], ["s-wid"]]) {
    const nodes = ids.map((id) => $("#" + id));
    const first = nodes.find((n) => n.children.length > 0);
    nodes.forEach((n) => n.classList.remove("sep-before"));
    if (first && seen) first.classList.add("sep-before");
    if (first) seen = true;
  }
}

function renderProfileButton() {
  const p = profiles();
  const box = $("#s-prof");
  box.replaceChildren();
  if (p.list.length < 2) return;
  const c = curProf();
  const b = el("div", "prof", esc((c.name || "?").trim().charAt(0).toUpperCase()));
  b.dataset.key = "prof";
  box.append(b);
}

/* ---------------- Widget kecil ---------------- */

let battery = null;
let music = null;
function renderWidgets() {
  const box = $("#s-wid");
  box.replaceChildren();
  if (cfg.music && music && music.title) {
    const w = el("div", "wid music");
    w.dataset.key = "music";
    w.innerHTML = `<div class="art" style="${music.thumb ? `background-image:url('${music.thumb}')` : ""}"><svg viewBox="0 0 24 24">${music.playing ? '<path d="M7 5h3.5v14H7zM13.5 5H17v14h-3.5z"/>' : '<path d="M8 5l11 7-11 7z"/>'}</svg></div><div class="t"><b>${esc(music.title)}</b><small>${esc(music.artist || "")}</small></div>`;
    box.append(w);
  }
  if (cfg.battery && battery) {
    const pct = Math.round(battery.level * 100);
    const w = el("div", "wid bat");
    w.dataset.key = "battery";
    w.innerHTML = `<div class="shape"><div class="fill${pct <= 20 && !battery.charging ? " low" : ""}" style="width:${pct}%"></div></div><small>${pct}%${battery.charging ? " ⚡" : ""}</small>`;
    box.append(w);
  }
  if (cfg.clock) {
    const d = new Date();
    const w = el("div", "wid clock");
    w.dataset.key = "clock";
    w.innerHTML = `<b>${String(d.getHours()).padStart(2, "0")}${SB.DEC === "." ? ":" : "."}${String(d.getMinutes()).padStart(2, "0")}</b><small>${new Intl.DateTimeFormat(SB.locale(), { weekday: "short", day: "numeric", month: "short" }).format(d)}</small>`;
    box.append(w);
  }
  markSeps();
}
/* Baterai dibaca langsung dari Windows (bacaan browser sering salah, mis. "0%"). */
async function initBattery() {
  const read = async () => {
    try {
      const b = await invoke("battery_status");
      const next = b ? { level: b.level / 100, charging: b.charging } : null;
      const changed = JSON.stringify(next) !== JSON.stringify(battery);
      battery = next;
      if (changed && cfg.battery && !bases) renderWidgets();
    } catch (_) {}
  };
  await read();
  setInterval(read, 30000);
}
async function updateMusic() {
  if (!cfg.music || !shown) return;
  try {
    const m = await invoke("media_info", { withThumb: !music || !music.thumb });
    const keepThumb = music && m && music.title === m.title ? music.thumb : null;
    const next = m ? { ...m, thumb: m.thumb || keepThumb } : null;
    const changed = JSON.stringify([next?.title, next?.playing, !!next?.thumb]) !== JSON.stringify([music?.title, music?.playing, !!music?.thumb]);
    music = next;
    if (changed && !bases) render();
  } catch (_) {}
}

/* ---------------- Ukuran jendela ---------------- */

function relayout() {
  const S = cfg.size;
  const M = cfg.mag;
  const headroom = S * (M - 1) + 40;
  // lebar aman saat ikon membesar (kurva pembesaran mencakup ±2,8 ikon) + lebar nyata bilah
  const magExtra = S * Math.max(0, M - 1) * 4 + 64;
  const real = bar.getBoundingClientRect().width;
  const popOpen = !pop.classList.contains("hidden");
  const popH = popOpen ? pop.offsetHeight + 16 : 0;
  const popW = popOpen ? pop.offsetWidth + Math.abs(parseFloat(pop.style.left) || 0) * 2 : 0;
  const w = Math.ceil(Math.max(baseW + magExtra, real + 64, popW + 48));
  const h = Math.ceil(S + 14 + 10 + Math.max(headroom, popH + 34));
  const key = w + "x" + h + "@" + (cfg.offset || 0);
  if (key === lastLayout) return Promise.resolve();
  lastLayout = key;
  window.__dockLayout = { w, h };
  return invoke("dock_layout", { w, h, offset: Number(cfg.offset) || 0 }).catch(() => {});
}

function applyCfg() {
  cfg = settings().dock;
  applyTheme(settings());
  document.body.style.setProperty("--S", cfg.size + "px");
  document.body.style.setProperty("--pad", Math.round(cfg.size * 0.14) + "px");
  stage.className = "stage " + (atTop ? "top" : "bottom") + (shown || DEMO ? "" : " hidden-state");
}

/* Bilah berubah lebar (widget, ikon baru, pembesaran) → pastikan jendela cukup lebar,
   supaya ujung kiri/kanan Dock tidak pernah terpotong. */
new ResizeObserver(() => {
  if (!bases && !drag) baseW = bar.offsetWidth;
  if (bar.getBoundingClientRect().width + 40 > innerWidth || (!bases && Math.abs(innerWidth - (baseW + cfg.size * Math.max(0, cfg.mag - 1) * 4 + 64)) > 24)) relayout();
}).observe(bar);

/* ---------------- Efek membesar (magnification) ---------------- */

let bases = null;
let magRaf = 0;
let hoverKey = null;
function computeBases() {
  bases = $$(".it", bar).map((n) => {
    const r = n.getBoundingClientRect();
    return [n, r.left + r.width / 2];
  });
}
function magnify(x) {
  const S = cfg.size;
  const M = cfg.mag;
  const R = S * 2.8;
  for (const [n, c] of bases) {
    const d = Math.abs(x - c);
    const f = d < R ? (Math.cos((d / R) * Math.PI) + 1) / 2 : 0;
    const s = S * (1 + (M - 1) * f);
    n.style.width = n.style.height = s.toFixed(1) + "px";
  }
}
function resetMag() {
  bar.classList.add("settle");
  for (const n of $$(".it", bar)) n.style.width = n.style.height = "";
  bases = null;
}
bar.addEventListener("mousemove", (e) => {
  if (drag) return;
  if (!bases) {
    bar.classList.remove("settle");
    computeBases();
  }
  cancelAnimationFrame(magRaf);
  const x = e.clientX;
  const target = e.target.closest(".it, .prof, .wid");
  magRaf = requestAnimationFrame(() => {
    if (cfg.mag > 1.02) magnify(x);
    hover(target);
  });
});
bar.addEventListener("mouseleave", () => {
  if (drag) return;
  cancelAnimationFrame(magRaf);
  resetMag();
  hover(null);
});

/* ---------------- Label nama & pratinjau saat hover ---------------- */

let hoverTimer = 0;
function itemOf(key) {
  if (!key) return null;
  if (key.startsWith("p:") || key.startsWith("r:")) return model.apps.find((m) => m.key === key);
  if (key.startsWith("m:")) {
    const w = model.mins.find((x) => "m:" + x.hwnd === key);
    return w && { type: "min", key, name: w.title, win: w };
  }
  if (key.startsWith("s:")) {
    const s = model.stacks.find((x) => "s:" + x.path === key);
    return s && { type: "stack", key, name: base(s.path.replace(/[\\/]+$/, "")) || s.name, path: s.path };
  }
  if (key === "bin") return { type: "bin", key, name: binCount ? `Recycle Bin (${binCount} item)` : "Recycle Bin (kosong)" };
  if (key === "prof") return { type: "prof", key, name: "Profil: " + curProf().name };
  if (key === "add") return { type: "add", key, name: "Tambah aplikasi ke Dock" };
  return null;
}
function hover(node) {
  const key = node && node.dataset.key;
  if (key === hoverKey) return positionLabel(node);
  hoverKey = key;
  clearTimeout(hoverTimer);
  const m = itemOf(key);
  if (!m || (popKind && popKind !== "preview")) {
    label.classList.remove("on");
    return;
  }
  if (popKind === "preview") {
    // pratinjau sudah terbuka: langsung pindah ke aplikasi yang disentuh
    if (m.type === "app" && m.wins.length && popKey !== m.key) openPreview(m, node);
    label.classList.remove("on");
    return;
  }
  label.innerHTML = esc(m.name) + (m.wins && m.wins.length > 1 ? `<small>${m.wins.length} jendela</small>` : "");
  label.classList.add("on");
  positionLabel(node);
  if (m.type === "app" && m.wins.length && cfg.preview) hoverTimer = setTimeout(() => hoverKey === m.key && openPreview(m, node), 650);
}
function positionLabel(node) {
  if (!node || !label.classList.contains("on")) return;
  const r = node.getBoundingClientRect();
  label.style.left = r.left + r.width / 2 + "px";
  label.style.top = atTop ? r.bottom + 10 + "px" : r.top - 34 + "px";
}

/* ---------------- Popover ---------------- */

function openPop(kind, node, anchor, key) {
  clearTimeout(hoverTimer);
  invoke("dock_thumbs_clear").catch(() => {});
  label.classList.remove("on");
  popKind = kind;
  popKey = key || null;
  pop.className = "pop" + (kind === "menu" ? " is-menu" : "");
  pop.style.left = "0px";
  pop.replaceChildren(node);
  invoke("dock_hold", { hold: true }).catch(() => {});
  // geser popover supaya berada di atas ikon asalnya
  const offset = () => {
    if (!anchor || !anchor.isConnected) return;
    const r = anchor.getBoundingClientRect();
    const cx = r.left + r.width / 2;
    const pw = pop.offsetWidth;
    const max = Math.max(0, (innerWidth - pw) / 2 - 12);
    const cur = parseFloat(pop.style.left) || 0;
    const center = innerWidth / 2 + cur;
    pop.style.left = Math.max(-max, Math.min(max, cur + (cx - center))) + "px";
  };
  offset();
  return relayout().then(() => later(30)).then(offset);
}
function closePop() {
  if (!popKind) return;
  invoke("dock_thumbs_clear").catch(() => {});
  if (popKind === "add") invoke("dock_keyboard", { on: false }).catch(() => {});
  popKind = null;
  popKey = null;
  pop.classList.add("hidden");
  pop.replaceChildren();
  invoke("dock_hold", { hold: !!drag }).catch(() => {});
  relayout();
}

/* Tutup popover bila mouse meninggalkan Dock cukup lama */
let leaveTimer = 0;
document.addEventListener("mouseleave", () => {
  clearTimeout(leaveTimer);
  leaveTimer = setTimeout(() => {
    if (popKind && !drag) closePop();
  }, popKind === "preview" ? 350 : 700);
});
document.addEventListener("mouseenter", () => clearTimeout(leaveTimer));
pop.addEventListener("mouseleave", (e) => {
  if (popKind === "preview" && !(e.relatedTarget && e.relatedTarget.closest && e.relatedTarget.closest(".bar"))) {
    clearTimeout(leaveTimer);
    leaveTimer = setTimeout(closePop, 350);
  }
});
pop.addEventListener("mouseenter", () => clearTimeout(leaveTimer));
stage.addEventListener("mousedown", (e) => {
  if (!e.target.closest(".pop, .bar")) closePop();
});
document.addEventListener("keydown", (e) => e.key === "Escape" && closePop());

/* ---------------- Pratinjau jendela (langsung dari Windows) ---------------- */

const X_SVG = '<svg viewBox="0 0 10 10"><path d="M2 2l6 6M8 2L2 8"/></svg>';
async function openPreview(m, anchor) {
  const list = m.wins.slice(0, 5);
  const box = el("div", "pv");
  for (const w of list) {
    const card = el("div", "pv-card" + (w.active ? " active" : ""));
    card.innerHTML = `<div class="pv-title">${ICON.get(m.icon) ? `<img src="${ICON.get(m.icon)}" alt="" />` : ""}<span title="${esc(w.title)}">${esc(w.title)}</span><button class="pv-x" title="Tutup jendela">${X_SVG}</button></div><div class="pv-shot">${ICON.get(m.icon) ? `<img src="${ICON.get(m.icon)}" alt="" />` : ""}</div>${w.min ? '<div class="pv-min">Diminimalkan</div>' : ""}`;
    card.addEventListener("click", (e) => {
      if (e.target.closest(".pv-x")) {
        invoke("dock_close", { hwnd: w.hwnd });
        card.style.opacity = "0.3";
        setTimeout(refreshWins, 400);
        setTimeout(() => (m.wins.length <= 1 ? closePop() : null), 450);
        return;
      }
      invoke("dock_focus", { hwnd: w.hwnd, toggle: false });
      closePop();
      setTimeout(refreshWins, 250);
    });
    box.append(card);
  }
  await openPop("preview", box, anchor, m.key);
  // pratinjau digambar Windows (DWM) tepat di kotak .pv-shot, setelah animasi selesai
  await later(320);
  if (popKind !== "preview" || popKey !== m.key) return;
  const dpr = devicePixelRatio || 1;
  const shots = $$(".pv-shot", pop);
  const items = list.map((w, i) => {
    const r = shots[i].getBoundingClientRect();
    return { hwnd: w.hwnd, x: Math.round(r.left * dpr), y: Math.round(r.top * dpr), w: Math.round(r.width * dpr), h: Math.round(r.height * dpr) };
  });
  try {
    const res = await invoke("dock_thumbs", { items });
    (res || []).forEach((ok, i) => ok && shots[i].classList.add("live"));
  } catch (_) {}
}

/* ---------------- Tumpukan folder ---------------- */

const IMG_EXT = /\.(jpe?g|png|webp|gif|bmp)$/i;
async function openStack(s, anchor) {
  if (popKind === "stack" && popKey === "s:" + s.path) return closePop();
  const box = el("div", "stack-box");
  box.innerHTML = `<div class="st-head"><b>${esc(s.name)}</b><button>Buka di File Explorer ↗</button></div><div class="st-grid"></div>`;
  box.querySelector(".st-head button").addEventListener("click", () => {
    invoke("open_item", { path: s.path });
    closePop();
  });
  const grid = box.querySelector(".st-grid");
  let list = [];
  try {
    list = await invoke("dock_list_dir", { path: s.path, limit: 15 });
  } catch (e) {
    grid.outerHTML = `<div class="st-empty">${esc(String(e))}</div>`;
  }
  if (!list.length && grid.isConnected) grid.outerHTML = `<div class="st-empty">Folder ini kosong.</div>`;
  list.forEach((f, i) => {
    const it = el("button", "st-it");
    it.style.setProperty("--i", i);
    it.title = f.name;
    it.innerHTML = `<div class="st-ic">${f.dir ? '<span class="ph">📁</span>' : '<span class="ph">📄</span>'}</div><span data-raw>${esc(f.name)}</span>`;
    const ic = it.querySelector(".st-ic");
    const set = (url) => url && (ic.innerHTML = `<img src="${url}" alt="" />`);
    if (IMG_EXT.test(f.name)) invoke("file_thumb", { path: f.path, size: 96 }).then(set).catch(() => {});
    else invoke("file_icon", { path: f.path }).then(set).catch(() => {});
    it.addEventListener("click", () => {
      invoke("open_item", { path: f.path });
      closePop();
    });
    grid.append(it);
  });
  openPop("stack", box, anchor, "s:" + s.path);
}

/* ---------------- Menu klik kanan ---------------- */

function menu(items, anchor) {
  const box = el("div", "menu");
  for (const it of items) {
    if (it === "-") {
      box.append(el("hr"));
      continue;
    }
    if (it.head) {
      box.append(el("div", "mh", esc(it.head)));
      continue;
    }
    const b = el("button", (it.danger ? "danger " : "") + (it.check === true ? "chk" : it.check === false ? "nochk" : ""), esc(it.label) + (it.hint ? `<small>${esc(it.hint)}</small>` : ""));
    b.addEventListener("click", () => {
      closePop();
      it.run();
    });
    box.append(b);
  }
  openPop("menu", box, anchor);
}

function profileItems() {
  const p = profiles();
  const out = [{ head: "Profil Dock" }];
  for (const x of p.list) out.push({ label: x.name + (x.from && x.to ? `  (${x.from}–${x.to})` : ""), check: x.id === p.active, run: () => setActiveProfile(x.id) });
  out.push({ label: "Kelola profil…", run: openDockSettings });
  return out;
}

async function openDockSettings() {
  await invoke("open_settings", {}).catch(() => {});
  if (!DEMO && T.event && T.event.emitTo) setTimeout(() => T.event.emitTo("settings", "settings-goto", "dock").catch(() => {}), 450);
}

async function addApps() {
  await invoke("dock_hold", { hold: true }).catch(() => {});
  const picked = await invoke("pick_items", { kind: "app" }).catch(() => []);
  await invoke("dock_hold", { hold: false }).catch(() => {});
  addPaths((picked || []).map((x) => x.path));
}
async function addFolder() {
  await invoke("dock_hold", { hold: true }).catch(() => {});
  const picked = await invoke("pick_items", { kind: "folder" }).catch(() => []);
  await invoke("dock_hold", { hold: false }).catch(() => {});
  addPaths((picked || []).map((x) => x.path));
}
/** Sematkan aplikasi (.exe/.lnk) atau folder ke profil yang aktif. */
async function addPaths(paths) {
  const infos = await Promise.all(paths.map((p) => invoke("inspect_path", { path: p }).catch(() => null)));
  let added = 0;
  let files = 0;
  updateProf((c) => {
    infos.forEach((info, i) => {
      if (!info) return;
      if (info.kind === "app" && !c.apps.some((a) => a.path.toLowerCase() === info.path.toLowerCase())) {
        c.apps.push({ path: info.path, name: info.name });
        added++;
      } else if (info.kind === "folder" && !c.stacks.some((s) => s.path.toLowerCase() === info.path.toLowerCase())) {
        c.stacks.push({ path: info.path, name: info.name });
        added++;
      } else if (info.kind === "file") files++;
    });
  });
  if (files && !added) flashTip("Seret file ke ikon aplikasi untuk membukanya");
  resolveExes();
}

bar.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  const node = e.target.closest(".it, .prof, .wid");
  const m = node ? itemOf(node.dataset.key) : null;
  const general = [{ label: "Tambah aplikasi…", run: () => openAddApps(bar.querySelector('[data-key="add"]') || bar) }, { label: "Tambah folder…", run: addFolder }, { label: "Salin aplikasi dari DeckCraft", run: copyFromBar }, "-", ...profileItems(), "-", { label: "Pengaturan Dock…", run: openDockSettings }, { label: "Sembunyikan Dock", hint: "Ctrl+Alt+D", run: () => hideDock(true, true) }];
  if (!m) return menu(general, node || bar);
  if (m.type === "app") {
    const items = [{ head: m.name }];
    for (const w of m.wins) items.push({ label: w.title.length > 46 ? w.title.slice(0, 45) + "…" : w.title, check: !!w.active, run: () => invoke("dock_focus", { hwnd: w.hwnd, toggle: false }) });
    if (m.wins.length) items.push("-");
    items.push({ label: m.wins.length ? "Buka jendela baru" : "Buka", run: () => launch(m) });
    items.push(m.pinned ? { label: "Lepas dari Dock", run: () => unpin(m) } : { label: "Simpan di Dock", run: () => updateProf((c) => c.apps.push({ path: m.path, name: m.name })) });
    items.push({ label: "Tampilkan di folder", run: () => invoke("reveal_item", { path: m.path }) });
    if (m.wins.length) items.push("-", { label: m.wins.length > 1 ? `Tutup ${m.wins.length} jendela` : "Tutup", run: () => (m.wins.forEach((w) => invoke("dock_close", { hwnd: w.hwnd })), setTimeout(refreshWins, 500)) });
    return menu(items, node);
  }
  if (m.type === "min") return menu([{ head: m.name.slice(0, 40) }, { label: "Pulihkan", run: () => focusWin(m.win.hwnd) }, { label: "Tutup jendela", run: () => (invoke("dock_close", { hwnd: m.win.hwnd }), setTimeout(refreshWins, 500)) }], node);
  if (m.type === "stack") return menu([{ head: m.name }, { label: "Buka di File Explorer", run: () => invoke("open_item", { path: m.path }) }, { label: "Hapus dari Dock", run: () => updateProf((c) => (c.stacks = c.stacks.filter((s) => s.path !== m.path))) }], node);
  if (m.type === "bin")
    return menu(
      [
        { label: "Buka Recycle Bin", run: () => invoke("open_item", { path: "shell:RecycleBinFolder" }) },
        { label: "Kosongkan Recycle Bin…", danger: true, run: () => invoke("dock_recycle_empty").then(updateBin).catch(() => {}) },
      ],
      node
    );
  if (m.type === "prof") return menu(profileItems(), node);
  if (m.type === "add") return openAddApps(node);
  menu(general, node);
});

/* ---------------- Tambah aplikasi: daftar aplikasi terpasang + pencarian ---------------- */

let appSources = null;
async function openAddApps(anchor) {
  if (popKind === "add") return closePop();
  if (!appSources) {
    try {
      const src = await invoke("search_sources");
      appSources = (src && src.apps ? src.apps : []).sort((a, b) => a.name.localeCompare(b.name, "id"));
    } catch (_) {
      appSources = [];
    }
  }
  const box = el("div", "addbox");
  box.innerHTML = `<div class="ad-head"><input class="ad-q" placeholder="Cari aplikasi…" spellcheck="false" /><button class="ad-file" title="Pilih file .exe atau pintasan">Pilih file…</button></div><div class="ad-grid"></div><div class="ad-foot">Klik aplikasi untuk menambah / melepas dari Dock · bisa juga seret aplikasi ke Dock</div>`;
  const grid = box.querySelector(".ad-grid");
  const q = box.querySelector(".ad-q");
  const inDock = (p) => (curProf().apps || []).some((a) => a.path.toLowerCase() === p.toLowerCase());
  const draw = () => {
    const t = q.value.trim().toLowerCase();
    const list = appSources.filter((a) => !t || a.name.toLowerCase().includes(t)).slice(0, 60);
    grid.replaceChildren();
    if (!list.length) grid.append(el("div", "st-empty", t ? "Tidak ditemukan. Coba “Pilih file…”." : "Daftar aplikasi tidak tersedia. Pakai “Pilih file…”."));
    list.forEach((a, i) => {
      const b = el("button", "ad-it" + (inDock(a.path) ? " on" : ""));
      b.style.setProperty("--i", Math.min(i, 20));
      b.title = a.name;
      b.innerHTML = `<div class="st-ic">${iconHtml(a.path, a.name, "app")}</div><span>${esc(a.name)}</span><i class="ad-check">✓</i>`;
      b.addEventListener("click", () => {
        if (inDock(a.path)) updateProf((c) => (c.apps = c.apps.filter((x) => x.path.toLowerCase() !== a.path.toLowerCase())));
        else {
          updateProf((c) => c.apps.push({ path: a.path, name: a.name }));
          resolveExes();
        }
        b.classList.toggle("on", inDock(a.path));
      });
      grid.append(b);
    });
  };
  q.addEventListener("input", draw);
  box.querySelector(".ad-file").addEventListener("click", () => {
    closePop();
    addApps();
  });
  draw();
  await openPop("add", box, anchor, "add");
  // izinkan mengetik di kotak pencarian
  await invoke("dock_keyboard", { on: true }).catch(() => {});
  setTimeout(() => q.focus(), 60);
}

function copyFromBar() {
  const apps = Store.get("items", []).filter((i) => i.kind === "app");
  if (!apps.length) return flashTip("Belum ada aplikasi yang disematkan di DeckCraft");
  updateProf((c) => {
    for (const a of apps) if (!c.apps.some((x) => x.path.toLowerCase() === a.path.toLowerCase())) c.apps.push({ path: a.path, name: a.name });
  });
  resolveExes();
}
function unpin(m) {
  updateProf((c) => (c.apps = c.apps.filter((a) => a.path !== m.path)));
}

/* ---------------- Klik ---------------- */

let suppressClick = false;
function bounce(key, ms = 1300) {
  bounceUntil.set(key, Date.now() + ms);
  const n = $(`.it[data-key="${CSS.escape(key)}"]`);
  if (n) {
    n.classList.remove("bounce");
    void n.offsetWidth;
    n.classList.add("bounce");
    setTimeout(() => n.classList.remove("bounce"), ms);
  }
}
function launch(m) {
  invoke("open_item", { path: m.path }).catch(() => flashTip("Aplikasi tidak bisa dibuka"));
  bounce(m.key);
  setTimeout(refreshWins, 1500);
  setTimeout(refreshWins, 3500);
}
function focusWin(hwnd, toggle) {
  invoke("dock_focus", { hwnd, toggle: !!toggle });
  setTimeout(refreshWins, 250);
}
bar.addEventListener("click", (e) => {
  if (suppressClick) return void (suppressClick = false);
  const node = e.target.closest(".it, .prof, .wid");
  if (!node) return;
  const key = node.dataset.key;
  if (key === "music") return invoke("media_control", { action: "toggle" }).then(() => setTimeout(updateMusic, 300));
  if (key === "clock" || key === "battery") return;
  const m = itemOf(key);
  if (!m) return;
  attention.delete(key);
  node.classList.remove("attention");
  if (m.type === "app") {
    if (!m.wins.length) return launch(m);
    if (m.wins.length === 1) {
      closePop();
      return focusWin(m.wins[0].hwnd, true);
    }
    if (popKind === "preview" && popKey === m.key) return closePop();
    return openPreview(m, node);
  }
  if (m.type === "min") return focusWin(m.win.hwnd);
  if (m.type === "stack") return openStack(m, node);
  if (m.type === "bin") return invoke("open_item", { path: "shell:RecycleBinFolder" });
  if (m.type === "prof") return menu(profileItems(), node);
  if (m.type === "add") return openAddApps(node);
});
// klik tengah: jendela baru
bar.addEventListener("auxclick", (e) => {
  if (e.button !== 1) return;
  const node = e.target.closest(".it.app");
  const m = node && itemOf(node.dataset.key);
  if (m) launch(m);
});
// gulir di tombol profil: ganti profil
bar.addEventListener("wheel", (e) => {
  if (!e.target.closest(".prof")) return;
  const p = profiles();
  const i = p.list.findIndex((x) => x.id === p.active);
  const next = p.list[(i + (e.deltaY > 0 ? 1 : -1) + p.list.length) % p.list.length];
  setActiveProfile(next.id);
});

/* ---------------- Seret untuk mengubah urutan / melepas ---------------- */

let drag = null;
bar.addEventListener("pointerdown", (e) => {
  if (e.button !== 0) return;
  const node = e.target.closest('.it[data-pinned="1"]');
  if (!node) return;
  drag = { node, key: node.dataset.key, x0: e.clientX, y0: e.clientY, on: false, pid: e.pointerId };
});
bar.addEventListener("pointermove", (e) => {
  if (!drag) return;
  const dx = e.clientX - drag.x0;
  const dy = e.clientY - drag.y0;
  if (!drag.on) {
    if (Math.hypot(dx, dy) < 7) return;
    drag.on = true;
    bar.setPointerCapture(drag.pid);
    resetMag();
    bar.classList.remove("settle");
    hover(null);
    invoke("dock_hold", { hold: true }).catch(() => {});
    drag.pins = $$('.it[data-pinned="1"]', bar);
    drag.from = drag.pins.indexOf(drag.node);
    drag.step = cfg.size + 4;
    drag.node.classList.add("dragging");
    drag.pins.forEach((n) => n !== drag.node && (n.style.transition = "transform 0.25s var(--ease)"));
  }
  const away = atTop ? dy > cfg.size * 1.6 : dy < -cfg.size * 1.6;
  drag.away = away;
  drag.node.classList.toggle("remove-hint", away);
  drag.node.style.transform = `translate(${dx}px, ${dy}px)`;
  const to = Math.max(0, Math.min(drag.pins.length - 1, drag.from + Math.round(dx / drag.step)));
  drag.to = away ? drag.from : to;
  drag.pins.forEach((n, i) => {
    if (n === drag.node) return;
    let shift = 0;
    if (!away && drag.from < to && i > drag.from && i <= to) shift = -drag.step;
    if (!away && drag.from > to && i < drag.from && i >= to) shift = drag.step;
    n.style.transform = shift ? `translateX(${shift}px)` : "";
  });
  label.classList.toggle("on", away);
  if (away) {
    label.textContent = "Lepas dari Dock";
    const r = drag.node.getBoundingClientRect();
    label.style.left = r.left + r.width / 2 + "px";
    label.style.top = atTop ? r.bottom + 8 + "px" : r.top - 32 + "px";
  }
});
function endDrag() {
  if (!drag) return;
  const d = drag;
  drag = null;
  if (!d.on) return;
  suppressClick = true;
  setTimeout(() => (suppressClick = false), 50);
  invoke("dock_hold", { hold: !!popKind }).catch(() => {});
  label.classList.remove("on");
  const path = model.apps.find((m) => m.key === d.key)?.path;
  if (d.away && path) {
    d.node.animate([{ transform: d.node.style.transform, opacity: 1 }, { transform: d.node.style.transform + " scale(0.2)", opacity: 0 }], { duration: 220, easing: "ease-in" }).onfinish = () => updateProf((c) => (c.apps = c.apps.filter((a) => a.path !== path)));
    return;
  }
  if (d.to !== d.from && path) {
    updateProf((c) => {
      const i = c.apps.findIndex((a) => a.path === path);
      if (i < 0) return;
      const [a] = c.apps.splice(i, 1);
      c.apps.splice(d.to, 0, a);
    });
  } else {
    d.pins.forEach((n) => (n.style.transform = ""));
  }
}
bar.addEventListener("pointerup", endDrag);
bar.addEventListener("pointercancel", endDrag);

/* ---------------- Seret file dari File Explorer ---------------- */

let dropTip = null;
let dropPaths = [];
function flashTip(text) {
  const t = el("div", "drop-tip", esc(text));
  const r = bar.getBoundingClientRect();
  t.style.left = r.left + r.width / 2 + "px";
  t.style.top = atTop ? r.bottom + 10 + "px" : r.top - 36 + "px";
  stage.append(t);
  setTimeout(() => t.remove(), 2200);
}
function dropTarget(x, y) {
  const elAt = document.elementFromPoint(x, y);
  const node = elAt && elAt.closest(".it");
  $$(".drop-on").forEach((n) => n !== node && n.classList.remove("drop-on"));
  bar.classList.remove("drop-pin");
  let text = "";
  let kind = null;
  const m = node && itemOf(node.dataset.key);
  if (m && m.type === "app") {
    kind = { t: "open", m };
    text = "Buka dengan " + m.name;
  } else if (m && m.type === "bin") {
    kind = { t: "bin" };
    text = "Pindahkan ke Recycle Bin";
  } else if (elAt && elAt.closest(".bar")) {
    kind = { t: "pin" };
    text = "Sematkan di Dock";
    bar.classList.add("drop-pin");
  }
  if (node && kind) node.classList.add("drop-on");
  if (!dropTip) {
    dropTip = el("div", "drop-tip");
    stage.append(dropTip);
  }
  dropTip.style.display = text ? "" : "none";
  dropTip.textContent = text;
  const r = (node || bar).getBoundingClientRect();
  dropTip.style.left = (node ? r.left + r.width / 2 : x) + "px";
  dropTip.style.top = atTop ? r.bottom + 10 + "px" : r.top - 36 + "px";
  return kind;
}
function clearDrop() {
  $$(".drop-on").forEach((n) => n.classList.remove("drop-on"));
  bar.classList.remove("drop-pin");
  if (dropTip) dropTip.remove();
  dropTip = null;
}
async function doDrop(kind, paths) {
  if (!kind || !paths.length) return;
  if (kind.t === "open") {
    for (const p of paths) await invoke("dock_open_with", { appPath: kind.m.exe || kind.m.path, file: p }).catch((e) => flashTip(String(e)));
    bounce(kind.m.key);
    setTimeout(refreshWins, 1500);
  } else if (kind.t === "bin") {
    try {
      await invoke("dock_recycle", { paths });
      flashTip(`${paths.length} item dipindah ke Recycle Bin`);
      updateBin();
    } catch (e) {
      flashTip(String(e));
    }
  } else if (kind.t === "pin") addPaths(paths);
}
if (!DEMO) {
  T.webview.getCurrentWebview().onDragDropEvent((ev) => {
    const p = ev.payload;
    const dpr = devicePixelRatio || 1;
    if (p.type === "enter") {
      dropPaths = p.paths || [];
      invoke("dock_hold", { hold: true }).catch(() => {});
    }
    if (p.type === "enter" || p.type === "over") dropTarget(p.position.x / dpr, p.position.y / dpr);
    else if (p.type === "leave") {
      clearDrop();
      invoke("dock_hold", { hold: !!popKind }).catch(() => {});
    } else if (p.type === "drop") {
      const kind = dropTarget(p.position.x / dpr, p.position.y / dpr);
      clearDrop();
      invoke("dock_hold", { hold: !!popKind }).catch(() => {});
      doDrop(kind, p.paths && p.paths.length ? p.paths : dropPaths);
    }
  });
}

/* ---------------- Jendela terbuka ---------------- */

let refreshing = false;
async function refreshWins() {
  if (refreshing) return;
  refreshing = true;
  try {
    const next = (await invoke("dock_windows")) || [];
    const sig = (l) => l.map((w) => [w.hwnd, w.min, w.active, w.exe].join()).join("|");
    if (sig(next) !== sig(wins)) {
      wins = next;
      if (!drag && !bases) render();
      else pendingRender = true;
    }
  } catch (_) {
  } finally {
    refreshing = false;
  }
}
let pendingRender = false;
bar.addEventListener("transitionend", () => {
  if (pendingRender && !bases && !drag) {
    pendingRender = false;
    render();
  }
});

async function resolveExes() {
  const paths = (curProf().apps || []).map((a) => a.path).filter((p) => !exeMap.has(p));
  if (!paths.length) return;
  const res = await invoke("dock_resolve", { paths }).catch(() => []);
  paths.forEach((p, i) => exeMap.set(p, (res && res[i]) || ""));
  render();
}

async function updateBin() {
  if (!cfg.bin) return;
  try {
    const b = await invoke("dock_recycle_info");
    const was = binCount > 0;
    binCount = b.count;
    if (was !== binCount > 0) render();
  } catch (_) {}
}

let shellTimer = 0;
listen("dock-shell", ({ code, hwnd }) => {
  if (code === 0x8006) {
    // aplikasi minta perhatian (mis. pesan WhatsApp masuk): ikon memantul
    const m = model.apps.find((a) => a.wins.some((w) => w.hwnd === hwnd));
    if (m) {
      attention.set(m.key, hwnd);
      $(`.it[data-key="${CSS.escape(m.key)}"]`)?.classList.add("attention");
      setTimeout(() => {
        attention.delete(m.key);
        $(`.it[data-key="${CSS.escape(m.key)}"]`)?.classList.remove("attention");
      }, 12000);
    } else refreshWins();
    return;
  }
  if (code === 4 || code === 0x8004) {
    for (const [k, h] of attention) if (h === hwnd) attention.delete(k);
  }
  clearTimeout(shellTimer);
  shellTimer = setTimeout(refreshWins, 150);
});

/* ---------------- Muncul & menyingkir ---------------- */

function reveal() {
  shown = true;
  stage.classList.remove("hidden-state", "out", "in");
  void stage.offsetWidth;
  stage.classList.add("in");
  setTimeout(() => stage.classList.remove("in"), 900);
  refreshWins();
  updateBin();
  updateMusic();
  renderWidgets();
}
function hideDock(force, user) {
  if (drag) return;
  closePop();
  resetMag();
  hover(null);
  stage.classList.remove("in");
  stage.classList.add("out");
  setTimeout(() => {
    invoke("dock_hide", { force: !!force, user: !!user }).catch(() => {});
    if (cfg.mode === "autohide" || force) {
      shown = false;
      stage.classList.remove("out");
      stage.classList.add("hidden-state");
    } else stage.classList.remove("out");
  }, 230);
}
listen("dock-reveal", reveal);
listen("dock-hide-req", (p) => hideDock(p && p.force, p && p.user));
listen("dock-config", (p) => {
  atTop = !!p.top;
  lastLayout = "";
  applyCfg();
  render();
});

/* ---------------- Mulai ---------------- */

(async function start() {
  await Store.init();
  applyCfg();
  Store.on("settings", () => {
    const before = JSON.stringify(cfg);
    applyCfg();
    if (JSON.stringify(cfg) !== before) {
      lastLayout = "";
      render();
      if (cfg.mode === "always" && !shown) reveal();
    }
  });
  Store.on("dockProfiles", () => {
    resolveExes();
    render();
  });
  Store.on("items", () => {});
  try {
    const r = await invoke("dock_config", { enabled: true, autohide: cfg.mode !== "always", pos: cfg.pos });
    atTop = !!(r && r.top);
  } catch (_) {}
  applyCfg();
  if (DEMO && !Store.get("dockProfiles", null)) {
    Store.set("dockProfiles", {
      active: "p1",
      list: [
        { id: "p1", name: "Kerja", from: "08.00", to: "16.00", apps: [{ path: "C:\\Program Files\\Microsoft Office\\EXCEL.EXE", name: "Excel" }, { path: "C:\\Program Files\\SketchUp\\SketchUp.exe", name: "SketchUp" }, { path: "C:\\Apps\\Chrome.lnk", name: "Chrome" }, { path: "C:\\Apps\\Word.lnk", name: "Word" }, { path: "C:\\Apps\\AutoCAD.lnk", name: "AutoCAD" }], stacks: [{ path: "C:\\Users\\Ahmad\\Downloads", name: "Downloads" }] },
        { id: "p2", name: "Santai", from: "", to: "", apps: [{ path: "C:\\Apps\\Spotify.lnk", name: "Spotify" }], stacks: [] },
      ],
    });
  }
  await resolveExes();
  await initBattery();
  render();
  await refreshWins();
  checkProfileRules();
  setInterval(checkProfileRules, 30000);
  setInterval(() => shown && !document.hidden && refreshWins(), 2000);
  setInterval(() => shown && cfg.clock && !bases && renderWidgets(), 15000);
  setInterval(() => shown && !document.hidden && updateMusic(), 3000);
  setInterval(() => shown && updateBin(), 10000);
  if (DEMO || cfg.mode === "always") reveal();
  // Baru saja diaktifkan: tampilkan sebentar supaya pengguna tahu letaknya.
  else if (Date.now() - (cfg.enabledAt || 0) < 15000) invoke("dock_show").catch(() => {});
})();
