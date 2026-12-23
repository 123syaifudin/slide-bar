"use strict";
/* =========================================================
   DeckCraft — panel alat melayang
   ========================================================= */

const { Store, invoke, listen, settings, patchSettings, applyTheme, uid, esc, $, $$, el, toast, flip, PANEL_TOOLS, toolOrder, toolIcon, Timer, timeAgo, parseReminder, fmtRemind, DEMO, T } = SB;
/* Tab mengikuti urutan & pilihan alat di Pengaturan; alat yang disembunyikan tetap bisa dibuka bila dipanggil */
let TOOLS = PANEL_TOOLS;
function visibleTools(extra) {
  const ids = new Set(PANEL_TOOLS.map((t) => t.id));
  const list = toolOrder().filter((t) => ids.has(t.id) && (t.on || t.id === extra));
  // alat tersembunyi (mis. Pembaruan) hanya tampil sebagai tab saat sedang dibuka
  if (extra && !list.some((t) => t.id === extra)) {
    const t = PANEL_TOOLS.find((x) => x.id === extra);
    if (t) list.push({ ...t, on: true });
  }
  return list;
}

let current = null;
let keepOpen = false; // true saat dialog pilih-file terbuka (jangan tutup panel)
let closing = false;
let hideTimer = 0;

/* ---------------- Buka / tutup panel ---------------- */

const pop = $("#pop");

let openedAt = 0;
let hadFocus = false;
function playIn(from) {
  clearTimeout(hideTimer);
  closing = false;
  openedAt = Date.now();
  hadFocus = document.hasFocus();
  pop.dataset.from = from || "right";
  pop.classList.remove("out", "in");
  void pop.offsetWidth;
  pop.classList.add("in");
}

function close() {
  if (closing || DEMO) return;
  if (document.activeElement && document.activeElement.blur) document.activeElement.blur();
  closing = true;
  window.dispatchEvent(new Event("panel-hidden"));
  pop.classList.remove("in");
  pop.classList.add("out");
  hideTimer = setTimeout(() => invoke("hide_panel"), 150);
}

function openTool(tool, from) {
  invoke("panel_ready").catch(() => {}); // halaman ini hidup (lihat open_panel_at)
  if (!PANEL_TOOLS.some((t) => t.id === tool)) tool = "calc";
  if (!TOOLS.some((t) => t.id === tool)) renderTabs(tool);
  playIn(from);
  switchView(tool, false);
  focusView(tool);
}

if (!DEMO) {
  T.window.getCurrentWindow().onFocusChanged(({ payload: focused }) => {
    if (focused) return void (hadFocus = true);
    if (!keepOpen && hadFocus && Date.now() - openedAt > 350) close();
  });
}
listen("panel-open", (p) => openTool(p.tool, p.from));
listen("panel-close", close);
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    if (current === "calc" && $("#calc-in").value && document.activeElement === $("#calc-in")) {
      $("#calc-in").value = "";
      updateCalc();
      return;
    }
    if (current === "work" && !$("#work-edit-view").classList.contains("off")) return closeEditor();
    close();
  }
});
document.addEventListener("contextmenu", (e) => {
  if (!["INPUT", "TEXTAREA"].includes(e.target.tagName) && !e.target.isContentEditable) e.preventDefault();
});

/** Jalankan dialog pilih-file tanpa menutup panel. */
async function withDialog(fn) {
  keepOpen = true;
  try {
    return await fn();
  } finally {
    setTimeout(() => {
      keepOpen = false;
      if (!DEMO) T.window.getCurrentWindow().setFocus().catch(() => {});
    }, 300);
  }
}

/* ---------------- Tab ---------------- */

function renderTabs(extra) {
  const nav = $("#tabs");
  const keepCur = current && extra !== current ? current : null;
  TOOLS = visibleTools(extra || keepCur);
  if (!TOOLS.length) TOOLS = PANEL_TOOLS.slice(0, 1);
  nav.querySelectorAll(".tab").forEach((b) => b.remove());
  const pop = ensureHeader(nav);
  for (const t of TOOLS) {
    const b = el("button", "tab", toolIcon(t, 34) + `<span class="tl">${t.short || t.name}</span>` + (t.dev ? '<span class="dev-dot"></span>' : "") + '<i class="nb"></i>');
    b.dataset.tab = t.id;
    b.title = t.name;
    b.addEventListener("click", () => {
      closeSwitcher();
      switchView(t.id, true);
      focusView(t.id);
    });
    pop.append(b);
  }
  // tombol Toko Alat (tambah alat)
  if (!TOOLS.some((t) => t.id === "store")) {
    const add = el("button", "tab tab-add", '<span class="add-ic"><svg viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg></span>');
    add.title = "Tambah alat (Toko Alat)";
    add.addEventListener("click", () => {
      renderTabs("store");
      switchView("store", true);
    });
    add.addEventListener("click", closeSwitcher);
    pop.append(add);
  }
  paintBadges();
  paintHeader();
}

/* ---------- Header ringkas: nama alat + pengganti alat (tanpa deretan ikon) ---------- */
function ensureHeader(nav) {
  let hd = nav.querySelector(".hdr");
  if (!hd) {
    hd = el("div", "hdr", `<button class="hd-cur" type="button" aria-haspopup="true" aria-expanded="false"><span class="hd-ic"></span><b class="hd-name"></b><i class="nb hd-nb"></i><svg class="hd-chev" viewBox="0 0 24 24"><path d="M6 9l6 6 6-6"/></svg></button><button class="hd-fs hidden" type="button" title="Layar penuh"><svg viewBox="0 0 24 24"><path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/></svg></button><button class="hd-x" type="button" title="Tutup (Esc)"><svg viewBox="0 0 24 24"><path d="M6 6l12 12M18 6L6 18"/></svg></button>`);
    nav.prepend(hd);
    hd.querySelector(".hd-cur").addEventListener("click", (e) => {
      e.stopPropagation();
      toggleSwitcher();
    });
    hd.querySelector(".hd-x").addEventListener("click", () => close());
    hd.querySelector(".hd-fs").addEventListener("click", () => {
      if (!current || !(current.startsWith("x-") || current === "lan")) return;
      const t = PANEL_TOOLS.find((x) => x.id === current);
      invoke("tool_window", { id: current === "lan" ? "lan" : current.slice(2), title: (t && t.name) || current }).catch((e) => console.warn("tool_window", e));
    });
    document.addEventListener("click", (e) => { if (!e.target.closest(".tabs")) closeSwitcher(); });
    document.addEventListener("keydown", (e) => { if (e.key === "Escape" && nav.classList.contains("open")) { closeSwitcher(); e.stopImmediatePropagation(); } }, true);
  }
  let pop = nav.querySelector(".tab-pop");
  if (!pop) {
    pop = el("div", "tab-pop");
    nav.append(pop);
  }
  pop.replaceChildren();
  return pop;
}
function toggleSwitcher() {
  const nav = $("#tabs");
  nav.classList.toggle("open");
  const hc = nav.querySelector(".hd-cur");
  if (hc) hc.setAttribute("aria-expanded", nav.classList.contains("open"));
}
function closeSwitcher() {
  const nav = $("#tabs");
  if (!nav) return;
  nav.classList.remove("open");
  const hc = nav.querySelector(".hd-cur");
  if (hc) hc.setAttribute("aria-expanded", "false");
}
function paintHeader() {
  const nav = $("#tabs");
  const t = (PANEL_TOOLS || []).find((x) => x.id === current);
  const hd = nav && nav.querySelector(".hdr");
  if (!hd || !t) return;
  hd.querySelector(".hd-ic").innerHTML = toolIcon(t, 24);
  hd.querySelector(".hd-name").textContent = t.name;
  hd.querySelector(".hd-fs").classList.toggle("hidden", !(current.startsWith("x-") || current === "lan") || !!window.SB_FULL);
}

