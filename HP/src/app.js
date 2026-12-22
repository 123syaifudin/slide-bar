"use strict";
/* DeckCraft Lite — aplikasi HP. Semua lewat bot Telegram yang sama dengan PC.
   Data lokal disimpan di HP (localStorage), disinkronkan per unit dengan SyncLogic (sync.js,
   salinan persis dari DeckCraft PC) — jadi aturan gabungnya sama di PC dan HP. */

const VERSION = "0.10.0";
const LANG = window.SB_LANG_ID || "id"; // ditentukan di bahasa.js sebelum halaman tampil
const LOC = LANG === "en" ? "en-GB" : "id-ID";
const T = window.__TAURI__;
const DEMO = !T;
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];

/** Elemen aman: teks selalu lewat textContent. */
function mk(tag, attrs, ...kids) {
  const n = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (k === "class") n.className = v;
    else if (k.startsWith("on")) n.addEventListener(k.slice(2), v);
    else if (k === "style") n.style.cssText = v;
    else if (v !== false && v !== null && v !== undefined) n.setAttribute(k, v === true ? "" : v);
  }
  for (const k of kids.flat()) if (k !== null && k !== undefined && k !== false) n.append(k);
  return n;
}
const L = {
  get(k, d) {
    try {
      const v = localStorage.getItem("lite:" + k);
      return v === null ? d : JSON.parse(v);
    } catch (_) {
      return d;
    }
  },
  set(k, v) {
    try {
      localStorage.setItem("lite:" + k, JSON.stringify(v));
    } catch (_) {
      toast("Memori HP penuh — hapus beberapa data");
    }
  },
};
const uid = () => Date.now().toString(36) + Math.random().toString(36).slice(2, 8);
let toastT = 0;
function toast(msg) {
  const t = $("#toast");
  t.textContent = msg;
  t.classList.add("on");
  clearTimeout(toastT);
  toastT = setTimeout(() => t.classList.remove("on"), 2600);
}
function ago(ts) {
  if (!ts) return "belum pernah";
  const s = Math.round((Date.now() - ts) / 1000);
  if (s < 45) return "baru saja";
  if (s < 3600) return Math.round(s / 60) + " mnt lalu";
  if (s < 86400) return Math.round(s / 3600) + " jam lalu";
  return Math.round(s / 86400) + " hari lalu";
}
const errText = (e) => String((e && e.message) || e).replace(/^(SETUP|OFFLINE):\s*/, "");

/* ---------------- Jembatan ke Rust (atau tiruan di browser) ---------------- */
async function invoke(cmd, args) {
  if (!DEMO) return T.core.invoke(cmd, args || {});
  return demo(cmd, args || {});
}
const demoFolders = () => JSON.parse(localStorage.getItem("lite-demo-folders") || '["Dari HP","Ruko Sukun","Ruko Sukun/45%","Ruko Sukun/Struktur","Survei Lokasi"]');
async function demo(cmd, a) {
  await new Promise((r) => setTimeout(r, 120));
  const doc = JSON.parse(localStorage.getItem("sb-demo-tgdoc") || '{"u":{}}');
  switch (cmd) {
    case "lite_status":
      return localStorage.getItem("lite-demo-paired") ? { paired: true, bot: "TeCloudDemoBot", title: "Arsip Proyek XYZ", chat: -1001234567890 } : { paired: false };
    case "lite_enc_unlock":
      if (String(a.pass).length < 8) throw "Kata sandi salah";
      return true;
    case "lite_pair":
      if (!String(a.text).startsWith("slidebar://pair?") && !/^[A-Za-z0-9]{5}-?[A-Za-z0-9]{6}$/.test(String(a.text).trim())) throw "Ini bukan QR DeckCraft. Buka Pengaturan › Cadangan & sinkron › Sambung HP di PC.";
      localStorage.setItem("lite-demo-paired", "1");
      return { bot: "TeCloudDemoBot", title: "Arsip Proyek XYZ" };
    case "lite_unpair":
      localStorage.removeItem("lite-demo-paired");
      return true;
    case "lite_pull":
      return { u: doc.u || {}, folders: demoFolders(), ids: [], inbox: [], at: Date.now() };
    case "lite_folder_add": {
      const name = String(a.name || "").split("/").map((x) => x.replace(/#/g, "").trim()).filter(Boolean).join("/");
      if (!name) throw "Nama folder 1–60 huruf";
      const f = demoFolders();
      const parts = name.split("/");
      parts.forEach((_, i) => {
        const pth = parts.slice(0, i + 1).join("/");
        if (!f.includes(pth)) f.push(pth);
      });
      localStorage.setItem("lite-demo-folders", JSON.stringify(f.sort()));
      return { name, folders: f };
    }
    case "lite_push":
      doc.u = SyncLogic.merge(doc.u || {}, a.units || {});
      localStorage.setItem("sb-demo-tgdoc", JSON.stringify(doc));
      return true;
    case "lite_send": {
      if (localStorage.getItem("lite-demo-offline")) throw "OFFLINE: tidak ada jaringan";
      const log = JSON.parse(localStorage.getItem("lite-demo-sent") || "[]");
      log.push({ caption: a.caption, n: a.files.length, asFile: a.asFile });
      localStorage.setItem("lite-demo-sent", JSON.stringify(log));
      return { sent: a.files.length, ids: [], msgs: [] };
    }
    case "lite_tool_pdf":
      localStorage.setItem("lite-demo-toolpdf", JSON.stringify({ title: (a.doc || {}).title, tool: a.tool }));
      return { bytes: 2048, name: ((a.doc || {}).title || "Laporan") + ".pdf" };
    case "lite_scan_pdf":
      localStorage.setItem("lite-demo-pdf", JSON.stringify({ pages: a.pages.length, name: a.name, caption: a.caption }));
      return { bytes: 1000 * a.pages.length };
    case "lite_redeposit":
      return true;
    case "lite_gallery": {
      const now = Date.now() / 1000;
      const dirs = ["Ruko Sukun/45%", "Ruko Sukun/45%", "Ruko Sukun/Struktur", "Survei Lokasi", "", "Ruko Sukun/30%"];
      const items = Array.from({ length: 18 }, (_, i) => ({ m: 100 + i, k: "photo", n: "IMG_" + (4000 + i) + ".jpg", d: Math.round(now - i * 3600), dir: dirs[i % dirs.length], cap: i % 3 ? "Pengecoran kolom lantai 2" : "", pc: dirs[i % dirs.length].endsWith("%") ? parseInt(dirs[i % dirs.length].split("/").pop()) : null, th: true }));
      return { items, folders: demoFolders() };
    }
    case "lite_thumbs": {
      const o = {};
      for (const m of a.ids) o[m] = "/Shop/tecloud/demo/f" + String((m - 100) % 18).padStart(2, "0") + ".jpg";
      return o;
    }
    case "lite_photo":
      return "/Shop/tecloud/demo/f" + String((a.m - 100) % 18).padStart(2, "0") + ".jpg";
  }
  throw "Perintah tidak dikenal: " + cmd;
}

/* ---------------- Tema ---------------- */
function applyTheme() {
  const t = L.get("theme", "auto");
  if (t === "auto") document.documentElement.removeAttribute("data-theme");
  else document.documentElement.dataset.theme = t;
  $$("#theme-seg button").forEach((b) => b.classList.toggle("on", b.dataset.v === t));
}
$$("#theme-seg button").forEach((b) => b.addEventListener("click", () => (L.set("theme", b.dataset.v), applyTheme())));

/* ---------------- Data & sinkron ---------------- */
// HP hanya mengubah to-do, catatan & snippet. Data lain (pin, tampilan, data alat) hanya
// dibaca dan diteruskan apa adanya, supaya tidak pernah menimpa data PC.
const OWN = { catatan: true, pin: false, tampilan: false, alat: false, riwayat: false };
const data = () => L.get("data", { note: "", todos: [], snippets: [] });
const units = () => L.get("units", {});
let pair = { paired: false };
let meta = L.get("meta", {});
let syncing = false;
let syncAgain = false;
let syncTimer = 0;
let folders = L.get("folders", []);

function setData(patch) {
  L.set("data", { ...data(), ...patch });
  scheduleSync(700);
}
function setMeta(patch) {
  meta = { ...meta, ...patch };
  L.set("meta", meta);
  renderStatus();
}

/* Mode hemat data: normal | hemat | manual */
const saverMode = () => {
  const m = L.get("saver", "normal");
  if (m === "normal" && navigator.connection && navigator.connection.saveData) return "hemat"; // ikuti Penghemat Data Android
  return m;
};
const saverEvery = () => ({ normal: 60e3, hemat: 300e3, manual: Infinity })[saverMode()];

async function sync(manual) {
  if (!pair.paired) return;
  if (syncing) return void (syncAgain = true);
  syncing = true;
  clearTimeout(syncTimer);
  setMeta({ state: "syncing" });
  try {
    const now = Date.now();
    const r = await invoke("lite_pull");
    // data terenkripsi yang belum terbuka tidak boleh digabung (bisa menghapus data lokal)
    if (r.locked > 0) throw "Data sinkron terenkripsi di PC. Buka kunci: Pengaturan › Enkripsi sinkron.";
    const remote = r.u || {};
    folders = r.folders || [];
    L.set("folders", folders);
    const d = data();
    const shadow = L.get("shadow", {});
    const local = SyncLogic.localUnits(SyncLogic.collect(d, OWN), shadow, OWN, now);
    // unit milik PC diteruskan apa adanya
    for (const [p, u] of Object.entries(units())) if (!local[p] && SyncLogic.catOf(p) !== "catatan") local[p] = u;
    const first = !Object.keys(shadow).length;
    let merged = first ? SyncLogic.merge({}, { ...local, ...remote }, now) : SyncLogic.merge(local, remote, now);
    const conflict = SyncLogic.noteConflict(local, remote, meta.last || 0, now);
    if (conflict) merged = { ...merged, note: conflict };
    const out = SyncLogic.rebuild(merged, d, OWN);
    if (Object.keys(out).length) L.set("data", { ...d, ...out });
    const changed = SyncLogic.diff(merged, remote);
    for (const p of Object.keys(changed)) if (SyncLogic.catOf(p) !== "catatan") delete changed[p];
    if (Object.keys(changed).length) await invoke("lite_push", { units: changed });
    L.set("units", merged);
    const sh = {};
    for (const [p, u] of Object.entries(merged)) if (SyncLogic.catOf(p) === "catatan") sh[p] = u.d ? { at: u.at, d: true } : { at: u.at, h: u.h };
    L.set("shadow", sh);
    await checkPending(r);
    setMeta({ state: "ok", last: Date.now(), err: "" });
    scheduleReminders();
    if (conflict) toast("Catatan diubah di HP dan PC — kedua versi disimpan");
    if (manual) toast("Tersinkron");
    renderAll();
  } catch (e) {
    const m = String(e);
    setMeta({ state: m.startsWith("OFFLINE") ? "offline" : "error", err: errText(e) });
    if (manual) toast(errText(e));
    scheduleSync(15e3);
  } finally {
    syncing = false;
    if (syncAgain) (syncAgain = false), scheduleSync(800);
  }
}
function scheduleSync(ms) {
  clearTimeout(syncTimer);
  syncTimer = setTimeout(() => sync(false), ms);
}

/* Kiriman yang belum terlihat di galeri PC → titipkan ulang (bila PC menimpa indeks). */
async function checkPending(r) {
  const pend = L.get("pending", []);
  if (!pend.length) return;
  const ids = new Set(r.ids || []);
  const inbox = new Set(r.inbox || []);
  const keep = [];
  const again = [];
  for (const p of pend) {
    const id = p.msg && p.msg.message_id;
    if (!id || ids.has(id) || Date.now() - p.at > 7 * 86400e3) continue;
    keep.push(p);
    if (!inbox.has(id) && Date.now() - p.at > 45e3) again.push(p.msg);
  }
  if (again.length) await invoke("lite_redeposit", { msgs: again }).catch(() => {});
  L.set("pending", keep);
}

/* ---------------- Navigasi ---------------- */
let page = "home";
function go(p, mode) {
  if (p !== "scan" && typeof stopQr === "function") stopQr();
  if (p !== "tool" && typeof toolNow !== "undefined" && toolNow) (toolNow = null), clearTimeout(toolPushT), pushToolData();
  page = p;
  document.body.classList.toggle("tool-open", p === "tool");
  if (p !== "tool") $("#p-tool").classList.remove("full");
  $$(".page").forEach((s) => s.classList.toggle("on", s.id === "p-" + p));
  const parent = { shop: "tools", shopd: "tools", dev: "tools", tool: "tools", gallery: "tools", report: "tools", visit: "tools", guide: "settings" }[p];
  const sideHas = (x) => !!document.querySelector(`.side [data-go="${x}"]`);
  $$(".tabs [data-go], .side [data-go]").forEach((b) => {
    const inSide = !!b.closest(".side");
    const want = inSide ? (sideHas(p) ? p : parent === "tools" && p === "shopd" ? "shop" : parent) : p in { home: 1, notes: 1, scan: 1, send: 1, tools: 1 } ? p : parent;
    b.classList.toggle("on", b.dataset.go === want);
  });
  if (p === "send" && mode) setSendMode(mode);
  if (p === "scan" && mode) setScanMode(mode);
  $("#main").scrollTop = 0;
  render(p);
}
document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-go]");
  if (b) go(b.dataset.go, b.dataset.mode);
});

/* ---------------- Status PC ---------------- */
function statusLine() {
  if (!pair.paired) return mk("span", { class: "st off" }, "Belum tersambung");
  const s = meta.state;
  if (s === "syncing") return mk("span", { class: "st" }, "Menyinkronkan…");
  const fresh = meta.last && Date.now() - meta.last < 10 * 60e3;
  if (s === "offline") return fresh ? mk("span", { class: "st" }, "Tersinkron · " + ago(meta.last)) : mk("span", { class: "st off" }, "Menunggu jaringan · " + ago(meta.last));
  if (s === "error") return fresh ? mk("span", { class: "st" }, "Tersinkron · " + ago(meta.last)) : mk("span", { class: "st off" }, "Belum tersinkron: " + (meta.err || "coba lagi"));
  return mk("span", { class: "st" }, "Tersinkron · " + ago(meta.last));
}
function renderStatus() {
  const card = $("#pc-card");
  card.replaceChildren(
    mk("div", { class: "ic" }, svg('<rect x="2" y="4" width="20" height="13" rx="2"/><path d="M8 21h8M12 17v4"/>')),
    mk("div", { class: "who" }, mk("b", {}, pair.paired ? pair.title || "Grup DeckCraft" : "Sambungkan ke PC"), statusLine()),
    pair.paired ? mk("button", { class: "btn", onclick: () => go("send", "pc") }, "Kirim") : mk("button", { class: "btn", onclick: () => go("scan", "qr") }, "Scan QR")
  );
  $("#side-pc").replaceChildren(mk("b", {}, pair.paired ? pair.title || "Grup DeckCraft" : "Belum tersambung"), statusLine());
  const chip = $("#notes-sync");
  chip.textContent = pair.paired ? (meta.state === "ok" ? "● Sama dengan PC" : "") : "Hanya di HP";
}
function svg(inner) {
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  s.setAttribute("viewBox", "0 0 24 24");
  s.setAttribute("class", "i");
  s.setAttribute("aria-hidden", "true");
  s.innerHTML = inner; // hanya teks tetap dari kode ini
  return s;
}


/* ---------------- Pintasan beranda (bisa diatur) ---------------- */
const QACT = {
  qr: { n: "Scan QR", g: ["#5ac8fa", "#0062cc"], p: '<path d="M3 7V5a2 2 0 0 1 2-2h2M17 3h2a2 2 0 0 1 2 2v2M21 17v2a2 2 0 0 1-2 2h-2M7 21H5a2 2 0 0 1-2-2v-2M7 12h10"/>', run: () => go("scan", "qr") },
  doc: { n: "Scan dokumen", g: ["#c07cf0", "#8e3ab8"], p: '<path d="M6 2h9l5 5v13a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2z"/><path d="M8 13h8M8 17h5"/>', run: () => go("scan", "doc") },
  cloud: { n: "Foto ke TeCloud", g: ["#ffb340", "#e35d00"], p: '<path d="M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z"/><circle cx="12" cy="13" r="4"/>', run: () => go("send", "cloud") },
  pc: { n: "Kirim file", g: ["#5de07c", "#1f8a3c"], p: '<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6M12 18v-6M9 15l3-3 3 3"/>', run: () => go("send", "pc") },
  notes: { n: "Catatan", g: ["#ffd60a", "#e0a000"], p: '<path d="M9 11l3 3 8-8"/><path d="M20 12v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11"/>', run: () => go("notes") },
  gallery: { n: "Galeri TeCloud", g: ["#d38cff", "#8e3ab8"], p: '<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><circle cx="9" cy="10" r="1.6"/><path d="m4 17 5-5 4 4 3-3 4 4"/>', run: () => go("gallery") },
  tools: { n: "Alat", g: ["#64d2ff", "#0a6cff"], p: '<rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/>', run: () => go("tools") },
  shop: { n: "Shop", g: ["#ff9f6b", "#ff375f"], p: '<path d="M4.5 9.5l1.2-4.2A1.5 1.5 0 0 1 7.1 4.2h9.8a1.5 1.5 0 0 1 1.4 1.1l1.2 4.2"/><path d="M5 10v9h14v-9"/>', run: () => go("shop") },
  sync: { n: "Sinkron", g: ["#30d158", "#12803a"], p: '<path d="M21 12a9 9 0 0 1-15.5 6.2M3 12A9 9 0 0 1 18.5 5.8"/><path d="M18.5 2v4h-4M5.5 22v-4h4"/>', run: () => sync(true) },
  settings: { n: "Pengaturan", g: ["#8e8e93", "#48484a"], p: '<circle cx="12" cy="12" r="3"/><path d="M12 3v3M12 18v3M3 12h3M18 12h3"/>', run: () => go("settings") },
};
const QDEF = ["qr", "cloud", "pc", "doc"];
const quickList = () => {
  const l = L.get("quick", QDEF);
  const ok = (Array.isArray(l) ? l : QDEF).filter((x) => typeof x === "string" && (QACT[x] || x.startsWith("tool:")));
  return ok.length ? ok.slice(0, 8) : QDEF;
};
function quickItem(k) {
  if (QACT[k]) return { ...QACT[k], k };
  const id = k.slice(5);
  const t = (L.get("catalog", null) || { tools: [] }).tools.find((x) => x.id === id);
  return t ? { k, n: t.short || t.name, g: t.g, p: t.svg, tool: t, run: () => openTool(t) } : null;
}
function renderQuick() {
  const box = $("#quick");
  if (!box) return;
  box.replaceChildren(
    ...quickList().map(quickItem).filter(Boolean).map((q) => {
      const ic = q.tool ? appIcon(q.tool, 40) : appIcon({ id: q.k, name: q.n, g: q.g, svg: q.p }, 40);
      return mk("button", { type: "button", onclick: q.run }, ic, mk("span", {}, q.n));
    })
  );
}
async function editQuick() {
  const cur = new Set(quickList());
  const tools = ((L.get("catalog", null) || { tools: [] }).tools || []).filter((t) => L.get("installed", {})[t.id] !== undefined || true);
  const all = [...Object.keys(QACT).map((k) => ({ k, n: QACT[k].n })), ...tools.map((t) => ({ k: "tool:" + t.id, n: t.name }))];
  const bg = $("#sheet");
  const box = $("#sheet-fields");
  $("#sheet-t").textContent = "Pintasan beranda (maks. 8)";
  $("#sheet-ok").textContent = "Simpan";
  const chk = all.map((a) => {
    const i = mk("input", { type: "checkbox", value: a.k });
    i.checked = cur.has(a.k);
    return mk("label", { class: "chkrow" }, i, mk("span", {}, a.n));
  });
  box.replaceChildren(...chk, mk("small", {}, "Ikon mengikuti folder Icon/ — ganti file di sana, tampilan ikut berubah."));
  $("#sheet-form .row2").querySelectorAll(".extra").forEach((x) => x.remove());
  bg.classList.remove("hidden");
  await new Promise((done) => {
    const fin = (save) => {
      bg.classList.add("hidden");
      $("#sheet-form").onsubmit = null;
      $("#sheet-ok").onclick = null;
      $("#sheet-no").onclick = null;
      if (save) {
        const picked = [...box.querySelectorAll("input:checked")].map((i) => i.value).slice(0, 8);
        L.set("quick", picked.length ? picked : QDEF);
        renderQuick();
      }
      done();
    };
    $("#sheet-no").onclick = () => fin(false);
    bg.onclick = (e) => { if (e.target === bg) fin(false); };
    const ok = (e) => (e && e.preventDefault(), fin(true));
    $("#sheet-form").onsubmit = ok;
    $("#sheet-ok").onclick = ok;
  });
}
document.addEventListener("click", (e) => e.target.closest("#quick-edit") && editQuick());

