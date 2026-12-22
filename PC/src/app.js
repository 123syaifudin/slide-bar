"use strict";
/* =========================================================
   DeckCraft — jendela bar
   ========================================================= */

const { Store, invoke, listen, settings, applyTheme, uid, esc, $, $$, el, toast, flip, TOOLS, toolOrder, toolIcon, Timer, fmtRemind, DEMO, T } = SB;
const KINDS = ["app", "folder", "file"];
const SIZES = { v: { s: 280, m: 320, l: 380 }, h: { s: 120, m: 144, l: 168 } };
function thickness(s) {
  const h = s.side === "taskbar";
  const custom = h ? s.thickH : s.thickV;
  return Number(custom) || SIZES[h ? "h" : "v"][s.size] || (h ? 144 : 320);
}

const iconCache = new Map();
let missing = new Set();
let applied = null; // pengaturan terakhir yang sudah diterapkan

/* ---------------- Pengaturan tampilan ---------------- */

function applySettings() {
  const s = settings();
  const prev = applied;
  applied = s;

  document.body.className = `side-${s.side} size-${s.size}${Number(s.toolRows) === 2 ? " tools-2" : ""}`;
  document.body.style.setProperty("--is", (Math.max(60, Math.min(140, Number(s.iconScale) || 100)) / 100).toFixed(2));
  applyTheme(s);

  const w = s.widgets;
  $("#w-cal").classList.toggle("hidden", !w.cal);
  $("#w-todo").classList.toggle("hidden", !w.todo);
  $("#w-sys").classList.toggle("hidden", !w.sys);
  $("#w-note").classList.toggle("hidden", !w.note);
  if (!w.media) $("#w-media").classList.add("hidden");
  $("#g-widgets").classList.toggle("hidden", !w.cal && !w.sys && !w.note && !w.todo && !w.media);
  const lone = w.sys !== w.note; // hanya salah satu → lebar penuh (mode vertikal)
  $("#w-sys").style.gridColumn = lone ? "1 / -1" : "";
  $("#w-note").style.gridColumn = lone ? "1 / -1" : "";

  if (prev) {
    if (prev.side !== s.side || prev.reserve !== s.reserve || thickness(prev) !== thickness(s)) {
      invoke("set_dock", { side: s.side, reserve: s.reserve, size: thickness(s) }).catch(() => {});
      if (prev.side !== s.side) playEnter();
    }
    if (prev.blur !== s.blur && !ecoOn) invoke("set_blur", { enabled: s.blur }).catch(() => {});
    if (prev.eco !== s.eco) invoke("battery_status").catch(() => null).then(applyEco);
  }
  if (prev) {
    const dk = (x) => JSON.stringify([x.dock.enabled, x.dock.mode, x.dock.pos]);
    if (dk(prev) !== dk(s)) invoke("dock_config", { enabled: !!s.dock.enabled, autohide: s.dock.mode !== "always", pos: s.dock.pos }).catch(() => {});
  }
  requestAnimationFrame(layoutLists);
  if (!prev || prev.tools !== s.tools || JSON.stringify(prev.tools) !== JSON.stringify(s.tools)) renderTools();
  if (!prev || prev.calHijri !== s.calHijri || prev.calPasaran !== s.calPasaran) renderCalendar();
  requestAnimationFrame(updateFade);
}

/* ---------------- Animasi masuk / keluar ---------------- */

function playEnter() {
  const bar = $("#bar");
  bar.classList.remove("leave", "enter");
  void bar.offsetWidth;
  bar.classList.add("enter");
  setTimeout(() => bar.classList.remove("enter"), 900);
}
listen("bar-show", playEnter);
listen("bar-hide", () => {
  const bar = $("#bar");
  bar.classList.remove("enter");
  bar.classList.add("leave");
  setTimeout(() => bar.classList.remove("leave"), 600);
});

/* ---------------- Jam & kalender ---------------- */

const fmtTime = new Intl.DateTimeFormat(SB.locale(), { hour: "2-digit", minute: "2-digit" });
const fmtDate = new Intl.DateTimeFormat(SB.locale(), { weekday: "long", day: "numeric", month: "long" });
let lastDay = -1;

function tick() {
  const now = new Date();
  $("#time").textContent = fmtTime.format(now);
  $("#date").textContent = fmtDate.format(now);
  if (now.getDate() !== lastDay) {
    const firstRun = lastDay === -1;
    lastDay = now.getDate();
    if (!firstRun) {
      // hari berganti: kalender ikut pindah ke hari ini
      Object.assign(calView, { y: now.getFullYear(), m: now.getMonth(), selected: now });
    }
    renderCalendar();
  }
  renderTimerPill();
}

/* Kalender lengkap: navigasi bulan, libur nasional, Hijriah, pasaran Jawa, tugas per tanggal */
const calView = { y: new Date().getFullYear(), m: new Date().getMonth(), selected: new Date() };
let showDay = false;

function renderCalendar() {
  const box = $("#w-cal");
  if (!box) return;
  const s = settings();
  const now = new Date();
  if (!box.querySelector(".calx")) {
    box.innerHTML = `<div class="cal-full"><div class="calx" id="calx"></div><div id="cx-day"></div></div><div class="cal-mini" id="cal-mini" title="Buka kalender"></div>`;
    $("#cal-mini").addEventListener("click", () => openTool("calendar", $("#w-cal")));
  }
  const todos = Store.get("todos", []);
  Cal.render($("#calx"), calView, {
    hijri: s.calHijri !== false,
    pasaran: s.calPasaran !== false,
    marks: Cal.marksFor(todos),
    onChange: (v) => {
      Object.assign(calView, v);
      renderCalendar();
    },
    onSelect: (d) => {
      const same = calView.selected && Cal.key(calView.selected) === Cal.key(d);
      calView.selected = d;
      showDay = same ? !showDay : true;
      renderCalendar();
    },
  });
  renderDay();
  const wd = new Intl.DateTimeFormat(SB.locale(), { weekday: "long" }).format(now);
  const month = Cal.MONTHS[now.getMonth()];
  $("#cal-mini").innerHTML = `<span class="m-wd">${wd}</span><span class="m-d">${now.getDate()}</span><span class="m-m">${s.calPasaran !== false ? Cal.pasaran(now) + " · " : ""}${month.slice(0, 3)}</span>`;
}

function renderDay() {
  const box = $("#cx-day");
  const d = calView.selected;
  if (!showDay || !d) {
    box.replaceChildren();
    return;
  }
  const s = settings();
  const k = Cal.key(d);
  const hol = Cal.holiday(d);
  const list = Cal.todosOn(Store.get("todos", []), k);
  let h = `<div class="cx-day"><div class="cxd-h"><b>${Cal.longDate(d)}</b><span>${esc(Cal.subLine(d, { hijri: s.calHijri !== false, pasaran: s.calPasaran !== false }))}</span></div>`;
  if (hol) h += `<span class="cxd-hol ${hol.type === "cuti" ? "cuti" : ""}">${hol.type === "cuti" ? "🏖️ " : "🎉 "}${esc(hol.name)}</span>`;
  h += `<div class="cxd-list">`;
  if (!list.length) h += `<div class="cxd-empty">Tidak ada tugas di tanggal ini.</div>`;
  for (const t of list)
    h += `<div class="cxd-item${t.done ? " done" : ""}" data-id="${t.id}"><button class="check${t.done ? " on" : ""}">${CHECK_SVG}</button><span data-raw>${esc(t.text)}</span>${t.remindAt && !t.done ? `<em>🔔 ${esc(new Date(t.remindAt).toLocaleTimeString(SB.locale(), { hour: "2-digit", minute: "2-digit" }))}</em>` : ""}</div>`;
  h += `</div><form class="cxd-add"><span>+</span><input placeholder="Tambah tugas untuk ${d.getDate()} ${Cal.MONTHS[d.getMonth()].slice(0, 3)}…" maxlength="300" /></form>`;
  if (s.calHijri !== false) h += `<div class="hijri-note">Tanggal Hijriah adalah perkiraan; penetapan resmi Kemenag bisa berbeda ±1 hari.</div>`;
  box.innerHTML = h + `</div>`;
  box.querySelectorAll(".cxd-item .check").forEach((c) =>
    c.addEventListener("click", () => {
      const id = c.closest(".cxd-item").dataset.id;
      const t = Store.get("todos", []).find((x) => x.id === id);
      if (t) updateTodo(id, { done: !t.done, doneAt: t.done ? 0 : Date.now() });
    })
  );
  box.querySelector("form").addEventListener("submit", (e) => {
    e.preventDefault();
    const input = e.target.querySelector("input");
    const v = input.value.trim();
    if (!v) return;
    const p = SB.parseReminder(v);
    let at = p.at;
    // jam yang ditulis ("jam 3 sore") dipakai pada tanggal yang dipilih
    if (at) {
      const t = new Date(at);
      at = new Date(d.getFullYear(), d.getMonth(), d.getDate(), t.getHours(), t.getMinutes()).getTime();
      if (at < Date.now()) at = null;
    }
    const all = Store.get("todos", []);
    all.unshift({ id: uid(), text: p.text, done: false, due: k, ...(at ? { remindAt: at } : {}), createdAt: Date.now(), updatedAt: Date.now() });
    Store.set("todos", all);
    toast("Tugas ditambahkan untuk " + d.getDate() + " " + Cal.MONTHS[d.getMonth()]);
  });
}