/* ---------- Lencana angka (hanya jumlah pemberitahuan) ---------- */
const badgeMap = () => {
  const b = { ...(Store.get("badges", {}) || {}) };
  const sum = (o) => Object.values(o || {}).reduce((a, x) => a + (+x || 0), 0);
  try {
    const n = todos().filter((t) => t && !t.deleted && !t.done).length;
    if (n) b.todo = n;
    const l = sum(Store.get("lanUnread", {}));
    if (l) b.lan = l;
    const ph = +Store.get("phoneUnread", 0) || 0;
    if (ph) b.phone = ph;
    const sh = +Store.get("shopUpdates", 0) || 0;
    if (sh) b.store = sh;
  } catch (_) {}
  return b;
};
function paintBadges() {
  const nav = $("#tabs");
  if (!nav) return;
  const b = badgeMap();
  let tot = 0;
  nav.querySelectorAll(".tab[data-tab]").forEach((tb) => {
    const id = tb.dataset.tab;
    const n = +b[id] || +b[id.replace(/^x-/, "")] || 0;
    const i = tb.querySelector(".nb");
    if (!i) return;
    i.textContent = n > 99 ? "99+" : String(n || "");
    i.classList.toggle("on", n > 0);
    if (id !== current) tot += n;
  });
  const hn = nav.querySelector(".hd-nb");
  if (hn) {
    hn.textContent = tot > 99 ? "99+" : String(tot || "");
    hn.classList.toggle("on", tot > 0);
  }
}
/** Alat lain memberi tahu ada yang baru: window.SBBadge.set("store", 3); 0 = hapus lencana. */
window.SBBadge = {
  set(id, n) {
    const b = { ...(Store.get("badges", {}) || {}) };
    const v = Math.max(0, Math.floor(+n || 0));
    if ((b[id] || 0) === v) return;
    if (v) b[id] = v; else delete b[id];
    Store.set("badges", b);
    paintBadges();
  },
};

/* Alat tambahan: satu tampilan per alat terpasang */
function ensureExtViews() {
  const box = $(".views");
  const want = new Set(PANEL_TOOLS.filter((t) => t.ext).map((t) => t.id));
  $$(".view.ext-view").forEach((v) => {
    if (!want.has(v.dataset.view)) {
      ExtHost.unmount(v.dataset.view.slice(2));
      delete VIEWS[v.dataset.view];
      v.remove();
    }
  });
  for (const t of PANEL_TOOLS.filter((x) => x.ext)) {
    if (!$(`.view[data-view="${t.id}"]`)) {
      const sec = el("section", "view ext-view");
      sec.dataset.view = t.id;
      box.append(sec);
    }
    VIEWS[t.id] = { show: () => ExtHost.show(t.ext) };
  }
}
window.addEventListener("open-tool", (e) => {
  const tool = e.detail;
  ensureExtViews();
  renderTabs(tool);
  switchView(tool, true);
});

let panelWide = false;
function switchView(tool, animate) {
  const order = TOOLS.map((t) => t.id);
  if (!order.includes(tool)) tool = order[0];
  const prev = current;
  current = tool;
  // alat lebar (mis. Aset) → panel 2× lebih lebar
  const wide = !!(TOOLS.find((t) => t.id === tool) || {}).wide;
  if (wide !== panelWide) {
    panelWide = wide;
    document.documentElement.classList.toggle("wide-panel", wide);
    invoke("panel_resize", { wide }).catch(() => {});
  }
  $$(".tab").forEach((b) => b.classList.toggle("on", b.dataset.tab === tool));
  const idx = order.indexOf(tool);
  const tab = $(`.tab[data-tab="${tool}"]`);
  paintHeader();
  paintBadges();
  closeSwitcher();

  const dir = prev && order.indexOf(prev) > idx ? "l" : "r";
  $$(".view").forEach((v) => {
    v.classList.remove("enter-r", "enter-l", "leave-r", "leave-l");
    const isNew = v.dataset.view === tool;
    const isOld = v.dataset.view === prev && prev !== tool;
    v.classList.toggle("on", isNew);
    if (animate && isNew && prev !== tool) v.classList.add("enter-" + dir);
    if (animate && isOld) {
      v.classList.add("leave-" + dir);
      setTimeout(() => v.classList.remove("leave-r", "leave-l"), 320);
    }
  });
  VIEWS[tool].show();
  ExtHost.trim(tool.startsWith("x-") ? tool.slice(2) : null); // satu alat saja yang hidup: yang lama ditutup
}

function focusView(tool) {
  const target = { calc: calcMode === "calc" ? "#calc-in" : "#conv-val", clip: "#clip-q", todo: "#todo-in" }[tool];
  if (target) setTimeout(() => $(target).focus(), 60);
}

/* =========================================================
   KALKULATOR
   ========================================================= */

let calcMode = "calc";
let lastCalc = null;
const calcIn = $("#calc-in");

const KEYS = [
  ["AC", "fn", "clear"], ["⌫", "fn", "back"], ["%", "fn", "%"], ["÷", "op", "÷"],
  ["7"], ["8"], ["9"], ["×", "op", "×"],
  ["4"], ["5"], ["6"], ["−", "op", "-"],
  ["1"], ["2"], ["3"], ["+", "op", "+"],
  ["( )", "fn", "paren"], ["0"], [",", "", ","], ["=", "eq", "eq"],
];

function renderKeys() {
  const box = $("#keys");
  for (const [label, cls, act] of KEYS) {
    const b = el("button", "key " + (cls || ""), esc(label));
    b.tabIndex = -1;
    b.addEventListener("mousedown", (e) => e.preventDefault()); // fokus tetap di input
    b.addEventListener("click", () => pressKey(act || label));
    box.append(b);
  }
}

function insertText(s) {
  const a = calcIn.selectionStart ?? calcIn.value.length;
  const b = calcIn.selectionEnd ?? calcIn.value.length;
  calcIn.value = calcIn.value.slice(0, a) + s + calcIn.value.slice(b);
  const p = a + s.length;
  calcIn.setSelectionRange(p, p);
}

function pressKey(act) {
  calcIn.focus();
  if (act === "clear") calcIn.value = "";
  else if (act === "back") {
    const a = calcIn.selectionStart;
    const b = calcIn.selectionEnd;
    if (a !== b) insertText("");
    else if (a > 0) {
      calcIn.value = calcIn.value.slice(0, a - 1) + calcIn.value.slice(a);
      calcIn.setSelectionRange(a - 1, a - 1);
    }
  } else if (act === "paren") {
    const v = calcIn.value.slice(0, calcIn.selectionStart);
    const open = (v.match(/\(/g) || []).length - (v.match(/\)/g) || []).length;
    insertText(open > 0 && /[\d)%]$/.test(v) ? ")" : "(");
  } else if (act === "eq") return commitCalc();
  else if ("+-×÷".includes(act)) insertText(` ${act === "-" ? "−" : act} `);
  else insertText(act);
  updateCalc();
}

function updateCalc() {
  const r = Calc.run(calcIn.value);
  const res = $("#calc-res");
  lastCalc = r.ok ? r : null;
  res.classList.toggle("err", !r.ok && !r.empty);
  if (r.empty) res.textContent = "0";
  else if (r.ok) res.textContent = r.text;
  else res.textContent = r.error === "Belum lengkap" ? "…" : r.error;
  $("#calc-hint").textContent = r.ok && r.kind === "calc" && Math.abs(r.value) >= 1000 ? Calc.rupiah(r.value) : r.ok && r.kind === "conv" ? "Hasil konversi" : "Bisa juga konversi: “250 cm ke m”";
}

function commitCalc() {
  if (!lastCalc) return;
  const res = $("#calc-res");
  res.classList.remove("bump");
  void res.offsetWidth;
  res.classList.add("bump");
  const hist = Store.get("calcHistory", []);
  const expr = calcIn.value.trim();
  if (!hist.length || hist[0].expr !== expr) {
    hist.unshift({ expr, result: lastCalc.text });
    Store.set("calcHistory", hist.slice(0, 30));
  }
  if (lastCalc.kind === "calc") calcIn.value = Calc.fmt(lastCalc.value);
  renderHist();
  updateCalc();
  calcIn.select();
}