/* ---------------- Beranda ---------------- */
function todoRow(t, small) {
  const cb = mk("input", { type: "checkbox", "aria-label": "Selesai: " + t.text });
  cb.checked = !!t.done;
  cb.addEventListener("change", () => toggleTodo(t.id, cb.checked));
  const tx = mk("span", { class: "tx", onclick: (e) => (e.preventDefault(), editTodo(t.id)) }, mk("span", {}, t.text), small ? mk("small", {}, small) : null);
  return mk("label", { class: "trow" + (t.done ? " done" : "") }, cb, tx);
}
const liveTodos = () => data().todos.filter((t) => t && !t.deleted && t.text);
function projects() {
  const u = units()["ext:catatan-lapangan#projects"];
  return u && !u.d && Array.isArray(u.v) ? u.v.filter((p) => p && p.id && p.name) : [];
}
function reportsOf(pid) {
  const u = units()["ext:catatan-lapangan#r:" + pid];
  return u && !u.d && Array.isArray(u.v) ? u.v : [];
}
/** Progres = nilai tertinggi dari: progres laporan terakhir, tahap foto, isian proyek. */
function progOf(p) {
  const rs = reportsOf(p.id);
  const withProg = rs.filter((r) => r && r.prog != null && r.prog !== "");
  const last = withProg.length ? +withProg[withProg.length - 1].prog || 0 : 0;
  const stage = Math.max(0, ...rs.flatMap((r) => (r && r.photos ? r.photos.map((x) => +x.pc || 0) : [])));
  return Math.max(last, stage, +p.prog || 0);
}
function renderHome() {
  const d = new Date();
  $("#today").textContent = d.toLocaleDateString(LOC, { weekday: "long", day: "numeric", month: "long" });
  const h = d.getHours();
  $("#greet").textContent = h < 11 ? "Selamat pagi" : h < 15 ? "Selamat siang" : h < 18 ? "Selamat sore" : "Selamat malam";
  renderStatus();
  renderQuick();
  const list = liveTodos().filter((t) => !t.done).slice(0, 4);
  const box = $("#home-todos");
  box.replaceChildren(...(list.length ? list.map((t) => todoRow(t)) : [mk("p", { class: "empty" }, "Tidak ada to-do. Tambah di tab Catatan.")]));
  const pj = $("#home-proj");
  const ps = projects();
  pj.replaceChildren(mk("div", { class: "card-h" }, mk("h2", {}, "Proyek aktif"), mk("span", { class: "muted small" }, "Catatan Lapangan")));
  pj.append(newProjForm());
  if (!ps.length) {
    pj.append(mk("p", { class: "empty" }, "Belum ada proyek. Buat di atas, atau di Catatan Lapangan (PC) — keduanya tersinkron."));
    return;
  }
  for (const p of ps.slice(0, 4)) pj.append(projCard(p, true));
}
/** Proyek baru langsung dari HP (setara PC); tersinkron lewat unit alat. */
function newProjForm() {
  const inp = mk("input", { placeholder: "+ Proyek baru (nama)", maxlength: "80", "aria-label": "Nama proyek baru", autocomplete: "off" });
  const add = () => {
    const name = inp.value.trim();
    if (!name) return inp.focus();
    const list = projects();
    if (list.some((p) => p.name.toLowerCase() === name.toLowerCase())) return toast("Proyek dengan nama itu sudah ada");
    toolSet("catatan-lapangan", "projects", [...list, { id: "p" + Date.now().toString(36) + Math.random().toString(36).slice(2, 5), name, prog: 0, created: Date.now() }]);
    toast("Proyek dibuat");
    renderHome();
  };
  inp.addEventListener("keydown", (e) => e.key === "Enter" && (e.preventDefault(), add()));
  return mk("div", { class: "frow", style: "gap:8px;margin:6px 0" }, inp, mk("button", { class: "pill", type: "button", onclick: add }, "Tambah"));
}
function projCard(p, withSend) {
  const v = Math.max(0, Math.min(100, progOf(p)));
  const rs = reportsOf(p.id);
  const last = rs.length ? rs[rs.length - 1] : null;
  const photos = rs.reduce((n, r) => n + ((r && r.photos && r.photos.length) || 0), 0);
  const stages = [...new Set(rs.flatMap((r) => (r && r.photos ? r.photos.map((x) => x.pc) : [])).filter((x) => x != null))].sort((a, b) => a - b);
  return mk(
    "div",
    { class: "proj" },
    mk("div", { class: "between" }, mk("b", {}, p.name), mk("b", {}, Math.round(v) + "%")),
    mk("div", { class: "bar", role: "img", "aria-label": `Progres ${Math.round(v)}%` }, mk("i", { style: `width:${v}%` })),
    mk("small", { class: "muted" }, `${rs.length} kunjungan · ${photos} foto`, last ? lastVisit(last.date) : null),
    stages.length ? mk("div", { class: "chips" }, stages.slice(-8).map((s) => mk("span", { class: s === stages[stages.length - 1] ? "on" : "" }, s + "%"))) : null,
    withSend
      ? mk(
          "div",
          { class: "mini-actions" },
          mk("button", { class: "link", onclick: () => openReports(p) }, "Laporan ›"),
          mk("button", { class: "link", onclick: () => (go("send", "cloud"), pickProject(p.id)) }, "+ Kirim foto"),
          mk("button", { class: "link", onclick: () => openGallery(projFolder(p)) }, "Lihat foto ›")
        )
      : null
  );
}