/* ---------------- Widget sistem ---------------- */

const RING = 113.1;
function setRing(node, pct) {
  const p = Math.max(0, Math.min(100, pct || 0));
  node.querySelector(".val").style.strokeDashoffset = RING - (RING * p) / 100;
  node.querySelector(".ring-num").textContent = Math.round(p);
}
async function updateStats() {
  if (!settings().widgets.sys || document.hidden) return;
  try {
    const s = await invoke("system_stats");
    setRing($("#ring-cpu"), s.cpu);
    setRing($("#ring-ram"), s.mem_total ? (s.mem_used / s.mem_total) * 100 : 0);
  } catch (_) {}
}
/* Memori & CPU yang dipakai DeckCraft sendiri */
const mb = (b) => (b >= 1e9 ? (b / 1e9).toFixed(2).replace(".", SB.DEC) + " GB" : Math.round(b / 1e6) + " MB");
async function updateUsage() {
  if (!settings().widgets.sys || document.hidden) return;
  try {
    const u = await invoke("app_usage");
    $("#sb-mem").textContent = "DeckCraft · " + mb(u.total);
    $("#sb-use").title = `DeckCraft memakai ${mb(u.total)} memori dan ${u.cpu.toFixed(1).replace(".", SB.DEC)}% CPU — klik untuk rincian`;
    $("#sb-detail").innerHTML = `<div><span>Aplikasi inti</span><b>${mb(u.core)}</b></div><div><span>Tampilan (WebView2)</span><b>${mb(u.view)}</b></div><div><span>Jumlah proses</span><b>${u.processes}</b></div><div><span>CPU</span><b>${u.cpu.toFixed(1).replace(".", SB.DEC)}%</b></div>`;
  } catch (_) {}
}
// Klik lingkaran RAM/CPU: lihat aplikasi apa yang membuat laptop berat
for (const id of ["ring-ram", "ring-cpu"]) {
  const r = document.getElementById(id);
  if (!r) continue;
  r.style.cursor = "pointer";
  r.title = "Lihat aplikasi yang paling berat";
  r.addEventListener("click", () => {
    Store.set("careTab", { tab: "apps", at: Date.now() });
    openTool("care", r);
  });
}
$("#sb-use").addEventListener("click", (e) => {
  e.stopPropagation();
  $("#sb-detail").classList.toggle("hidden");
});

async function initBattery() {
  // Dibaca langsung dari Windows: bacaan baterai versi browser sering salah ("0%").
  const show = async () => {
    let b = null;
    try {
      b = await invoke("battery_status");
    } catch (_) {}
    applyEco(b);
    Otomasi.battery(b);
    if (!b) return $("#battery").classList.add("hidden"); // PC tanpa baterai
    const pct = Math.round(b.level);
    $("#battery").classList.remove("hidden");
    $("#bat-text").textContent = pct + "%" + (b.charging ? " ⚡" : "");
    $("#bat-fill").style.width = pct + "%";
    $("#bat-fill").classList.toggle("low", pct <= 20 && !b.charging);
  };
  await show();
  setInterval(show, 30000);
}

/* ---------------- Alat ---------------- */

function renderTools() {
  const box = $("#tools");
  if (!box) return;
  box.replaceChildren();
  const shown = toolOrder().filter((x) => x.on);
  box.style.setProperty("--tcols", Math.max(1, Math.ceil(shown.length / 2)));
  for (const t of shown) {
    const b = el("button", "tool", `${toolIcon(t, 44)}<span class="lbl">${t.short}</span>`);
    b.dataset.tool = t.id;
    b.title = t.name;
    b.addEventListener("click", () => (t.window ? invoke("open_search").catch(() => {}) : openTool(t.id, b)));
    // tombol tutup seperti ikon aplikasi: alat disembunyikan dari bar (dipasang lagi lewat tombol + di judul Alat)
    const x = el("button", "unpin tool-x", MINUS_SVG);
    x.title = "Sembunyikan dari bar";
    x.addEventListener("click", (e) => {
      e.stopPropagation();
      setToolOn(t.id, false);
    });
    b.append(x);
    box.append(b);
  }
  renderBadges();
}

function setToolOn(id, on) {
  const arr = toolOrder().map((t) => ({ id: t.id, on: t.id === id ? on : t.on }));
  SB.patchSettings({ tools: arr });
}

function openTool(tool, anchor) {
  const r = (anchor || $(`[data-tool="${tool}"]`) || $("#tools")).getBoundingClientRect();
  invoke("open_panel", { tool, ax: r.left + r.width / 2, ay: r.top + r.height / 2 }).catch((e) => toast("Gagal membuka: " + e));
}

function renderBadges() {
  // lencana angka alat Shop (SBX.badge) — hanya jumlah pemberitahuan
  for (const [id, n] of Object.entries(Store.get("badges", {}) || {})) if (id.startsWith("x-")) setBadge(id, +n || 0);
  setBadge("lan", Object.values(Store.get("lanUnread", {})).reduce((a, b) => a + (b || 0), 0));
  setBadge("phone", Store.get("phoneUnread", 0) || 0);
  setBadge("store", Store.get("shopUpdates", 0) || 0);
  const n = Store.get("todos", []).filter((t) => !t.done && !t.deleted).length;
  const btn = $('[data-tool="todo"]');
  if (!btn) return;
  let b = btn.querySelector(".badge");
  if (n > 0) {
    if (!b) {
      b = el("span", "badge");
      btn.append(b);
    }
    b.textContent = n > 99 ? "99+" : n;
  } else if (b) b.remove();
}

function setBadge(tool, n) {
  const btn = $(`[data-tool="${tool}"]`);
  if (!btn) return;
  let b = btn.querySelector(".badge");
  if (n > 0) {
    if (!b) btn.append((b = el("span", "badge")));
    b.textContent = n > 99 ? "99+" : n;
  } else if (b) b.remove();
}

/* ---------------- Berbagi di jaringan: pesan & file masuk ---------------- */