function renderHist() {
  const box = $("#hist-list");
  const hist = Store.get("calcHistory", []);
  box.replaceChildren();
  if (!hist.length) {
    box.append(el("div", "hist-empty", "Tekan Enter atau = untuk menyimpan hitungan."));
    return;
  }
  for (const h of hist) {
    const b = el("button", "hist-item", `<span class="e">${esc(h.expr)}</span><span class="r">${esc(h.result)}</span>`);
    b.title = "Klik untuk memakai lagi";
    b.addEventListener("click", () => {
      calcIn.value = h.expr;
      updateCalc();
      calcIn.focus();
    });
    box.append(b);
  }
}

async function copy(text, label) {
  try {
    await invoke("copy_text", { text });
    toast(label || "Disalin");
  } catch (_) {
    toast("Gagal menyalin");
  }
}

calcIn.addEventListener("input", updateCalc);
calcIn.addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    e.preventDefault();
    commitCalc();
  }
});
$("#copy-res").addEventListener("click", () => lastCalc && copy(lastCalc.kind === "calc" ? Calc.fmt(lastCalc.value) : lastCalc.text, "Hasil disalin"));
$("#copy-rp").addEventListener("click", () => lastCalc && copy(Calc.rupiah(lastCalc.value), "Disalin sebagai Rupiah"));
$("#copy-tb").addEventListener("click", () => {
  if (!lastCalc) return;
  const v = Math.round(lastCalc.value * 100) / 100;
  const words = SB.terbilang(String(v).replace(".", ","), { style: "judul" });
  if (words) copy(words, words.length > 60 ? "Terbilang disalin" : words);
});
$("#hist-clear").addEventListener("click", () => {
  Store.set("calcHistory", []);
  renderHist();
});
$$("#calc-mode button").forEach((b) =>
  b.addEventListener("click", () => {
    calcMode = b.dataset.v;
    $$("#calc-mode button").forEach((x) => x.classList.toggle("on", x === b));
    $$('.view[data-view="calc"] .pane').forEach((p) => p.classList.toggle("hidden", p.dataset.pane !== calcMode));
    focusView("calc");
  })
);

/* ---- Konversi ---- */
let convCat = "length";
const DEFAULT_PAIR = { length: ["m", "cm"], area: ["m2", "ha"], volume: ["m3", "l"], mass: ["kg", "ton"], temp: ["c", "f"] };

function renderConvCats() {
  const box = $("#conv-cats");
  box.replaceChildren();
  for (const [id, c] of Object.entries(Calc.CATS)) {
    const b = el("button", "chip" + (id === convCat ? " on" : ""), c.label);
    b.addEventListener("click", () => {
      convCat = id;
      renderConvCats();
      fillUnits();
    });
    box.append(b);
  }
}
function fillUnits() {
  const units = Object.entries(Calc.CATS[convCat].units);
  const [a, b] = DEFAULT_PAIR[convCat];
  for (const [sel, def] of [["#conv-from", a], ["#conv-to", b]]) {
    const s = $(sel);
    s.innerHTML = units.map(([u, [label]]) => `<option value="${u}">${esc(label)}</option>`).join("");
    s.value = def;
  }
  updateConv();
}
function convValue() {
  try {
    return Calc.evaluate($("#conv-val").value || "0");
  } catch (_) {
    return NaN;
  }
}
function updateConv() {
  const v = convValue();
  const from = $("#conv-from").value;
  const to = $("#conv-to").value;
  const out = $("#conv-res");
  const all = $("#conv-all");
  all.replaceChildren();
  if (Number.isNaN(v)) {
    out.textContent = "—";
    return;
  }
  out.textContent = Calc.fmt(Calc.convert(v, from, to));
  for (const [u, [label]] of Object.entries(Calc.CATS[convCat].units)) {
    if (u === from) continue;
    const val = Calc.fmt(Calc.convert(v, from, u));
    const row = el("button", "conv-line", `<span>${esc(label)}</span><b>${esc(val)} ${esc(Calc.unitSym(u))}</b>`);
    row.title = "Klik untuk menyalin";
    row.addEventListener("click", () => copy(val, "Disalin"));
    all.append(row);
  }
}
$("#conv-val").addEventListener("input", updateConv);
$("#conv-from").addEventListener("change", updateConv);
$("#conv-to").addEventListener("change", updateConv);
$("#conv-res").addEventListener("click", () => copy($("#conv-res").textContent, "Disalin"));
$("#conv-swap").addEventListener("click", () => {
  const a = $("#conv-from").value;
  $("#conv-from").value = $("#conv-to").value;
  $("#conv-to").value = a;
  updateConv();
});

/* =========================================================
   CLIPBOARD
   ========================================================= */

const PIN_SVG = '<svg viewBox="0 0 24 24"><path d="M9 4h6l-1 6 3 3v2H7v-2l3-3zM12 15v5"/></svg>';
const X_SVG = '<svg viewBox="0 0 24 24"><path d="M6 6l12 12M18 6L6 18"/></svg>';
const snippets = () => Store.get("snippets", []).filter((s) => !s.deleted);

function renderClip() {
  const q = $("#clip-q").value.trim().toLowerCase();
  const match = (t) => !q || t.toLowerCase().includes(q);
  const pins = snippets().filter((s) => match(s.text));
  const pinTexts = new Set(snippets().map((s) => s.text));
  const hist = Store.get("clipHistory", []).filter((h) => match(h.text) && !pinTexts.has(h.text));
  const box = $("#clip-scroll");
  const s = settings();
  $("#clip-rec").checked = s.clipEnabled !== false;
  $("#rec-lbl").textContent = s.clipEnabled !== false ? "Merekam" : "Dijeda";

  flip(box, () => {
    box.replaceChildren();
    if (!pins.length && !hist.length) {
      box.append(
        el(
          "div",
          "empty-state",
          q ? `<div class="big">🔍</div><b>Tidak ditemukan</b>Tidak ada yang cocok dengan “${esc(q)}”.` : `<div class="big">📋</div><b>Belum ada riwayat</b>Teks yang kamu salin (Ctrl+C) akan muncul di sini.<br/>Sematkan yang sering dipakai supaya tidak hilang.`
        )
      );
      return;
    }
    if (pins.length) {
      box.append(el("div", "sub-head", "<span>📌 Disematkan</span>"));
      pins.forEach((p) => box.append(clipItem(p.text, p.updatedAt, p.id, true)));
    }
    if (hist.length) {
      box.append(el("div", "sub-head", "<span>Terbaru</span>"));
      hist.forEach((h) => box.append(clipItem(h.text, h.at, h.id, false)));
    }
  });
  const n = Store.get("clipHistory", []).length;
  $("#clip-info").textContent = n ? `${n} item · maks ${s.clipMax}` : "";
}

function clipItem(text, at, id, pinned) {
  const b = el("div", "clip-item" + (pinned ? " pinned" : ""));
  b.dataset.key = (pinned ? "p" : "h") + id;
  b.tabIndex = 0;
  const t = el("div", "clip-text");
  t.textContent = text; t.dataset.raw = "";
  const meta = el("div", "clip-meta", pinned ? "Disematkan" : timeAgo(at) + (text.length > 200 ? ` · ${text.length} karakter` : ""));
  const acts = el("div", "clip-acts");
  const pin = el("button", "ib pin" + (pinned ? " on" : ""), PIN_SVG);
  pin.title = pinned ? "Lepas sematan" : "Sematkan";
  pin.addEventListener("click", (e) => {
    e.stopPropagation();
    pinned ? unpinSnippet(id) : pinSnippet(text);
  });
  const del = el("button", "ib del", X_SVG);
  del.title = "Hapus";
  del.addEventListener("click", (e) => {
    e.stopPropagation();
    pinned ? unpinSnippet(id) : deleteHist(id);
  });
  acts.append(pin, del);
  b.append(t, meta, acts);
  const doCopy = async () => {
    try {
      await invoke("copy_text", { text });
      const c = el("div", "copied", "Disalin ✓");
      b.append(c);
      setTimeout(() => c.remove(), 900);
    } catch (_) {
      toast("Gagal menyalin");
    }
  };
  b.addEventListener("click", doCopy);
  b.addEventListener("keydown", (e) => e.key === "Enter" && doCopy());
  return b;
}