/* ---------------- Laporan kunjungan (Catatan Lapangan) ---------------- */
const isoDay = (d) => `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
const dayOf = (s) => {
  const [y, m, d] = String(s || "").split("-").map(Number);
  return new Date(y || 1970, (m || 1) - 1, d || 1);
};
const daysAgo = (s) => Math.round((dayOf(isoDay(new Date())) - dayOf(s)) / 864e5);
function lastVisit(date) {
  const n = daysAgo(date);
  const t = n <= 0 ? " · dikunjungi hari ini" : n === 1 ? " · terakhir kemarin" : ` · terakhir ${n} hari lalu`;
  return mk("span", { class: n > 7 ? "late" : "" }, t);
}
const fmtDay = (s) => dayOf(s).toLocaleDateString(LOC, { weekday: "long", day: "numeric", month: "long", year: "numeric" });
const WXS = [["Cerah", "☀️"], ["Berawan", "⛅"], ["Hujan", "🌧"], ["Hujan lebat", "⛈"]];
let RP = null; // proyek yang sedang dibuka
let V = null; // laporan yang sedang diubah
function sections(p) {
  const on = p && p.fmt && Array.isArray(p.fmt.on) ? p.fmt.on : ["prog", "wx", "crew", "task", "mat", "tool", "note", "foto", "sig"];
  return new Set(on);
}
function saveReports(pid, list) {
  const sorted = list.slice().sort((a, b) => String(a.date).localeCompare(String(b.date)));
  toolSet("catatan-lapangan", "r:" + pid, sorted);
  clearTimeout(toolPushT);
  return pushToolData();
}
function openReports(p) {
  RP = p;
  go("report");
}
function renderReport() {
  if (!RP) return go("tools");
  const p = projects().find((x) => x.id === RP.id) || RP;
  RP = p;
  $("#rp-title").textContent = p.name;
  const rs = reportsOf(p.id).slice().sort((a, b) => String(b.date).localeCompare(String(a.date)));
  const v = Math.round(progOf(p));
  $("#rp-sum").replaceChildren(
    mk("div", { class: "between" }, mk("b", {}, "Kemajuan " + v + "%"), mk("span", { class: "muted small" }, rs.length + " kunjungan")),
    mk("div", { class: "bar", style: "margin:8px 0" }, mk("i", { style: `width:${Math.min(100, v)}%` })),
    rs[0] ? mk("small", { class: "muted" }, "Terakhir: " + fmtDay(rs[0].date), lastVisit(rs[0].date)) : mk("small", { class: "muted" }, "Belum ada kunjungan"),
    mk("div", { class: "mini-actions", style: "margin-top:8px" }, mk("button", { class: "link", onclick: () => openGallery(projFolder(p)) }, "Lihat foto ›"), mk("button", { class: "link", onclick: () => (go("send", "cloud"), pickProject(p.id)) }, "+ Kirim foto"))
  );
  $("#rp-list").replaceChildren(
    ...(rs.length
      ? rs.map((r) => {
          const d = dayOf(r.date);
          const tasks = (r.tasks || []).map((t) => t[0]).filter(Boolean);
          const crew = (r.crew || []).reduce((a, c) => a + (+c[1] || 0), 0);
          return mk(
            "button",
            { class: "rep", onclick: () => openVisit(r.id) },
            mk("span", { class: "dt" }, mk("b", {}, String(d.getDate())), mk("small", {}, d.toLocaleDateString(LOC, { month: "short" }))),
            mk(
              "span",
              { class: "bd" },
              mk("b", {}, tasks.join(", ") || "Belum ada uraian pekerjaan"),
              mk("small", {}, [r.prog != null ? "📈 " + r.prog + "%" : "", "📷 " + ((r.photos || []).length), crew ? "👷 " + crew : "", (r.wx || []).filter(Boolean).length ? (r.wx || []).map((w) => (WXS.find((x) => x[0] === w) || ["", ""])[1]).join("") : "", r.pdf ? "PDF ✓" : ""].filter(Boolean).join("  "))
            )
          );
        })
      : [mk("p", { class: "empty" }, "Belum ada laporan. Ketuk “+ Laporan kunjungan”, atau kirim foto ke proyek ini — laporannya dibuat otomatis di PC.")])
  );
}

/* ---------------- Laporan: pratinjau & ekspor PDF dari HP ---------------- */
function reportDoc(p, list, one) {
  const rs = list.slice().sort((a, b) => String(a.date).localeCompare(String(b.date)));
  const v = Math.round(progOf(p));
  const photos = rs.reduce((n, r) => n + ((r.photos || []).length), 0);
  const co = L.get("company", "");
  const doc = {
    title: one ? "Laporan Kunjungan " + fmtDay(one.date) : "Laporan Kemajuan Proyek",
    subtitle: p.name + (co ? " · " + co : ""),
    file: (one ? "Laporan " + p.name + " " + one.date : "Laporan " + p.name + " " + isoDay(new Date())).replace(/[\\/:*?"<>|#]/g, "-"),
    meta: [["Proyek", p.name], ["Kemajuan", v + "%"], ["Kunjungan", String(rs.length)], ["Foto", String(photos)], ["Dibuat", fmtDay(isoDay(new Date()))], ["Dari", "DeckCraft Lite (HP)"]],
    sections: [],
  };
  if (!one) {
    doc.sections.push({ title: "Ringkasan kunjungan", head: ["Tanggal", "Pekerjaan", "Progres", "Pekerja", "Foto"], widths: [1.3, 4, 1, 1, 0.9], align: ["l", "l", "r", "r", "r"], rows: rs.map((r) => [r.date, (r.tasks || []).map((t) => t[0]).filter(Boolean).join(", ") || "-", r.prog != null ? r.prog + "%" : "-", String((r.crew || []).reduce((a, c) => a + (+c[1] || 0), 0)), String((r.photos || []).length)]) });
  }
  for (const r of one ? [one] : rs) {
    const tag = one ? "" : fmtDay(r.date) + " - ";
    if ((r.tasks || []).length) doc.sections.push({ title: tag + "Uraian pekerjaan", head: ["No", "Pekerjaan"], widths: [0.6, 6], rows: r.tasks.map((t, i) => [String(i + 1), t[0]]) });
    if ((r.crew || []).some((c) => c[0])) doc.sections.push({ title: tag + "Tenaga kerja", head: ["Jabatan", "Orang"], widths: [5, 1], align: ["l", "r"], rows: r.crew.filter((c) => c[0]).map((c) => [c[0], String(c[1])]) });
    if ((r.mats || []).some((c) => c[0])) doc.sections.push({ title: tag + "Material", head: ["Material", "Jumlah"], widths: [5, 1.5], align: ["l", "r"], rows: r.mats.filter((c) => c[0]).map((c) => [c[0], String(c[1])]) });
    if (r.note) doc.sections.push({ title: tag + "Catatan", head: ["Isi"], rows: [[r.note]] });
  }
  return doc;
}
function previewReport(p, list, one) {
  const doc = reportDoc(p, list, one);
  const old = $("#rep-prev");
  if (old) old.remove();
  const tbl = (s) => mk("div", { class: "pv-sec" }, s.title ? mk("h3", {}, s.title) : null, mk("table", {}, mk("thead", {}, mk("tr", {}, s.head.map((h) => mk("th", {}, h)))), mk("tbody", {}, s.rows.map((r) => mk("tr", {}, r.map((c) => mk("td", {}, String(c))))))));
  const close = () => $("#rep-prev") && $("#rep-prev").remove();
  const send = async (e) => {
    if (!pair.paired) return void toast("Sambungkan ke PC dulu — PDF dikirim ke TeCloud");
    e.target.disabled = true;
    e.target.textContent = "Membuat PDF…";
    try {
      const r = await invoke("lite_tool_pdf", { doc, tool: "Catatan Lapangan" });
      toast("PDF terkirim ke TeCloud › Dari HP (" + Math.round(r.bytes / 1024) + " KB)");
    } catch (x) {
      toast(errText(x));
    } finally {
      e.target.disabled = false;
      e.target.textContent = "Ekspor PDF";
    }
  };
  document.body.append(
    mk("div", { class: "rep-prev", id: "rep-prev" },
      mk("div", { class: "pv-bar" }, mk("button", { class: "pill ghost", onclick: close }, "Tutup"), mk("b", {}, "Pratinjau PDF"), mk("button", { class: "pill", onclick: send }, "Ekspor PDF")),
      mk("div", { class: "pv-paper" }, mk("h2", {}, doc.title), mk("p", { class: "muted" }, doc.subtitle), mk("div", { class: "pv-meta" }, doc.meta.map((m) => mk("span", {}, mk("small", {}, m[0]), mk("b", {}, m[1])))), doc.sections.map(tbl)))
  );
}
document.addEventListener("click", (e) => {
  if (!e.target.closest("#rp-prev") || !RP) return;
  const rs = reportsOf(RP.id);
  if (!rs.length) return toast("Belum ada laporan untuk dipratinjau");
  previewReport(RP, rs, null);
});
$("#rp-new").addEventListener("click", () => openVisit(null));
function openVisit(id) {
  const p = RP;
  const rs = reportsOf(p.id);
  const today = isoDay(new Date());
  let r = id ? rs.find((x) => x.id === id) : rs.find((x) => x.date === today);
  const isNew = !r;
  if (isNew) {
    const prev = rs.slice().sort((a, b) => String(b.date).localeCompare(String(a.date)))[0];
    r = { id: uid(), date: today, prog: null, progAuto: true, wx: ["", "", ""], crew: prev ? prev.crew.map((c) => [c[0], c[1]]) : [["Mandor", 1], ["Tukang", 0], ["Pekerja", 0]], tasks: [], mats: [], tools: prev ? (prev.tools || []).map((t) => t.slice()) : [], note: "", photos: [] };
  }
  V = { isNew, r: JSON.parse(JSON.stringify(r)) };
  go("visit");
}
function renderVisit() {
  if (!V) return go("report");
  const r = V.r;
  const sec = sections(RP);
  $("#vs-proj").textContent = RP.name;
  $("#vs-title").textContent = V.isNew ? "Kunjungan baru" : "Ubah laporan";
  $("#vs-date").value = r.date;
  const pc = r.prog == null ? -5 : +r.prog;
  $("#vs-pc").value = pc;
  $("#vs-pcv").textContent = pc < 0 ? "—" : pc + "%";
  const stage = Math.max(-1, ...(r.photos || []).map((x) => (x.pc == null ? -1 : +x.pc)));
  $("#vs-pchint").textContent = stage >= 0 ? `Tahap foto tertinggi: ${stage}%` + (r.prog == null ? " (dipakai otomatis bila kosong)" : "") : "Kosongkan (geser paling kiri) bila belum diukur";
  $("#sec-task").classList.toggle("hidden", !sec.has("task"));
  $("#sec-wx").classList.toggle("hidden", !sec.has("wx"));
  $("#sec-crew").classList.toggle("hidden", !sec.has("crew"));
  $("#sec-mat").classList.toggle("hidden", !sec.has("mat"));
  $("#sec-note").classList.toggle("hidden", !sec.has("note"));
  $("#vs-tasks").replaceChildren(
    ...r.tasks.map((t, i) => mk("div", { class: "vrow" }, mk("span", { class: "tx" }, (i + 1) + ". " + t[0]), mk("button", { class: "del", "aria-label": "Hapus " + t[0], onclick: () => (r.tasks.splice(i, 1), renderVisit()) }, "×")))
  );
  $("#vs-wx").replaceChildren(
    ...["Pagi", "Siang", "Sore"].map((lbl, i) =>
      mk("div", { class: "wxrow" }, mk("span", {}, lbl), mk("div", { class: "seg mini" }, WXS.map(([w, e]) => mk("button", { class: r.wx[i] === w ? "on" : "", title: w, "aria-label": lbl + " " + w, onclick: () => ((r.wx[i] = r.wx[i] === w ? "" : w), renderVisit()) }, e))))
    )
  );
  const rowsOf = (key, holder, ph) =>
    $(holder).replaceChildren(
      ...r[key].map((c, i) => {
        const a = mk("input", { value: c[0] || "", placeholder: ph[0], "aria-label": ph[0] });
        const b = mk("input", { class: "n", value: c[1] ?? "", placeholder: ph[1], "aria-label": ph[1], inputmode: key === "crew" ? "numeric" : "text" });
        a.addEventListener("input", () => (c[0] = a.value));
        b.addEventListener("input", () => (c[1] = key === "crew" ? +b.value || 0 : b.value));
        return mk("div", { class: "vrow" }, a, b, mk("button", { class: "del", "aria-label": "Hapus baris", onclick: () => (r[key].splice(i, 1), renderVisit()) }, "×"));
      })
    );
  rowsOf("crew", "#vs-crew", ["Jabatan (mis. Tukang batu)", "Org"]);
  rowsOf("mats", "#vs-mat", ["Material (mis. Semen)", "Jml"]);
  if (document.activeElement !== $("#vs-note")) $("#vs-note").value = r.note || "";
  $("#vs-photos").textContent = "Foto: " + (r.photos || []).length;
  $("#vs-del").classList.toggle("hidden", V.isNew);
}
$("#vs-pc").addEventListener("input", (e) => {
  const v = +e.target.value;
  V.r.prog = v < 0 ? null : v;
  V.r.progAuto = v < 0;
  $("#vs-pcv").textContent = v < 0 ? "—" : v + "%";
});
$("#vs-date").addEventListener("change", (e) => (V.r.date = e.target.value || V.r.date));
$("#vs-note").addEventListener("input", (e) => (V.r.note = e.target.value));
$("#vs-crew-add").addEventListener("click", () => (V.r.crew.push(["", 1]), renderVisit(), $$("#vs-crew input").slice(-2)[0].focus()));
$("#vs-mat-add").addEventListener("click", () => (V.r.mats.push(["", ""]), renderVisit(), $$("#vs-mat input").slice(-2)[0].focus()));
$("#vs-back").addEventListener("click", () => go("report"));
$("#vs-prev") && $("#vs-prev").addEventListener("click", () => previewReport(RP, reportsOf(RP.id), V.r));
$("#vs-send").addEventListener("click", () => (go("send", "cloud"), pickProject(RP.id)));
let delArmed = false;
$("#vs-del").addEventListener("click", async (e) => {
  if (!delArmed) {
    delArmed = true;
    e.target.textContent = "Yakin hapus?";
    setTimeout(() => ((delArmed = false), (e.target.textContent = "Hapus")), 3000);
    return;
  }
  const list = reportsOf(RP.id).filter((x) => x.id !== V.r.id);
  await saveReports(RP.id, list);
  toast("Laporan dihapus");
  V = null;
  go("report");
});
$("#vs-save").addEventListener("click", async () => {
  const r = V.r;
  r.crew = r.crew.filter((c) => String(c[0]).trim());
  r.mats = r.mats.filter((c) => String(c[0]).trim());
  const list = reportsOf(RP.id);
  if (list.some((x) => x.date === r.date && x.id !== r.id)) return void toast("Sudah ada laporan tanggal itu — buka dari daftar");
  const i = list.findIndex((x) => x.id === r.id);
  if (i >= 0) list[i] = { ...list[i], ...r };
  else list.push(r);
  if (!pair.paired) return void toast("Sambungkan ke PC dulu");
  $("#vs-save").disabled = true;
  try {
    await saveReports(RP.id, list);
    toast("Laporan tersimpan — muncul di Catatan Lapangan PC");
    const wasNew = V.isNew;
    V = null;
    go("report");
    if (wasNew) nextVisit(RP);
  } finally {
    $("#vs-save").disabled = false;
  }
});
/* Jadwal kunjungan berikutnya → to-do berpengingat */
async function nextVisit(p) {
  const d = new Date(Date.now() + 3 * 864e5);
  d.setHours(8, 0, 0, 0);
  const r = await ask("Kunjungan berikutnya?", [{ name: "at", label: "Ingatkan saya pada", type: "datetime-local", value: toLocalInput(d.getTime()), hint: "Jadi to-do berpengingat. Tekan Batal bila belum tahu." }], "Jadwalkan");
  if (!r || r === "__extra" || !r.at) return;
  const at = fromLocalInput(r.at);
  const dd = data();
  const now = Date.now();
  dd.todos.push({ id: uid(), text: "Kunjungan proyek " + p.name, done: false, doneAt: 0, createdAt: now, updatedAt: now, remindAt: at });
  setData({ todos: dd.todos });
  if (!L.get("remind", false)) L.set("remind", true);
  scheduleReminders();
  toast("Kunjungan dijadwalkan");
}

/* Saran uraian pekerjaan: template + pekerjaan yang pernah dipakai + tambahan pribadi */
function workPool() {
  const pool = new Map();
  for (const [cat, list] of Object.entries(WORK_TEMPLATES)) for (const t of list) pool.set(t.toLowerCase(), { t, cat });
  for (const t of L.get("tplCustom", [])) if (!pool.has(t.toLowerCase())) pool.set(t.toLowerCase(), { t, cat: "Tambahan Anda" });
  for (const p of projects())
    for (const r of reportsOf(p.id))
      for (const x of r.tasks || []) {
        const t = String(x[0] || "").trim();
        if (t && !pool.has(t.toLowerCase())) pool.set(t.toLowerCase(), { t, cat: "Pernah dipakai" });
      }
  return [...pool.values()];
}
const norm = (s) => s.toLowerCase().replace(/[^a-z0-9%]+/g, " ").trim();
function suggest(q) {
  const words = norm(q).split(" ").filter(Boolean);
  if (!words.length) return [];
  const used = new Set((V ? V.r.tasks : []).map((t) => t[0].toLowerCase()));
  return workPool()
    .filter((x) => !used.has(x.t.toLowerCase()))
    .map((x) => {
      const n = norm(x.t + " " + x.cat);
      if (!words.every((w) => n.includes(w))) return null;
      const name = norm(x.t);
      let sc = 0;
      for (const w of words) sc += name.startsWith(w) ? 4 : (" " + name).includes(" " + w) ? 2 : 1;
      if (x.cat === "Pernah dipakai" || x.cat === "Tambahan Anda") sc += 1;
      return { ...x, sc };
    })
    .filter(Boolean)
    .sort((a, b) => b.sc - a.sc || a.t.length - b.t.length)
    .slice(0, 8);
}
function addTask(t) {
  t = String(t || "").replace(/\s+/g, " ").trim();
  if (!t || !V) return;
  if (V.r.tasks.some((x) => x[0].toLowerCase() === t.toLowerCase())) return void toast("Sudah ada di daftar");
  V.r.tasks.push([t]);
  if (!workPool().some((x) => x.t.toLowerCase() === t.toLowerCase())) {
    L.set("tplCustom", [t, ...L.get("tplCustom", [])].slice(0, 300));
    toast("“" + t + "” ditambahkan ke daftar pekerjaan");
  }
  $("#vs-task-in").value = "";
  $("#vs-ac").classList.add("hidden");
  renderVisit();
  $("#vs-task-in").focus();
}
$("#vs-task-in").addEventListener("input", (e) => {
  const q = e.target.value;
  const box = $("#vs-ac");
  if (!q.trim()) return void box.classList.add("hidden");
  const list = suggest(q);
  const exact = list.some((x) => x.t.toLowerCase() === q.trim().toLowerCase());
  box.replaceChildren(
    ...list.map((x) => mk("button", { type: "button", onmousedown: (ev) => ev.preventDefault(), onclick: () => addTask(x.t) }, mk("span", {}, x.t), mk("small", {}, x.cat))),
    exact ? null : mk("button", { type: "button", class: "new", onmousedown: (ev) => ev.preventDefault(), onclick: () => addTask(q) }, "+ Tambah “" + q.trim() + "” sebagai pekerjaan baru")
  );
  box.classList.remove("hidden");
});
$("#vs-task-in").addEventListener("keydown", (e) => {
  if (e.key !== "Enter") return;
  e.preventDefault();
  // Enter = pilih saran teratas; teks baru ditambahkan lewat tombol "+ Tambah …"
  const first = suggest(e.target.value)[0];
  addTask(first ? first.t : e.target.value);
});
$("#vs-task-in").addEventListener("blur", () => setTimeout(() => $("#vs-ac").classList.add("hidden"), 150));

/* ---------------- Catatan ---------------- */
let notesTab = "todo";
$$("#notes-seg button").forEach((b) =>
  b.addEventListener("click", () => {
    notesTab = b.dataset.v;
    $$("#notes-seg button").forEach((x) => x.classList.toggle("on", x === b));
    $$("#p-notes .sub").forEach((s) => s.classList.toggle("on", s.id === "n-" + notesTab));
    renderNotes();
  })
);
function toggleTodo(id, done) {
  const d = data();
  const t = d.todos.find((x) => x.id === id);
  if (!t) return;
  Object.assign(t, { done, doneAt: done ? Date.now() : 0, updatedAt: Date.now() });
  setData({ todos: d.todos });
  renderAll();
}
function deleteTodo(id) {
  const d = data();
  const t = d.todos.find((x) => x.id === id);
  if (!t) return;
  Object.assign(t, { deleted: true, text: "", updatedAt: Date.now() });
  setData({ todos: d.todos });
  renderAll();
  toast("To-do dihapus");
}
$("#todo-add").addEventListener("submit", (e) => {
  e.preventDefault();
  const v = $("#todo-in").value.trim();
  if (!v) return;
  const d = data();
  const now = Date.now();
  d.todos.push({ id: uid(), text: v, done: false, doneAt: 0, createdAt: now, updatedAt: now });
  setData({ todos: d.todos });
  $("#todo-in").value = "";
  renderAll();
});
/* Template catatan: disisipkan di akhir catatan (tidak menimpa) */
(() => {
  const sel = $("#note-tpl");
  if (!sel || typeof NOTE_TEMPLATES === "undefined") return;
  NOTE_TEMPLATES.forEach((t, i) => sel.append(mk("option", { value: String(i) }, t.n)));
  sel.addEventListener("change", () => {
    const t = NOTE_TEMPLATES[+sel.value];
    sel.value = "";
    if (!t) return;
    const ta = $("#note-in");
    ta.value = (ta.value ? ta.value.replace(/\s+$/, "") + "\n\n" : "") + fillTpl(t.t);
    ta.dispatchEvent(new Event("input", { bubbles: true }));
    ta.focus();
    toast("Template “" + t.n + "” ditambahkan");
  });
})();
let noteT = 0;
$("#note-in").addEventListener("input", (e) => {
  clearTimeout(noteT);
  const v = e.target.value;
  noteT = setTimeout(() => setData({ note: v }), 600);
});
const toLocalInput = (ms) => {
  if (!ms) return "";
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}T${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
};
const fromLocalInput = (v) => (v ? new Date(v).getTime() || 0 : 0);
async function editTodo(id) {
  const d = data();
  const t = d.todos.find((x) => x.id === id);
  if (!t) return;
  const r = await ask("Ubah to-do", [{ name: "text", label: "To-do", value: t.text, required: true, max: 300 }, { name: "at", label: "Ingatkan (opsional)", type: "datetime-local", value: toLocalInput(t.remindAt), hint: "Kosongkan bila tidak perlu pengingat" }], "Simpan", "Hapus");
  if (!r) return;
  if (r === "__extra") return deleteTodo(id);
  const at = fromLocalInput(r.at);
  Object.assign(t, { text: r.text, updatedAt: Date.now() });
  if (at) Object.assign(t, { remindAt: at, reminded: false });
  else delete t.remindAt;
  setData({ todos: d.todos });
  renderAll();
  scheduleReminders();
}
$("#todo-remind").addEventListener("click", async () => {
  const r = await ask("To-do dengan pengingat", [{ name: "text", label: "To-do", value: $("#todo-in").value.trim(), required: true, max: 300 }, { name: "at", label: "Ingatkan", type: "datetime-local", value: toLocalInput(Date.now() + 3600e3) }], "Tambah");
  if (!r || r === "__extra") return;
  const d = data();
  const now = Date.now();
  const at = fromLocalInput(r.at);
  d.todos.push({ id: uid(), text: r.text, done: false, doneAt: 0, createdAt: now, updatedAt: now, ...(at ? { remindAt: at } : {}) });
  setData({ todos: d.todos });
  $("#todo-in").value = "";
  renderAll();
  if (at && !L.get("remind", false)) {
    L.set("remind", true);
    toast("Pengingat dinyalakan");
  }
  scheduleReminders();
});
async function editSnippet(id) {
  const d = data();
  const sn = id ? d.snippets.find((x) => x.id === id) : null;
  const r = await ask(sn ? "Ubah snippet" : "Snippet baru", [{ name: "text", label: "Teks", type: "textarea", value: sn ? sn.text : "", required: true, placeholder: "mis. alamat kantor, nomor rekening proyek, salam pembuka…" }], "Simpan", sn ? "Hapus" : null);
  if (!r) return;
  const now = Date.now();
  if (r === "__extra") Object.assign(sn, { deleted: true, text: "", updatedAt: now });
  else if (sn) Object.assign(sn, { text: r.text, updatedAt: now });
  else d.snippets.unshift({ id: uid(), text: r.text, updatedAt: now });
  setData({ snippets: d.snippets });
  renderAll();
}
$("#snip-add").addEventListener("click", () => editSnippet(null));
$("#notes-q").addEventListener("input", () => renderNotes());

function renderNotes() {
  renderStatus();
  const q = ($("#notes-q").value || "").trim().toLowerCase();
  const all = liveTodos().filter((t) => !q || t.text.toLowerCase().includes(q));
  const open = all.filter((t) => !t.done);
  const done = all.filter((t) => t.done).slice(-10).reverse();
  const g = $("#todo-groups");
  const row = (t) => {
    const r = todoRow(t, t.remindAt ? "🔔 " + new Date(t.remindAt).toLocaleString(LOC, { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }) : "");
    r.append(mk("button", { class: "del", "aria-label": "Hapus " + t.text, onclick: (e) => (e.preventDefault(), deleteTodo(t.id)) }, svg('<path d="M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14"/>')));
    return r;
  };
  g.replaceChildren(
    mk("h2", { class: "gh" }, "Belum selesai"),
    mk("div", { class: "card list" }, open.length ? open.map(row) : mk("p", { class: "empty" }, "Semua beres.")),
    ...(done.length ? [mk("h2", { class: "gh" }, "Selesai"), mk("div", { class: "card list" }, done.map(row))] : [])
  );
  const ta = $("#note-in");
  if (document.activeElement !== ta) ta.value = data().note || "";
  const nu = units().note;
  $("#note-meta").textContent = nu && nu.at > 1 ? "Terakhir diubah " + ago(nu.at) : "";
  const sn = data().snippets.filter((s) => s && !s.deleted && (s.text || s.title) && (!q || (s.text || "").toLowerCase().includes(q)));
  $("#snips").replaceChildren(
    ...(sn.length
      ? sn.map((s) =>
          mk(
            "div",
            { class: "trow" },
            mk("span", { class: "tx", onclick: () => editSnippet(s.id) }, mk("b", {}, s.title || (s.text || "").split("\n")[0].slice(0, 60)), mk("small", {}, (s.text || "").slice(0, 120))),
            mk("button", { class: "pill ghost", onclick: () => copyText(s.text || "") }, "Salin")
          )
        )
      : [mk("p", { class: "empty" }, "Belum ada snippet. Sematkan teks dari riwayat clipboard di PC.")])
  );
}
async function copyText(t) {
  try {
    await navigator.clipboard.writeText(t);
    toast("Disalin");
  } catch (_) {
    toast("Tidak bisa menyalin");
  }
}

/* ---------------- Lembar isian (pengganti prompt) ---------------- */
function ask(title, fields, okText, extra, note) {
  return new Promise((done) => {
    const bg = $("#sheet");
    $("#sheet-t").textContent = title;
    $("#sheet-ok").textContent = okText || "Simpan";
    const box = $("#sheet-fields");
    box.replaceChildren(
      ...fields.map((f) => {
        let inp;
        if (f.type === "textarea") {
          inp = mk("textarea", { name: f.name, placeholder: f.placeholder || "", maxlength: f.max || 4000, required: f.required || false, rows: 5 });
          inp.value = f.value || "";
        } else inp = mk("input", { name: f.name, value: f.value || "", placeholder: f.placeholder || "", type: f.type || "text", maxlength: f.max || 120, required: f.required || false, autocomplete: "off" });
        return mk("label", {}, f.label, inp, f.hint ? mk("small", {}, f.hint) : null);
      })
    );
    if (note) box.append(mk("p", { class: "muted small", style: "overflow-wrap:anywhere;white-space:pre-wrap;max-height:40vh;overflow:auto", "data-raw": "" }, LANG === "en" ? note.replace(/^Hanya ke: /, "Only to: ") : note));
    const row = $("#sheet-form .row2");
    row.querySelectorAll(".extra").forEach((x) => x.remove());
    if (extra) row.insertBefore(mk("button", { type: "button", class: "pill extra " + (/^(Hapus|Buang)/.test(extra) ? "red" : "ghost"), onclick: () => close("__extra") }, extra), $("#sheet-ok"));
    bg.classList.remove("hidden");
    setTimeout(() => {
      const first = box.querySelector("input");
      if (first) first.focus();
    }, 50);
    const close = (val) => {
      bg.classList.add("hidden");
      $("#sheet-form").onsubmit = null;
      $("#sheet-ok").onclick = null;
      $("#sheet-no").onclick = null;
      done(val);
    };
    $("#sheet-no").onclick = () => close(null);
    bg.onclick = (e) => e.target === bg && close(null);
    const submit = (e) => {
      if (e) e.preventDefault();
      const out = {};
      for (const i of box.querySelectorAll("input, textarea")) out[i.name] = i.type === "textarea" || i.tagName === "TEXTAREA" ? i.value.replace(/\s+$/, "") : i.value.trim();
      const miss = [...box.querySelectorAll("input[required], textarea[required]")].find((i) => !i.value.trim());
      if (miss) return void (miss.focus(), toast("Isi " + (miss.closest("label").firstChild.textContent || "kolom ini").toLowerCase() + " dulu"));
      close(out);
    };
    // tombol memanggil langsung (di sebagian WebView klik tombol tidak memicu submit)
    $("#sheet-form").onsubmit = submit;
    $("#sheet-ok").onclick = submit;
  });
}

/* Folder TeCloud baru dari HP (masuk ke PC lewat indeks TeCloud) */
async function newFolder(parent) {
  const r = await ask("Folder TeCloud baru", [{ name: "name", label: "Nama folder", value: parent ? parent + "/" : "", placeholder: "mis. Ruko Sukun/Struktur", required: true, hint: "Pakai / untuk subfolder. Folder langsung muncul di TeCloud PC." }], "Buat folder");
  if (!r || !r.name) return null;
  try {
    const res = await invoke("lite_folder_add", { name: r.name });
    folders = res.folders || folders.concat(res.name);
    L.set("folders", folders);
    toast("Folder “" + res.name + "” dibuat");
    return res.name;
  } catch (e) {
    toast(errText(e));
    return null;
  }
}

/* Proyek Catatan Lapangan baru dari HP */
async function newProject() {
  if (!pair.paired) return void toast("Sambungkan ke PC dulu");
  const today = new Date().toISOString().slice(0, 10);
  const r = await ask(
    "Proyek baru",
    [
      { name: "name", label: "Nama proyek", placeholder: "mis. Ruko Sukun 2 Lantai", required: true, max: 100 },
      { name: "loc", label: "Lokasi", placeholder: "mis. Jl. Sukun Raya 12, Malang", max: 160 },
      { name: "mulai", label: "Tanggal mulai", type: "date", value: today },
    ],
    "Buat proyek"
  );
  if (!r || !r.name) return null;
  const name = r.name.replace(/[#%]/g, "").trim();
  if (!name) return null;
  try {
    const folder = (await invoke("lite_folder_add", { name })).name;
    const now = Date.now();
    const list = projects();
    const p = { id: uid(), name, loc: r.loc || "", tag: "#" + folder.replace(/\s+/g, "_"), folder, mulai: r.mulai || today, seen: [] };
    const next = list.concat(p);
    const unit = { at: now, h: SyncLogic.hash(next), v: next };
    await invoke("lite_push", { units: { "ext:catatan-lapangan#projects": unit } });
    L.set("units", { ...units(), "ext:catatan-lapangan#projects": unit });
    if (!folders.includes(folder)) (folders = folders.concat(folder)), L.set("folders", folders);
    toast("Proyek “" + name + "” dibuat — muncul di Catatan Lapangan PC");
    renderAll();
    return p;
  } catch (e) {
    toast(errText(e));
    return null;
  }
}

/* ---------------- Kirim ---------------- */
let sendMode = "cloud";
let picked = []; // {file, url}
function setSendMode(m) {
  sendMode = m;
  $$("#send-seg button").forEach((b) => b.classList.toggle("on", b.dataset.v === m));
  $("#cloud-form").classList.toggle("hidden", m !== "cloud");
  $("#pc-form").classList.toggle("hidden", m !== "pc");
  renderSend();
}
$$("#send-seg button").forEach((b) => b.addEventListener("click", () => setSendMode(b.dataset.v)));
function addFiles(list) {
  for (const f of list) {
    if (picked.length >= 60) return void toast("Maksimal 60 berkas sekali kirim");
    if (f.size > 48 * 1024 * 1024) {
      toast(`“${f.name}” terlalu besar (maks. 48 MB)`);
      continue;
    }
    picked.push({ file: f, url: f.type.startsWith("image/") ? URL.createObjectURL(f) : "" });
  }
  renderSend();
}
for (const id of ["#pick-photos", "#pick-files", "#pick-cam"]) $(id).addEventListener("change", (e) => (addFiles([...e.target.files]), (e.target.value = "")));
function projFolder(p) {
  if (!p) return "";
  return String(p.folder || (p.tag || "").replace(/^#/, "").replace(/_/g, " ") || p.name).trim();
}
let projChosen = null;
function pickProject(id) {
  projChosen = id;
  $("#f-proj").value = id;
  fillFolders();
}
function fillProjects() {
  const sel = $("#f-proj");
  const cur = sel.value;
  const ps = projects();
  sel.replaceChildren(mk("option", { value: "" }, "Tanpa proyek"), ...ps.map((p) => mk("option", { value: p.id }, p.name)));
  for (const f of folders.filter((f) => !f.includes("/") && !/%$/.test(f) && !ps.some((p) => projFolder(p) === f))) sel.append(mk("option", { value: "f:" + f }, "Folder: " + f));
  sel.append(mk("option", { value: "__newp" }, "+ Proyek baru…"), mk("option", { value: "__newf" }, "+ Folder baru…"));
  // pilihan pengguna dipertahankan; selain itu proyek pertama
  const want = projChosen !== null ? projChosen : ps.length ? ps[0].id : "";
  sel.value = [...sel.options].some((o) => o.value === want) ? want : ps.length ? ps[0].id : "";
  fillFolders();
}
function baseFolder() {
  const v = $("#f-proj").value;
  if (!v) return "";
  if (v.startsWith("f:")) return v.slice(2);
  return projFolder(projects().find((p) => p.id === v));
}
function fillFolders() {
  const base = baseFolder();
  const sel = $("#f-folder");
  const cur = sel.value;
  sel.disabled = !base;
  if (!base) return void sel.replaceChildren(mk("option", { value: "" }, "—"));
  const subs = folders.filter((f) => f.startsWith(base + "/") && !/(^|\/)\d+([.,]\d+)?%$/.test(f));
  sel.replaceChildren(mk("option", { value: base }, base), ...subs.map((f) => mk("option", { value: f }, f.slice(base.length + 1))), mk("option", { value: "__new" }, "+ Subfolder baru…"));
  sel.value = [...sel.options].some((o) => o.value === cur) ? cur : base;
}
$("#f-proj").addEventListener("change", async (e) => {
  const v = e.target.value;
  if (v === "__newp" || v === "__newf") {
    e.target.value = projChosen || "";
    if (v === "__newp") {
      const p = await newProject();
      if (p) projChosen = p.id;
    } else {
      const f = await newFolder("");
      if (f) projChosen = "f:" + f.split("/")[0];
    }
    fillProjects();
    return;
  }
  projChosen = v;
  fillFolders();
});
$("#f-folder").addEventListener("change", async (e) => {
  if (e.target.value !== "__new") return;
  const base = baseFolder();
  e.target.value = base;
  const f = await newFolder(base);
  fillFolders();
  if (f) e.target.value = f;
});
$("#f-pc").addEventListener("input", (e) => ($("#f-pcv").textContent = +e.target.value < 0 ? "—" : e.target.value + "%"));
function caption() {
  if (sendMode === "pc") return "#Dari_HP";
  const folder = $("#f-folder").value || baseFolder();
  const pc = +$("#f-pc").value;
  const parts = [];
  if (folder) parts.push("#" + folder.split("/").map((s) => s.trim().replace(/\s+/g, "_")).join("/"));
  const cap = $("#f-cap").value.trim().replace(/#/g, "");
  if (cap) parts.push(cap);
  if (pc >= 0) parts.push(pc + "%");
  return parts.join(" ");
}
function renderSend() {
  const tiles = $("#tiles");
  tiles.replaceChildren(
    ...picked.map((p, i) =>
      mk(
        "div",
        { class: "tile", style: p.url ? `background-image:url("${p.url}")` : "" },
        p.url ? null : svg('<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/>'),
        p.url ? null : mk("span", { class: "nm" }, p.file.name),
        mk("button", { class: "x", "aria-label": "Buang " + p.file.name, onclick: () => (p.url && URL.revokeObjectURL(p.url), picked.splice(i, 1), renderSend()) }, "×")
      )
    ),
    mk("button", { class: "tile addb", "aria-label": "Tambah dari galeri", onclick: () => $(sendMode === "pc" ? "#pick-files" : "#pick-photos").click() }, svg('<path d="M12 5v14M5 12h14"/>')),
    mk("button", { class: "tile addb", "aria-label": "Ambil foto dari kamera", onclick: () => $("#pick-cam").click() }, svg('<path d="M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z"/><circle cx="12" cy="13" r="4"/>'))
  );
  $("#send-count").textContent = picked.length ? picked.length + " dipilih" : "";
  const btn = $("#send-btn");
  btn.disabled = !picked.length || !pair.paired || sending;
  btn.textContent = !pair.paired ? "Sambungkan ke PC dulu (Scan QR)" : sending ? "Mengirim…" : !picked.length ? "Pilih foto atau berkas dulu" : sendMode === "pc" ? `Kirim ${picked.length} berkas ke PC` : `Kirim ${picked.length} foto ke TeCloud`;
  if (sendMode === "cloud") fillProjects();
}
const readB64 = (file) =>
  new Promise((ok, no) => {
    const r = new FileReader();
    r.onload = () => ok(String(r.result));
    r.onerror = () => no(new Error("Berkas tidak bisa dibaca"));
    r.readAsDataURL(file);
  });
let sending = false;

/* ---------- Antrean kiriman (IndexedDB) — tahan sinyal hilang & aplikasi ditutup ---------- */
const Q = (() => {
  let dbp = null;
  const db = () =>
    (dbp ||= new Promise((ok, no) => {
      const r = indexedDB.open("slidebar-lite", 1);
      r.onupgradeneeded = () => r.result.createObjectStore("q", { keyPath: "id" });
      r.onsuccess = () => ok(r.result);
      r.onerror = () => no(r.error);
    }));
  const tx = async (mode, fn) => {
    const d = await db();
    return new Promise((ok, no) => {
      const t = d.transaction("q", mode);
      const st = t.objectStore("q");
      const res = fn(st);
      t.oncomplete = () => ok(res && "result" in res ? res.result : undefined);
      t.onerror = () => no(t.error);
    });
  };
  return {
    add: (job) => tx("readwrite", (st) => st.put(job)),
    del: (id) => tx("readwrite", (st) => st.delete(id)),
    all: async () => ((await tx("readonly", (st) => st.getAll())) || []).sort((a, b) => a.at - b.at),
  };
})();
let queueInfo = { n: 0, files: 0, err: "" };
async function refreshQueue() {
  try {
    const jobs = await Q.all();
    queueInfo = { n: jobs.length, files: jobs.reduce((t, j) => t + j.files.length, 0), err: (jobs.find((j) => j.err) || {}).err || "" };
  } catch (_) {
    queueInfo = { n: 0, files: 0, err: "" };
  }
  const box = $("#queue-box");
  const ban = $("#queue-banner");
  const has = queueInfo.n > 0;
  box.classList.toggle("hidden", !has);
  ban.classList.toggle("hidden", !has);
  if (has) {
    const t = `${queueInfo.files} berkas menunggu dikirim` + (queueInfo.err ? " · " + queueInfo.err : "");
    box.replaceChildren(mk("span", {}, t), mk("button", { class: "pill", onclick: () => flushQueue(true) }, flushing ? "Mengirim…" : "Kirim sekarang"));
    ban.replaceChildren(mk("span", {}, t), mk("span", {}, "›"));
  }
  const sq = $("#set-queue");
  if (sq) sq.textContent = has ? `${queueInfo.files} berkas menunggu` : "Kosong";
}
let flushing = false;
async function flushQueue(manual) {
  if (flushing || !pair.paired) return;
  flushing = true;
  let sent = 0;
  try {
    for (const job of await Q.all()) {
      try {
        const r = await invoke("lite_send", { files: job.files, caption: job.caption, asFile: job.asFile });
        const pend = L.get("pending", []);
        for (const m of r.msgs || []) pend.push({ msg: m, at: Date.now() });
        L.set("pending", pend.slice(-300));
        await Q.del(job.id);
        sent += job.files.length;
        await refreshQueue();
      } catch (e) {
        const m = String(e);
        job.err = m.startsWith("OFFLINE") ? "menunggu sinyal" : errText(e);
        job.tries = (job.tries || 0) + 1;
        await Q.add(job);
        if (manual) toast(m.startsWith("OFFLINE") ? "Belum ada sinyal — dicoba lagi otomatis" : errText(e));
        break; // urutan dijaga: berikutnya menunggu yang ini
      }
    }
  } finally {
    flushing = false;
    await refreshQueue();
    if (sent) toast(`${sent} berkas terkirim ke TeCloud`);
  }
}

/* ---------- Cap foto & ukuran ---------- */
const SIZE = { asli: 4096, sedang: 2048, hemat: 1280 };
const QUAL = { asli: 0.92, sedang: 0.85, hemat: 0.75 };
let gps = null;
function getGps() {
  return new Promise((ok) => {
    if (!navigator.geolocation) return ok(null);
    navigator.geolocation.getCurrentPosition(
      (p) => ok((gps = { lat: p.coords.latitude, lng: p.coords.longitude, acc: Math.round(p.coords.accuracy || 0), at: Date.now() })),
      () => ok(gps && Date.now() - gps.at < 10 * 60e3 ? gps : null),
      { enableHighAccuracy: true, timeout: 9000, maximumAge: 60e3 }
    );
  });
}
function loadImg(file) {
  return new Promise((ok, no) => {
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => ok({ img, url });
    img.onerror = () => (URL.revokeObjectURL(url), no(new Error("gambar tidak terbaca")));
    img.src = url;
  });
}
const pad2 = (n) => String(n).padStart(2, "0");
function stampLines(when, place, where) {
  const d = new Date(when);
  const bulan = ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des"][d.getMonth()];
  const tz = -d.getTimezoneOffset() / 60;
  const zone = tz === 7 ? "WIB" : tz === 8 ? "WITA" : tz === 9 ? "WIT" : "UTC" + (tz >= 0 ? "+" : "") + tz;
  const lines = [];
  const co = (L.get("company", "") || "").trim();
  if (co) lines.push(co);
  if (place) lines.push(place);
  lines.push(`${pad2(d.getDate())} ${bulan} ${d.getFullYear()} · ${pad2(d.getHours())}.${pad2(d.getMinutes())} ${zone}`);
  if (where) lines.push(`${where.lat.toFixed(6)}, ${where.lng.toFixed(6)}${where.acc ? " (±" + where.acc + " m)" : ""}`);
  return lines;
}
/** Satu berkas → {name, data(base64)} siap kirim; foto diperkecil / diberi cap bila diminta. */
async function prepare(file, opt) {
  const isImg = /^image\/(jpeg|png|webp|heic|heif)/.test(file.type) || /\.(jpe?g|png|webp)$/i.test(file.name);
  if (!isImg || (opt.size === "asli" && !opt.stamp)) return { name: file.name || `FILE_${Date.now()}`, data: await readB64(file) };
  const { img, url } = await loadImg(file);
  try {
    const max = SIZE[opt.size] || 4096;
    const s = Math.min(1, max / Math.max(img.naturalWidth, img.naturalHeight));
    const w = Math.round(img.naturalWidth * s), h = Math.round(img.naturalHeight * s);
    const c = document.createElement("canvas");
    c.width = w;
    c.height = h;
    const g = c.getContext("2d");
    g.drawImage(img, 0, 0, w, h);
    if (opt.stamp) {
      const lines = stampLines(file.lastModified || Date.now(), opt.place, opt.gps);
      const fs = Math.max(14, Math.round(Math.min(w, h) * 0.032));
      const lh = Math.round(fs * 1.35);
      const padv = Math.round(fs * 0.7);
      const boxH = lines.length * lh + padv * 2;
      g.fillStyle = "rgba(0,0,0,0.55)";
      g.fillRect(0, h - boxH, w, boxH);
      g.fillStyle = "#ffffff";
      g.textBaseline = "top";
      lines.forEach((t, i) => {
        g.font = `${i === 0 ? "700" : "500"} ${fs}px Roboto, Arial, sans-serif`;
        let txt = t;
        while (g.measureText(txt).width > w - padv * 2 && txt.length > 4) txt = txt.slice(0, -2);
        if (txt !== t) txt = txt.slice(0, -1) + "…";
        g.fillText(txt, padv, h - boxH + padv + i * lh);
      });
    }
    const data = c.toDataURL("image/jpeg", QUAL[opt.size] || 0.85);
    const base = (file.name || "IMG_" + Date.now()).replace(/\.[^.]+$/, "");
    return { name: base + ".jpg", data };
  } finally {
    URL.revokeObjectURL(url);
  }
}

$("#send-btn").addEventListener("click", async () => {
  if (sending || !picked.length) return;
  sending = true;
  renderSend();
  const prog = $("#send-prog");
  prog.classList.remove("hidden");
  const cap = caption();
  const toPc = sendMode === "pc";
  const opt = {
    size: toPc ? "asli" : $("#f-size").value,
    stamp: !toPc && $("#f-stamp").checked,
    place: toPc ? "" : [projects().find((p) => p.id === $("#f-proj").value)?.name || baseFolder(), $("#f-folder").value && $("#f-folder").value !== baseFolder() ? $("#f-folder").value.split("/").pop() : ""].filter(Boolean).join(" · "),
    gps: null,
  };
  const asFile = toPc || $("#f-orig").checked;
  L.set("sendPrefs", { size: $("#f-size").value, stamp: $("#f-stamp").checked, orig: $("#f-orig").checked });
  try {
    if (opt.stamp) {
      $("#send-btn").textContent = "Mengambil lokasi GPS…";
      opt.gps = await getGps();
      if (!opt.gps) toast("Lokasi tidak didapat — cap tanpa koordinat");
    }
    let done = 0;
    for (let i = 0; i < picked.length; i += 10) {
      const chunk = picked.slice(i, i + 10);
      const files = [];
      for (const p of chunk) {
        files.push(await prepare(p.file, opt));
        done++;
        prog.firstElementChild.style.width = Math.round((done / picked.length) * 100) + "%";
        $("#send-btn").textContent = `Menyiapkan ${done}/${picked.length}…`;
      }
      // foto biasa > 10 MB tidak diterima Telegram → kirim sebagai berkas
      const big = files.some((f) => f.data.length * 0.75 > 9.5 * 1024 * 1024);
      await Q.add({ id: uid(), at: Date.now() + i, caption: cap, asFile: asFile || big, files });
    }
    picked.forEach((p) => p.url && URL.revokeObjectURL(p.url));
    picked = [];
    $("#f-cap").value = "";
    await refreshQueue();
    toast(navigator.onLine === false ? "Tersimpan di antrean — terkirim otomatis saat ada sinyal" : "Mengirim…");
    flushQueue(false);
  } catch (e) {
    toast("Gagal menyiapkan foto: " + errText(e));
  } finally {
    sending = false;
    setTimeout(() => prog.classList.add("hidden"), 600);
    prog.firstElementChild.style.width = "0";
    renderSend();
  }
});

/* ---------------- Scan ---------------- */
let scanMode = "qr";
function setScanMode(m) {
  scanMode = m;
  $$("#scan-seg button").forEach((b) => b.classList.toggle("on", b.dataset.v === m));
  $$("#p-scan .sub").forEach((s) => s.classList.toggle("on", s.id === "s-" + m));
  $("#scan-title").textContent = m === "qr" ? "Scan QR" : "Scan dokumen";
}
$$("#scan-seg button").forEach((b) => b.addEventListener("click", () => setScanMode(b.dataset.v)));
async function pairWith(text) {
  try {
    const r = await invoke("lite_pair", { text: String(text || "").trim() });
    pair = { paired: true, ...r };
    L.set("shadow", {}); // sinkron pertama: data PC didahulukan
    toast("Tersambung ke grup " + r.title);
    L.set("onboarded", true);
    $("#onb").classList.add("hidden");
    flushQueue(false);
    go("home");
    sync(false);
  } catch (e) {
    toast(errText(e));
  }
}
/* Scan QR di dalam aplikasi (kamera browser + jsQR) — tidak membuka aplikasi lain */
let qrStream = null;
let qrTimer = 0;
function stopQr() {
  clearInterval(qrTimer);
  if (qrStream) qrStream.getTracks().forEach((t) => t.stop());
  qrStream = null;
  $(".frame").classList.remove("live");
  $("#qr-scan").textContent = "Buka kamera";
}
function readQr(img, w, h) {
  const c = document.createElement("canvas");
  const s = Math.min(1, 900 / Math.max(w, h));
  c.width = Math.round(w * s);
  c.height = Math.round(h * s);
  const g = c.getContext("2d", { willReadFrequently: true });
  g.drawImage(img, 0, 0, c.width, c.height);
  const d = g.getImageData(0, 0, c.width, c.height);
  const r = jsQR(d.data, c.width, c.height, { inversionAttempts: "attemptBoth" });
  return r && r.data ? r.data : null;
}
$("#qr-scan").addEventListener("click", async () => {
  if (qrStream) return stopQr();
  if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) return void toast("Kamera tidak tersedia — pakai “Foto QR-nya saja”");
  try {
    qrStream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: { ideal: "environment" }, width: { ideal: 1280 } }, audio: false });
  } catch (e) {
    qrStream = null;
    return void toast("Kamera ditolak — izinkan kamera di Setelan HP › Aplikasi › DeckCraft Lite, atau pakai “Foto QR-nya saja”");
  }
  const v = $("#qr-video");
  v.srcObject = qrStream;
  await v.play().catch(() => {});
  $(".frame").classList.add("live");
  $("#qr-scan").textContent = "Tutup kamera";
  qrTimer = setInterval(async () => {
    if (!v.videoWidth) return;
    const text = readQr(v, v.videoWidth, v.videoHeight);
    if (text && text.startsWith("slidebar://")) {
      stopQr();
      if (navigator.vibrate) navigator.vibrate(60);
      await pairWith(text);
    }
  }, 250);
});
$("#qr-photo").addEventListener("click", () => $("#qr-file").click());
$("#qr-file").addEventListener("change", (e) => {
  const f = e.target.files[0];
  e.target.value = "";
  if (!f) return;
  const url = URL.createObjectURL(f);
  const img = new Image();
  img.onload = async () => {
    const text = readQr(img, img.naturalWidth, img.naturalHeight);
    URL.revokeObjectURL(url);
    if (text) await pairWith(text);
    else toast("QR tidak terbaca — foto lebih dekat & tegak lurus ke layar");
  };
  img.src = url;
});
$("#qr-paste").addEventListener("click", () => pairWith($("#qr-text").value));

let pages = [];
async function addPages(files) {
  for (const f of files) {
    if (!f.type.startsWith("image/")) continue;
    try {
      pages.push(await shrinkJpeg(f, 2000, 0.85));
    } catch (_) {
      toast("Foto tidak bisa dibaca");
    }
  }
  renderPages();
}
function shrinkJpeg(file, max, q) {
  return new Promise((ok, no) => {
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => {
      const s = Math.min(1, max / Math.max(img.naturalWidth, img.naturalHeight));
      const c = document.createElement("canvas");
      c.width = Math.round(img.naturalWidth * s);
      c.height = Math.round(img.naturalHeight * s);
      const g = c.getContext("2d");
      g.fillStyle = "#fff";
      g.fillRect(0, 0, c.width, c.height);
      g.drawImage(img, 0, 0, c.width, c.height);
      URL.revokeObjectURL(url);
      ok(c.toDataURL("image/jpeg", q));
    };
    img.onerror = () => (URL.revokeObjectURL(url), no(new Error("gambar rusak")));
    img.src = url;
  });
}
function renderPages() {
  $("#pages").replaceChildren(
    ...(pages.length
      ? pages.map((src, i) => mk("div", { class: "pg", style: `background-image:url("${src}")` }, mk("b", {}, "Hal. " + (i + 1)), mk("button", { class: "x", "aria-label": "Buang halaman " + (i + 1), onclick: () => (pages.splice(i, 1), renderPages()) }, "×")))
      : [mk("p", { class: "hint", style: "grid-column:1/-1;align-self:center" }, "Belum ada halaman.")])
  );
  $("#page-pdf").disabled = !pages.length || !pair.paired;
  $("#page-pdf").textContent = pages.length ? `Buat PDF (${pages.length})` : "Buat PDF";
}
$("#page-cam").addEventListener("click", () => $("#pick-page").click());
$("#page-g").addEventListener("click", () => $("#pick-page-g").click());
$("#pick-page").addEventListener("change", (e) => (addPages([...e.target.files]), (e.target.value = "")));
$("#pick-page-g").addEventListener("change", (e) => (addPages([...e.target.files]), (e.target.value = "")));
$("#page-pdf").addEventListener("click", async (e) => {
  const b = e.currentTarget;
  if (!pages.length) return;
  b.disabled = true;
  b.textContent = "Membuat PDF…";
  try {
    const d = new Date();
    const p = (n) => String(n).padStart(2, "0");
    const name = ($("#pdf-name").value.trim() || `Scan ${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}.${p(d.getMinutes())}`).replace(/[\\/:*?"<>|#]/g, "-");
    const r = await invoke("lite_scan_pdf", { pages, name, caption: "#Dari_HP " + name });
    if (r.msg) {
      const pend = L.get("pending", []);
      pend.push({ msg: r.msg, at: Date.now() });
      L.set("pending", pend.slice(-300));
    }
    toast(`PDF ${pages.length} halaman terkirim — ada di TeCloud PC, folder Dari HP`);
    pages = [];
    $("#pdf-name").value = "";
  } catch (err) {
    toast(errText(err));
  } finally {
    renderPages();
  }
});

/* ---------------- Alat & Shop ---------------- */
// katalog diterbitkan otomatis dari folder Shop/ (GitHub Actions) — sama dengan Shop di PC
const ALAT = DEMO ? "/katalog/" : "https://raw.githubusercontent.com/123syaifudin/slide-bar/HEAD/katalog/";
const CATALOG = ALAT + "katalog.json";
/** Alat PC yang punya padanan bawaan di HP. */
const HP_TWIN = {
  tecloud: { page: "gallery", label: "Buka Galeri", note: "Di HP dipakai lewat Galeri TeCloud & Kirim." },
  "catatan-lapangan": { page: "tools", label: "Lihat proyek", note: "Di HP dipakai lewat Laporan kunjungan & kirim foto progres." },
};
const PERM_TXT = { aset: "mengunduh aset ke laptop", translate: "menerjemahkan lewat internet", telegram: "membuka TeCloud", lapangan: "data Catatan Lapangan" };

function cleanSvg(src) {
  const ok = new Set(["path", "circle", "rect", "ellipse", "line", "polyline", "polygon", "g"]);
  const attrs = new Set(["d", "cx", "cy", "r", "rx", "ry", "x", "y", "x1", "y1", "x2", "y2", "width", "height", "points", "stroke-width", "transform", "opacity"]);
  const out = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  out.setAttribute("viewBox", "0 0 24 24");
  out.setAttribute("class", "i");
  out.setAttribute("aria-hidden", "true");
  try {
    const doc = new DOMParser().parseFromString(`<svg xmlns="http://www.w3.org/2000/svg">${String(src || "").slice(0, 8000)}</svg>`, "image/svg+xml");
    const copy = (from, to) => {
      for (const c of from.children) {
        if (!ok.has(c.tagName)) continue;
        const n = document.createElementNS("http://www.w3.org/2000/svg", c.tagName);
        for (const at of c.attributes) if (attrs.has(at.name) && !/url|script/i.test(at.value)) n.setAttribute(at.name, at.value);
        copy(c, n);
        to.append(n);
      }
    };
    copy(doc.documentElement, out);
  } catch (_) {}
  return out;
}
const safeColor = (c, d) => (/^#[0-9a-f]{3,8}$/i.test(String(c || "")) ? c : d);
/** Ikon kotak membulat bergradasi, sama seperti di bar PC. */
/* Ikon dari folder Icon/ di GitHub (PNG tanpa latar). Diunduh sekali, disimpan di HP. */
const IconStore = (() => {
  const KEY = "sb_icons_v2";
  const BASE = () => localStorage.getItem("sb_icon_base") || "https://raw.githubusercontent.com/123syaifudin/slide-bar/main/Icon/";
  let c = {};
  try { c = JSON.parse(localStorage.getItem(KEY) || "{}") || {}; } catch (_) {}
  const pend = new Set();
  let saveT = 0;
  const save = () => { clearTimeout(saveT); saveT = setTimeout(() => { try { localStorage.setItem(KEY, JSON.stringify(c)); } catch (_) { c = {}; } }, 600); };
  const idOf = (id) => String(id || "").replace(/^x-/, "").replace(/^_/, "");
  const get = (id) => { const e = c[idOf(id)]; return e && e.u && Date.now() - e.t < 6 * 3600e3 ? e.u : e && e.u ? e.u : null; };
  const shrink = (url) => new Promise((res) => {
    const im = new Image();
    im.onload = () => {
      try {
        const k = Math.min(1, 160 / Math.max(im.naturalWidth || 160, im.naturalHeight || 160));
        const cv = document.createElement("canvas");
        cv.width = Math.max(1, Math.round((im.naturalWidth || 160) * k));
        cv.height = Math.max(1, Math.round((im.naturalHeight || 160) * k));
        cv.getContext("2d").drawImage(im, 0, 0, cv.width, cv.height);
        res(cv.toDataURL("image/png"));
      } catch (_) { res(null); }
    };
    im.onerror = () => res(null);
    im.crossOrigin = "anonymous";
    im.src = url;
  });
  async function fetchOne(id) {
    const n = idOf(id);
    const e = c[n];
    if (e && Date.now() - e.t < (e.u ? 6 * 3600e3 : 2 * 3600e3)) return;
    if (pend.has(n) || !/^[a-z0-9_-]{1,60}$/i.test(n)) return;
    pend.add(n);
    let u = null;
    for (const ext of ["png", "svg"]) {
      try {
        const r = await fetch(BASE() + encodeURIComponent(n) + "." + ext, { cache: "no-cache" });
        if (!r.ok) continue;
        const b = await r.blob();
        const url = await new Promise((ok) => { const f = new FileReader(); f.onload = () => ok(f.result); f.onerror = () => ok(null); f.readAsDataURL(b); });
        u = ext === "png" ? (await shrink(url)) || url : url;
        if (u) break;
      } catch (_) {}
    }
    c[n] = { u, t: Date.now() };
    pend.delete(n);
    save();
    if (u) document.querySelectorAll('[data-ic="' + n + '"]').forEach((el) => paint(el, u));
  }
  function paint(el, u) {
    el.classList.add("png");
    el.replaceChildren(mk("img", { src: u, alt: "", draggable: "false" }));
  }
  const want = (id) => { if (typeof navigator !== "undefined" && navigator.onLine === false) return; fetchOne(id); };
  const clear = () => { c = {}; try { localStorage.removeItem(KEY); } catch (_) {} };
  return { get, want, clear, idOf, paint };
})();
function appIcon(t, size) {
  const g = Array.isArray(t.g) ? t.g : ["#8e8e93", "#48484a"];
  const box = mk("span", { class: "aicon", style: `--a:${safeColor(g[0], "#8e8e93")};--b:${safeColor(g[1], "#48484a")};--s:${size || 56}px` });
  const id = t.icon || t.id;
  if (id) {
    box.dataset.ic = IconStore.idOf(id);
    const u = IconStore.get(id);
    if (u) { IconStore.paint(box, u); IconStore.want(id); return box; }
    IconStore.want(id);
  }
  if (t.svg) box.append(cleanSvg(t.svg));
  else box.append(mk("b", {}, (t.name || "?").replace(/[^A-Za-z]/g, "").slice(0, 2) || "?"));
  return box;
}

async function loadCatalog(force) {
  const old = L.get("catalog", null);
  if (!force && old && Date.now() - old.at < 30 * 60e3) return old;
  try {
    const r = await fetch(CATALOG, { cache: "no-cache" });
    if (!r.ok) throw 0;
    const c = await r.json();
    const keep = ["id", "name", "short", "subtitle", "kategori", "desc", "version", "author", "g", "svg", "notes", "file", "sha256", "size", "perms", "platform", "shots", "net"];
    const tools = (c.tools || [])
      .filter((t) => /^[a-z0-9][a-z0-9-]{1,40}$/.test(String(t.id || "")) && !String(t.id).startsWith("dev-"))
      .map((t) => Object.fromEntries(keep.map((k) => [k, t[k] ?? null])));
    L.set("catalog", { at: Date.now(), tools });
    autoUpdate(tools);
  } catch (_) {}
  return L.get("catalog", null);
}
const catTools = () => (L.get("catalog", null) || {}).tools || [];
const installed = () => L.get("installed", {});
const isNewer = (a, b) => {
  const pa = String(a || "0").split(".").map(Number), pb = String(b || "0").split(".").map(Number);
  for (let i = 0; i < 3; i++) if ((pa[i] || 0) !== (pb[i] || 0)) return (pa[i] || 0) > (pb[i] || 0);
  return false;
};
/** Bisa dipakai di HP: dinyatakan di manifest (platform "hp"), atau alat lama tanpa izin khusus. */
const forHp = (t) => !!t && (Array.isArray(t.platform) ? t.platform.includes("hp") : !(t.perms || []).length);
const canRun = (t) => forHp(t) && t.file && t.sha256;

async function installTool(t, quiet) {
  await toolHtml(t); // unduh + cek sidik jari
  L.set("installed", { ...installed(), [t.id]: { version: t.version, at: Date.now() } });
  if (!quiet) toast(`${t.name} terpasang`);
  renderAll();
}
function removeTool(t) {
  const all = installed();
  delete all[t.id];
  L.set("installed", all);
  for (const k of Object.keys(localStorage)) if (k.startsWith(`lite:tool:${t.id}@`)) localStorage.removeItem(k);
  ToolDb.del(t.id);
  toast(`${t.name} dihapus dari HP · datanya tetap tersimpan`);
  renderAll();
}
/** Alat yang sudah dipasang diperbarui sendiri di latar belakang. */
async function autoUpdate(tools) {
  const inst = installed();
  for (const t of tools) {
    if (!inst[t.id] || !canRun(t) || !isNewer(t.version, inst[t.id].version)) continue;
    try {
      const first = inst[t.id].version === "0";
      await installTool(t, true);
      if (!first) toast(`${t.name} diperbarui ke ${t.version}`);
    } catch (_) {}
  }
}
// alat Hitung Material dulu tampil tanpa dipasang → anggap terpasang supaya tidak hilang
if (!L.get("installed", null)) L.set("installed", { "hitung-material": { version: "0", at: Date.now() } });

const BUILTIN = [
  { id: "_gallery", name: "Galeri TeCloud", g: ["#d38cff", "#8e3ab8"], svg: '<path d="M15 8h.01" /> <path d="M3 6a3 3 0 0 1 3 -3h12a3 3 0 0 1 3 3v12a3 3 0 0 1 -3 3h-12a3 3 0 0 1 -3 -3v-12" /> <path d="M3 16l5 -5c.928 -.893 2.072 -.893 3 0l5 5" /> <path d="M14 14l1 -1c.928 -.893 2.072 -.893 3 0l3 3" />', run: () => go("gallery") },
  { id: "_report", name: "Laporan", g: ["#64d2ff", "#0a6cff"], svg: '<path d="M14 3v4a1 1 0 0 0 1 1h4" /> <path d="M17 21h-10a2 2 0 0 1 -2 -2v-14a2 2 0 0 1 2 -2h7l5 5v11a2 2 0 0 1 -2 2" /> <path d="M9 17h6" /> <path d="M9 13h6" />', run: () => ($("#cl-box").scrollIntoView({ behavior: "smooth", block: "start" })) },
  { id: "_scan", name: "Scan PDF", g: ["#ffb340", "#f06a00"], svg: '<path d="M5 12h14" /> <path d="M3 7v-2a2 2 0 0 1 2 -2h2" /> <path d="M3 17v2a2 2 0 0 0 2 2h2" /> <path d="M17 3h2a2 2 0 0 1 2 2v2" /> <path d="M17 21h2a2 2 0 0 0 2 -2v-2" />', run: () => go("scan", "doc") },
  { id: "_dev", name: "Developer", g: ["#ff9f6b", "#ff375f"], svg: '<path d="M8 7a4 4 0 1 0 8 0a4 4 0 0 0 -8 0" /> <path d="M6 21v-2a4 4 0 0 1 4 -4h3.5" /> <path d="M20 21l2 -2l-2 -2" /> <path d="M17 17l-2 2l2 2" />', run: () => go("dev") },
];

let catLoaded = false;
function renderTools() {
  if (!catLoaded) {
    catLoaded = true;
    loadCatalog().then(() => (page === "tools" || page === "shop") && render(page));
  }
  const inst = installed();
  const mine = catTools().filter((t) => inst[t.id] && canRun(t));
  const grid = $("#app-grid");
  grid.replaceChildren(
    ...BUILTIN.map((t) => mk("button", { class: "apptile", onclick: t.run }, appIcon(t), mk("span", {}, t.name))),
    ...mine.map((t) => mk("button", { class: "apptile", onclick: () => openTool(t), oncontextmenu: (e) => (e.preventDefault(), openDetail(t.id)) }, appIcon(t), mk("span", {}, t.short || t.name))),
    mk("button", { class: "apptile add", onclick: () => go("shop"), "aria-label": "Tambah alat dari Shop" }, mk("span", { class: "aicon plus" }, "+"), mk("span", {}, "Tambah"))
  );
  const forPhone = catTools().filter((t) => canRun(t) && !inst[t.id]).length;
  $("#shop-sub").textContent = forPhone ? `${forPhone} alat siap dipasang di HP — gratis` : "Lihat semua alat DeckCraft — gratis, tanpa update aplikasi";

  const box = $("#cl-box");
  const ps = projects();
  box.replaceChildren(mk("div", { class: "card-h" }, mk("h2", {}, "Laporan kunjungan"), mk("button", { class: "link", onclick: newProject }, "+ Proyek baru")));
  if (!ps.length) box.append(mk("p", { class: "empty" }, "Belum ada proyek. Buat dari sini atau dari Catatan Lapangan di PC."));
  for (const p of ps) box.append(projCard(p, true));
}

/* ---- Shop ---- */
let shopCat = "Semua";
function toolState(t) {
  const inst = installed()[t.id];
  if (canRun(t)) {
    if (!inst) return { k: "get", label: "Pasang" };
    if (isNewer(t.version, inst.version)) return { k: "upd", label: "Perbarui" };
    return { k: "open", label: "Buka" };
  }
  if (HP_TWIN[t.id]) return { k: "twin", label: HP_TWIN[t.id].label };
  return { k: "pc", label: "Info" };
}
async function doAction(t, btn) {
  const st = toolState(t);
  if (st.k === "open") return openTool(t);
  if (st.k === "twin") return go(HP_TWIN[t.id].page);
  if (st.k === "pc") return toast("Alat ini butuh DeckCraft di laptop (Windows)");
  if (btn) (btn.disabled = true), (btn.textContent = "Memasang…");
  try {
    await installTool(t);
  } catch (e) {
    toast(errText(e));
    if (btn) (btn.disabled = false), (btn.textContent = st.label);
  }
}
const platBadge = (t) =>
  canRun(t) ? mk("span", { class: "plat hp" }, "HP & PC") : HP_TWIN[t.id] ? mk("span", { class: "plat twin" }, "Ada versi HP") : mk("span", { class: "plat pc" }, "Khusus PC");
function renderShop() {
  if (!catLoaded) {
    catLoaded = true;
    loadCatalog().then(() => page === "shop" && renderShop());
  }
  const all = catTools();
  const cats = ["Semua", "Untuk HP", ...[...new Set(all.map((t) => t.kategori).filter(Boolean))].sort()];
  if (!cats.includes(shopCat)) shopCat = "Semua";
  $("#shop-cats").replaceChildren(...cats.map((c) => mk("button", { class: c === shopCat ? "on" : "", onclick: () => ((shopCat = c), renderShop()) }, c)));
  const q = ($("#shop-q").value || "").trim().toLowerCase();
  const list = all
    .filter((t) => shopCat === "Semua" || (shopCat === "Untuk HP" ? canRun(t) || HP_TWIN[t.id] : t.kategori === shopCat))
    .filter((t) => !q || [t.name, t.subtitle, t.desc, t.kategori].join(" ").toLowerCase().includes(q))
    .sort((a, b) => (canRun(b) ? 2 : HP_TWIN[b.id] ? 1 : 0) - (canRun(a) ? 2 : HP_TWIN[a.id] ? 1 : 0) || a.name.localeCompare(b.name));
  const box = $("#shop-list");
  if (!all.length) {
    box.replaceChildren(mk("div", { class: "card empty" }, navigator.onLine === false ? "Tidak ada internet — Shop butuh koneksi untuk memuat daftar alat." : "Memuat Shop…"));
  } else if (!list.length) box.replaceChildren(mk("div", { class: "card empty" }, "Tidak ada alat yang cocok."));
  else
    box.replaceChildren(
      ...list.map((t) => {
        const st = toolState(t);
        const btn = mk("button", { class: "get " + st.k, onclick: (e) => (e.stopPropagation(), doAction(t, btn)) }, st.label);
        return mk(
          "div",
          { class: "sitem", role: "button", tabindex: "0", onclick: () => openDetail(t.id), onkeydown: (e) => e.key === "Enter" && openDetail(t.id) },
          appIcon(t, 60),
          mk("span", { class: "tx" }, mk("b", {}, t.name), mk("small", {}, t.subtitle || t.desc || ""), mk("span", { class: "foot" }, mk("span", { class: "meta" }, platBadge(t), t.kategori ? mk("span", { class: "kat" }, t.kategori) : null), btn))
        );
      })
    );
  const c = L.get("catalog", null);
  $("#shop-note").textContent = c ? `Diperbarui ${ago(c.at)} · alat baru muncul otomatis tanpa update aplikasi.` : "";
}
$("#shop-q").addEventListener("input", () => renderShop());

/* ---- Detail alat ---- */
let detailId = "";
const shotCache = {};
async function shotUrl(sh) {
  if (shotCache[sh.file]) return shotCache[sh.file];
  const r = await fetch(ALAT + sh.file, { cache: "force-cache" });
  if (!r.ok) throw 0;
  const blob = await r.blob();
  if (blob.size > 3e6 || !/^image\/(png|jpe?g|webp)$/.test(blob.type || "image/png")) throw 0;
  return (shotCache[sh.file] = URL.createObjectURL(blob));
}
function openDetail(id) {
  detailId = id;
  go("shopd");
}
function renderDetail() {
  const t = catTools().find((x) => x.id === detailId);
  const body = $("#sd-body");
  if (!t) return void body.replaceChildren(mk("p", { class: "empty" }, "Alat tidak ditemukan."));
  $("#sd-title").textContent = t.name;
  const st = toolState(t);
  const btn = mk("button", { class: "big grad", onclick: () => doAction(t, btn) }, st.k === "pc" ? "Khusus DeckCraft PC" : st.label);
  btn.disabled = st.k === "pc";
  const inst = installed()[t.id];
  const hero = mk("div", { class: "card sd-hero" }, appIcon(t, 84), mk("div", { class: "tx" }, mk("b", {}, t.name), mk("small", {}, t.subtitle || ""), mk("span", { class: "meta" }, platBadge(t), mk("span", { class: "kat" }, "v" + (t.version || "?") + (t.author ? " · " + t.author : "")))));
  const parts = [hero, btn];
  if (inst && canRun(t)) parts.push(mk("button", { class: "pill red", style: "align-self:center", onclick: () => (removeTool(t), go("shop")) }, "Hapus dari HP"));
  if (st.k === "twin") parts.push(mk("div", { class: "note-blue" }, HP_TWIN[t.id].note));
  if (st.k === "pc")
    parts.push(mk("div", { class: "note-blue" }, (t.perms || []).length ? `Butuh akses ${(t.perms || []).map((p) => PERM_TXT[p] || p).join(", ")} yang hanya ada di laptop. Pasang lewat Shop di DeckCraft PC.` : "Pembuatnya menandai alat ini untuk laptop saja. Pasang lewat Shop di DeckCraft PC."));
  const shots = Array.isArray(t.shots) ? t.shots.slice(0, 6) : [];
  if (shots.length) {
    const row = mk("div", { class: "shots" });
    for (const sh of shots) {
      const im = mk("img", { alt: "Tangkapan layar " + t.name, loading: "lazy" });
      shotUrl(sh).then((u) => (im.src = u)).catch(() => im.remove());
      row.append(im);
    }
    parts.push(row);
  }
  if (t.desc) parts.push(mk("div", { class: "card" }, mk("h2", {}, "Tentang"), mk("p", { class: "sd-p" }, t.desc)));
  if (t.notes) parts.push(mk("div", { class: "card" }, mk("h2", {}, "Yang baru di " + (t.version || "")), mk("p", { class: "sd-p" }, t.notes)));
  parts.push(mk("p", { class: "muted small", style: "text-align:center" }, "Data alat tersinkron otomatis antara HP & PC."));
  body.replaceChildren(...parts);
}

/* ---- Developer & donatur (sama dengan alat Developer di PC) ---- */
const DONASI = DEMO ? "/Donasi/donatur.json" : "https://raw.githubusercontent.com/123syaifudin/slide-bar/HEAD/Donasi/donatur.json";
let devBusy = false;
const rp = (n) => "Rp" + Math.round(Number(n) || 0).toLocaleString(LOC);
const okUrl = (u) => /^https:\/\/[^\s"<>\\]+$/.test(String(u || "")) ? String(u) : "";
async function loadDev(force) {
  const old = L.get("donatur", null);
  if (!force && old && Date.now() - old.at < 10 * 60e3) return;
  devBusy = true;
  page === "dev" && renderDev();
  try {
    const r = await fetch(DONASI, { cache: "no-cache" });
    if (!r.ok) throw 0;
    const d = await r.json();
    const p = d.profil || {};
    const str = (x, n) => String(x ?? "").replace(/\s+/g, " ").trim().slice(0, n);
    const row = (x) => ({ nama: str(x.nama, 40) || "Anonim", total: Math.max(0, Number(x.total) || 0), kali: Math.max(0, Number(x.kali) || 0), tanggal: str(x.tanggal || x.terakhir, 25) });
    L.set("donatur", {
      at: Date.now(),
      profil: { nama: str(p.nama, 40), peran: str(p.peran, 60), bio: str(p.bio, 400), github: str(p.github, 39).replace(/[^A-Za-z0-9-]/g, ""), donasi: okUrl(p.donasi), ajakan: str(p.ajakan, 200), tautan: (p.tautan || []).slice(0, 8).map((l) => ({ label: str(l.label, 30), url: okUrl(l.url) })).filter((l) => l.label && l.url) },
      top: (d.top || []).slice(0, 100).map(row),
      terbaru: (d.terbaru || []).slice(0, 10).map(row),
      total: Number((d.ringkas || {}).total) || 0,
      donatur: Number((d.ringkas || {}).donatur) || 0,
      diperbarui: str(d.diperbarui, 30),
    });
  } catch (_) {
    if (force) toast("Tidak bisa memuat — periksa internet");
  }
  devBusy = false;
  page === "dev" && renderDev();
}
let devAll = false;
function renderDev() {
  const d = L.get("donatur", null);
  if (!d && !devBusy) loadDev();
  else if (d && Date.now() - d.at > 10 * 60e3 && !devBusy) loadDev();
  const p = (d && d.profil) || { nama: "Misterx", peran: "Pengembang Slide Bar · XYZ Institut", bio: "Orang yang senang terus belajar dan berkembang.", github: "123syaifudin", tautan: [{ label: "GitHub", url: "https://github.com/123syaifudin" }] };
  const av = mk("div", { class: "dv-av" }, (p.nama || "M").slice(0, 1).toUpperCase());
  if (p.github) {
    const im = new Image();
    im.alt = "";
    im.onload = () => av.replaceChildren(im);
    im.src = `https://github.com/${encodeURIComponent(p.github)}.png?size=160`;
  }
  const parts = [mk("div", { class: "card dv-prof" }, av, mk("div", { class: "tx" }, mk("b", {}, p.nama || "Developer"), p.peran ? mk("small", {}, p.peran) : null))];
  if (p.bio) parts.push(mk("p", { class: "dv-bio" }, p.bio));
  if ((p.tautan || []).length) parts.push(mk("div", { class: "mini-actions" }, ...p.tautan.map((l) => mk("button", { class: "pill ghost", onclick: () => openUrl(l.url) }, l.label + " ↗"))));
  const go2 = mk("button", { class: "big grad warm", onclick: () => p.donasi && openUrl(p.donasi) }, p.donasi ? "Traktir lewat Trakteer ↗" : "Halaman donasi segera hadir");
  go2.disabled = !p.donasi;
  parts.push(mk("div", { class: "card dv-don" }, mk("div", { class: "dv-don-t" }, mk("span", { class: "dv-heart" }, "♥"), mk("b", {}, "Dukung DeckCraft")), mk("p", {}, p.ajakan || "DeckCraft gratis. Dukunganmu membantu pengembangan terus berjalan."), go2));
  parts.push(mk("div", { class: "dv-stats" }, mk("div", {}, mk("b", {}, rp(d && d.total)), mk("span", {}, "terkumpul")), mk("div", {}, mk("b", {}, ((d && d.donatur) || 0).toLocaleString(LOC)), mk("span", {}, "donatur"))));
  parts.push(mk("div", { class: "card-h" }, mk("h2", {}, "Top donatur"), mk("button", { class: "link", onclick: () => loadDev(true) }, devBusy ? "Memuat…" : "Muat ulang")));
  const top = (d && d.top) || [];
  const list = mk("div", { class: "card list" });
  if (!top.length) list.append(mk("p", { class: "empty" }, d ? "Belum ada donatur. Jadilah yang pertama!" : devBusy ? "Memuat…" : "Belum termuat — periksa internet."));
  (devAll ? top : top.slice(0, 10)).forEach((x, i) =>
    list.append(mk("div", { class: "dv-row" + (i < 3 ? " r" + (i + 1) : "") }, mk("span", { class: "rank" }, String(i + 1)), mk("span", { class: "tx" }, mk("b", {}, x.nama), x.kali > 1 ? mk("small", {}, x.kali + "× dukungan") : null), mk("span", { class: "amt" }, rp(x.total))))
  );
  if (top.length > 10) list.append(mk("button", { class: "link", style: "width:100%", onclick: () => ((devAll = !devAll), renderDev()) }, devAll ? "Tampilkan lebih sedikit" : `Lihat semua (${top.length})`));
  parts.push(list);
  if (d && d.terbaru && d.terbaru.length) {
    parts.push(mk("h2", { class: "gh" }, "Dukungan terbaru"));
    parts.push(mk("div", { class: "card list" }, ...d.terbaru.slice(0, 5).map((x) => mk("div", { class: "dv-row" }, mk("span", { class: "tx" }, mk("b", {}, x.nama), mk("small", {}, x.tanggal ? new Date(x.tanggal).toLocaleDateString(LOC, { day: "numeric", month: "short", year: "numeric" }) : "")), mk("span", { class: "amt" }, rp(x.total))))));
  }
  parts.push(mk("p", { class: "muted small", style: "text-align:center" }, "Daftar donatur diperbarui otomatis dari Trakteer."));
  $("#dev-body").replaceChildren(...parts);
}