const fmtBytes = (b) => (b >= 1e9 ? (b / 1e9).toFixed(1).replace(".", SB.DEC) + " GB" : b >= 1e6 ? (b / 1e6).toFixed(1).replace(".", SB.DEC) + " MB" : Math.max(1, Math.round(b / 1e3)) + " KB");
function lanPush(peer, name, msg) {
  const all = Store.get("lanChats", {});
  const c = all[peer] || { name, msgs: [] };
  c.name = name || c.name;
  c.msgs.push(msg);
  if (c.msgs.length > 300) c.msgs = c.msgs.slice(-300);
  all[peer] = c;
  Store.set("lanChats", all);
}
function lanUpdate(tid, patch) {
  const all = Store.get("lanChats", {});
  for (const k of Object.keys(all)) {
    const m = all[k].msgs.find((x) => x.tid === tid);
    if (m) {
      Object.assign(m, patch);
      Store.set("lanChats", all);
      return true;
    }
  }
  return false;
}
function lanUnread(peer) {
  if (Store.get("lanOpen", null) === peer) return;
  const u = Store.get("lanUnread", {});
  u[peer] = (u[peer] || 0) + 1;
  Store.set("lanUnread", u);
}
function openLan(peer) {
  Store.set("lanOpenReq", { peer, at: Date.now() });
  openTool("lan");
}
function dropBanner(wid) {
  if (curBanner && curBanner.wid === wid) hideBanner();
  for (let i = bannerQueue.length - 1; i >= 0; i--) if (bannerQueue[i].wid === wid) bannerQueue.splice(i, 1);
}
/* Pengirim tepercaya: sudah pernah diizinkan, atau anggota grup yang sama → file diterima tanpa bertanya lagi */
function lanTrusted(id) {
  const c = Store.get("lan", {}) || {};
  return (c.trusted || []).some((x) => x.id === id) || (c.groups || []).some((g) => (g.members || []).some((m) => m.id === id));
}
function lanRemember(id, name) {
  const c = Store.get("lan", {}) || {};
  if (c.rememberSenders === false || lanTrusted(id)) return;
  Store.set("lan", { ...c, trusted: [...(c.trusted || []), { id, name }] });
}
listen("lan-chat", (m) => {
  // pesan grup masuk ke utas grupnya sendiri; sebutkan pengirimnya
  const gk = m.group && m.group.id ? "g:" + m.group.id : null;
  const key = gk || m.from.id;
  const cc = Store.get("lan", {}) || {};
  if (gk && !(cc.groups || []).some((g) => g.id === m.group.id)) {
    // grup belum ada di komputer ini → tetap tampil di obrolan pengirim
    lanPush(m.from.id, m.from.name, { id: uid(), me: false, text: `[${m.group.name}] ${m.text}`, at: m.at });
    if (Store.get("lanOpen", null) !== m.from.id) lanUnread(m.from.id);
    return;
  }
  lanPush(key, gk ? m.group.name : m.from.name, { id: uid(), me: false, text: m.text, at: m.at, from: gk ? m.from.name : undefined });
  if (Store.get("lanOpen", null) === key) return;
  lanUnread(key);
  showBanner({ src: "lan", icon: "💬", title: gk ? `${m.group.name} · ${m.from.name}` : m.from.name, sub: m.text, go: ["Balas", () => openLan(key)], close: ["Tutup"] });
});
listen("lan-offer", (o) => {
  const names = o.files.slice(0, 2).map((f) => f.name).join(", ") + (o.files.length > 2 ? ` +${o.files.length - 2} lainnya` : "");
  lanPush(o.from.id, o.from.name, { id: uid(), tid: o.tid, me: false, kind: "file", files: o.files, total: o.total, state: "offer", at: Date.now() });
  lanUnread(o.from.id);
  if (lanTrusted(o.from.id)) {
    // sudah diizinkan sebelumnya / sesama anggota grup → langsung terima
    invoke("lan_answer", { wid: o.wid, answer: "yes" });
    lanUpdate(o.tid, { state: "receiving" });
    return;
  }
  showBanner({
    src: "lan",
    ask: true,
    wid: o.wid,
    icon: "📥",
    title: `${o.from.name} mengirim ${o.files.length} file (${fmtBytes(o.total)})`,
    sub: names,
    go: ["Terima", () => (invoke("lan_answer", { wid: o.wid, answer: "yes" }), lanRemember(o.from.id, o.from.name), lanUpdate(o.tid, { state: "receiving" }))],
    close: ["Tolak", () => (invoke("lan_answer", { wid: o.wid, answer: "no" }), lanUpdate(o.tid, { state: "rejected" }))],
  });
});
listen("lan-access", (a) => {
  // anggota grup yang sama boleh membuka folder bersama tanpa bertanya lagi
  const gm = ((Store.get("lan", {}) || {}).groups || []).some((g) => (g.members || []).some((m) => m.id === a.from.id));
  if (gm) return void invoke("lan_answer", { wid: a.wid, answer: "once" });
  showBanner({
    src: "lan",
    ask: true,
    wid: a.wid,
    icon: "🔐",
    title: `${a.from.name} ingin membuka folder bersama`,
    sub: "Izinkan selama DeckCraft terbuka? (Bisa diatur “selalu” di alat Berbagi)",
    go: ["Izinkan", () => invoke("lan_answer", { wid: a.wid, answer: "once" })],
    close: ["Tolak", () => invoke("lan_answer", { wid: a.wid, answer: "no" })],
  });
});
listen("lan-keychange", (k) =>
  showBanner({ src: "lan", icon: "🔐", title: `Kunci keamanan ${k.name} berubah`, sub: "Sambungan ditahan. Cocokkan kode keamanannya dulu.", go: ["Periksa", () => openLan(k.id)], close: ["Tutup"] }));
listen("lan-asked", ({ wid }) => dropBanner(wid));
listen("lan-received", (r) => {
  if (!lanUpdate(r.tid, { state: "received", paths: r.files })) lanPush(r.from.id, r.from.name, { id: uid(), tid: r.tid, me: false, kind: "file", files: r.files.map((p) => ({ name: p.split(/[\\/]/).pop() })), paths: r.files, total: r.total, state: "received", at: Date.now() });
  showBanner({ src: "lan", icon: "✅", title: `${r.files.length} file diterima dari ${r.from.name}`, sub: "Tersimpan di Downloads › Slide Bar", go: ["Buka folder", () => invoke("open_item", { path: r.folder })], close: ["Tutup"] });
});
/* ---------------- Alat tambahan diperbarui otomatis ---------------- */
listen("ext-updated", (u) => {
  const clean = (x) => String(x || "").replace(/[<>&]/g, "");
  showBanner({ src: "shop", icon: "✨", title: `${clean(u.name)} diperbarui ke ${clean(u.version)}`, sub: clean(u.notes) || "Pembaruan otomatis dari Toko Alat", go: ["Buka", () => openTool("x-" + u.id)], close: ["Tutup"] });
});

/* ---------------- Sambung HP: file & teks dari HP ---------------- */

listen("phone-batch", (b) => {
  if (!b.count) return;
  Store.set("phoneUnread", (Store.get("phoneUnread", 0) || 0) + b.count);
  const more = b.count > b.names.length ? ` +${b.count - b.names.length} lainnya` : "";
  showBanner({
    src: "hp",
    icon: "📱",
    title: b.count === 1 ? `File dari ${b.device}` : `${b.count} file dari ${b.device}`,
    sub: b.names.join(", ") + more,
    go: ["Buka folder", () => invoke("open_item", { path: b.folder })],
    close: ["Lihat", () => openTool("phone")],
  });
});
listen("phone-clip", (c) => {
  Store.set("phoneClipLast", { text: c.text, device: c.device, at: c.at });
  const sub = c.text.length > 90 ? c.text.slice(0, 90) + "…" : c.text;
  if (c.copied) showBanner({ src: "hp", icon: "📋", title: `Teks dari ${c.device} sudah disalin`, sub: sub + "  —  tinggal Ctrl+V", close: ["Tutup"] });
  else showBanner({ src: "hp", icon: "📋", title: `Teks dari ${c.device}`, sub, go: ["Salin", () => invoke("copy_text", { text: c.text })], close: ["Tutup"] });
});
listen("phone-device", (d) => {
  if (Store.get("phoneSeenDev", null) === d.id) return; // sudah pernah diberi tahu
  Store.set("phoneSeenDev", d.id);
  showBanner({ src: "hp", icon: "📱", title: `${d.name} tersambung`, sub: "Kirim foto & file dari HP sekarang bisa langsung masuk laptop", close: ["Oke"] });
});

listen("lan-done", (d) => {
  if (d.dir === "out") lanUpdate(d.tid, { state: d.ok ? "sent" : d.declined ? "declined" : "failed", error: d.error || null });
  if (d.dir === "in" && !d.ok) lanUpdate(d.tid, { state: "failed" });
});

/* ---------------- Pembaruan otomatis ---------------- */