function pinSnippet(text) {
  const list = Store.get("snippets", []);
  list.unshift({ id: uid(), text, updatedAt: Date.now() });
  Store.set("snippets", list);
  renderClip();
}
function unpinSnippet(id) {
  const list = Store.get("snippets", []);
  const s = list.find((x) => x.id === id);
  if (!s) return;
  const text = s.text;
  Object.assign(s, { deleted: true, text: "", updatedAt: Date.now() });
  Store.set("snippets", list);
  // kembalikan ke riwayat supaya tidak hilang begitu saja
  const hist = Store.get("clipHistory", []);
  if (!hist.some((h) => h.text === text)) {
    hist.unshift({ id: "c" + Date.now(), text, at: Date.now() });
    Store.set("clipHistory", hist);
  }
  renderClip();
}
function deleteHist(id) {
  Store.set("clipHistory", Store.get("clipHistory", []).filter((h) => h.id !== id));
  renderClip();
}

let clearArmed = false;
$("#clip-clear").addEventListener("click", (e) => {
  const b = e.currentTarget;
  if (!clearArmed) {
    clearArmed = true;
    b.textContent = "Yakin? Klik lagi";
    setTimeout(() => {
      clearArmed = false;
      b.textContent = "Hapus riwayat";
    }, 3000);
    return;
  }
  clearArmed = false;
  b.textContent = "Hapus riwayat";
  Store.set("clipHistory", []);
  renderClip();
  toast("Riwayat clipboard dihapus");
});
$("#clip-q").addEventListener("input", renderClip);
$("#clip-q").addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    const first = $("#clip-scroll .clip-item");
    if (first) first.click();
  }
});
$("#clip-rec").addEventListener("change", (e) => {
  patchSettings({ clipEnabled: e.target.checked });
  renderClip();
});

/* =========================================================
   TO-DO
   ========================================================= */

const CHECK_SVG = '<svg viewBox="0 0 12 12"><path d="M2.5 6.2l2.3 2.3L9.5 3.6"/></svg>';
let doneOpen = false;
const todos = () => Store.get("todos", []);

function saveTodos(list) {
  Store.set("todos", list);
}

function renderTodos() {
  const all = todos().filter((t) => !t.deleted);
  const open = all.filter((t) => !t.done);
  const done = all.filter((t) => t.done).sort((a, b) => (b.doneAt || 0) - (a.doneAt || 0));
  $("#todo-meta").textContent = open.length ? `${open.length} tersisa` : all.length ? "Semua beres 🎉" : "";
  const scroll = $("#todo-scroll");
  flip(scroll, () => {
    const ob = $("#todo-open");
    ob.replaceChildren();
    if (!open.length) ob.append(el("div", "empty-state", all.length ? '<div class="big">🎉</div><b>Semua tugas selesai</b>Kerja bagus! Tambah tugas baru di atas.' : '<div class="big">✅</div><b>Belum ada tugas</b>Ketik tugas di atas lalu tekan Enter.<br/>Tugas ikut tersinkron ke Google Drive.'));
    open.forEach((t) => ob.append(todoItem(t)));
    const head = $("#done-head");
    head.classList.toggle("hidden", !done.length);
    head.classList.toggle("open", doneOpen);
    $("#done-lbl").textContent = `Selesai (${done.length})`;
    const db = $("#todo-done");
    db.classList.toggle("collapsed", !doneOpen);
    db.replaceChildren();
    if (doneOpen) done.forEach((t) => db.append(todoItem(t)));
  });
}

function todoItem(t) {
  const row = el("div", "todo-item" + (t.done ? " done" : ""));
  row.dataset.key = t.id;
  const c = el("button", "check", CHECK_SVG);
  c.title = t.done ? "Tandai belum selesai" : "Tandai selesai";
  c.addEventListener("click", () => toggleTodo(t.id, row));
  const wrap = el("div", "tx-wrap");
  const tx = el("div", "tx");
  tx.textContent = t.text; tx.dataset.raw = "";
  tx.title = "Klik dua kali untuk mengubah";
  tx.addEventListener("dblclick", () => editTodo(t.id, tx));
  wrap.append(tx);
  if (t.remindAt && !t.done) {
    const late = t.remindAt < Date.now();
    wrap.append(el("div", "rem" + (late ? " late" : ""), "🔔 " + esc(fmtRemind(t.remindAt))));
  } else if (t.due && !t.done) {
    const [y, m, d] = t.due.split("-").map(Number);
    const today = Cal.key(new Date());
    wrap.append(el("div", "rem due" + (t.due < today ? " late" : ""), "📅 " + (t.due === today ? "Hari ini" : `${d} ${Cal.MONTHS[m - 1].slice(0, 3)}${y !== new Date().getFullYear() ? " " + y : ""}`)));
  }
  const bell = el("button", "ib bell" + (t.remindAt && !t.done ? " set" : ""), BELL_SVG);
  bell.title = "Atur pengingat";
  bell.addEventListener("click", () => toggleRemPop(t, row));
  const x = el("button", "ib x", X_SVG);
  x.title = "Hapus";
  x.addEventListener("click", () => deleteTodo(t.id, row));
  row.append(c, wrap);
  if (!t.done) row.append(bell);
  row.append(x);
  return row;
}

const BELL_SVG = '<svg viewBox="0 0 24 24"><path d="M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15zM10 20.5a2 2 0 0 0 4 0"/></svg>';

function setRemind(id, at) {
  const list = todos();
  const t = list.find((x) => x.id === id);
  if (!t) return;
  t.remindAt = at || 0;
  t.reminded = false;
  t.updatedAt = Date.now();
  saveTodos(list);
  renderTodos();
  if (at) toast("Pengingat: " + fmtRemind(at));
}

function toggleRemPop(t, row) {
  const open = row.nextElementSibling && row.nextElementSibling.classList.contains("rem-pop");
  $$(".rem-pop").forEach((p) => p.remove());
  if (open) return;
  const now = new Date();
  const at = (h, m, addDay) => new Date(now.getFullYear(), now.getMonth(), now.getDate() + (addDay || 0), h, m).getTime();
  const evening = at(17, 0) > Date.now() ? at(17, 0) : at(17, 0, 1);
  const pop = el("div", "rem-pop");
  const opts = [
    ["15 mnt", Date.now() + 15 * 60e3],
    ["1 jam", Date.now() + 3600e3],
    [evening > at(23, 59) ? "Besok 17.00" : "Sore 17.00", evening],
    ["Besok 09.00", at(9, 0, 1)],
  ];
  for (const [label, v] of opts) {
    const b = el("button", "", label);
    b.addEventListener("click", () => setRemind(t.id, v));
    pop.append(b);
  }
  // Pemilih tanggal & jam digambar di dalam panel: pemilih bawaan browser membuka popup
  // tersendiri yang membuat panel tertutup sebelum jadwal sempat dipilih.
  const custom = el("button", "", "Pilih tanggal & jam…");
  const host = el("div", "sp-host hidden");
  custom.addEventListener("click", () => {
    if (!host.classList.contains("hidden")) return host.classList.add("hidden");
    host.classList.remove("hidden");
    SchedulePicker.mount(host, { value: t.remindAt || 0, onPick: (v) => setRemind(t.id, v), onCancel: () => host.classList.add("hidden") });
  });
  pop.append(custom, host);
  if (t.remindAt) {
    const d = el("button", "del", "Hapus pengingat");
    d.addEventListener("click", () => setRemind(t.id, 0));
    pop.append(d);
  }
  row.after(pop);
}