/* ---------------- Alat yang bisa berjalan di HP ---------------- */
// alat untuk HP (platform "hp") berjalan di kotak pasir; data tersinkron dengan PC.
// Fungsi khusus laptop (buka file, aset, terjemahan) menolak dengan pesan yang jelas.
const TOOL_CSP = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; connect-src 'none'; media-src 'none'; frame-src 'none'; form-action 'none'; base-uri 'none'";
const TOOL_BRIDGE = `(function(){
  let n = 0; const wait = new Map(); const themeFns = []; const evFns = {};
  function applyTheme(t){ const r = document.documentElement; r.dataset.mode = t.mode; r.style.setProperty("--accent", t.accent || "#0a84ff"); themeFns.forEach(f => { try { f(t); } catch(_){} }); }
  addEventListener("message", (e) => {
    if (e.source !== parent) return;
    const d = e.data || {};
    if (d.sbxr) { const w = wait.get(d.sbxr); if (!w) return; wait.delete(d.sbxr); d.ok ? w.res(d.v) : w.rej(new Error(d.err || "Gagal")); }
    else if (d.sbxEvent === "theme") applyTheme(d);
    else if (d.sbxEvent) (evFns[d.sbxEvent] || []).forEach((f) => { try { f(d.data); } catch (_) {} });
  });
  const call = (m, a) => new Promise((res, rej) => { const id = ++n; wait.set(id, { res, rej }); parent.postMessage({ sbx: id, m, a: a || {} }, "*"); });
  const log = (msg, at) => { try { parent.postMessage({ sbxLog: 1, msg: String(msg).slice(0, 400), at: at || "" }, "*"); } catch (_) {} };
  addEventListener("error", (e) => log(e.message || "Error", e.lineno ? "baris " + e.lineno : ""));
  addEventListener("unhandledrejection", (e) => log("Promise gagal: " + ((e.reason && e.reason.message) || e.reason)));
  addEventListener("securitypolicyviolation", (e) => log("Diblokir (" + e.violatedDirective.split("-")[0] + "): " + (e.blockedURI || "kode inline")));
  const pcOnly = () => Promise.reject(new Error("Fitur ini hanya ada di DeckCraft PC"));
  window.SBX = {
    get: (k) => call("get", { k }), set: (k, v) => call("set", { k, v }),
    toast: (t) => call("toast", { t: String(t) }), copy: (t) => call("copy", { t: String(t) }),
    remind: (id, text, at) => call("remind", { id: String(id), text: String(text || ""), at: Number(at) || 0 }),
    info: () => call("info"), full: () => Promise.resolve(false), onTheme: (f) => themeFns.push(f),
    pdf: (doc) => call("pdf", { doc }), open: (p) => call("open", { p }), reveal: (p) => call("open", { p }), photo: () => call("photo"), assets: pcOnly, download: pcOnly, preview: pcOnly, translate: pcOnly, tg: pcOnly, lap: pcOnly, ocr: pcOnly,
    badge: (n) => call("badge", { n: Number(n) || 0 }), openUrl: (u) => call("openUrl", { url: String(u) }), save: (n, d) => call("save", { name: String(n), data: String(d) }),
    fetch: (u, o) => call("fetch", { url: String(u), o: o || {} }),
    pickFile: (accept) => call("pickFile", { accept: String(accept || "") }),
    opened: () => call("opened"), background: () => Promise.reject(new Error("Di HP, alat berhenti saat ditutup")), notify: pcOnly,
    on: (name, f) => (evFns[name] = evFns[name] || []).push(f),
  };
})();`;
/** Foto untuk alat (SBX.photo): kamera/galeri → JPEG ≤1600 px sebagai data URL. */
function pickPhotoForTool() {
  return new Promise((res, rej) => {
    const inp = mk("input", { type: "file", accept: "image/*", hidden: true });
    document.body.append(inp);
    const done = () => inp.remove();
    inp.addEventListener("change", async () => {
      const f = inp.files && inp.files[0];
      done();
      if (!f) return rej(new Error("Batal"));
      try {
        const bmp = await createImageBitmap(f);
        const k = Math.min(1, 1600 / Math.max(bmp.width, bmp.height));
        const c = document.createElement("canvas");
        c.width = Math.round(bmp.width * k);
        c.height = Math.round(bmp.height * k);
        c.getContext("2d").drawImage(bmp, 0, 0, c.width, c.height);
        res(c.toDataURL("image/jpeg", 0.85));
      } catch (e) {
        rej(new Error("Foto tidak bisa dibaca"));
      }
    });
    addEventListener("focus", () => setTimeout(() => inp.isConnected && (done(), rej(new Error("Batal"))), 1500), { once: true });
    inp.click();
  });
}
/** Berkas untuk alat (SBX.pickFile): { name, size, data: ArrayBuffer }. */
function pickFileForTool(accept) {
  return new Promise((res, rej) => {
    const inp = mk("input", { type: "file", accept: accept || false, hidden: true });
    document.body.append(inp);
    inp.addEventListener("change", async () => {
      const f = inp.files && inp.files[0];
      inp.remove();
      if (!f) return rej(new Error("Batal"));
      if (f.size > 40e6) return rej(new Error("Berkas lebih dari 40 MB"));
      res({ name: f.name, size: f.size, data: await f.arrayBuffer() });
    });
    inp.addEventListener("cancel", () => (inp.remove(), rej(new Error("Batal"))));
    inp.click();
  });
}
async function sha256hex(text) {
  const b = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, "0")).join("");
}
/* Isi alat disimpan di IndexedDB: localStorage hanya ±5 MB, alat seperti Penampil Dokumen tidak muat. */
const ToolDb = (() => {
  let p = null;
  const db = () => (p ||= new Promise((ok, no) => {
    const r = indexedDB.open("deckcraft-alat", 1);
    r.onupgradeneeded = () => r.result.createObjectStore("t");
    r.onsuccess = () => ok(r.result);
    r.onerror = () => ((p = null), no(r.error));
  }));
  const tx = async (mode, fn) => {
    const d = await db();
    return new Promise((ok, no) => {
      const t = d.transaction("t", mode), q = fn(t.objectStore("t"));
      t.oncomplete = () => ok(q && q.result);
      t.onerror = t.onabort = () => no(t.error);
    });
  };
  return {
    get: (id) => tx("readonly", (s) => s.get(id)).catch(() => null),
    put: (id, v) => tx("readwrite", (s) => s.put(v, id)),
    del: (id) => tx("readwrite", (s) => s.delete(id)).catch(() => {}),
  };
})();
async function toolHtml(t) {
  const saved = await ToolDb.get(t.id);
  if (saved && saved.version === t.version) return saved.html;
  const old = L.get(`tool:${t.id}@${t.version}`, null); // pindahan dari versi 0.8 ke bawah
  if (old) {
    await ToolDb.put(t.id, { version: t.version, html: old }).then(() => localStorage.removeItem(`lite:tool:${t.id}@${t.version}`)).catch(() => {});
    return old;
  }
  const r = await fetch(ALAT + t.file, { cache: "no-cache" });
  if (!r.ok) throw new Error("Alat belum bisa diunduh — periksa internet");
  const html = await r.text();
  if (crypto.subtle && (await sha256hex(html)) !== String(t.sha256).toLowerCase()) throw new Error("File alat tidak cocok dengan katalog — dibatalkan demi keamanan");
  for (const k of Object.keys(localStorage)) if (k.startsWith(`lite:tool:${t.id}@`)) localStorage.removeItem(k); // versi lama
  await ToolDb.put(t.id, { version: t.version, html }).catch(() => { throw new Error("Memori HP penuh — hapus beberapa data"); });
  return html;
}
const darkNow = () => {
  const th = L.get("theme", "auto");
  return th === "dark" || (th === "auto" && matchMedia("(prefers-color-scheme: dark)").matches);
};
function buildTool(html) {
  const boot = `<meta http-equiv="Content-Security-Policy" content="${TOOL_CSP}"><script>${TOOL_BRIDGE.replace(/\n\s*/g, " ")}<\/script>`;
  const pre = `<html data-mode="${darkNow() ? "dark" : "light"}">`;
  if (/<head[^>]*>/i.test(html)) return html.replace(/<html[^>]*>/i, pre).replace(/<head[^>]*>/i, (m) => m + boot);
  return `<!doctype html>${pre}<head>${boot}</head><body>${html}</body></html>`;
}
let toolNow = null;
let toolPushT = 0;
const toolDirty = {};
const netDenied = new Set(), netAsk = {};
function toolData(id) {
  const out = {};
  const pre = `ext:${id}#`;
  for (const [k, u] of Object.entries(units())) if (k.startsWith(pre) && !u.d) out[k.slice(pre.length)] = u.v;
  return out;
}
function toolSet(id, k, v) {
  const p = `ext:${id}#${k}`;
  const all = units();
  const now = Date.now();
  all[p] = v === null || v === undefined ? { at: now, h: "", d: true } : { at: now, h: SyncLogic.hash(v), v };
  L.set("units", all);
  toolDirty[p] = all[p];
  clearTimeout(toolPushT);
  toolPushT = setTimeout(pushToolData, 700);
}
async function pushToolData() {
  // data alat uji coba tidak pernah dikirim ke PC
  for (const k of Object.keys(toolDirty)) if (k.startsWith("ext:dev-")) delete toolDirty[k];
  const u = { ...toolDirty };
  if (!Object.keys(u).length || !pair.paired) return;
  if (L.get("toolSync", true) === false) return; // mode lokal: progres alat hanya di HP
  try {
    await invoke("lite_push", { units: u });
    for (const k of Object.keys(u)) if (toolDirty[k] === u[k]) delete toolDirty[k];
  } catch (_) {
    toolPushT = setTimeout(pushToolData, 30e3);
  }
}
function toolFull(on) {
  $("#p-tool").classList.toggle("full", on);
}
document.addEventListener("click", (e) => {
  if (e.target.closest("#tool-full")) toolFull(true);
  else if (e.target.closest("#tool-fs")) toolFull(false);
});
/* Tombol kembali Android menutup alat dulu, bukan keluar aplikasi */
addEventListener("popstate", () => { if (page === "tool") go("tools"); });
async function openTool(t, open) {
  go("tool");
  try { history.pushState({ tool: 1 }, ""); } catch (_) {}
  $("#tool-title").textContent = t.name;
  $("#tool-dev").classList.toggle("hidden", !t.dev);
  const box = $("#tool-box");
  box.replaceChildren(mk("p", { class: "empty" }, "Memuat alat…"));
  let html;
  try {
    html = t.dev || (await toolHtml(t));
  } catch (e) {
    return void box.replaceChildren(mk("p", { class: "empty" }, errText(e)));
  }
  const f = mk("iframe", { sandbox: "allow-scripts", title: t.name });
  toolNow = { t, f, open };
  f.srcdoc = buildTool(html);
  f.addEventListener("load", () => f.contentWindow && f.contentWindow.postMessage({ sbxEvent: "theme", mode: darkNow() ? "dark" : "light", accent: "#0a84ff" }, "*"));
  box.replaceChildren(f);
}
addEventListener("message", async (e) => {
  if (!toolNow || e.source !== toolNow.f.contentWindow) return;
  const d = e.data || {};
  if (d.sbxLog) return toolNow.t.dev && devLog(String(d.msg || "").slice(0, 400), String(d.at || "").slice(0, 40));
  if (!d.sbx) return;
  const id = toolNow.t.id;
  const reply = (ok, v, err) => toolNow && toolNow.f.contentWindow && toolNow.f.contentWindow.postMessage({ sbxr: d.sbx, ok, v, err }, "*");
  const a = d.a || {};
  try {
    switch (d.m) {
      case "get":
        return reply(true, toolData(id)[String(a.k)] ?? null);
      case "set": {
        const size = JSON.stringify(a.v ?? null).length;
        if (size > 4e6) return reply(false, null, "Data alat terlalu besar (maks 4 MB)");
        toolSet(id, String(a.k).slice(0, 190), a.v);
        return reply(true, true);
      }
      case "toast":
        toast(String(a.t || "").slice(0, 160));
        return reply(true, true);
      case "remind": {
        // pengingat dari alat (mis. Catatan) → masuk To-do dengan penanda, memakai notifikasi yang sama
        const rid = "note-" + id + "-" + String(a.id || "").replace(/[^\w-]/g, "").slice(0, 40);
        if (rid.endsWith("-")) return reply(false, null, "ID pengingat kosong");
        const at = Number(a.at) || 0;
        if (at && at <= Date.now()) return reply(false, null, "Pilih waktu yang akan datang");
        const dd = data();
        const todos = dd.todos.slice();
        const i = todos.findIndex((t) => t && t.id === rid);
        const now = Date.now();
        if (!at) {
          if (i >= 0) todos[i] = { ...todos[i], deleted: true, text: "", updatedAt: now };
        } else {
          const rec = { id: rid, text: ("📝 " + String(a.text || "Catatan")).slice(0, 300), done: false, doneAt: 0, createdAt: i >= 0 ? todos[i].createdAt || now : now, updatedAt: now, remindAt: at };
          if (i < 0 && todos.filter((t) => t && !t.deleted && String(t.id).startsWith("note-" + id + "-")).length >= 200) return reply(false, null, "Terlalu banyak pengingat dari alat ini");
          if (i >= 0) todos[i] = rec; else todos.unshift(rec);
        }
        setData({ todos });
        renderAll();
        scheduleReminders();
        return reply(true, true);
      }
      case "copy":
        await navigator.clipboard.writeText(String(a.t || ""));
        return reply(true, true);
      case "badge":
        return reply(true, true);
      case "openUrl": {
        const url = String(a.url || "");
        if (!/^https:\/\/[^\s"<>\\]+$/.test(url)) return reply(false, null, "Alamat harus https:// yang sah");
        if (!(await ask("Buka tautan di browser?", [], "Buka", null, url))) return reply(false, null, "Dibatalkan");
        openUrl(url);
        return reply(true, true);
      }
      case "pickFile":
        return reply(true, await pickFileForTool(a.accept));
      case "opened": {
        const o = toolNow.open; // berkas yang dibuka dari aplikasi lain, diberikan sekali saja
        toolNow.open = null;
        return reply(true, o || null);
      }
      case "save": {
        if (!pair.paired) return reply(false, null, "Sambungkan HP ke PC dulu — berkas dikirim ke TeCloud");
        const m = String(a.data || "").match(/^data:[^,]*;base64,([\s\S]+)$/);
        if (!m) return reply(false, null, "Data berkas tidak valid");
        toast("Mengirim berkas…");
        const r = await invoke("lite_tool_file", { name: String(a.name || ""), data: m[1], tool: toolNow.t.name });
        toast("Berkas terkirim ke TeCloud › Dari HP");
        return reply(true, "TeCloud › Dari HP › " + r.name);
      }
      case "fetch": {
        const net = (toolNow.t.net || []).filter((x) => typeof x === "string").slice(0, 12);
        if (!net.length) return reply(false, null, "Alat ini tidak mendaftarkan alamat internet");
        const g = L.get("netGrants", {});
        if (String(g[id] || "") !== String(net)) {
          if (netDenied.has(id)) return reply(false, null, "Izin internet ditolak");
          netAsk[id] ||= ask("Izinkan alat ini memakai internet?", [], "Izinkan", null, "Hanya ke: " + net.join(", ")).finally(() => delete netAsk[id]);
          if (!(await netAsk[id])) { netDenied.add(id); return reply(false, null, "Izin internet ditolak"); }
          L.set("netGrants", { ...L.get("netGrants", {}), [id]: net });
        }
        const o = a.o && typeof a.o === "object" ? a.o : {};
        return reply(true, await invoke("lite_fetch", { url: String(a.url || ""), allow: net, method: o.method || null, body: o.body == null ? null : String(o.body), binary: !!o.binary }));
      }
      case "info":
        return reply(true, { app: "DeckCraft Lite", lang: LANG, version: VERSION, mobile: true, platform: "hp", full: false, canFull: false });
      case "pdf": {
        if (!pair.paired) return reply(false, null, "Sambungkan HP ke PC dulu — PDF dikirim ke TeCloud");
        toast("Membuat PDF…");
        const r = await invoke("lite_tool_pdf", { doc: a.doc || {}, tool: toolNow.t.name });
        toast("PDF terkirim ke TeCloud › Dari HP");
        return reply(true, "TeCloud › Dari HP › " + r.name);
      }
      case "open":
        toast("PDF ada di TeCloud PC, folder Dari HP");
        return reply(true, true);
      case "photo": {
        const url = await pickPhotoForTool();
        return reply(true, url);
      }
      default:
        return reply(false, null, "Fitur ini hanya ada di DeckCraft PC");
    }
  } catch (err) {
    reply(false, null, errText(err));
  }
});

/* ---------------- Coba alat dari berkas (untuk pembuat alat) ----------------
   Sama dengan "Mode pengembang" di PC: index.html dijalankan di kotak pasir yang sama, hanya di HP
   ini, tidak masuk Shop. Datanya memakai id "dev-…" dan tidak dikirim ke PC. */
const devLogs = [];
function devLog(msg, at) {
  devLogs.push((at ? at + ": " : "") + msg);
  devLogs.splice(0, devLogs.length - 50);
  $("#tool-dev-n").textContent = `${devLogs.length} error`;
}
async function devRun(files) {
  const all = [...files], main = all.find((f) => /\.html?$/i.test(f.name));
  if (!main) return toast("Pilih index.html alat Anda");
  if (main.size > 6e6) return toast("index.html lebih dari 6 MB");
  let m = {};
  const mf = all.find((f) => /\.json$/i.test(f.name));
  try { if (mf) m = JSON.parse(await mf.text()) || {}; } catch (_) { return toast("manifest.json tidak bisa dibaca"); }
  const str = (v, n) => (typeof v === "string" ? v.slice(0, n) : "");
  const id = "dev-" + (str(m.id, 40).toLowerCase().replace(/[^a-z0-9-]/g, "") || "uji");
  devLogs.length = 0;
  $("#tool-dev-n").textContent = "Tidak ada error";
  openTool({ id, name: str(m.name, 60) || main.name, version: str(m.version, 12) || "0", net: Array.isArray(m.net) ? m.net : [], dev: await main.text() });
}
$("#dev-try").addEventListener("click", () => {
  const inp = mk("input", { type: "file", accept: ".html,.htm,.json", multiple: true, hidden: true });
  document.body.append(inp);
  inp.addEventListener("change", () => (devRun(inp.files), inp.remove()));
  inp.addEventListener("cancel", () => inp.remove());
  inp.click();
});
$("#tool-dev-n").addEventListener("click", async () => {
  const t = devLogs.join("\n");
  if ((await ask("Error dari alat", [], "Salin", null, t || "—")) && t) copyText(t);
});

/* ---------------- Berkas dari aplikasi lain (WhatsApp, Files, …) ----------------
   Android menyalin berkasnya ke folder aplikasi (MainActivity.kt); di sini pengguna memilih tujuannya. */
const VIEWER = "penampil-dokumen", VIEWABLE = /\.(pdf|docx|pptx|xlsx?|xlsm|csv|txt)$/i;
let sharedBusy = false;
async function checkShared() {
  if (sharedBusy || locked || DEMO) return;
  sharedBusy = true;
  const cloud = [];
  try {
    const list = await invoke("lite_shared");
    for (const s of list) {
      const type = (s.name.match(/\.(jpe?g|png|webp)$/i) || [])[1];
      const f = new File([await invoke("lite_shared_read", { file: s.file })], s.name, { type: type ? "image/" + type.toLowerCase().replace("jpg", "jpeg") : "" });
      await invoke("lite_shared_done", { file: s.file });
      if (list.length === 1 && VIEWABLE.test(s.name)) {
        const y = await ask("Buka berkas ini?", [], "Buka", "Kirim ke TeCloud", s.name);
        if (!y) return;
        if (y !== "__extra") return void (await openShared(f));
      }
      cloud.push(f);
    }
  } catch (_) {
  } finally {
    sharedBusy = false;
    if (cloud.length) {
      go("send", "cloud");
      addFiles(cloud);
    }
  }
}
async function openShared(f) {
  const find = () => catTools().find((x) => x.id === VIEWER && canRun(x));
  if (!find()) await loadCatalog(true);
  const t = find();
  if (!t) return toast("Penampil Dokumen belum bisa diunduh — periksa internet");
  if (!installed()[t.id]) {
    toast("Memasang Penampil Dokumen…");
    try { await installTool(t, true); } catch (e) { return toast(errText(e)); }
  }
  openTool(t, { name: f.name, size: f.size, data: await f.arrayBuffer() });
}
/** Berkas besar disalin Android di latar, jadi diperiksa beberapa kali setelah aplikasi tampil. */
const watchShared = () => [200, 1200, 3500, 9000].forEach((ms) => setTimeout(() => document.visibilityState === "visible" && checkShared(), ms));
document.addEventListener("visibilitychange", () => document.visibilityState === "visible" && watchShared());

/* ---------------- Panduan lengkap ---------------- */
const REL = "https://github.com/123syaifudin/slide-bar/releases";
function linkBtns(url, label) {
  return mk("div", { class: "acts" }, mk("button", { class: "pill", onclick: () => openUrl(url) }, label || "Buka"), mk("button", { class: "pill ghost", onclick: () => copyText(url) }, "Salin link"));
}
function renderGuide() {
  const done = L.get("guide", {});
  const mark = (k) => mk("button", { class: "pill ghost", onclick: () => (L.set("guide", { ...L.get("guide", {}), [k]: !L.get("guide", {})[k] }), renderGuide()) }, done[k] ? "✓ Sudah" : "Tandai sudah");
  const step = (n, key, title, ...body) => mk("div", { class: "step" + (done[key] || (key === "hp" && pair.paired) ? " done" : "") }, mk("div", { class: "step-h" }, mk("span", { class: "step-n" }, done[key] || (key === "hp" && pair.paired) ? "✓" : String(n)), mk("h2", {}, title)), ...body);
  const li = (...k) => mk("li", {}, ...k);
  const b = (t) => mk("b", {}, t);
  const code = (t) => mk("code", {}, t);
  $("#guide").replaceChildren(
    step(1, "intro", "Apa itu DeckCraft & Lite?",
      mk("p", {}, "DeckCraft adalah bilah samping untuk Windows: to-do, catatan, pin aplikasi, dan alat seperti Catatan Lapangan & TeCloud. DeckCraft Lite (aplikasi ini) adalah temannya di HP — kirim foto proyek, isi to-do, scan dokumen, dan lihat progres."),
      mk("p", {}, "Keduanya tersambung lewat bot Telegram milik Anda sendiri. Gratis, tanpa akun baru, dan data hanya ada di grup Telegram Anda.")),
    step(2, "pc", "Pasang DeckCraft di PC (Windows 10/11)",
      mk("ol", {}, li("Di PC, buka halaman rilis GitHub: ", code("github.com/123syaifudin/slide-bar/releases")), li("Pilih rilis paling atas yang ", b("bukan"), " berawalan “hp-v”, lalu di bagian ", b("Assets"), " unduh ", code("Slide-Bar-Setup-x.x.x.exe"), "."), li("Buka file-nya dan ikuti langkah pasang. Slide Bar muncul di sisi layar.")),
      mk("div", { class: "tip" }, "Muncul layar biru “Windows protected your PC”? Klik ", b("More info"), " › ", b("Run anyway"), ". Ini wajar untuk aplikasi yang belum bersertifikat berbayar."),
      linkBtns(REL, "Buka halaman unduhan"),
      mark("pc")),
    step(3, "bot", "Buat bot Telegram (sekali saja)",
      mk("ol", {}, li("Buka Telegram, cari ", b("@BotFather"), " (centang biru)."), li("Kirim ", code("/newbot"), ", beri nama (mis. ", code("Proyek Saya"), "), lalu username yang berakhiran ", code("bot"), "."), li("BotFather membalas dengan ", b("token"), " seperti ", code("123456789:AAH…"), ". Simpan — token ini kunci data Anda, jangan dibagikan.")),
      linkBtns("https://t.me/BotFather", "Buka @BotFather"),
      mark("bot")),
    step(4, "grup", "Buat grup & tambahkan bot",
      mk("ol", {}, li("Di Telegram buat ", b("grup baru"), " (boleh hanya Anda sendiri + bot)."), li("Tambahkan bot Anda ke grup, lalu jadikan ", b("admin"), " (Info grup › Administrator)."), li("Kirim pesan ", code("/tecloud"), " di grup itu.")),
      mark("grup")),
    step(5, "sambung", "Sambungkan DeckCraft PC ke bot",
      mk("ol", {}, li("Di PC: klik ikon gerigi DeckCraft › ", b("Pengaturan"), "."), li("Bagian ", b("Cadangan & sinkron"), " › pilih ", b("Telegram"), "."), li("Tempel token bot › ", b("Sambungkan"), " › pilih grup Anda.")),
      mk("div", { class: "tip" }, "Grup tidak muncul? Pastikan bot sudah di grup dan Anda sudah mengirim /tecloud, lalu klik ", b("Cari grup"), "."),
      mark("sambung")),
    step(6, "hp", "Sambungkan HP ini",
      mk("ol", {}, li("Di PC: Pengaturan › Cadangan & sinkron › ", b("Sambung HP"), " — muncul QR."), li("Di HP: tombol ", b("Scan"), " (tengah bawah) › ", b("Buka kamera"), ", arahkan ke QR."), li("Kamera bermasalah? Pakai ", b("Foto QR-nya saja"), ", atau ", b("Tempel kode"), ".")),
      pair.paired ? mk("p", {}, "✓ Sudah tersambung ke grup " + (pair.title || "")) : mk("div", { class: "acts" }, mk("button", { class: "pill", onclick: () => go("scan", "qr") }, "Scan QR sekarang"))),
    step(7, "tips", "Tips memakai di lapangan",
      mk("ul", {}, li(b("Kirim foto berpersen: "), "Kirim › pilih proyek & folder › geser progres › satu keterangan untuk semua foto. Masuk otomatis ke laporan Catatan Lapangan."), li(b("Tanpa sinyal? "), "Tetap tekan Kirim — foto masuk antrean dan terkirim sendiri saat ada internet."), li(b("Bukti lapangan: "), "nyalakan Cap tanggal, lokasi & proyek."), li(b("Pembaruan: "), "aplikasi memberi tahu bila ada versi baru — cukup ketuk Perbarui."))),
  );
}

/* ---------------- Kunci aplikasi (PIN / sidik jari) ---------------- */
let locked = false;
let pinBuf = "";
let hiddenAt = 0;
async function pinHash(pin) {
  const salt = L.get("pinSalt", "");
  return sha256hex(salt + ":" + pin);
}
async function bioAvailable() {
  if (DEMO) return false;
  try {
    const st = await T.core.invoke("plugin:biometric|status");
    return !!(st && st.isAvailable);
  } catch (_) {
    return false;
  }
}
async function bioAuth() {
  try {
    await T.core.invoke("plugin:biometric|authenticate", { reason: "Buka DeckCraft Lite", options: { allowDeviceCredential: false, cancelTitle: "Pakai PIN" } });
    unlock();
  } catch (_) {}
}
function drawPin(err) {
  const len = L.get("pinLen", 4);
  const dots = $("#pin-dots");
  dots.replaceChildren(...Array.from({ length: len }, (_, i) => mk("i", { class: i < pinBuf.length ? "on" : "" })));
  dots.classList.toggle("err", !!err);
}
function buildPad() {
  const keys = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "", "0", "⌫"];
  $("#pin-pad").replaceChildren(
    ...keys.map((k) => (k ? mk("button", { class: k === "⌫" ? "fn" : "", "aria-label": k === "⌫" ? "Hapus" : k, onclick: () => pinKey(k) }, k) : mk("span", {})))
  );
}
async function pinKey(k) {
  if (k === "⌫") pinBuf = pinBuf.slice(0, -1);
  else if (pinBuf.length < 6) pinBuf += k;
  drawPin();
  if (pinBuf.length === L.get("pinLen", 4)) {
    if ((await pinHash(pinBuf)) === L.get("pinHash", "")) unlock();
    else {
      pinBuf = "";
      drawPin(true);
      if (navigator.vibrate) navigator.vibrate(120);
    }
  }
}
function lockNow() {
  if (!L.get("lock", false) || !L.get("pinHash", "")) return;
  locked = true;
  pinBuf = "";
  drawPin();
  $("#lock").classList.remove("hidden");
  bioAvailable().then((ok) => {
    $("#bio-btn").classList.toggle("hidden", !ok);
    if (ok) bioAuth();
  });
}
function unlock() {
  locked = false;
  pinBuf = "";
  $("#lock").classList.add("hidden");
  checkShared();
}
$("#bio-btn").addEventListener("click", bioAuth);
document.addEventListener("keydown", (e) => {
  if (!locked) return;
  if (/^\d$/.test(e.key)) pinKey(e.key);
  else if (e.key === "Backspace") pinKey("⌫");
});
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "hidden") hiddenAt = Date.now();
  else if (hiddenAt && Date.now() - hiddenAt > 60e3) lockNow();
});
async function setupLock(on) {
  if (!on) {
    L.set("lock", false);
    return toast("Kunci aplikasi dimatikan");
  }
  const r = await ask("Buat PIN", [{ name: "a", label: "PIN baru (4–6 angka)", type: "password", required: true, max: 6 }, { name: "b", label: "Ulangi PIN", type: "password", required: true, max: 6 }], "Simpan PIN");
  if (!r || r === "__extra" || !/^\d{4,6}$/.test(r.a) || r.a !== r.b) {
    $("#set-lock").checked = false;
    if (r && r !== "__extra") toast(!/^\d{4,6}$/.test(r.a) ? "PIN harus 4–6 angka" : "PIN tidak sama");
    return;
  }
  const salt = uid() + uid();
  L.set("pinSalt", salt);
  L.set("pinLen", r.a.length);
  L.set("pinHash", await sha256hex(salt + ":" + r.a));
  L.set("lock", true);
  toast((await bioAvailable()) ? "Kunci aktif — bisa dibuka dengan sidik jari atau PIN" : "Kunci aktif dengan PIN");
}
$("#set-lock").addEventListener("change", (e) => setupLock(e.target.checked));

