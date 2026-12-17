"use strict";
/* Slide Bar Lite — aplikasi HP. Semua lewat bot Telegram yang sama dengan PC.
   Data lokal disimpan di HP (localStorage), disinkronkan per unit dengan SyncLogic (sync.js,
   salinan persis dari Slide Bar PC) — jadi aturan gabungnya sama di PC dan HP. */

const VERSION = "0.1.0";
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
async function demo(cmd, a) {
  await new Promise((r) => setTimeout(r, 120));
  const doc = JSON.parse(localStorage.getItem("sb-demo-tgdoc") || '{"u":{}}');
  switch (cmd) {
    case "lite_status":
      return localStorage.getItem("lite-demo-paired") ? { paired: true, bot: "TeCloudDemoBot", title: "Arsip Proyek XYZ" } : { paired: false };
    case "lite_pair":
      if (!String(a.text).startsWith("slidebar://pair?")) throw "Ini bukan QR Slide Bar. Buka Pengaturan › Cadangan & sinkron › Sambung HP di PC.";
      localStorage.setItem("lite-demo-paired", "1");
      return { bot: "TeCloudDemoBot", title: "Arsip Proyek XYZ" };
    case "lite_unpair":
      localStorage.removeItem("lite-demo-paired");
      return true;
    case "lite_pull":
      return { u: doc.u || {}, folders: ["Dari HP", "Ruko Sukun", "Ruko Sukun/45%", "Ruko Sukun/Struktur", "Survei Lokasi"], ids: [], inbox: [], at: Date.now() };
    case "lite_push":
      doc.u = SyncLogic.merge(doc.u || {}, a.units || {});
      localStorage.setItem("sb-demo-tgdoc", JSON.stringify(doc));
      return true;
    case "lite_send": {
      const log = JSON.parse(localStorage.getItem("lite-demo-sent") || "[]");
      log.push({ caption: a.caption, n: a.files.length, asFile: a.asFile });
      localStorage.setItem("lite-demo-sent", JSON.stringify(log));
      return { sent: a.files.length, ids: [], msgs: [] };
    }
    case "lite_scan_pdf":
      localStorage.setItem("lite-demo-pdf", JSON.stringify({ pages: a.pages.length, name: a.name, caption: a.caption }));
      return { bytes: 1000 * a.pages.length };
    case "lite_redeposit":
      return true;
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
  scheduleSync(2500);
}
function setMeta(patch) {
  meta = { ...meta, ...patch };
  L.set("meta", meta);
  renderStatus();
}

async function sync(manual) {
  if (!pair.paired) return;
  if (syncing) return void (syncAgain = true);
  syncing = true;
  clearTimeout(syncTimer);
  setMeta({ state: "syncing" });
  try {
    const now = Date.now();
    const r = await invoke("lite_pull");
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
    if (conflict) toast("Catatan diubah di HP dan PC — kedua versi disimpan");
    if (manual) toast("Tersinkron");
    renderAll();
  } catch (e) {
    const m = String(e);
    setMeta({ state: m.startsWith("OFFLINE") ? "offline" : "error", err: errText(e) });
    if (manual) toast(errText(e));
    scheduleSync(60e3);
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
  page = p;
  $$(".page").forEach((s) => s.classList.toggle("on", s.id === "p-" + p));
  $$("[data-go]").forEach((b) => b.classList.toggle("on", b.dataset.go === p && !b.classList.contains("round")));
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
  if (s === "offline") return mk("span", { class: "st off" }, "Offline · " + ago(meta.last));
  if (s === "error") return mk("span", { class: "st off" }, "Gagal: " + (meta.err || "coba lagi"));
  return mk("span", { class: "st" }, "Tersinkron · " + ago(meta.last));
}
function renderStatus() {
  const card = $("#pc-card");
  card.replaceChildren(
    mk("div", { class: "ic" }, svg('<rect x="2" y="4" width="20" height="13" rx="2"/><path d="M8 21h8M12 17v4"/>')),
    mk("div", { class: "who" }, mk("b", {}, pair.paired ? pair.title || "Grup Slide Bar" : "Sambungkan ke PC"), statusLine()),
    pair.paired ? mk("button", { class: "btn", onclick: () => go("send", "pc") }, "Kirim") : mk("button", { class: "btn", onclick: () => go("scan", "qr") }, "Scan QR")
  );
  $("#side-pc").replaceChildren(mk("b", {}, pair.paired ? pair.title || "Grup Slide Bar" : "Belum tersambung"), statusLine());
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

/* ---------------- Beranda ---------------- */
function todoRow(t, small) {
  const cb = mk("input", { type: "checkbox", "aria-label": "Selesai: " + t.text });
  cb.checked = !!t.done;
  cb.addEventListener("change", () => toggleTodo(t.id, cb.checked));
  const tx = mk("span", { class: "tx" }, mk("span", {}, t.text), small ? mk("small", {}, small) : null);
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
function progOf(p) {
  const rs = reportsOf(p.id).filter((r) => r && r.prog != null);
  return rs.length ? +rs[rs.length - 1].prog || 0 : +p.prog || 0;
}
function renderHome() {
  const d = new Date();
  $("#today").textContent = d.toLocaleDateString("id-ID", { weekday: "long", day: "numeric", month: "long" });
  const h = d.getHours();
  $("#greet").textContent = h < 11 ? "Selamat pagi" : h < 15 ? "Selamat siang" : h < 18 ? "Selamat sore" : "Selamat malam";
  renderStatus();
  const list = liveTodos().filter((t) => !t.done).slice(0, 4);
  const box = $("#home-todos");
  box.replaceChildren(...(list.length ? list.map((t) => todoRow(t)) : [mk("p", { class: "empty" }, "Tidak ada to-do. Tambah di tab Catatan.")]));
  const pj = $("#home-proj");
  const ps = projects();
  pj.replaceChildren(mk("div", { class: "card-h" }, mk("h2", {}, "Proyek aktif"), mk("span", { class: "muted small" }, "Catatan Lapangan")));
  if (!ps.length) {
    pj.append(mk("p", { class: "empty" }, pair.paired ? "Belum ada proyek. Buat proyek di Catatan Lapangan (PC)." : "Sambungkan ke PC untuk melihat proyek."));
    return;
  }
  for (const p of ps.slice(0, 4)) pj.append(projCard(p, true));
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
    mk("small", { class: "muted" }, `${rs.length} laporan · ${photos} foto${last ? " · terakhir " + (last.date || "") : ""}`),
    stages.length ? mk("div", { class: "chips" }, stages.slice(-8).map((s) => mk("span", { class: s === stages[stages.length - 1] ? "on" : "" }, s + "%"))) : null,
    withSend ? mk("button", { class: "link", style: "align-self:flex-start", onclick: () => (go("send", "cloud"), pickProject(p.id)) }, "+ Kirim foto ke proyek ini") : null
  );
}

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
let noteT = 0;
$("#note-in").addEventListener("input", (e) => {
  clearTimeout(noteT);
  const v = e.target.value;
  noteT = setTimeout(() => setData({ note: v }), 600);
});
function renderNotes() {
  renderStatus();
  const all = liveTodos();
  const open = all.filter((t) => !t.done);
  const done = all.filter((t) => t.done).slice(-10).reverse();
  const g = $("#todo-groups");
  const row = (t) => {
    const r = todoRow(t, t.remindAt ? new Date(t.remindAt).toLocaleString("id-ID", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }) : "");
    r.append(mk("button", { class: "del", "aria-label": "Hapus " + t.text, onclick: (e) => (e.preventDefault(), deleteTodo(t.id)) }, svg('<path d="M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14"/>')));
    return r;
  };
  g.replaceChildren(
    mk("h2", { class: "gh" }, "Belum selesai"),
    mk("div", { class: "card list" }, open.length ? open.map(row) : mk("p", { class: "empty" }, "Semua beres.")),
    done.length ? mk("h2", { class: "gh" }, "Selesai") : null,
    done.length ? mk("div", { class: "card list" }, done.map(row)) : null
  );
  const ta = $("#note-in");
  if (document.activeElement !== ta) ta.value = data().note || "";
  const nu = units().note;
  $("#note-meta").textContent = nu && nu.at > 1 ? "Terakhir diubah " + ago(nu.at) : "";
  const sn = data().snippets.filter((s) => s && !s.deleted && (s.text || s.title));
  $("#snips").replaceChildren(
    ...(sn.length
      ? sn.map((s) =>
          mk(
            "div",
            { class: "trow" },
            mk("span", { class: "tx" }, mk("b", {}, s.title || (s.text || "").split("\n")[0].slice(0, 60)), mk("small", {}, (s.text || "").slice(0, 120))),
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
  sel.replaceChildren(mk("option", { value: base }, base), ...subs.map((f) => mk("option", { value: f }, f.slice(base.length + 1))));
  sel.value = [...sel.options].some((o) => o.value === cur) ? cur : base;
}
$("#f-proj").addEventListener("change", (e) => ((projChosen = e.target.value), fillFolders()));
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
$("#send-btn").addEventListener("click", async () => {
  if (sending || !picked.length) return;
  sending = true;
  renderSend();
  const prog = $("#send-prog");
  prog.classList.remove("hidden");
  const cap = caption();
  const asFile = sendMode === "pc" || $("#f-orig").checked;
  let done = 0;
  try {
    for (let i = 0; i < picked.length; i += 10) {
      const chunk = picked.slice(i, i + 10);
      // foto biasa > 10 MB tidak diterima Telegram → kirim sebagai berkas
      const big = chunk.some((p) => p.file.size > 9.5 * 1024 * 1024);
      const files = [];
      for (const p of chunk) files.push({ name: p.file.name || `IMG_${Date.now()}.jpg`, data: await readB64(p.file) });
      const r = await invoke("lite_send", { files, caption: cap, asFile: asFile || big });
      const pend = L.get("pending", []);
      for (const m of r.msgs || []) pend.push({ msg: m, at: Date.now() });
      L.set("pending", pend.slice(-300));
      done += chunk.length;
      prog.firstElementChild.style.width = Math.round((done / picked.length) * 100) + "%";
    }
    toast(sendMode === "pc" ? "Terkirim — ada di TeCloud PC, folder Dari HP" : `${done} foto masuk TeCloud${cap ? " · " + cap : ""}`);
    picked.forEach((p) => p.url && URL.revokeObjectURL(p.url));
    picked = [];
    $("#f-cap").value = "";
  } catch (e) {
    toast(`Terkirim ${done}, gagal: ${errText(e)}`);
    picked = picked.slice(done);
  } finally {
    sending = false;
    setTimeout(() => prog.classList.add("hidden"), 800);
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
    go("home");
    sync(false);
  } catch (e) {
    toast(errText(e));
  }
}
$("#qr-scan").addEventListener("click", async () => {
  if (DEMO) return void toast("Kamera hanya ada di aplikasi HP — pakai “Tempel kode”");
  try {
    const perm = await T.core.invoke("plugin:barcode-scanner|request_permissions").catch(() => "granted");
    if (perm && perm !== "granted" && perm.camera !== "granted") return void toast("Izinkan kamera untuk scan QR");
    const r = await T.core.invoke("plugin:barcode-scanner|scan", { windowed: false, formats: ["QR_CODE"] });
    if (r && r.content) await pairWith(r.content);
  } catch (e) {
    toast("Scan dibatalkan");
  }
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

/* ---------------- Alat ---------------- */
const CATALOG = "https://raw.githubusercontent.com/123syaifudin/slide-bar/HEAD/alat/katalog.json";
async function loadCatalog() {
  if (DEMO) return L.get("catalog", null);
  try {
    const r = await fetch(CATALOG, { cache: "no-cache" });
    if (!r.ok) throw 0;
    const c = await r.json();
    L.set("catalog", { at: Date.now(), tools: (c.tools || []).map((t) => ({ id: t.id, name: t.name, desc: t.desc || t.short || "", g: t.g || "", version: t.version })) });
  } catch (_) {}
  return L.get("catalog", null);
}
let catLoaded = false;
async function renderTools() {
  const box = $("#cl-box");
  const ps = projects();
  box.replaceChildren(mk("div", { class: "card-h" }, mk("h2", {}, "Catatan Lapangan"), mk("span", { class: "muted small" }, "dari PC")));
  if (!ps.length) box.append(mk("p", { class: "empty" }, "Belum ada proyek yang tersinkron."));
  for (const p of ps) box.append(projCard(p, true));
  if (!catLoaded) {
    catLoaded = true;
    loadCatalog().then(renderTools);
  }
  const cat = L.get("catalog", null);
  const u = units();
  const list = (cat && cat.tools) || Object.keys(u).filter((k) => k.startsWith("tool#") && !u[k].d).map((k) => ({ id: k.slice(5), name: (u[k].v && u[k].v.name) || k.slice(5), desc: "" }));
  const colors = ["#c25e00", "#0062cc", "#1f7a35", "#8e3ab8", "#55555a", "#b0006a"];
  $("#tool-list").replaceChildren(
    ...(list.length
      ? list.map((t, i) => {
          const onPc = u["tool#" + t.id] && !u["tool#" + t.id].d;
          return mk(
            "div",
            { class: "tool" },
            mk("span", { class: "ab", style: `background:${colors[i % colors.length]}` }, (t.name || "?").replace(/[^A-Za-z]/g, "").slice(0, 2) || "?"),
            mk("span", { class: "tx" }, mk("b", {}, t.name), t.desc ? mk("small", {}, t.desc) : null),
            onPc ? mk("span", { class: "badge" }, "Di PC") : null
          );
        })
      : [mk("p", { class: "empty" }, "Daftar alat belum termuat. Sambungkan internet.")])
  );
}

/* ---------------- Pengaturan ---------------- */
let unpairArmed = false;
function renderSettings() {
  const box = $("#set-pair");
  const upd = L.get("upd", null);
  $("#ver").textContent = "Slide Bar Lite " + VERSION + (upd && newer(upd.v, VERSION) ? ` · versi ${upd.v} tersedia di GitHub (Releases › lite-v${upd.v})` : "");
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

/* ---------------- Pembaruan aplikasi ---------------- */
const newer = (a, b) => {
  const x = a.split(".").map(Number), y = b.split(".").map(Number);
  for (let i = 0; i < 3; i++) if ((x[i] || 0) !== (y[i] || 0)) return (x[i] || 0) > (y[i] || 0);
  return false;
};
async function checkUpdate() {
  if (DEMO) return;
  const last = L.get("updChecked", 0);
  if (Date.now() - last < 6 * 3600e3 && L.get("upd", null) === null) return;
  try {
    const r = await fetch("https://api.github.com/repos/123syaifudin/slide-bar/releases?per_page=20");
    if (!r.ok) return;
    const list = await r.json();
    const lite = list.filter((x) => /^lite-v\d/.test(x.tag_name || "") && !x.draft).map((x) => ({ v: x.tag_name.replace(/^lite-v/, ""), url: x.html_url }));
    const best = lite.sort((a, b) => (newer(a.v, b.v) ? -1 : 1))[0];
    L.set("updChecked", Date.now());
    L.set("upd", best && newer(best.v, VERSION) ? best : null);
    renderSettings();
  } catch (_) {}
}

/* ---------------- Render ---------------- */
function render(p) {
  if (p === "home") renderHome();
  else if (p === "notes") renderNotes();
  else if (p === "send") renderSend();
  else if (p === "scan") renderPages();
  else if (p === "tools") renderTools();
  else if (p === "settings") renderSettings();
}
function renderAll() {
  renderStatus();
  render(page);
}

(async function start() {
  applyTheme();
  try {
    pair = await invoke("lite_status");
  } catch (_) {
    pair = { paired: false };
  }
  renderAll();
  renderPages();
  if (pair.paired) sync(false);
  setInterval(() => document.visibilityState === "visible" && pair.paired && scheduleSync(0), 60e3);
  document.addEventListener("visibilitychange", () => document.visibilityState === "visible" && pair.paired && scheduleSync(300));
  addEventListener("online", () => pair.paired && scheduleSync(500));
  setInterval(renderStatus, 30e3);
  checkUpdate();
})();