function toggleTodo(id, row) {
  const willDone = !row.classList.contains("done");
  row.classList.toggle("done", willDone);
  setTimeout(() => {
    const list = todos();
    const t = list.find((x) => x.id === id);
    if (!t) return;
    t.done = willDone;
    t.doneAt = willDone ? Date.now() : 0;
    t.updatedAt = Date.now();
    saveTodos(list);
    renderTodos();
  }, willDone ? 500 : 150);
}

function deleteTodo(id, row) {
  row.classList.add("leaving");
  setTimeout(() => {
    const list = todos();
    const t = list.find((x) => x.id === id);
    if (!t) return;
    const backup = { ...t };
    Object.assign(t, { deleted: true, text: "", updatedAt: Date.now() });
    saveTodos(list);
    renderTodos();
    toast("Tugas dihapus", "Urungkan", () => {
      const l = todos();
      const i = l.findIndex((x) => x.id === id);
      if (i >= 0) l[i] = { ...backup, updatedAt: Date.now() };
      saveTodos(l);
      renderTodos();
    });
  }, 220);
}

function editTodo(id, tx) {
  tx.contentEditable = "true";
  tx.focus();
  getSelection().selectAllChildren(tx);
  let done = false;
  const finish = (commit) => {
    if (done) return;
    done = true;
    tx.contentEditable = "false";
    const v = tx.textContent.trim();
    const list = todos();
    const t = list.find((x) => x.id === id);
    if (commit && t && v && v !== t.text) {
      const p = parseReminder(v);
      t.text = p.text;
      if (p.at) {
        t.remindAt = p.at;
        t.reminded = false;
      }
      t.updatedAt = Date.now();
      saveTodos(list);
    }
    renderTodos();
  };
  tx.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      finish(true);
    }
    if (e.key === "Escape") {
      e.stopPropagation();
      finish(false);
    }
  });
  tx.addEventListener("blur", () => finish(true), { once: true });
}

$("#todo-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const v = $("#todo-in").value.trim();
  if (!v) return;
  const list = todos();
  const p = parseReminder(v);
  list.unshift({ id: uid(), text: p.text, done: false, ...(p.at ? { remindAt: p.at } : {}), createdAt: Date.now(), updatedAt: Date.now() });
  saveTodos(list);
  $("#todo-in").value = "";
  updateAddHint();
  renderTodos();
  if (p.at) toast("Pengingat: " + fmtRemind(p.at));
});
const addHint = el("p", "add-hint", "Tip: tulis waktu langsung, mis. <b>“Kirim RAB jam 3 sore”</b> atau <b>“besok jam 9”</b>.");
$("#todo-form").after(addHint);
function updateAddHint() {
  const v = $("#todo-in").value.trim();
  const p = v ? parseReminder(v) : null;
  addHint.innerHTML = p && p.at ? `🔔 Pengingat akan berbunyi <b>${esc(fmtRemind(p.at))}</b>` : "Tip: tulis waktu langsung, mis. <b>“Kirim RAB jam 3 sore”</b> atau <b>“besok jam 9”</b>.";
}
$("#todo-in").addEventListener("input", updateAddHint);
$("#done-head").addEventListener("click", (e) => {
  if (e.target.id === "done-clear") return;
  doneOpen = !doneOpen;
  renderTodos();
});
$("#done-clear").addEventListener("click", (e) => {
  e.stopPropagation();
  const now = Date.now();
  const list = todos().map((t) => (t.done && !t.deleted ? { ...t, deleted: true, text: "", updatedAt: now } : t));
  saveTodos(list);
  renderTodos();
  toast("Tugas selesai dibersihkan");
});

/* =========================================================
   FOKUS
   ========================================================= */

const DIAL = 603.2; // keliling r=96
const PLAY = '<svg viewBox="0 0 24 24"><path d="M7 4.5v15l12.5-7.5z"/></svg>';
const PAUSE = '<svg viewBox="0 0 24 24"><path d="M6.5 4.5h4v15h-4zM13.5 4.5h4v15h-4z"/></svg>';

function renderFocus() {
  const t = Timer.get();
  const p = settings().pomodoro;
  const left = Timer.left(t);
  const brk = t.mode !== "focus";
  $$("#focus-mode button").forEach((b) => b.classList.toggle("on", b.dataset.v === t.mode));
  $("#d-time").textContent = Timer.fmt(left);
  $("#d-label").textContent = brk ? (t.mode === "long" ? "Istirahat panjang" : "Istirahat sejenak") : `Sesi ${Math.min(t.round, p.rounds)} dari ${p.rounds}`;
  const frac = t.duration ? left / t.duration : 1;
  $("#d-val").style.strokeDashoffset = (DIAL * (1 - frac)).toFixed(1);
  const dial = $(".dial");
  dial.classList.toggle("break", brk);
  dial.classList.toggle("running", t.running);
  const btn = $("#f-start");
  btn.classList.toggle("break", brk && !t.running);
  btn.classList.toggle("pause", t.running);
  $("#f-start-ic").innerHTML = t.running ? PAUSE : PLAY;
  $("#f-start-lbl").textContent = t.running ? "Jeda" : left < t.duration ? "Lanjut" : "Mulai";
  $("#focus-meta").textContent = t.doneToday ? `🍅 ${t.doneToday} sesi hari ini` : "";
}

$("#f-start").addEventListener("click", () => {
  Timer.get().running ? Timer.pause() : Timer.start();
  renderFocus();
});
$("#f-reset").addEventListener("click", () => {
  Timer.reset();
  renderFocus();
});
$("#f-skip").addEventListener("click", () => {
  Timer.skip();
  renderFocus();
});
$$("#focus-mode button").forEach((b) =>
  b.addEventListener("click", () => {
    if (Timer.get().running && !confirmSwitch()) return;
    Timer.setMode(b.dataset.v);
    renderFocus();
  })
);
let switchArmed = 0;
function confirmSwitch() {
  if (Date.now() - switchArmed < 3000) return true;
  switchArmed = Date.now();
  toast("Timer sedang berjalan — klik sekali lagi untuk ganti mode");
  return false;
}
$$("[data-adj]").forEach((b) =>
  b.addEventListener("click", () => {
    Timer.adjust(Number(b.dataset.adj));
    renderFocus();
  })
);
setInterval(() => current === "focus" && !document.hidden && renderFocus(), 250);

/* =========================================================
   WORKSPACE
   ========================================================= */

const EMOJIS = ["📁", "📐", "💼", "🎓", "🏗️", "🎨", "💻", "📊", "🎵", "🚀"];
const PLAY_S = '<svg viewBox="0 0 24 24"><path d="M7 4.5v15l12.5-7.5z"/></svg>';
const EDIT_SVG = '<svg viewBox="0 0 24 24"><path d="M4 20h4L19 9l-4-4L4 16zM14 6l4 4"/></svg>';
const FOLDER_S = '<svg viewBox="0 0 32 32"><path d="M3 8.5A2.5 2.5 0 0 1 5.5 6h6.2c.7 0 1.3.3 1.8.8L15 8.3h11.5A2.5 2.5 0 0 1 29 10.8V24a2.5 2.5 0 0 1-2.5 2.5h-21A2.5 2.5 0 0 1 3 24z" fill="#3a9bf4"/></svg>';
const FILE_S = '<svg viewBox="0 0 32 32"><path d="M8 3.5h11l7 7v17a1.5 1.5 0 0 1-1.5 1.5h-16A1.5 1.5 0 0 1 7 27.5V5A1.5 1.5 0 0 1 8 3.5z" fill="#fff" stroke="#aeaeb2"/></svg>';
const APP_S = '<svg viewBox="0 0 42 42"><rect x="3" y="3" width="36" height="36" rx="9" fill="#8e8e93"/></svg>';
const iconCache = new Map();