/* Bagikan foto galeri lewat Telegram (teruskan ke WhatsApp, simpan ke galeri HP, dll.) */
function tgLink(m) {
  const c = String(pair.chat || "");
  return c.startsWith("-100") ? `https://t.me/c/${c.slice(4)}/${m}` : "";
}
$("#v-tg").addEventListener("click", () => {
  const it = vList[vIdx];
  const url = it && tgLink(it.m);
  if (!url) return void toast("Link hanya tersedia untuk supergrup Telegram");
  openUrl(url);
});
$("#v-link").addEventListener("click", () => {
  const it = vList[vIdx];
  const url = it && tgLink(it.m);
  if (!url) return void toast("Link hanya tersedia untuk supergrup Telegram");
  copyText(url);
});

/* ---------------- Pengaturan ---------------- */
let unpairArmed = false;
$("#set-company").addEventListener("input", (e) => L.set("company", e.target.value.slice(0, 60)));
$("#set-remind").addEventListener("change", (e) => {
  L.set("remind", e.target.checked);
  if (e.target.checked) scheduleReminders().then(() => toast("Pengingat to-do aktif"));
});
$$("#lang-seg button").forEach((b) => {
  b.classList.toggle("on", b.dataset.v === LANG);
  b.addEventListener("click", () => { if (b.dataset.v === LANG) return; L.set("lang", b.dataset.v); location.reload(); });
});
function renderSettings() {
  if (document.activeElement !== $("#set-company")) $("#set-company").value = L.get("company", "");
  $("#set-remind").checked = !!L.get("remind", false);
  $("#set-lock").checked = !!L.get("lock", false) && !!L.get("pinHash", "");
  refreshQueue();
  const box = $("#set-pair");
  const upd = L.get("upd", null);
  const has = upd && newer(upd.v, VERSION);
  const ver = $("#ver");
  ver.replaceChildren(
    mk("span", { class: "muted" }, "DeckCraft Lite " + VERSION + (has ? "" : " · terbaru")),
    has ? mk("button", { class: "pill", style: "margin-left:10px", onclick: installUpdate }, "Perbarui ke " + upd.v) : mk("button", { class: "pill ghost", style: "margin-left:10px", onclick: () => (L.set("updChecked", 0), checkUpdate(true)) }, "Periksa")
  );
  const tsw = $("#set-toolsync");
  if (tsw) {
    tsw.checked = L.get("toolSync", true) !== false;
    tsw.onchange = () => (L.set("toolSync", tsw.checked), tsw.checked && Object.keys(toolDirty).length && pushToolData(), toast(tsw.checked ? "Progres alat ikut tersimpan di Telegram kamu" : "Progres alat hanya di HP ini"));
  }
  const sv = $("#set-saver");
  if (sv) {
    sv.value = L.get("saver", "normal");
    sv.onchange = () => (L.set("saver", sv.value), toast({ normal: "Sinkron otomatis tiap menit", hemat: "Hemat data: sinkron tiap 5 menit, gambar dimuat seperlunya", manual: "Manual: sinkron hanya saat Anda menekan Sinkron" }[sv.value]));
  }
  const ep = $("#set-enc");
  if (ep) ep.onclick = async () => {
    const pass = ($("#set-encpass").value || "").trim();
    if (!pass) return $("#set-encpass").focus();
    try {
      await invoke("lite_enc_unlock", { pass });
      $("#set-encpass").value = "";
      toast("Kunci terbuka");
      sync(true);
    } catch (e) {
      toast(errText(e));
    }
  };
  const rf = $("#set-icons");
  if (rf) rf.onclick = () => (IconStore.clear(), toast("Ikon dimuat ulang dari folder Icon/"), renderAll());
  if (!pair.paired) {
    box.replaceChildren(mk("div", { class: "frow" }, mk("span", {}, "Belum tersambung ke PC"), mk("button", { class: "pill", onclick: () => go("scan", "qr") }, "Scan QR")));
    return;
  }
  box.replaceChildren(
    mk("div", { class: "frow" }, mk("span", {}, "Grup"), mk("b", {}, pair.title || "—")),
    mk("div", { class: "frow" }, mk("span", {}, "Bot"), mk("span", { class: "muted" }, pair.bot ? "@" + pair.bot : "—")),
    mk("div", { class: "frow" }, statusLine(), mk("button", { class: "pill", onclick: () => sync(true) }, "Sinkron sekarang")),
    mk(
      "div",
      { class: "frow" },
      mk("span", { class: "muted small" }, "Data di HP tetap ada setelah diputus."),
      mk(
        "button",
        {
          class: "pill red",
          onclick: async (e) => {
            if (!unpairArmed) {
              unpairArmed = true;
              e.target.textContent = "Yakin?";
              setTimeout(() => ((unpairArmed = false), (e.target.textContent = "Putuskan")), 3000);
              return;
            }
            await invoke("lite_unpair");
            pair = { paired: false };
            setMeta({ state: "", last: 0 });
            renderAll();
            toast("Sambungan diputus");
          },
        },
        "Putuskan"
      )
    )
  );
}