/* Kotak kecil dekat jam: GitHub · pembaruan · versi */
function renderRelbox() {
  const u = Store.get("updateInfo", null);
  const has = !!(u && u.available);
  const upd = $("#rb-upd");
  upd.classList.toggle("has", has);
  upd.title = has ? `DeckCraft ${u.version} tersedia — klik untuk memperbarui` : "Periksa pembaruan";
  const ver = $("#rb-ver");
  ver.textContent = "v" + SB.APP_INFO.version;
  ver.classList.toggle("new", has);
  ver.title = has ? `Versi baru ${u.version} tersedia · lihat catatan` : "Lihat catatan pembaruan";
}
/* Tautan komunitas: isi `APP_INFO.links` di common.js (atau settings.links) — kosong = tombol memberi tahu */
for (const [id, key, label] of [["#rb-tg", "telegram", "Telegram"], ["#rb-dc", "discord", "Discord"]])
  $(id).addEventListener("click", () => {
    const url = String(((settings().links || {})[key]) || (SB.APP_INFO.links || {})[key] || "").trim();
    if (!/^https:\/\//i.test(url)) return toast(`Tautan grup ${label} belum diisi`);
    invoke("open_item", { path: url }).catch(() => toast("Tidak bisa membuka browser"));
  });
$("#rb-gh").addEventListener("click", () => invoke("open_item", { path: "https://github.com/123syaifudin/slide-bar" }).catch(() => toast("Tidak bisa membuka browser")));
$("#rb-ver").addEventListener("click", () => openTool("update", $("#rb-ver")));
$("#tools-add").addEventListener("click", (e) => (e.stopPropagation(), openTool("alat", e.currentTarget)));
$("#rb-upd").addEventListener("click", async () => {
  const btn = $("#rb-upd");
  const u = Store.get("updateInfo", null);
  if (u && u.available) return openTool("update", btn);
  btn.classList.add("spin");
  try {
    const r = await invoke("update_check");
    Store.set("updateInfo", { ...r, checkedAt: Date.now() });
    if (r.available) openTool("update", btn);
    else toast(`DeckCraft ${SB.APP_INFO.version} sudah versi terbaru`);
  } catch (e) {
    toast(String(e));
  }
  setTimeout(() => btn.classList.remove("spin"), 400);
});
Store.on("updateInfo", renderRelbox);

async function autoUpdateCheck() {
  const u = settings().update || {};
  if (u.auto === false) return;
  try {
    const r = await invoke("update_check");
    Store.set("updateInfo", { ...r, checkedAt: Date.now() });
    SB.patchSettings({ update: { ...(settings().update || {}), lastCheck: Date.now() } });
    if (!r.available || (settings().update || {}).skip === r.version) return;
    showBanner({
      src: "update",
      icon: "✨",
      title: `DeckCraft ${r.version} tersedia`,
      sub: (r.notes || "Pembaruan siap dipasang").split("\n")[0].slice(0, 90),
      go: [
        "Perbarui",
        () => {
          toast("Mengunduh pembaruan…");
          invoke("update_install").catch((e) => toast(String(e)));
        },
      ],
      close: ["Nanti", () => SB.patchSettings({ update: { ...(settings().update || {}), skip: r.version } })],
    });
  } catch (_) {}
}
setTimeout(autoUpdateCheck, 25000);
setInterval(autoUpdateCheck, 6 * 3600e3);

/* ---------------- Widget tugas ---------------- */

const CHECK_SVG = '<svg viewBox="0 0 12 12"><path d="M2.5 6.2l2.3 2.3L9.5 3.6"/></svg>';

function renderTodoWidget() {
  const list = $("#tw-list");
  const todos = Store.get("todos", []).filter((t) => !t.deleted);
  const open = todos.filter((t) => !t.done);
  $("#tw-count").textContent = open.length ? `${open.length} tersisa` : "";
  flip(list, () => {
    list.replaceChildren();
    if (!open.length) {
      list.append(el("div", "tw-empty", todos.length ? "Semua selesai 🎉" : "Belum ada tugas. Klik untuk menambah."));
      return;
    }
    const max = settings().side === "taskbar" ? 3 : 5;
    for (const t of open.slice(0, max)) {
      const row = el("div", "tw-item");
      row.dataset.key = t.id;
      const c = el("button", "check", CHECK_SVG);
      c.title = "Tandai selesai";
      c.addEventListener("click", (e) => {
        e.stopPropagation();
        completeTodo(t.id, row);
      });
      const s = el("span");
      s.textContent = t.text; s.dataset.raw = "";
      s.dataset.raw = "";
      row.append(c, s);
      if (t.remindAt) {
        const b = el("span", "tw-bell" + (t.remindAt < Date.now() ? " late" : ""), "🔔 " + esc(fmtRemind(t.remindAt)));
        row.append(b);
      }
      row.addEventListener("click", () => openTool("todo"));
      list.append(row);
    }
    if (open.length > max) list.append(el("div", "tw-more", `+${open.length - max} lainnya`));
  });
}

function completeTodo(id, row) {
  row.classList.add("done");
  setTimeout(() => {
    const todos = Store.get("todos", []);
    const t = todos.find((x) => x.id === id);
    if (!t) return;
    t.done = true;
    t.doneAt = t.updatedAt = Date.now();
    Store.set("todos", todos);
  }, 550);
}

$("#tw-open").addEventListener("click", () => openTool("todo"));

/* ---------------- Pil timer fokus ---------------- */

function renderTimerPill() {
  const pill = $("#timer-pill");
  const t = Timer.get();
  const active = t.running || (t.remaining > 0 && t.remaining < t.duration);
  pill.classList.toggle("hidden", !active);
  if (!active) return;
  pill.classList.toggle("paused", !t.running);
  pill.classList.toggle("break", t.mode !== "focus");
  $("#tp-text").textContent = (t.running ? "" : "⏸ ") + Timer.fmt(Timer.left(t));
}
$("#timer-pill").addEventListener("click", () => openTool("focus", $("#timer-pill")));

listen("timer-done", () => {
  const t = Timer.get();
  if (!t.running) return; // sudah ditangani / dibatalkan
  const info = Timer.finish();
  const breakNext = info.next !== "focus";
  showBanner({
    src: "fokus",
    icon: breakNext ? "☕️" : "🍅",
    title: info.was === "focus" ? "Sesi fokus selesai! 🎉" : "Istirahat selesai",
    sub: breakNext ? `Waktunya ${info.next === "long" ? "istirahat panjang" : "istirahat"} ${info.minutes} menit.` : `Siap fokus lagi ${info.minutes} menit?`,
    go: [breakNext ? "Istirahat" : "Mulai fokus", () => Timer.start()],
    close: ["Nanti", () => {}],
  });
});

const bannerQueue = [];
let bannerTimer;
let curBanner = null;
/* Notifikasi Windows: tampil di atas jendela apa pun dan ikut Pusat Notifikasi Windows.
   Diklik = tombol utamanya dijalankan. `src` = sumber (bisa dimatikan satu per satu di Pengaturan). */
const osActs = new Map();
async function osNotify(b) {
  const n = settings().notif;
  if (!n.on || (n.off || []).includes(b.src)) return false;
  const id = uid();
  if (b.go) osActs.set(id, b);
  if (osActs.size > 20) osActs.delete(osActs.keys().next().value);
  return invoke("notify_show", { title: `${b.icon || ""} ${SB.tr(b.title)}`.trim(), body: SB.tr(b.sub || ""), sound: !!n.sound, long: !!n.long, dnd: n.dnd !== false, data: { id } }).catch(() => false);
}
listen("notify-click", (d) => {
  if (d && d.tool) return invoke("open_panel", { tool: d.tool, ax: 0, ay: 300 }).catch(() => {});
  const b = osActs.get(d && d.id);
  invoke("show_bar").catch(() => {});
  if (!b) return;
  osActs.delete(d.id);
  // jawaban ya/tidak (terima file, izin folder) tidak dijalankan dari klik sembarang: tampilkan spanduknya
  if (b.ask) return;
  if (curBanner === b) hideBanner();
  if (b.go) b.go[1]();
});
function showBanner(b) {
  if (!b._logged) {
    // simpan di Pusat notifikasi (hanya perangkat ini, tidak disinkronkan)
    b._logged = true;
    try {
      const log = Store.get("notifLog", []);
      log.unshift({ icon: b.icon || "", title: String(b.title || "").slice(0, 120), sub: String(b.sub || "").slice(0, 160), at: Date.now(), src: b.src || "" });
      Store.set("notifLog", log.slice(0, 60));
    } catch (_) {}
    osNotify(b);
    // sumber yang dimatikan tidak menumpuk di bilah; permintaan yang butuh jawaban tetap tampil
    if (!b.ask && (settings().notif.off || []).includes(b.src)) return;
  }
  if ($("#banner").classList.contains("on")) {
    // jangan menumpuk: pesan dari sumber dan judul yang sama saling menggantikan, antrean maks. 4
    const same = bannerQueue.findIndex((x) => !x.ask && x.src === b.src && x.title === b.title);
    if (same >= 0) bannerQueue.splice(same, 1);
    if (bannerQueue.length >= 4) { const old = bannerQueue.findIndex((x) => !x.ask); if (old >= 0) bannerQueue.splice(old, 1); }
    bannerQueue.push(b);
    return;
  }
  curBanner = b;
  $("#bn-ic").textContent = b.icon || "⏰";
  $("#bn-title").textContent = b.title;
  $("#bn-sub").textContent = b.sub || "";
  $("#bn-go").hidden = !b.go;
  $("#bn-go").textContent = b.go ? b.go[0] : "";
  $("#bn-close").textContent = (b.close || ["Tutup"])[0];
  $("#bn-go").onclick = () => {
    hideBanner();
    if (b.go) b.go[1]();
  };
  $("#bn-close").onclick = () => {
    hideBanner();
    if (b.close && b.close[1]) b.close[1]();
  };
  $("#banner").classList.add("on");
  clearTimeout(bannerTimer);
  bannerTimer = setTimeout(hideBanner, b.ask ? 120000 : b.go ? 20000 : 7000);
}
function hideBanner() {
  curBanner = null;
  $("#banner").classList.remove("on");
  if (bannerQueue.length) setTimeout(() => showBanner(bannerQueue.shift()), 450);
}

/* ---------------- Pengingat to-do ---------------- */

function scheduleReminders() {
  const list = Store.get("todos", [])
    .filter((t) => t.remindAt && !t.done && !t.deleted && !t.reminded)
    .map((t) => ({ id: t.id, at: t.remindAt, title: t.text }));
  invoke("set_reminders", { list }).catch(() => {});
}

function updateTodo(id, patch) {
  const list = Store.get("todos", []);
  const t = list.find((x) => x.id === id);
  if (!t) return;
  Object.assign(t, patch, { updatedAt: Date.now() });
  Store.set("todos", list);
}

function remindBanner(id, title, late) {
  showBanner({
    src: "ingat",
    icon: "🔔",
    title: late ? "Pengingat terlewat" : "Pengingat",
    sub: title,
    go: ["Selesai ✓", () => updateTodo(id, { done: true, doneAt: Date.now(), reminded: true })],
    close: ["Tunda 10 mnt", () => updateTodo(id, { remindAt: Date.now() + 10 * 60e3, reminded: false })],
  });
}

listen("reminder-due", (r) => {
  const t = Store.get("todos", []).find((x) => x.id === r.id);
  if (!t || t.done || t.deleted || t.reminded) return;
  updateTodo(r.id, { reminded: true });
  remindBanner(r.id, t.text, false);
});

/* ---------------- LiteCap (pintasan keyboard) ---------------- */

const stamp = () => { const d = new Date(), p = (n) => String(n).padStart(2, "0"); return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}.${p(d.getMinutes())}.${p(d.getSeconds())}`; };
async function capture(mode) {
  try {
    const r = await invoke("cap_start", { mode, stamp: stamp() });
    if (r && r.path) capResult(r);
  } catch (e) {
    toast(String(e));
  }
}
/** Teks dari layar diserahkan ke Asisten (diminta dari sana, atau dari tombol di spanduk). */
function askAi(text, prompt) {
  Store.set("aiPending", { at: Date.now(), text, prompt: prompt || "" });
  invoke("open_panel", { tool: "asisten", ax: settings().side === "left" ? 0 : screen.width, ay: 240 }).catch((e) => toast(String(e)));
}
function capResult(r) {
  if (r.text !== undefined) {
    const w = Store.get("aiScreen", null);
    if (w) Store.set("aiScreen", null);
    if (w && Date.now() - w.at < 180e3) return askAi(r.text, w.prompt);
    const ai = (settings().ai || {}).model ? { go: ["Tanya Asisten", () => askAi(r.text)] } : {};
    return showBanner({ src: "cap", icon: "🔤", title: "Teks dari layar sudah disalin", sub: r.text.replace(/\s+/g, " ").slice(0, 140), ...ai, close: ["Tutup"] });
  }
  showBanner({ src: "cap", icon: "📸", title: r.video ? "Rekaman layar tersimpan" : "Tangkapan layar disalin", sub: r.path ? r.path.split(/[\\/]/).pop() : `${r.w} × ${r.h}`, ...(r.path ? { go: ["Buka", () => invoke("open_item", { path: r.path })] } : {}), close: ["Tutup"] });
}
listen("cap-key", (mode) => capture(mode));
Store.on("capResult", (r) => r && Date.now() - (r.at || 0) < 8000 && (r.error ? toast(r.error) : capResult(r)));

/* ---------------- Mode hemat ---------------- */

let ecoOn = false;
function applyEco(bat) {
  const s = settings();
  const low = bat && !bat.charging && !bat.ac && bat.level <= 25;
  const on = s.eco === "on" || (s.eco !== "off" && !!low);
  if (on === ecoOn) return;
  ecoOn = on;
  document.body.classList.toggle("eco", on);
  // kaca buram adalah efek yang paling memakai GPU; pengaturan pengguna sendiri tidak diubah
  invoke("set_blur", { enabled: on ? false : s.blur }).catch(() => {});
}
/** Jalankan `fn` berkala hanya saat bilah terlihat; empat kali lebih jarang di mode hemat. */
function every(ms, fn) {
  let n = 0;
  setInterval(() => {
    if (document.hidden) return;
    if (ecoOn && n++ % 4) return;
    fn();
  }, ms);
}

/* ---------------- Widget musik ---------------- */

const PLAY_SVG = '<svg viewBox="0 0 24 24"><path d="M7 4.5v15l12.5-7.5z"/></svg>';
const PAUSE_SVG = '<svg viewBox="0 0 24 24"><path d="M6.5 4.5h4v15h-4zM13.5 4.5h4v15h-4z"/></svg>';
let mediaKey = "";
async function updateMedia() {
  const card = $("#w-media");
  if (!settings().widgets.media || document.hidden) return;
  let m = null;
  try {
    m = await invoke("media_info", { withThumb: false });
  } catch (_) {}
  const has = m && (m.title || m.artist);
  card.classList.toggle("hidden", !has);
  if (!has) {
    mediaKey = "";
    return;
  }
  card.classList.toggle("paused", !m.playing);
  $("#mw-title").textContent = m.title || "Tanpa judul"; $("#mw-title").toggleAttribute("data-raw", !!m.title);
  $("#mw-artist").textContent = m.artist || appName(m.app);
  $("#mw-play").innerHTML = m.playing ? PAUSE_SVG : PLAY_SVG;
  const key = m.title + "|" + m.artist;
  if (key !== mediaKey) {
    mediaKey = key;
    const art = $("#mw-art");
    art.style.backgroundImage = "";
    art.classList.add("empty");
    try {
      const full = await invoke("media_info", { withThumb: true });
      if (full && full.thumb && mediaKey === key) {
        art.style.backgroundImage = `url("${full.thumb}")`;
        art.classList.remove("empty");
      }
    } catch (_) {}
  }
}
function appName(id) {
  const s = String(id || "").split(/[\\!]/).pop().replace(/\.exe$/i, "");
  return s ? s.charAt(0).toUpperCase() + s.slice(1) : "";
}
async function mediaCtl(action) {
  await invoke("media_control", { action }).catch(() => {});
  setTimeout(updateMedia, 350);
}
$("#mw-prev").addEventListener("click", () => mediaCtl("prev"));
$("#mw-next").addEventListener("click", () => mediaCtl("next"));
$("#mw-play").addEventListener("click", () => mediaCtl("toggle"));
$(".mw-info").addEventListener("click", () => openTool("music", $("#w-media")));

/* ---------------- Status sinkron ---------------- */

function renderSync() {
  const btn = $("#btn-sync");
  const acc = Store.get("account", null);
  btn.classList.toggle("hidden", !acc);
  if (!acc) return;
  const m = Store.get("syncMeta", {});
  btn.classList.remove("syncing", "offline", "error");
  if (["syncing", "offline", "error"].includes(m.state)) btn.classList.add(m.state);
  btn.title =
    m.state === "syncing" ? "Menyinkronkan…" :
    m.state === "offline" ? "Offline — akan disinkronkan saat online" :
    m.state === "error" ? "Gagal sinkron: " + (m.message || "") :
    m.lastSyncAt ? `Tersinkron ${SB.timeAgo(m.lastSyncAt)} · ${acc.email}` : "Google Drive";
}
$("#btn-sync").addEventListener("click", () => {
  Store.set("syncRequest", Date.now());
  if (SyncEngine) SyncEngine.run();
});

/* ---------------- Ikon file ---------------- */

const FOLDER_SVG = `<svg viewBox="0 0 32 32"><defs><linearGradient id="fg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#7cc4ff"/><stop offset="1" stop-color="#3a9bf4"/></linearGradient></defs><path d="M3 8.5A2.5 2.5 0 0 1 5.5 6h6.2c.7 0 1.3.3 1.8.8L15 8.3h11.5A2.5 2.5 0 0 1 29 10.8V24a2.5 2.5 0 0 1-2.5 2.5h-21A2.5 2.5 0 0 1 3 24z" fill="#2f86e0"/><path d="M3 12.5A2.5 2.5 0 0 1 5.5 10h21a2.5 2.5 0 0 1 2.5 2.5V24a2.5 2.5 0 0 1-2.5 2.5h-21A2.5 2.5 0 0 1 3 24z" fill="url(#fg)"/></svg>`;
const FILE_SVG = `<svg viewBox="0 0 32 32"><path d="M8 3.5h11l7 7v17a1.5 1.5 0 0 1-1.5 1.5h-16A1.5 1.5 0 0 1 7 27.5V5A1.5 1.5 0 0 1 8 3.5z" fill="#fff" stroke="#c7c7cc"/><path d="M19 3.5V9a1.5 1.5 0 0 0 1.5 1.5H26" fill="#e5e5ea" stroke="#c7c7cc"/></svg>`;
const APP_SVG = `<svg viewBox="0 0 42 42"><rect x="3" y="3" width="36" height="36" rx="9" fill="#8e8e93"/><rect x="12" y="12" width="18" height="18" rx="4" fill="#fff" opacity=".85"/></svg>`;
const MINUS_SVG = `<svg viewBox="0 0 10 10"><path d="M2 5h6"/></svg>`;

function iconEl(item) {
  const wrap = el("div", "ic");
  if (item.kind === "folder") {
    wrap.innerHTML = FOLDER_SVG;
    return wrap;
  }
  wrap.innerHTML = item.kind === "app" ? APP_SVG : FILE_SVG;
  const apply = (url) => {
    if (!url) return;
    const img = new Image();
    img.src = url;
    img.alt = "";
    img.draggable = false;
    img.onload = () => wrap.replaceChildren(img);
  };
  if (iconCache.has(item.path)) apply(iconCache.get(item.path));
  else loadIcon(item.path, apply, 0);
  return wrap;
}

/** Muat ikon; bila gagal (mis. Windows masih sibuk saat baru menyala) coba lagi beberapa kali. */
function loadIcon(path, apply, attempt) {
  invoke("file_icon", { path })
    .then((url) => {
      if (url) {
        iconCache.set(path, url);
        apply(url);
      } else if (attempt < 2) setTimeout(() => loadIcon(path, apply, attempt + 1), 1500 * (attempt + 1));
    })
    .catch(() => attempt < 2 && setTimeout(() => loadIcon(path, apply, attempt + 1), 1500 * (attempt + 1)));
}

/* ---------------- Daftar sematan ---------------- */

const EMPTY = {
  app: "Belum ada aplikasi. Klik + atau seret ke sini.",
  folder: "Belum ada folder yang disematkan.",
  file: "Belum ada file yang disematkan.",
};
const items = () => Store.get("items", []);

function render() {
  const all = items();
  for (const kind of KINDS) {
    const box = $("#list-" + kind);
    const list = all.filter((i) => i.kind === kind);
    flip(box, () => {
      box.replaceChildren();
      if (!list.length) {
        box.innerHTML = `<div class="empty">${EMPTY[kind]}</div>`;
        return;
      }
      for (const item of list) box.append(itemEl(item));
    });
  }
  layoutLists();
  updateFade();
}

/* Mode taskbar: folder & file diisi ke bawah dulu sampai penuh, baru menambah kolom.
   Lebar kolom tetap, sehingga bagian ini tidak memanjang dan barisnya rapat. */
function layoutLists() {
  for (const kind of ["folder", "file"]) {
    const box = $("#list-" + kind);
    if (!box) continue;
    if (!document.body.classList.contains("side-taskbar")) {
      box.style.gridTemplateRows = box.style.gridTemplateColumns = "";
      continue;
    }
    const n = box.querySelectorAll(".row").length;
    const rowH = Math.round(26 * (Number(settings().iconScale) || 100) / 100) + 2;
    const avail = box.parentElement.clientHeight - (box.previousElementSibling ? box.previousElementSibling.offsetHeight : 0) - 8;
    const rows = Math.max(1, Math.floor(avail / rowH));
    const cols = Math.max(1, Math.ceil(n / rows));
    box.style.gridTemplateRows = `repeat(${Math.min(rows, Math.max(n, 1))}, ${rowH}px)`;
    box.style.gridTemplateColumns = n ? `repeat(${cols}, 176px)` : "";
  }
}
new ResizeObserver(() => layoutLists()).observe(document.documentElement);

function itemEl(item) {
  const node = el("div", item.kind === "app" ? "app" : "row");
  node.dataset.key = item.id;
  node.title = missing.has(item.path) ? `Tidak ditemukan: ${item.path}` : item.path;
  node.append(iconEl(item));
  if (item.kind === "app") {
    const lbl = el("div", "lbl");
    lbl.textContent = item.name; lbl.dataset.raw = "";
    node.append(lbl);
  } else {
    const txt = el("div", "txt");
    const name = el("div", "name");
    // nama dari path asli: folder bertitik ("1.0 NAMA FOLDER") tidak terpotong
    name.textContent = item.path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || item.name; name.dataset.raw = "";
    const sub = el("div", "sub");
    sub.textContent = parentOf(item.path);
    txt.append(name, sub);
    node.append(txt);
  }
  const un = el("button", "unpin", MINUS_SVG);
  un.title = "Lepas sematan";
  un.addEventListener("click", (e) => {
    e.stopPropagation();
    removeItem(item.id);
  });
  node.append(un);
  if (missing.has(item.path)) node.classList.add("missing");
  node.addEventListener("click", () => openItem(item, node));
  node.addEventListener("contextmenu", (e) => showMenu(e, item));
  return node;
}

function parentOf(path) {
  const i = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"));
  return i > 0 ? path.slice(0, i) : path;
}

async function checkMissing() {
  const all = items();
  if (!all.length) return;
  try {
    const paths = all.map((i) => i.path);
    const ok = await invoke("paths_exist", { paths });
    const next = new Set(paths.filter((_, i) => ok && ok[i] === false));
    const changed = next.size !== missing.size || [...next].some((p) => !missing.has(p));
    missing = next;
    if (changed) render();
  } catch (_) {}
}

async function openItem(item, node) {
  if (node && item.kind === "app") {
    node.classList.remove("launch");
    void node.offsetWidth;
    node.classList.add("launch");
  }
  if (missing.has(item.path)) return relocateHint(item);
  try {
    await invoke("open_item", { path: item.path });
  } catch (e) {
    toast("Tidak bisa dibuka — mungkin sudah dipindah atau dihapus", "Lepas", () => removeItem(item.id));
  }
}

/* Pin dari laptop lain (lewat sinkron) yang lokasinya belum ada di sini */
function relocateHint(item) {
  toast("Tidak ada di laptop ini", "Pilih lokasi", async () => {
    try {
      const kind = item.kind === "folder" ? "folder" : item.kind === "app" ? "app" : "file";
      const [info] = await invoke("pick_items", { kind });
      if (!info) return;
      const all = items();
      const it = all.find((i) => i.id === item.id);
      if (!it) return;
      Object.assign(it, { path: info.path, kind: info.kind || it.kind });
      Store.set("items", all);
      checkMissing();
      toast("Lokasi diperbarui");
    } catch (_) {
      toast("Gagal membuka dialog");
    }
  });
}

function addItems(infos) {
  const all = items();
  let added = 0;
  for (const info of infos) {
    if (!info || all.some((i) => i.path.toLowerCase() === info.path.toLowerCase())) continue;
    all.push({ id: uid(), kind: info.kind, name: info.name, path: info.path });
    added++;
  }
  if (added) {
    Store.set("items", all);
    toast(added === 1 ? "Disematkan" : `${added} item disematkan`);
  } else if (infos.length) toast("Sudah ada di DeckCraft");
}

$$("[data-add]").forEach((btn) =>
  btn.addEventListener("click", async () => {
    try {
      addItems(await invoke("pick_items", { kind: btn.dataset.add }));
    } catch (_) {
      toast("Gagal membuka dialog");
    }
  })
);

function removeItem(id) {
  const all = items();
  const idx = all.findIndex((i) => i.id === id);
  if (idx < 0) return;
  const item = all[idx];
  const node = document.querySelector(`[data-key="${id}"]`);
  const finish = () => {
    const now = items().filter((i) => i.id !== id);
    Store.set("items", now);
    toast(`“${item.name}” dilepas`, "Urungkan", () => {
      const back = items();
      back.splice(Math.min(idx, back.length), 0, item);
      Store.set("items", back);
    });
  };
  if (node) {
    node.classList.add("leaving");
    setTimeout(finish, 200);
  } else finish();
}

function moveItem(id, dir) {
  const all = items();
  const item = all.find((i) => i.id === id);
  const same = all.filter((i) => i.kind === item.kind);
  const other = same[same.indexOf(item) + dir];
  if (!other) return;
  const a = all.indexOf(item);
  const b = all.indexOf(other);
  [all[a], all[b]] = [all[b], all[a]];
  Store.set("items", all);
}

function renameItem(id) {
  const host = document.querySelector(`[data-key="${id}"]`);
  const label = host && host.querySelector(".lbl, .name");
  if (!label) return;
  label.contentEditable = "true";
  label.style.userSelect = "text";
  label.focus();
  getSelection().selectAllChildren(label);
  let done = false;
  const finish = (commit) => {
    if (done) return;
    done = true;
    label.contentEditable = "false";
    const v = label.textContent.trim();
    const all = items();
    const it = all.find((i) => i.id === id);
    if (commit && it && v && v !== it.name) {
      it.name = v;
      Store.set("items", all);
    } else render();
  };
  label.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      finish(true);
    }
    if (e.key === "Escape") finish(false);
  });
  label.addEventListener("blur", () => finish(true), { once: true });
  host.addEventListener("click", (e) => e.stopPropagation(), { capture: true, once: true });
}

/* ---------------- Menu klik kanan ---------------- */

function menuEntries(item) {
  const same = items().filter((i) => i.kind === item.kind);
  const pos = same.findIndex((i) => i.id === item.id);
  const up = pos > 0;
  const down = pos < same.length - 1;
  const h = settings().side === "taskbar";
  return [
    ["Buka", () => openItem(item)],
    ["Tampilkan di File Explorer", () => invoke("reveal_item", { path: item.path }).catch(() => toast("Lokasi tidak ditemukan"))],
    ["Ganti nama…", () => renameItem(item.id)],
    "-",
    up && ["Pindah ke " + (h ? "kiri" : "atas"), () => moveItem(item.id, -1)],
    down && ["Pindah ke " + (h ? "kanan" : "bawah"), () => moveItem(item.id, 1)],
    (up || down) && "-",
    ["Lepas sematan", () => removeItem(item.id), "del"],
  ].filter(Boolean);
}

async function showMenu(e, item) {
  e.preventDefault();
  const entries = menuEntries(item);
  if (!DEMO && T.menu) {
    try {
      const menu = await T.menu.Menu.new({ items: entries.map((en) => (en === "-" ? { item: "Separator" } : { text: en[0], action: en[1] })) });
      await menu.popup();
      return;
    } catch (err) {
      console.warn("Menu asli gagal", err);
    }
  }
  const ctx = $("#ctx");
  ctx.replaceChildren();
  for (const en of entries) {
    if (en === "-") {
      ctx.append(el("hr"));
      continue;
    }
    const b = el("button", en[2] || "");
    b.textContent = en[0];
    b.addEventListener("click", () => {
      ctx.classList.remove("on");
      en[1]();
    });
    ctx.append(b);
  }
  ctx.classList.add("on");
  const r = ctx.getBoundingClientRect();
  ctx.style.left = Math.max(8, Math.min(e.clientX, innerWidth - r.width - 8)) + "px";
  ctx.style.top = Math.max(8, Math.min(e.clientY, innerHeight - r.height - 8)) + "px";
}
document.addEventListener("click", (e) => {
  if (!$("#ctx").contains(e.target)) $("#ctx").classList.remove("on");
});
document.addEventListener("contextmenu", (e) => {
  if (e.target.tagName !== "TEXTAREA" && !e.defaultPrevented) e.preventDefault();
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    $("#ctx").classList.remove("on");
    if ($("#banner").classList.contains("on")) $("#bn-close").click();
  }
});

/* ---------------- Gulir (mode horizontal) ---------------- */

const scroller = $("#scroll");
const horiz = () => settings().side === "taskbar";

/* Indikator gulir tipis & transparan (pengganti scrollbar bawaan) */
const SB_V = $("#sbar-v");
const SB_H = $("#sbar-h");
let sbTimer = 0;
function updateFade() {
  scroller.classList.toggle("more-right", scroller.scrollLeft + scroller.clientWidth < scroller.scrollWidth - 4);
  scroller.classList.toggle("more-left", scroller.scrollLeft > 4);
  placeIndicator();
}
function placeIndicator() {
  const h = horiz();
  const bar = h ? SB_H : SB_V;
  (h ? SB_V : SB_H).classList.remove("on");
  const box = scroller.getBoundingClientRect();
  const host = $("#bar").getBoundingClientRect();
  const total = h ? scroller.scrollWidth : scroller.scrollHeight;
  const view = h ? scroller.clientWidth : scroller.clientHeight;
  bar.style.display = total > view + 2 ? "" : "none";
  if (total <= view + 2) return;
  if (h) {
    bar.style.left = box.left - host.left + 4 + "px";
    bar.style.width = box.width - 8 + "px";
  } else {
    bar.style.top = box.top - host.top + 4 + "px";
    bar.style.height = box.height - 8 + "px";
  }
  const track = (h ? box.width : box.height) - 8;
  const len = Math.max(28, (track * view) / total);
  const pos = ((track - len) * (h ? scroller.scrollLeft : scroller.scrollTop)) / (total - view);
  const thumb = bar.firstElementChild;
  if (h) {
    thumb.style.width = len + "px";
    thumb.style.left = pos + "px";
  } else {
    thumb.style.height = len + "px";
    thumb.style.top = pos + "px";
  }
}
function flashIndicator() {
  const bar = horiz() ? SB_H : SB_V;
  bar.classList.add("on");
  clearTimeout(sbTimer);
  sbTimer = setTimeout(() => bar.classList.remove("on"), 900);
}
scroller.addEventListener("scroll", () => {
  $("#ctx").classList.remove("on");
  updateFade();
  flashIndicator();
});
scroller.addEventListener("mouseenter", () => {
  placeIndicator();
  flashIndicator();
});
addEventListener("resize", updateFade);
new ResizeObserver(updateFade).observe(scroller);

// Seret indikator untuk menggulir
for (const bar of [SB_V, SB_H]) {
  bar.firstElementChild.addEventListener("mousedown", (e) => {
    e.preventDefault();
    const h = bar === SB_H;
    const start = h ? e.clientX : e.clientY;
    const startScroll = h ? scroller.scrollLeft : scroller.scrollTop;
    const box = scroller.getBoundingClientRect();
    const track = (h ? box.width : box.height) - 8;
    const total = h ? scroller.scrollWidth : scroller.scrollHeight;
    const view = h ? scroller.clientWidth : scroller.clientHeight;
    const len = Math.max(28, (track * view) / total);
    const ratio = (total - view) / Math.max(1, track - len);
    bar.classList.add("drag");
    smooth.stop();
    const move = (ev) => {
      const d = ((h ? ev.clientX : ev.clientY) - start) * ratio;
      if (h) scroller.scrollLeft = startScroll + d;
      else scroller.scrollTop = startScroll + d;
    };
    const up = () => {
      bar.classList.remove("drag");
      flashIndicator();
      removeEventListener("mousemove", move);
      removeEventListener("mouseup", up);
    };
    addEventListener("mousemove", move);
    addEventListener("mouseup", up);
  });
}

/* Gulir halus: roda mouse dianimasikan dengan perlambatan lembut */
const smooth = (() => {
  let target = null;
  let raf = 0;
  const axis = () => (horiz() ? "scrollLeft" : "scrollTop");
  const max = () => (horiz() ? scroller.scrollWidth - scroller.clientWidth : scroller.scrollHeight - scroller.clientHeight);
  function step() {
    const a = axis();
    const cur = scroller[a];
    const d = target - cur;
    if (Math.abs(d) < 0.5) {
      scroller[a] = target;
      target = null;
      raf = 0;
      return;
    }
    scroller[a] = cur + d * 0.18;
    raf = requestAnimationFrame(step);
  }
  return {
    by(delta) {
      const a = axis();
      target = Math.max(0, Math.min(max(), (target ?? scroller[a]) + delta));
      if (!raf) raf = requestAnimationFrame(step);
    },
    stop() {
      cancelAnimationFrame(raf);
      raf = 0;
      target = null;
    },
  };
})();
scroller.addEventListener(
  "wheel",
  (e) => {
    if (e.target.tagName === "TEXTAREA" || e.ctrlKey) return;
    const h = horiz();
    let d = h ? (Math.abs(e.deltaY) > Math.abs(e.deltaX) ? e.deltaY : e.deltaX) : e.deltaY;
    if (e.deltaMode === 1) d *= 32; // baris → piksel
    if (!d) return;
    e.preventDefault();
    smooth.by(d * (h ? 1.3 : 1));
  },
  { passive: false }
);

/* ---------------- Drag & drop dari Explorer ---------------- */

function initDrop() {
  if (DEMO) return;
  const drop = $("#drop");
  T.webview.getCurrentWebview().onDragDropEvent(async (ev) => {
    const p = ev.payload;
    if (p.type === "enter" || p.type === "over") drop.classList.add("on");
    else if (p.type === "leave") drop.classList.remove("on");
    else if (p.type === "drop") {
      drop.classList.remove("on");
      const infos = await Promise.all((p.paths || []).map((path) => invoke("inspect_path", { path }).catch(() => null)));
      addItems(infos.filter(Boolean));
    }
  });
}

/* ---------------- Catatan ---------------- */

/* Catatan berkategori / layar penuh = alat Shop "Catatan" (dibuka di jendela sendiri) */
async function openNotesTool() {
  const exts = Store.get("exts", {}) || {};
  if (!exts.catatan) {
    toast("Pasang alat “Catatan” dari Shop untuk catatan berfolder");
    return openTool("store", $("#note-folders"));
  }
  try {
    await invoke("tool_window", { id: "catatan", title: "Catatan" });
  } catch (e) {
    toast("Tidak bisa membuka Catatan");
  }
}
$("#note-folders").addEventListener("click", openNotesTool);
$("#note-full").addEventListener("click", openNotesTool);
const note = $("#note");
let noteTimer;
note.addEventListener("input", () => {
  clearTimeout(noteTimer);
  noteTimer = setTimeout(() => {
    Store.set("note", note.value);
    Store.set("noteUpdatedAt", Date.now());
  }, 400);
});
note.addEventListener("blur", () => {
  if (note.value !== Store.get("note", "")) {
    clearTimeout(noteTimer);
    Store.set("note", note.value);
    Store.set("noteUpdatedAt", Date.now());
  }
});

/* ---------------- Tombol ---------------- */

$("#btn-hide").addEventListener("click", () => invoke("hide_bar"));
$("#btn-settings").addEventListener("click", () => {
  const r = $("#btn-settings").getBoundingClientRect();
  invoke("open_settings", { ax: r.left + r.width / 2, ay: r.top + r.height / 2 }).catch(() => toast("Gagal membuka pengaturan"));
});

/* ---------------- Mulai ---------------- */

(async function start() {
  await Store.init();
  // 0.6.2: Dock kini selalu di belakang jendela lain, jadi bawaannya "selalu tampil".
  {
    const raw = Store.get("settings", {});
    // 0.7: tampilan Dock ala Mac tanpa widget (bisa dinyalakan lagi di Pengaturan)
    if (raw.dock && !raw.dock.v3) SB.patchSettings({ dock: { clock: false, battery: false, music: false, v3: true } });
    if (raw.dock && !raw.dock.v2) {
      const s2 = SB.patchSettings({ dock: { mode: "always", v2: true } });
      if (s2.dock.enabled) invoke("dock_config", { enabled: true, autohide: false, pos: s2.dock.pos }).catch(() => {});
    }
  }
  applySettings();
  renderRelbox();
  note.value = Store.get("note", "");
  renderTools();
  renderTodoWidget();
  render();
  renderSync();
  tick();
  playEnter();

  Store.on("settings", applySettings);
  Store.on("items", () => {
    render();
    checkMissing();
  });
  Store.on(["lanUnread", "phoneUnread", "shopUpdates", "badges"], renderBadges);
  Store.on("exts", renderTools);
  Store.on("todos", () => {
    renderTodoWidget();
    renderBadges();
    scheduleReminders();
    renderCalendar();
  });
  Store.on("note", (v) => {
    if (document.activeElement !== note) note.value = v || "";
  });
  Store.on("timer", renderTimerPill);
  Store.on(["account", "syncMeta"], renderSync);
  // Pesan dari jendela lain (mis. hasil login saat pengaturan sudah tertutup)
  Store.on("notice", (n) => n && n.text && Date.now() - (n.at || 0) < 10000 && toast(n.text));
  const startNotice = Store.get("notice", null);
  if (startNotice && startNotice.text && Date.now() - (startNotice.at || 0) < 20000) setTimeout(() => toast(startNotice.text), 1200);
  let hadAccount = !!Store.get("account", null);
  Store.on("account", (a) => {
    if (a && !hadAccount) toast("Masuk sebagai " + (a.email || a.name) + " — menyinkronkan…");
    hadAccount = !!a;
  });

  // Lanjutkan alarm timer bila aplikasi dibuka ulang saat timer berjalan.
  const t = Timer.get();
  if (t.running) {
    if (t.endsAt <= Date.now()) Timer.finish();
    else invoke("schedule_alarm", { atMs: t.endsAt });
  }

  // Pengingat yang terlewat saat laptop mati / aplikasi tertutup
  scheduleReminders();
  Store.get("todos", [])
    .filter((t) => t.remindAt && t.remindAt < Date.now() && !t.reminded && !t.done && !t.deleted)
    .slice(0, 3)
    .forEach((t) => {
      updateTodo(t.id, { reminded: true });
      remindBanner(t.id, t.text, true);
    });
  updateMedia();
  every(3000, updateMedia);
  updateUsage();
  every(15000, updateUsage);
  every(60000, renderTodoWidget);

  setInterval(tick, 1000);
  updateStats();
  every(2500, updateStats);
  setInterval(() => invoke("refresh_dock").catch(() => {}), 4000);
  every(120000, checkMissing);
  every(30000, renderSync);
  initBattery();
  initDrop();
  checkMissing();
  if (SyncEngine) SyncEngine.start();
  Otomasi.start();
})();