function smallIcon(p) {
  const w = el("span", "ic-s", p.kind === "folder" ? FOLDER_S : p.kind === "app" ? APP_S : FILE_S);
  if (p.kind === "folder") return w;
  const apply = (url) => {
    if (!url) return;
    const img = new Image();
    img.src = url;
    img.onload = () => w.replaceChildren(img);
  };
  if (iconCache.has(p.path)) apply(iconCache.get(p.path));
  else
    invoke("file_icon", { path: p.path })
      .then((u) => {
        if (u) iconCache.set(p.path, u);
        apply(u);
      })
      .catch(() => {});
  return w;
}

const workspaces = () => Store.get("workspaces", []);

function renderWorkList() {
  const box = $("#work-list");
  const list = workspaces();
  box.replaceChildren();
  if (!list.length) {
    const e = el("div", "empty-state", '<div class="big">🗂️</div><b>Buka banyak hal dengan satu klik</b>Gabungkan aplikasi, folder, dan file yang biasa kamu buka bersamaan — misalnya Excel + folder proyek + PDF AHSP.');
    const b = el("button", "pill-btn primary", "Buat workspace");
    b.style.marginTop = "8px";
    b.addEventListener("click", () => openEditor(null));
    e.append(b);
    box.append(e);
    return;
  }
  for (const w of list) {
    const card = el("div", "ws-card");
    const top = el("div", "ws-top");
    top.append(el("div", "ws-emoji", esc(w.emoji || "📁")));
    const info = el("div", "ws-info");
    info.append(el("div", "ws-name", esc(w.name)), el("div", "ws-count", `${w.paths.length} item`));
    const edit = el("button", "ib ws-edit", EDIT_SVG);
    edit.title = "Ubah";
    edit.addEventListener("click", () => openEditor(w.id));
    const go = el("button", "ws-open", PLAY_S + "Buka");
    go.addEventListener("click", () => launchWorkspace(w, card));
    top.append(info, edit, go);
    const chips = el("div", "ws-items");
    w.paths.slice(0, 6).forEach((p) => {
      const c = el("span", "ws-chip");
      c.append(smallIcon(p), Object.assign(el("span"), { textContent: p.name }));
      chips.append(c);
    });
    if (w.paths.length > 6) chips.append(el("span", "ws-chip", `<span>+${w.paths.length - 6}</span>`));
    card.append(top, chips);
    box.append(card);
  }
}

async function launchWorkspace(w, card) {
  if (!w.paths.length) return toast("Workspace ini masih kosong");
  card.classList.remove("opening");
  void card.offsetWidth;
  card.classList.add("opening");
  toast(`Membuka ${w.paths.length} item…`);
  let failed = 0;
  for (const p of w.paths) {
    try {
      await invoke("open_item", { path: p.path });
    } catch (_) {
      failed++;
    }
    await new Promise((r) => setTimeout(r, 350));
  }
  if (failed) toast(`${failed} item tidak ditemukan — mungkin sudah dipindah`);
  else setTimeout(close, 400);
}

/* ---- Editor ---- */
let draft = null;

function openEditor(id) {
  const w = id ? workspaces().find((x) => x.id === id) : null;
  draft = w ? JSON.parse(JSON.stringify(w)) : { id: null, name: "", emoji: "📁", paths: [] };
  $("#we-name").value = draft.name;
  $("#we-delete").classList.toggle("hidden", !id);
  renderEditor();
  $("#work-list-view").classList.add("behind");
  $("#work-edit-view").classList.remove("off");
  setTimeout(() => $("#we-name").focus(), 250);
}
function closeEditor() {
  $("#work-list-view").classList.remove("behind");
  $("#work-edit-view").classList.add("off");
  draft = null;
  renderWorkList();
}

function renderEditor() {
  $("#we-emoji").textContent = draft.emoji;
  const er = $("#emoji-row");
  er.replaceChildren();
  EMOJIS.forEach((e) => {
    const b = el("button", e === draft.emoji ? "on" : "", e);
    b.addEventListener("click", () => {
      draft.emoji = e;
      renderEditor();
    });
    er.append(b);
  });
  $("#we-count").textContent = draft.paths.length ? `${draft.paths.length} item` : "";
  const items = $("#we-items");
  items.replaceChildren();
  items.className = draft.paths.length ? "card-list" : "";
  if (!draft.paths.length) {
    items.append(el("div", "we-empty", "Belum ada isi. Tambahkan dari tombol di bawah."));
  } else {
    draft.paths.forEach((p, i) => {
      const r = el("div", "cl-row");
      const rm = el("button", "mini-btn rem", "−");
      rm.title = "Keluarkan";
      rm.addEventListener("click", () => {
        draft.paths.splice(i, 1);
        renderEditor();
      });
      r.append(smallIcon(p), Object.assign(el("span", "nm"), { textContent: p.name, title: p.path }), rm);
      items.append(r);
    });
  }
  const pins = $("#we-pins");
  pins.replaceChildren();
  const avail = Store.get("items", []).filter((it) => !draft.paths.some((p) => p.path === it.path));
  $("#we-pins-head").classList.toggle("hidden", !avail.length);
  avail.forEach((it) => {
    const r = el("div", "cl-row");
    const add = el("button", "mini-btn add", "+");
    add.title = "Tambahkan";
    add.addEventListener("click", () => {
      draft.paths.push({ kind: it.kind, name: it.name, path: it.path });
      renderEditor();
    });
    r.append(smallIcon(it), Object.assign(el("span", "nm"), { textContent: it.name, title: it.path }), add);
    pins.append(r);
  });
}

$("#work-new").addEventListener("click", () => openEditor(null));
$("#we-back").addEventListener("click", closeEditor);
$("#we-emoji").addEventListener("click", () => {
  const i = EMOJIS.indexOf(draft.emoji);
  draft.emoji = EMOJIS[(i + 1) % EMOJIS.length];
  renderEditor();
});
$("#we-name").addEventListener("input", (e) => (draft.name = e.target.value));
$("#we-name").addEventListener("keydown", (e) => e.key === "Enter" && $("#we-save").click());
$$("[data-pick]").forEach((b) =>
  b.addEventListener("click", async () => {
    const picked = await withDialog(() => invoke("pick_items", { kind: b.dataset.pick }).catch(() => []));
    for (const p of picked || []) if (!draft.paths.some((x) => x.path === p.path)) draft.paths.push({ kind: p.kind, name: p.name, path: p.path });
    renderEditor();
  })
);
$("#we-save").addEventListener("click", () => {
  const name = (draft.name || "").trim();
  if (!name) {
    $("#we-name").focus();
    $("#we-name").animate([{ transform: "translateX(0)" }, { transform: "translateX(-6px)" }, { transform: "translateX(6px)" }, { transform: "translateX(0)" }], { duration: 300 });
    return toast("Beri nama workspace dulu");
  }
  const list = workspaces();
  if (draft.id) {
    const i = list.findIndex((w) => w.id === draft.id);
    if (i >= 0) list[i] = { ...draft, name };
  } else list.push({ ...draft, id: uid(), name });
  Store.set("workspaces", list);
  toast("Workspace disimpan");
  closeEditor();
});
let delArmed = false;
$("#we-delete").addEventListener("click", (e) => {
  if (!delArmed) {
    delArmed = true;
    e.currentTarget.textContent = "Klik sekali lagi untuk menghapus";
    setTimeout(() => {
      delArmed = false;
      $("#we-delete").textContent = "Hapus workspace";
    }, 3000);
    return;
  }
  delArmed = false;
  e.currentTarget.textContent = "Hapus workspace";
  Store.set("workspaces", workspaces().filter((w) => w.id !== draft.id));
  toast("Workspace dihapus");
  closeEditor();
});

/* =========================================================
   WARNA
   ========================================================= */