/* ---------------- Galeri TeCloud ---------------- */
let gal = { items: [], folders: [], at: 0 };
let gDir = "";
let gShown = 60;
const thumbCache = new Map();
let gLoading = false;
async function loadGallery(force) {
  if (!pair.paired || gLoading) return;
  if (!force && Date.now() - gal.at < 60e3) return;
  gLoading = true;
  try {
    const r = await invoke("lite_gallery");
    gal = { items: r.items || [], folders: r.folders || [], at: Date.now() };
  } catch (e) {
    toast(errText(e));
  } finally {
    gLoading = false;
  }
  if (page === "gallery") renderGallery();
}
function openGallery(dir) {
  gDir = dir || "";
  gShown = 60;
  go("gallery");
}
const inDir = (d, dir) => !dir || d === dir || d.startsWith(dir + "/");
function renderGallery() {
  if (!pair.paired) {
    $("#g-grid").replaceChildren();
    $("#g-empty").textContent = "Sambungkan ke PC untuk melihat galeri.";
    $("#g-empty").classList.remove("hidden");
    return;
  }
  if (!gal.at) {
    $("#g-empty").textContent = "Memuat galeri…";
    $("#g-empty").classList.remove("hidden");
    loadGallery(true);
    return;
  }
  const q = $("#g-q").value.trim().toLowerCase();
  $("#g-title").textContent = gDir ? gDir.split("/").pop() : "Galeri";
  $("#g-crumb").textContent = gDir ? "TeCloud / " + gDir.split("/").slice(0, -1).join(" / ") : "TeCloud";
  $("#g-up").classList.toggle("hidden", !gDir);
  // subfolder langsung di bawah folder ini, diurutkan (persen: 0% → 100%)
  const depth = gDir ? gDir.split("/").length : 0;
  const subs = [...new Set(gal.folders.concat(gal.items.map((i) => i.dir || "")).filter((f) => f && inDir(f, gDir) && f !== gDir).map((f) => f.split("/").slice(0, depth + 1).join("/")))];
  const pcv = (f) => (/^(\d+(?:[.,]\d+)?)%$/.exec(f.split("/").pop()) || [])[1];
  subs.sort((a, b) => (pcv(a) !== undefined && pcv(b) !== undefined ? parseFloat(pcv(a)) - parseFloat(pcv(b)) : a.localeCompare(b, "id")));
  const count = (f) => gal.items.filter((i) => inDir(i.dir || "", f)).length;
  $("#g-folders").replaceChildren(...subs.map((f) => mk("button", { onclick: () => openGallery(f) }, f.split("/").pop(), mk("small", {}, String(count(f))))));
  const list = gal.items.filter((i) => (gDir ? (i.dir || "") === gDir : !i.dir || q) && (!q || (i.n + " " + (i.cap || "") + " " + (i.dir || "")).toLowerCase().includes(q)));
  const all = q ? gal.items.filter((i) => inDir(i.dir || "", gDir) && (i.n + " " + (i.cap || "") + " " + (i.dir || "")).toLowerCase().includes(q)) : list;
  const vis = all.slice(0, gShown);
  $("#g-empty").textContent = subs.length ? "Tidak ada foto langsung di folder ini — buka subfolder di atas." : "Belum ada foto di sini.";
  $("#g-empty").classList.toggle("hidden", vis.length > 0);
  $("#g-more").classList.toggle("hidden", all.length <= gShown);
  const need = [];
  $("#g-grid").replaceChildren(
    ...vis.map((it, idx) => {
      const t = thumbCache.get(it.m);
      if (!t && it.th) need.push(it.m);
      return mk(
        "button",
        { "data-m": it.m, "aria-label": it.cap || it.n, style: t ? `background-image:url("${t}")` : "", onclick: () => openViewer(vis, idx) },
        it.k !== "photo" ? mk("span", { class: "k" }, it.n) : it.cap ? mk("span", { class: "k" }, it.cap) : null,
        it.pc != null ? mk("span", { class: "p" }, Math.round(it.pc) + "%") : null
      );
    })
  );
  fetchThumbs(need);
}
async function fetchThumbs(ids) {
  if (saverMode() !== "normal") ids = ids.slice(0, 24); // hemat data: hanya layar pertama, sisanya saat dibuka
  for (let i = 0; i < ids.length; i += 24) {
    let r = {};
    try {
      r = await invoke("lite_thumbs", { ids: ids.slice(i, i + 24) });
    } catch (_) {
      return;
    }
    for (const [m, url] of Object.entries(r)) {
      thumbCache.set(+m, url);
      const b = document.querySelector(`#g-grid [data-m="${m}"]`);
      if (b) b.style.backgroundImage = `url("${url}")`;
    }
  }
}
$("#g-up").addEventListener("click", () => openGallery(gDir.split("/").slice(0, -1).join("/")));
$("#g-more").addEventListener("click", () => ((gShown += 60), renderGallery()));
let gqT = 0;
$("#g-q").addEventListener("input", () => (clearTimeout(gqT), (gqT = setTimeout(renderGallery, 200))));
let vList = [], vIdx = 0;
async function openViewer(list, idx) {
  vList = list;
  vIdx = idx;
  $("#viewer").classList.remove("hidden");
  showViewer();
}
async function showViewer() {
  const it = vList[vIdx];
  if (!it) return;
  const img = $("#v-img");
  img.src = thumbCache.get(it.m) || "";
  const when = new Date((it.d || 0) * 1000).toLocaleString(LOC, { day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit" });
  $("#v-cap").replaceChildren(mk("b", {}, it.cap || it.n), mk("small", {}, [it.dir || "Tanpa folder", it.ex && it.ex !== "-" ? "diambil " + it.ex : "dikirim " + when, it.from].filter(Boolean).join(" · ")));
  $("#v-prev").classList.toggle("hidden", vIdx <= 0);
  $("#v-next").classList.toggle("hidden", vIdx >= vList.length - 1);
  if (it.k !== "photo") return;
  const want = it.m;
  try {
    const full = await invoke("lite_photo", { m: it.m });
    if (vList[vIdx] && vList[vIdx].m === want) img.src = full;
  } catch (e) {
    toast(errText(e));
  }
}
$("#v-close").addEventListener("click", () => ($("#viewer").classList.add("hidden"), ($("#v-img").src = "")));
$("#v-prev").addEventListener("click", () => (vIdx--, showViewer()));
$("#v-next").addEventListener("click", () => (vIdx++, showViewer()));
let vTouch = 0;
$("#viewer").addEventListener("touchstart", (e) => (vTouch = e.touches[0].clientX), { passive: true });
$("#viewer").addEventListener("touchend", (e) => {
  const dx = e.changedTouches[0].clientX - vTouch;
  if (Math.abs(dx) < 60) return;
  if (dx < 0 && vIdx < vList.length - 1) vIdx++, showViewer();
  else if (dx > 0 && vIdx > 0) vIdx--, showViewer();
});

/* ---------------- Pengingat to-do (notifikasi HP) ---------------- */
async function notif(cmd, args) {
  if (DEMO) return null;
  return T.core.invoke("plugin:notification|" + cmd, args || {});
}
const nid = (id) => {
  let h = 7;
  for (const c of String(id)) h = (Math.imul(h, 31) + c.charCodeAt(0)) | 0;
  return Math.abs(h) % 2000000000;
};
async function scheduleReminders() {
  if (DEMO || !L.get("remind", false)) return;
  try {
    let ok = await notif("is_permission_granted");
    if (!ok) ok = (await notif("request_permission")) === "granted";
    if (!ok) return;
  } catch (_) {
    return;
  }
  const done = L.get("notified", {});
  const now = Date.now();
  const want = liveTodos().filter((t) => t.remindAt && !t.done && t.remindAt > now - 60e3 && t.remindAt < now + 30 * 86400e3);
  for (const t of want) {
    const key = t.id + "@" + t.remindAt;
    if (done[key]) continue;
    try {
      await notif("notify", { options: { id: nid(key), title: "To-do DeckCraft", body: t.text, schedule: { at: { date: new Date(Math.max(t.remindAt, now + 5000)), repeating: false, allowWhileIdle: true } } } });
      done[key] = now;
    } catch (_) {}
  }
  for (const k of Object.keys(done)) if (now - done[k] > 40 * 86400e3) delete done[k];
  L.set("notified", done);
}

/* ---------------- Pembaruan aplikasi ---------------- */
const newer = (a, b) => {
  const x = a.split(".").map(Number), y = b.split(".").map(Number);
  for (let i = 0; i < 3; i++) if ((x[i] || 0) !== (y[i] || 0)) return (x[i] || 0) > (y[i] || 0);
  return false;
};
async function checkUpdate(manual) {
  if (DEMO) return;
  const last = L.get("updChecked", 0);
  if (Date.now() - last < 3 * 3600e3) return void renderUpd();
  try {
    const r = await fetch("https://api.github.com/repos/123syaifudin/slide-bar/releases?per_page=20");
    if (!r.ok) return;
    const list = await r.json();
    const lite = list
      .filter((x) => /^(lite|hp)-v\d/.test(x.tag_name || "") && !x.draft)
      .map((x) => {
        const apk = (x.assets || []).find((a) => /\.apk$/i.test(a.name || ""));
        return { v: x.tag_name.replace(/^(lite|hp)-v/, ""), url: x.html_url, apk: apk ? apk.browser_download_url : "", size: apk ? apk.size : 0 };
      })
      .filter((x) => x.apk);
    const best = lite.sort((a, b) => (newer(a.v, b.v) ? -1 : 1))[0];
    L.set("updChecked", Date.now());
    L.set("upd", best && newer(best.v, VERSION) ? best : null);
    renderUpd();
    renderSettings();
    if (manual) toast(L.get("upd", null) ? "Ada versi baru" : "Sudah versi terbaru");
  } catch (_) {
    if (manual) toast("Tidak bisa memeriksa — periksa internet");
  }
}

function openUrl(url) {
  if (DEMO) return void window.open(url, "_blank");
  T.core.invoke("plugin:opener|open_url", { url }).catch(() => toast("Tidak bisa membuka browser"));
}
function installUpdate() {
  const u = L.get("upd", null);
  if (!u) return;
  toast("Mengunduh versi " + u.v + "… Setelah selesai, ketuk notifikasi unduhan › Perbarui. Data tetap aman.");
  openUrl(u.apk);
}
function renderUpd() {
  const u = L.get("upd", null);
  const show = u && newer(u.v, VERSION);
  const b = $("#upd-banner");
  b.classList.toggle("hidden", !show);
  if (show) b.replaceChildren(mk("span", {}, `Versi ${u.v} tersedia`), mk("span", {}, "Perbarui ›"));
}
$("#upd-banner").addEventListener("click", installUpdate);

/* ---------------- Render ---------------- */
function render(p) {
  if (p === "shop") return renderShop();
  if (p === "shopd") return renderDetail();
  if (p === "dev") return renderDev();
  if (p === "home") renderHome();
  else if (p === "notes") renderNotes();
  else if (p === "send") renderSend();
  else if (p === "scan") renderPages();
  else if (p === "tools") renderTools();
  else if (p === "settings") renderSettings();
  else if (p === "gallery") renderGallery();
  else if (p === "guide") renderGuide();
  else if (p === "report") renderReport();
  else if (p === "visit") renderVisit();
}
function renderAll() {
  renderStatus();
  render(page);
}

/* Panduan pertama kali */
function onboarding() {
  if (pair.paired || L.get("onboarded", false)) return;
  $("#onb").classList.remove("hidden");
}
$("#onb-guide").addEventListener("click", () => (L.set("onboarded", true), $("#onb").classList.add("hidden"), go("guide")));
$("#onb-go").addEventListener("click", () => (L.set("onboarded", true), $("#onb").classList.add("hidden"), go("scan", "qr")));
$("#onb-skip").addEventListener("click", () => (L.set("onboarded", true), $("#onb").classList.add("hidden")));

(async function start() {
  applyTheme();
  buildPad();
  lockNow();
  const sp = L.get("sendPrefs", null);
  if (sp) {
    $("#f-size").value = sp.size || "asli";
    $("#f-stamp").checked = !!sp.stamp;
    $("#f-orig").checked = sp.orig !== false;
  }
  try {
    pair = await invoke("lite_status");
  } catch (_) {
    pair = { paired: false };
  }
  renderAll();
  renderPages();
  if (pair.paired) sync(false);
  onboarding();
  watchShared();
  refreshQueue().then(() => pair.paired && flushQueue(false));
  setInterval(() => pair.paired && navigator.onLine !== false && flushQueue(false), 45e3);
  addEventListener("online", () => pair.paired && flushQueue(false));
  setInterval(() => document.visibilityState === "visible" && pair.paired && Date.now() - (meta.last || 0) >= saverEvery() && scheduleSync(0), 30e3);
  document.addEventListener("visibilitychange", () => document.visibilityState === "visible" && pair.paired && saverMode() !== "manual" && Date.now() - (meta.last || 0) >= Math.min(saverEvery(), 120e3) && scheduleSync(300));
  addEventListener("online", () => pair.paired && saverMode() !== "manual" && scheduleSync(500));
  setInterval(renderStatus, 30e3);
  checkUpdate();
})();