let selColor = null;
const colors = () => Store.get("colorHistory", []);
function hexToRgb(hex) {
  const n = parseInt(hex.replace("#", ""), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}
function rgbToHsl(r, g, b) {
  r /= 255; g /= 255; b /= 255;
  const max = Math.max(r, g, b), min = Math.min(r, g, b);
  let h = 0, s = 0;
  const l = (max + min) / 2;
  if (max !== min) {
    const d = max - min;
    s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
    h = max === r ? (g - b) / d + (g < b ? 6 : 0) : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    h *= 60;
  }
  return [Math.round(h), Math.round(s * 100), Math.round(l * 100)];
}
function renderColor() {
  const list = colors();
  const cur = selColor || (list[0] && list[0].hex) || "#0A84FF";
  const [r, g, b] = hexToRgb(cur);
  const [h, s, l] = rgbToHsl(r, g, b);
  $("#swatch-big").style.background = cur;
  const vals = $("#swatch-vals");
  vals.replaceChildren();
  for (const [k, v] of [["HEX", cur.toUpperCase()], ["RGB", `rgb(${r}, ${g}, ${b})`], ["HSL", `hsl(${h}, ${s}%, ${l}%)`]]) {
    const row = el("button", "sv", `<span>${k}</span><b>${esc(v)}</b><i>Salin</i>`);
    row.addEventListener("click", () => copy(v, k + " disalin"));
    vals.append(row);
  }
  const box = $("#swatches");
  box.replaceChildren();
  if (!list.length) box.append(el("div", "hist-empty", "Belum ada warna yang diambil."));
  list.slice(0, 32).forEach((c) => {
    const sw = el("button", "sw" + (c.hex === cur ? " on" : ""));
    sw.style.background = c.hex;
    sw.title = c.hex;
    sw.addEventListener("click", () => {
      selColor = c.hex;
      renderColor();
    });
    box.append(sw);
  });
}
$("#pick-btn").addEventListener("click", async () => {
  selColor = null;
  if (DEMO) {
    const hex = "#" + Math.floor(Math.random() * 0xffffff).toString(16).padStart(6, "0").toUpperCase();
    Store.set("colorHistory", [{ hex, at: Date.now() }, ...colors().filter((c) => c.hex !== hex)].slice(0, 32));
    return renderColor();
  }
  keepOpen = true;
  try {
    await invoke("pick_color");
  } catch (e) {
    toast(String(e));
  } finally {
    setTimeout(() => (keepOpen = false), 600);
  }
});
$("#color-clear").addEventListener("click", () => {
  Store.set("colorHistory", []);
  selColor = null;
  renderColor();
});

/* =========================================================
   MUSIK & VOLUME
   ========================================================= */

const MU_PLAY = '<svg viewBox="0 0 24 24"><path d="M7 4.5v15l12.5-7.5z"/></svg>';
const MU_PAUSE = '<svg viewBox="0 0 24 24"><path d="M6.5 4.5h4v15h-4zM13.5 4.5h4v15h-4z"/></svg>';
const SPK = (lvl, muted) =>
  `<svg viewBox="0 0 24 24"><path d="M4 9.5h3.5L12 5.5v13l-4.5-4H4z"/>${muted ? '<path d="M16 9.5l5 5M21 9.5l-5 5"/>' : (lvl > 0 ? '<path d="M15.5 9.5a3.5 3.5 0 0 1 0 5"/>' : "") + (lvl > 0.5 ? '<path d="M18 7a7 7 0 0 1 0 10"/>' : "")}</svg>`;
let muKey = "";
let volDragging = false;
async function renderMusic() {
  let m = null;
  try {
    m = await invoke("media_info", { withThumb: false });
  } catch (_) {}
  const has = m && (m.title || m.artist);
  $("#mu-body").classList.toggle("hidden", !has);
  $("#mu-empty").classList.toggle("hidden", !!has);
  if (has) {
    $("#mu-body").classList.toggle("paused", !m.playing);
    $("#mu-title").textContent = m.title || "Tanpa judul"; $("#mu-title").toggleAttribute("data-raw", !!m.title);
    $("#mu-artist").textContent = m.artist || "";
    const app = String(m.app || "").split(/[\\!]/).pop().replace(/\.exe$/i, "");
    $("#mu-app").textContent = app ? "dari " + app.charAt(0).toUpperCase() + app.slice(1) : "";
    $("#mu-play").innerHTML = m.playing ? MU_PAUSE : MU_PLAY;
    const key = m.title + "|" + m.artist;
    if (key !== muKey) {
      muKey = key;
      const art = $("#mu-art");
      art.style.backgroundImage = "";
      art.classList.add("empty");
      invoke("media_info", { withThumb: true })
        .then((f) => {
          if (f && f.thumb && muKey === key) {
            art.style.backgroundImage = `url("${f.thumb}")`;
            art.classList.remove("empty");
          }
        })
        .catch(() => {});
    }
  } else {
    muKey = "";
    $("#mu-app").textContent = "";
  }
  if (!volDragging) {
    try {
      const v = await invoke("volume_get");
      if (v) showVol(v.level, v.muted);
    } catch (_) {}
  }
}
let volMuted = false;
function showVol(level, muted) {
  volMuted = muted;
  const pct = Math.round(level * 100);
  const r = $("#vol");
  r.value = pct;
  r.style.setProperty("--fill", (muted ? 0 : pct) + "%");
  $("#vol-val").textContent = muted ? "Bisu" : pct + "%";
  $("#vol-mute").innerHTML = SPK(level, muted);
  $("#vol-mute").title = muted ? "Bunyikan" : "Bisukan";
}
async function mu(action) {
  await invoke("media_control", { action }).catch(() => {});
  setTimeout(renderMusic, 300);
}
$("#mu-prev").addEventListener("click", () => mu("prev"));
$("#mu-next").addEventListener("click", () => mu("next"));
$("#mu-play").addEventListener("click", () => mu("toggle"));
let volRaf = 0;
$("#vol").addEventListener("input", (e) => {
  volDragging = true;
  const v = Number(e.target.value);
  showVol(v / 100, false);
  cancelAnimationFrame(volRaf);
  volRaf = requestAnimationFrame(() => invoke("volume_set", { level: v / 100, mute: null }).catch(() => {}));
});
$("#vol").addEventListener("change", () => setTimeout(() => (volDragging = false), 400));
$("#vol-mute").addEventListener("click", async () => {
  await invoke("volume_set", { level: null, mute: !volMuted }).catch(() => {});
  renderMusic();
});
setInterval(() => current === "music" && !document.hidden && renderMusic(), 1500);

/* ---------------- Daftar tampilan ---------------- */

/* =========================================================
   KALENDER (panel) — dipakai saat bar mendatar
   ========================================================= */
const pcal = { y: new Date().getFullYear(), m: new Date().getMonth(), selected: new Date() };
function renderCalView() {
  const v = $('.view[data-view="calendar"]');
  const s = settings();
  if (!v.querySelector(".calx")) {
    v.innerHTML = `<header class="vh"><h1>Kalender</h1><button class="link" id="pcal-today">Hari ini</button></header><div class="calx pcalx" id="pcalx"></div><div class="pcal-day scroll-view" id="pcal-day"></div>`;
    $("#pcal-today").addEventListener("click", () => {
      const n = new Date();
      Object.assign(pcal, { y: n.getFullYear(), m: n.getMonth(), selected: n });
      renderCalView();
    });
  }
  Cal.render($("#pcalx"), pcal, {
    hijri: s.calHijri !== false,
    pasaran: s.calPasaran !== false,
    marks: Cal.marksFor(Store.get("todos", [])),
    onChange: (x) => (Object.assign(pcal, x), renderCalView()),
    onSelect: (d) => ((pcal.selected = d), renderCalView()),
  });
  const d = pcal.selected;
  const k = Cal.key(d);
  const hol = Cal.holiday(d);
  const list = Cal.todosOn(Store.get("todos", []), k);
  const box = $("#pcal-day");
  let h = `<div class="cxd-h"><b>${Cal.longDate(d)}</b><span>${esc(Cal.subLine(d, { hijri: s.calHijri !== false, pasaran: s.calPasaran !== false }))}</span></div>`;
  if (hol) h += `<span class="cxd-hol ${hol.type === "cuti" ? "cuti" : ""}">${hol.type === "cuti" ? "🏖️ " : "🎉 "}${esc(hol.name)}</span>`;
  h += `<div class="cxd-list">${list.length ? list.map((t) => `<div class="cxd-item${t.done ? " done" : ""}" data-id="${t.id}"><button class="check${t.done ? " on" : ""}"><svg viewBox="0 0 12 12"><path d="M2.5 6.2l2.3 2.3L9.5 3.6"/></svg></button><span data-raw>${esc(t.text)}</span></div>`).join("") : `<div class="cxd-empty">Tidak ada tugas di tanggal ini.</div>`}</div>`;
  h += `<form class="cxd-add"><span>+</span><input placeholder="Tambah tugas untuk ${d.getDate()} ${Cal.MONTHS[d.getMonth()].slice(0, 3)}…" maxlength="300" /></form>`;
  box.innerHTML = h;
  box.querySelectorAll(".cxd-item .check").forEach((c) =>
    c.addEventListener("click", () => {
      const id = c.closest(".cxd-item").dataset.id;
      const all = Store.get("todos", []);
      const t = all.find((x) => x.id === id);
      if (!t) return;
      t.done = !t.done;
      t.doneAt = t.done ? Date.now() : 0;
      t.updatedAt = Date.now();
      Store.set("todos", all);
    })
  );
  box.querySelector("form").addEventListener("submit", (e) => {
    e.preventDefault();
    const inp = e.target.querySelector("input");
    const val = inp.value.trim();
    if (!val) return;
    const pr = parseReminder(val);
    let at = pr.at;
    if (at) {
      const t = new Date(at);
      at = new Date(d.getFullYear(), d.getMonth(), d.getDate(), t.getHours(), t.getMinutes()).getTime();
      if (at < Date.now()) at = null;
    }
    const all = Store.get("todos", []);
    all.unshift({ id: uid(), text: pr.text, done: false, due: k, ...(at ? { remindAt: at } : {}), createdAt: Date.now(), updatedAt: Date.now() });
    Store.set("todos", all);
    setTimeout(() => $("#pcal-day input") && $("#pcal-day input").focus(), 30);
  });
}

const keepFn = (v) => {
  keepOpen = v;
  if (!v && !DEMO) T.window.getCurrentWindow().setFocus().catch(() => {});
};
LanTool.setKeepOpen(keepFn);
PhoneTool.setKeepOpen(keepFn);
TokoTool.setKeepOpen(keepFn);
ExtHost.setKeepOpen(keepFn);
ReceiptTool.setKeepOpen(keepFn);
DocTools.setKeepOpen((v) => {
  keepOpen = v;
  if (!v && !DEMO) T.window.getCurrentWindow().setFocus().catch(() => {});
});

/* Seret file dari File Explorer langsung ke panel */
if (!DEMO) {
  T.webview.getCurrentWebview().onDragDropEvent((ev) => {
    const p = ev.payload;
    const zone = $("#pdrop");
    // alat tambahan yang menerima file (mis. TeCloud) menangani seretan sendiri
    const extId = current.startsWith("x-") ? current.slice(2) : "";
    if (extId && ExtHost.wantsDrop(extId)) {
      if (p.type === "enter" || p.type === "over") ExtHost.drag(extId, true);
      else if (p.type === "leave") ExtHost.drag(extId, false);
      else if (p.type === "drop") {
        ExtHost.drag(extId, false);
        if ((p.paths || []).length) ExtHost.drop(extId, p.paths);
      }
      return;
    }
    const can = ["pdf", "image", "rename", "lan", "phone"].includes(current);
    if (p.type === "enter" || p.type === "over") {
      $("#pdrop-t").textContent = current === "phone" ? "Lepaskan untuk mengirim ke HP" : can ? "Lepaskan untuk memproses" : "Lepaskan untuk membuka alat PDF";
      zone.classList.add("on");
    } else if (p.type === "leave") zone.classList.remove("on");
    else if (p.type === "drop") {
      zone.classList.remove("on");
      const paths = p.paths || [];
      if (!paths.length) return;
      if (!can) {
        const isImg = paths.every((x) => /\.(jpe?g|png|webp|bmp|gif|tiff?)$/i.test(x));
        const tool = isImg ? "image" : paths.some((x) => /\.pdf$/i.test(x)) ? "pdf" : "rename";
        if (!TOOLS.some((t) => t.id === tool)) renderTabs(tool);
        switchView(tool, true);
      }
      if (current === "lan") return LanTool.onDrop(paths);
      if (current === "phone") return PhoneTool.onDrop(paths);
      DocTools.onDrop(current, paths);
    }
  });
}

const VIEWS = {
  calc: { show: () => (calcMode === "calc" ? (renderHist(), updateCalc()) : updateConv()) },
  clip: { show: renderClip },
  todo: { show: renderTodos },
  focus: { show: renderFocus },
  work: { show: () => (draft ? renderEditor() : renderWorkList()) },
  color: { show: renderColor },
  music: { show: renderMusic },
  calendar: { show: renderCalView },
  pdf: { show: DocTools.render.pdf },
  image: { show: DocTools.render.image },
  rename: { show: DocTools.render.rename },
  qr: { show: DocTools.render.qr },
  lan: { show: () => LanTool.show() },
  phone: { show: () => PhoneTool.show() },
  care: { show: () => CareTool.show() },
  receipt: { show: () => ReceiptTool.show() },
  update: { show: () => UpdateTool.show() },
  alat: { show: () => AlatTool.show() },
  notif: { show: () => NotifTool.show() },
  cap: { show: () => CapTool.show() },
  asisten: { show: () => AsistenTool.show() },
  otomasi: { show: () => OtomasiTool.show() },
  perangkat: { show: () => PerangkatTool.show() },
  dev: { show: () => DevTool.show() },
  store: { show: () => TokoTool.show() },
};

/* ---------------- Mulai ---------------- */

(async function start() {
  await Store.init();
  await Store.load("clipHistory");
  applyTheme(settings(), false);
  ensureExtViews();
  renderTabs();
  renderKeys();
  renderConvCats();
  fillUnits();

  Store.on("settings", () => {
    applyTheme(settings(), false);
    if (current === "clip") renderClip();
    if (current === "focus") renderFocus();
    if (current === "calendar") renderCalView();
    const ids = visibleTools(current).map((t) => t.id).join();
    if (ids !== TOOLS.map((t) => t.id).join()) {
      renderTabs();
      if (current) switchView(current, false);
    }
  });
  Store.on("exts", () => {
    ensureExtViews();
    const gone = current && current.startsWith("x-") && !PANEL_TOOLS.some((t) => t.id === current);
    renderTabs(gone ? "store" : current);
    if (gone) switchView("store", false);
    else if (current) switchView(current, false);
  });
  Store.on(["clipHistory", "snippets"], () => current === "clip" && renderClip());
  Store.on("todos", () => (current === "todo" && renderTodos(), current === "calendar" && renderCalView()));
  Store.on("timer", () => current === "focus" && renderFocus());
  Store.on(["workspaces", "items"], () => current === "work" && (draft ? renderEditor() : renderWorkList()));
  Store.on("calcHistory", () => current === "calc" && renderHist());
  Store.on("colorHistory", () => current === "color" && renderColor());

  const [tool, from] = decodeURIComponent(location.hash.slice(1) || "calc:right").split(":");
  openTool(tool, from);
})();

// Panel berubah lebar → geser ulang penanda tab
window.addEventListener("resize", () => {
  closeSwitcher();
});
Store.on && Store.on("badges", paintBadges);
Store.on && Store.on(["todos", "lanUnread", "phoneUnread", "shopUpdates"], paintBadges);

/* Panel tidak boleh tergeser ke samping (mis. saat isi alat meminta fokus) */
{
  const pop = document.querySelector(".pop");
  if (pop) pop.addEventListener("scroll", () => { if (pop.scrollLeft) pop.scrollLeft = 0; });
}
