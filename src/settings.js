"use strict";
/* Jendela Pengaturan. Semua perubahan langsung disimpan ke penyimpanan
   bersama; bar & panel ikut berubah seketika. */

const { Store, invoke, settings, patchSettings, applyTheme, $, $$, el, esc, toast, timeAgo, DEMO, T } = SB;

const HINTS = {
  left: "Bar vertikal di tepi kiri layar.",
  right: "Bar vertikal di tepi kanan layar.",
  taskbar: "Bar memanjang menempel tepat di atas taskbar. Kalau taskbar di atas layar, bar menempel di bawahnya.",
};

function setSeg(sel, v) {
  $$(sel + " button").forEach((b) => b.classList.toggle("on", b.dataset.v === String(v)));
}

const THICK = { v: { s: 280, m: 320, l: 380, min: 240, max: 480 }, h: { s: 120, m: 144, l: 168, min: 100, max: 240 } };
function thickInfo(s) {
  const h = s.side === "taskbar";
  const t = THICK[h ? "h" : "v"];
  const custom = Number(h ? s.thickH : s.thickV);
  return { h, t, value: custom || t[s.size] || t.m };
}
function fill() {
  const s = settings();
  applyTheme(s, false);
  setSeg("#seg-side", s.side);
  setSeg("#seg-size", s.size);
  setSeg("#seg-theme", s.theme);
  setSeg("#seg-clipmax", s.clipMax);
  $("#side-hint").textContent = HINTS[s.side] || "";
  setSeg("#seg-reserve", s.reserve ? "1" : "0");
  $("#reserve-hint").textContent = s.reserve
    ? "Explorer, browser, dan aplikasi lain berhenti di tepi Slide Bar"
    : "Jendela lain boleh menutupi Slide Bar (seperti widget desktop). Panel alat tetap muncul di atas";
  $("#opt-blur").checked = !!s.blur;
  $("#opt-clip").checked = s.clipEnabled !== false;
  $("#opt-gtasks").checked = !!s.gtasks;
  renderGtasksPerm();
  const r = $("#opt-transparency");
  if (document.activeElement !== r) r.value = s.transparency;
  r.style.setProperty("--fill", (s.transparency / 90) * 100 + "%");
  $("#t-val").textContent = Math.round(s.transparency) + "%";
  const ti = thickInfo(s);
  const th = $("#opt-thick");
  th.min = ti.t.min;
  th.max = ti.t.max;
  if (document.activeElement !== th) th.value = ti.value;
  th.style.setProperty("--fill", ((ti.value - ti.t.min) / (ti.t.max - ti.t.min)) * 100 + "%");
  $("#thick-lbl").textContent = ti.h ? "Tinggi bar" : "Lebar bar";
  $("#thick-val").textContent = ti.value + " px";
  const is = Number(s.iconScale) || 100;
  const ir = $("#opt-iconscale");
  if (document.activeElement !== ir) ir.value = is;
  ir.style.setProperty("--fill", ((is - 60) / 80) * 100 + "%");
  $("#is-val").textContent = is + "%";
  $$("[data-widget]").forEach((c) => (c.checked = s.widgets[c.dataset.widget] !== false));
  if (document.activeElement !== $("#pm-focus")) $("#pm-focus").value = s.pomodoro.focus;
  if (document.activeElement !== $("#pm-short")) $("#pm-short").value = s.pomodoro.short;
  $("#opt-hijri").checked = s.calHijri !== false;
  $("#opt-pasaran").checked = s.calPasaran !== false;
  setSeg("#seg-rows", String(Number(s.toolRows) === 2 ? 2 : 1));
  $("#rows-hint").textContent = s.side === "taskbar" ? "Dua baris membuat bar mendatar lebih ringkas" : "Berlaku saat bar di posisi taskbar (mendatar)";
  renderToolList();
  fillDock(s);
}

/* ---------- Dock ---------- */
function fillDock(s) {
  const d = s.dock;
  $("#opt-dock").checked = !!d.enabled;
  $("#dock-opts").classList.toggle("off", !d.enabled);
  setSeg("#seg-dockpos", d.pos);
  setSeg("#seg-dockmode", d.mode);
  const sz = $("#opt-docksize");
  if (document.activeElement !== sz) sz.value = d.size;
  sz.style.setProperty("--fill", ((d.size - 36) / 36) * 100 + "%");
  $("#docksize-val").textContent = d.size + " px";
  const mg = $("#opt-dockmag");
  const mv = Math.round(d.mag * 100);
  if (document.activeElement !== mg) mg.value = mv;
  mg.style.setProperty("--fill", ((mv - 100) / 120) * 100 + "%");
  $("#dockmag-val").textContent = mv === 100 ? "Mati" : mv + "%";
  $$("[data-dock]").forEach((c) => (c.checked = !!d[c.dataset.dock]));
  const off = $("#opt-dockoff");
  const ov = Number(d.offset) || 0;
  if (document.activeElement !== off) off.value = ov;
  off.style.setProperty("--fill", (ov / 300) * 100 + "%");
  $("#dockoff-val").textContent = ov ? ov + " px" : "Menempel";
  renderProfiles();
  renderDockApps();
  $("#opt-updauto").checked = (s.update || {}).auto !== false;
}

/* ---------- Pembaruan ---------- */
let updInfo = null;
const fmtMb = (b) => (b / 1e6).toFixed(1).replace(".", ",") + " MB";
async function checkUpdate(manual) {
  const btn = $("#upd-btn");
  btn.disabled = true;
  btn.textContent = "Memeriksa…";
  try {
    updInfo = await invoke("update_check");
    Store.set("updateInfo", { ...updInfo, checkedAt: Date.now() });
    patchSettings({ update: { ...(settings().update || {}), lastCheck: Date.now() } });
    showUpdate();
    if (manual && !updInfo.available) toast("Slide Bar sudah versi terbaru");
  } catch (e) {
    $("#upd-state").textContent = String(e);
    btn.textContent = "Coba lagi";
  }
  btn.disabled = false;
}
function showUpdate() {
  const btn = $("#upd-btn");
  if (updInfo && updInfo.available) {
    $("#upd-state").textContent = `Versi ${updInfo.version} tersedia${updInfo.size ? " · " + fmtMb(updInfo.size) : ""} (sekarang ${updInfo.current})`;
    btn.textContent = "Perbarui sekarang";
    btn.classList.add("go");
    const n = $("#upd-notes");
    n.classList.toggle("hidden", !updInfo.notes);
    n.textContent = updInfo.notes || "";
  } else {
    $("#upd-state").textContent = `Versi ${SB.APP_INFO.version} · sudah terbaru`;
    btn.textContent = "Periksa pembaruan";
    btn.classList.remove("go");
  }
}
$("#upd-btn").addEventListener("click", async () => {
  if (!(updInfo && updInfo.available)) return checkUpdate(true);
  const btn = $("#upd-btn");
  btn.disabled = true;
  btn.textContent = "Mengunduh…";
  $("#upd-bar").classList.remove("hidden");
  try {
    await invoke("update_install");
    $("#upd-state").textContent = "Memasang… Slide Bar akan terbuka lagi sebentar lagi";
  } catch (e) {
    toast(String(e));
    btn.disabled = false;
    btn.textContent = "Coba lagi";
    $("#upd-bar").classList.add("hidden");
  }
});
SB.listen("update-progress", (p) => {
  if (p.stage === "download" && p.total) $("#upd-fill").style.width = Math.round((p.done / p.total) * 100) + "%";
  if (p.stage === "verified") ($("#upd-fill").style.width = "100%"), ($("#upd-btn").textContent = "Memasang…");
});
$("#opt-updauto").addEventListener("change", (e) => patchSettings({ update: { ...(settings().update || {}), auto: e.target.checked } }));

/* Daftar aplikasi Dock (profil aktif): lepas, ubah urutan, tambah */
const curDockProf = () => {
  const p = dockProfiles();
  return p.list.find((x) => x.id === p.active) || p.list[0];
};
function saveDockProf(fn) {
  const p = structuredClone(dockProfiles());
  const c = p.list.find((x) => x.id === p.active) || p.list[0];
  c.apps ||= [];
  fn(c);
  Store.set("dockProfiles", p);
}
function renderDockApps() {
  const box = $("#dock-apps");
  const c = curDockProf();
  const apps = c.apps || [];
  $("#dapps-hint").textContent = `Profil “${c.name}” · ${apps.length} aplikasi`;
  const sig = JSON.stringify(apps.map((a) => a.path));
  if (box.dataset.sig === sig) return;
  box.dataset.sig = sig;
  box.replaceChildren();
  if (!apps.length) box.append(el("div", "dl-empty", "Belum ada aplikasi. Klik “+ Tambah aplikasi”."));
  apps.forEach((a, i) => {
    const r = el("div", "dl-row");
    r.innerHTML = `<span class="dl-ic"></span><span class="dl-n">${esc(a.name)}</span>`;
    invoke("file_icon", { path: a.path }).then((u) => u && (r.querySelector(".dl-ic").innerHTML = `<img src="${u}" alt="" />`)).catch(() => {});
    const mk = (t, title, fn, dis) => {
      const b = el("button", "tl-b", t);
      b.title = title;
      b.disabled = !!dis;
      b.addEventListener("click", fn);
      return b;
    };
    r.append(
      mk("▲", "Naikkan", () => saveDockProf((c) => ([c.apps[i - 1], c.apps[i]] = [c.apps[i], c.apps[i - 1]])), i === 0),
      mk("▼", "Turunkan", () => saveDockProf((c) => ([c.apps[i + 1], c.apps[i]] = [c.apps[i], c.apps[i + 1]])), i === apps.length - 1),
      mk("✕", "Lepas dari Dock", () => saveDockProf((c) => c.apps.splice(i, 1)))
    );
    box.append(r);
  });
  if (!$("#dapps-pick").classList.contains("hidden")) drawAppPick();
}
let installed = null;
async function drawAppPick() {
  if (!installed) {
    try {
      installed = ((await invoke("search_sources")).apps || []).sort((a, b) => a.name.localeCompare(b.name, "id"));
    } catch (_) {
      installed = [];
    }
  }
  const t = $("#dapps-q").value.trim().toLowerCase();
  const inDock = new Set((curDockProf().apps || []).map((a) => a.path.toLowerCase()));
  const list = $("#dapps-list");
  list.replaceChildren();
  const hits = installed.filter((a) => !t || a.name.toLowerCase().includes(t)).slice(0, 80);
  if (!hits.length) list.append(el("div", "dl-empty", t ? "Tidak ditemukan — coba “Pilih file…”" : "Daftar aplikasi tidak tersedia"));
  for (const a of hits) {
    const on = inDock.has(a.path.toLowerCase());
    const b = el("button", "dp-it" + (on ? " on" : ""), `<span class="dl-ic"></span><span class="dl-n">${esc(a.name)}</span><span class="dp-st">${on ? "✓ Di Dock" : "+ Tambah"}</span>`);
    invoke("file_icon", { path: a.path }).then((u) => u && (b.querySelector(".dl-ic").innerHTML = `<img src="${u}" alt="" />`)).catch(() => {});
    b.addEventListener("click", () => {
      saveDockProf((c) => {
        const k = c.apps.findIndex((x) => x.path.toLowerCase() === a.path.toLowerCase());
        if (k >= 0) c.apps.splice(k, 1);
        else c.apps.push({ path: a.path, name: a.name });
      });
      setTimeout(drawAppPick, 30);
    });
    list.append(b);
  }
}
$("#dapps-add").addEventListener("click", () => {
  const pk = $("#dapps-pick");
  pk.classList.toggle("hidden");
  if (!pk.classList.contains("hidden")) {
    drawAppPick();
    setTimeout(() => $("#dapps-q").focus(), 50);
  }
});
$("#dapps-q").addEventListener("input", drawAppPick);
$("#dapps-file").addEventListener("click", async () => {
  const picked = (await invoke("pick_items", { kind: "app" }).catch(() => [])) || [];
  if (picked.length) saveDockProf((c) => picked.forEach((x) => !c.apps.some((a) => a.path.toLowerCase() === x.path.toLowerCase()) && c.apps.push({ path: x.path, name: x.name })));
});
$("#opt-dockoff").addEventListener("input", (e) => {
  const v = Number(e.target.value);
  $("#dockoff-val").textContent = v ? v + " px" : "Menempel";
  e.target.style.setProperty("--fill", (v / 300) * 100 + "%");
});
$("#opt-dockoff").addEventListener("change", (e) => patchSettings({ dock: { offset: Number(e.target.value) } }));
const dockProfiles = () => {
  const p = Store.get("dockProfiles", null);
  return p && p.list && p.list.length ? p : { active: "p1", list: [{ id: "p1", name: "Utama", apps: [], stacks: [], from: "", to: "" }] };
};
function renderProfiles() {
  const box = $("#prof-list");
  const p = dockProfiles();
  const sig = JSON.stringify([p.active, p.list.map((x) => [x.id, x.name, x.from, x.to, (x.apps || []).length, (x.stacks || []).length])]);
  if (box.dataset.sig === sig || box.contains(document.activeElement)) return;
  box.dataset.sig = sig;
  box.replaceChildren();
  const save = (fn) => {
    const next = structuredClone(dockProfiles());
    fn(next);
    Store.set("dockProfiles", next);
  };
  p.list.forEach((x, i) => {
    const r = el("div", "prow" + (x.id === p.active ? " on" : ""));
    r.innerHTML = `<button class="pr-act" title="Pakai profil ini"></button><input class="pr-name" maxlength="20" value="${esc(x.name)}" /><span class="pr-cnt">${(x.apps || []).length} aplikasi</span><input class="pr-t" placeholder="08.00" maxlength="5" value="${esc(x.from || "")}" title="Mulai otomatis" />–<input class="pr-t" placeholder="16.00" maxlength="5" value="${esc(x.to || "")}" title="Selesai" /><button class="pr-del" title="Hapus profil">✕</button>`;
    r.querySelector(".pr-act").addEventListener("click", () => save((n) => (n.active = x.id)));
    const [nm, f, t] = r.querySelectorAll("input");
    nm.addEventListener("change", () => save((n) => (n.list[i].name = nm.value.trim() || "Profil " + (i + 1))));
    const okTime = (v) => !v || /^\d{1,2}[.:]\d{2}$/.test(v);
    for (const [inp, key] of [[f, "from"], [t, "to"]])
      inp.addEventListener("change", () => {
        const v = inp.value.trim().replace(":", ".");
        if (!okTime(v)) return toast("Tulis jam seperti 08.00");
        save((n) => (n.list[i][key] = v));
      });
    const del = r.querySelector(".pr-del");
    del.disabled = p.list.length < 2;
    del.addEventListener("click", () => {
      if (!confirm(`Hapus profil "${x.name}"? Daftar aplikasinya ikut terhapus.`)) return;
      save((n) => {
        n.list.splice(i, 1);
        if (n.active === x.id) n.active = n.list[0].id;
      });
    });
    box.append(r);
  });
}
$("#prof-add").addEventListener("click", () => {
  const p = structuredClone(dockProfiles());
  const id = "p" + Date.now().toString(36);
  p.list.push({ id, name: "Profil " + (p.list.length + 1), apps: [], stacks: [], from: "", to: "" });
  Store.set("dockProfiles", p);
});
$("#opt-dock").addEventListener("change", (e) => patchSettings({ dock: { enabled: e.target.checked, enabledAt: e.target.checked ? Date.now() : 0 } }));
$$("#seg-dockpos button").forEach((b) => b.addEventListener("click", () => patchSettings({ dock: { pos: b.dataset.v } })));
$$("#seg-dockmode button").forEach((b) => b.addEventListener("click", () => patchSettings({ dock: { mode: b.dataset.v } })));
$("#opt-docksize").addEventListener("input", (e) => {
  $("#docksize-val").textContent = e.target.value + " px";
  e.target.style.setProperty("--fill", ((e.target.value - 36) / 36) * 100 + "%");
});
$("#opt-docksize").addEventListener("change", (e) => patchSettings({ dock: { size: Number(e.target.value) } }));
$("#opt-dockmag").addEventListener("input", (e) => {
  const v = Number(e.target.value);
  $("#dockmag-val").textContent = v === 100 ? "Mati" : v + "%";
  e.target.style.setProperty("--fill", ((v - 100) / 120) * 100 + "%");
});
$("#opt-dockmag").addEventListener("change", (e) => patchSettings({ dock: { mag: Number(e.target.value) / 100 } }));
$$("[data-dock]").forEach((c) => c.addEventListener("change", () => patchSettings({ dock: { [c.dataset.dock]: c.checked } })));

/* ---------- Daftar alat: tampil/sembunyi & urutan ---------- */
$("#open-store").addEventListener("click", () => invoke("open_panel", { tool: "store", ax: screen.width - 60, ay: 120 }).catch((e) => toast(String(e))));
function renderToolList() {
  const box = $("#tool-list");
  const list = SB.toolOrder();
  const sig = list.map((t) => t.id + (t.on ? 1 : 0)).join();
  if (box.dataset.sig === sig) return;
  box.dataset.sig = sig;
  const save = (arr) => patchSettings({ tools: arr.map((t) => ({ id: t.id, on: t.on })) });
  box.replaceChildren();
  list.forEach((t, i) => {
    const r = el("div", "tl-row" + (t.on ? "" : " off"));
    r.innerHTML = `${SB.toolIcon(t, 26)}<span class="tl-n">${esc(t.name)}</span>`;
    const mv = (d) => {
      const arr = SB.toolOrder();
      const j = i + d;
      if (j < 0 || j >= arr.length) return;
      [arr[i], arr[j]] = [arr[j], arr[i]];
      SB.flip(box, () => save(arr));
    };
    const up = el("button", "tl-b", "▲");
    up.title = "Naikkan";
    up.disabled = i === 0;
    up.addEventListener("click", () => mv(-1));
    const dn = el("button", "tl-b", "▼");
    dn.title = "Turunkan";
    dn.disabled = i === list.length - 1;
    dn.addEventListener("click", () => mv(1));
    const sw = el("input", "switch");
    sw.type = "checkbox";
    sw.checked = t.on;
    sw.addEventListener("change", () => {
      const arr = SB.toolOrder();
      arr[i].on = sw.checked;
      if (!arr.some((x) => x.on)) {
        sw.checked = true;
        return toast("Sisakan minimal satu alat");
      }
      save(arr);
    });
    r.append(up, dn, sw);
    box.append(r);
  });
}

/* ---------- Memori Slide Bar ---------- */
const fmb = (b) => (b >= 1e9 ? (b / 1e9).toFixed(2).replace(".", ",") + " GB" : Math.round(b / 1e6) + " MB");
async function updateMem() {
  try {
    const u = await invoke("app_usage");
    $("#mem-total").textContent = fmb(u.total);
    const pct = (x) => (u.total ? Math.max(3, (x / u.total) * 100) : 0);
    $("#mem-grid").innerHTML = `<div class="membar"><i style="width:${pct(u.core)}%;background:var(--accent)"></i><i style="width:${pct(u.view)}%;background:#af52de"></i></div>
      <div class="memleg"><span><i style="background:var(--accent)"></i>Aplikasi inti <b>${fmb(u.core)}</b></span><span><i style="background:#af52de"></i>Tampilan WebView2 <b>${fmb(u.view)}</b></span><span>${u.processes} proses · CPU ${u.cpu.toFixed(1).replace(".", ",")}%</span></div>`;
  } catch (_) {}
}

/* ---------- Kontrol ---------- */
for (const [sel, key, num] of [["#seg-side", "side"], ["#seg-size", "size"], ["#seg-theme", "theme"], ["#seg-clipmax", "clipMax", true]]) {
  $$(sel + " button").forEach((b) =>
    b.addEventListener("click", () => {
      const patch = { [key]: num ? Number(b.dataset.v) : b.dataset.v };
      // memilih ukuran baku menghapus ukuran khusus dari slider
      if (key === "size") patch[settings().side === "taskbar" ? "thickH" : "thickV"] = null;
      patchSettings(patch);
      fill();
    })
  );
}
// Slider tebal bar: tampilan langsung, bar diubah saat slider dilepas (supaya tidak berkedip)
$("#opt-thick").addEventListener("input", (e) => {
  const ti = thickInfo(settings());
  const v = Number(e.target.value);
  e.target.style.setProperty("--fill", ((v - ti.t.min) / (ti.t.max - ti.t.min)) * 100 + "%");
  $("#thick-val").textContent = v + " px";
});
$("#opt-thick").addEventListener("change", (e) => {
  patchSettings({ [settings().side === "taskbar" ? "thickH" : "thickV"]: Number(e.target.value) });
});
let isRaf = 0;
$("#opt-iconscale").addEventListener("input", (e) => {
  const v = Number(e.target.value);
  e.target.style.setProperty("--fill", ((v - 60) / 80) * 100 + "%");
  $("#is-val").textContent = v + "%";
  cancelAnimationFrame(isRaf);
  isRaf = requestAnimationFrame(() => patchSettings({ iconScale: v }));
});
$("#opt-hijri").addEventListener("change", (e) => patchSettings({ calHijri: e.target.checked }));
$("#opt-pasaran").addEventListener("change", (e) => patchSettings({ calPasaran: e.target.checked }));
$$("#seg-rows button").forEach((b) => b.addEventListener("click", () => (patchSettings({ toolRows: Number(b.dataset.v) }), fill())));
setInterval(() => !document.hidden && updateMem(), 3000);
updateMem();
$$("#seg-reserve button").forEach((b) => b.addEventListener("click", () => (patchSettings({ reserve: b.dataset.v === "1" }), fill())));
$("#opt-blur").addEventListener("change", (e) => patchSettings({ blur: e.target.checked }));
$("#opt-clip").addEventListener("change", (e) => patchSettings({ clipEnabled: e.target.checked }));
$("#opt-gtasks").addEventListener("change", (e) => {
  patchSettings({ gtasks: e.target.checked });
  renderGtasksPerm();
  if (e.target.checked && hasTasksScope()) Store.set("syncRequest", Date.now());
});
const hasTasksScope = () => String((Store.get("account", {}) || {}).scopes || "").includes("auth/tasks");
function renderGtasksPerm() {
  const need = settings().gtasks && Store.get("account", null) && !hasTasksScope();
  $("#gtasks-perm").classList.toggle("hidden", !need);
}
$("#btn-gtasks-perm").addEventListener("click", () => doLogin($("#btn-gtasks-perm")));
$$("[data-widget]").forEach((c) => c.addEventListener("change", () => patchSettings({ widgets: { [c.dataset.widget]: c.checked } })));

let raf = 0;
$("#opt-transparency").addEventListener("input", (e) => {
  const v = Number(e.target.value);
  e.target.style.setProperty("--fill", (v / 90) * 100 + "%");
  $("#t-val").textContent = v + "%";
  cancelAnimationFrame(raf);
  raf = requestAnimationFrame(() => patchSettings({ transparency: v }));
});

for (const id of ["pm-focus", "pm-short"]) {
  $("#" + id).addEventListener("change", (e) => {
    const key = id === "pm-focus" ? "focus" : "short";
    const max = key === "focus" ? 180 : 60;
    const v = Math.max(1, Math.min(max, Math.round(Number(e.target.value) || 0)));
    e.target.value = v;
    patchSettings({ pomodoro: { [key]: v } });
    // timer yang sedang diam ikut menyesuaikan
    const t = SB.Timer.get();
    if (!t.running && t.mode === key && t.remaining === t.duration) SB.Timer.setMode(key, true);
  });
}

$("#opt-autostart").addEventListener("change", async (e) => {
  if (DEMO) return;
  try {
    await invoke("set_autostart", { enabled: e.target.checked });
    toast(e.target.checked ? "Slide Bar akan terbuka saat Windows menyala" : "Buka otomatis dimatikan");
  } catch (_) {
    e.target.checked = !e.target.checked;
    toast("Gagal mengubah pengaturan");
  }
});

$("#btn-quit").addEventListener("click", () => invoke("quit_app"));

/* ---------- Akun Google ---------- */
function renderAccount() {
  const acc = Store.get("account", null);
  const client = Store.get("googleClient", {});
  $("#acct-out").classList.toggle("hidden", !!acc);
  $("#acct-in").classList.toggle("hidden", !acc);
  const hasClient = !!(client.id && client.id.trim());
  $("#btn-login").disabled = false;
  $("#client-state").textContent = hasClient ? "Tersimpan" : "Belum diisi";
  $("#client-state").classList.toggle("ok", hasClient);
  if (document.activeElement !== $("#cid")) $("#cid").value = client.id || "";
  if (document.activeElement !== $("#csecret")) $("#csecret").value = client.secret || "";
  if (acc) {
    $("#acc-name").textContent = acc.name || acc.email;
    $("#acc-email").textContent = acc.email;
    const av = $("#avatar");
    av.textContent = (acc.name || acc.email || "?").trim()[0].toUpperCase();
    if (acc.picture) {
      const img = new Image();
      img.referrerPolicy = "no-referrer";
      img.onload = () => av.replaceChildren(img);
      img.src = acc.picture;
    }
    renderSync();
  }
}

function renderSync() {
  const m = Store.get("syncMeta", {});
  const dot = $("#sync-dot");
  dot.className = "dot " + (m.state || "");
  $("#sync-text").textContent =
    m.state === "syncing" ? "Menyinkronkan…" :
    m.state === "offline" ? "Offline — akan dicoba lagi" :
    m.state === "error" ? "Gagal: " + (m.message || "coba lagi") :
    m.lastSyncAt ? "Tersinkron " + timeAgo(m.lastSyncAt) : "Menunggu sinkron pertama…";
  $("#sync-text").title = m.message || "";
  $("#btn-sync").disabled = m.state === "syncing";
}

$("#save-client").addEventListener("click", () => {
  const id = $("#cid").value.trim();
  const secret = $("#csecret").value.trim();
  if (id && !/\.apps\.googleusercontent\.com$/.test(id)) {
    toast("Client ID biasanya berakhiran .apps.googleusercontent.com");
  }
  Store.set("googleClient", { id, secret });
  renderAccount();
  if (id) {
    $("#client-box").open = false;
    toast("Client ID disimpan");
  }
});

async function doLogin(btn) {
  const client = Store.get("googleClient", {});
  if (!client.id || !client.id.trim()) {
    const box = $("#client-box");
    box.open = true;
    box.scrollIntoView({ behavior: "smooth", block: "start" });
    setTimeout(() => $("#cid").focus(), 350);
    toast("Isi Client ID Google dulu (sekali saja)");
    return;
  }
  const err = $("#login-err");
  err.classList.add("hidden");
  btn.classList.add("busy");
  btn.disabled = true;
  const lbl = btn.querySelector("span") || btn;
  const old = lbl.textContent;
  lbl.textContent = "Lanjutkan di browser";
  try {
    await invoke("google_login", { tasks: !!settings().gtasks });
    toast("Berhasil masuk — menyinkronkan…");
    Store.set("syncRequest", Date.now());
  } catch (e) {
    const msg = String(e).replace(/^OFFLINE: /, "");
    notice("Login Google: " + msg);
    if (Store.get("account", null)) toast(msg);
    else {
      err.textContent = msg;
      err.classList.remove("hidden");
    }
  } finally {
    btn.classList.remove("busy");
    btn.disabled = false;
    lbl.textContent = old;
    renderAccount();
    renderGtasksPerm();
  }
}
$("#btn-login").addEventListener("click", () => doLogin($("#btn-login")));

let logoutArmed = false;
$("#btn-logout").addEventListener("click", async (e) => {
  if (!logoutArmed) {
    logoutArmed = true;
    e.currentTarget.textContent = "Yakin?";
    setTimeout(() => {
      logoutArmed = false;
      $("#btn-logout").textContent = "Keluar";
    }, 3000);
    return;
  }
  logoutArmed = false;
  $("#btn-logout").textContent = "Keluar";
  await invoke("google_logout").catch(() => {});
  toast("Keluar dari akun Google. Data tetap tersimpan di laptop ini.");
});

$("#btn-sync").addEventListener("click", () => Store.set("syncRequest", Date.now()));

$$("[data-url]").forEach((a) =>
  a.addEventListener("click", (e) => {
    e.preventDefault();
    if (DEMO) window.open(a.dataset.url);
    else invoke("open_item", { path: a.dataset.url });
  })
);

/* ---------- Buka / tutup (panel melayang) ---------- */
const sheet = $("#sheet");
let closing = false;
let hideTimer = 0;
let openedAt = 0;
let hadFocus = false;
let keepOpen = false;
function playIn(from) {
  clearTimeout(hideTimer);
  closing = false;
  openedAt = Date.now();
  hadFocus = document.hasFocus();
  sheet.dataset.from = from || "right";
  sheet.classList.remove("out", "in");
  void sheet.offsetWidth;
  sheet.classList.add("in");
  fill();
  renderAccount();
}
function close() {
  if (closing || DEMO) return;
  closing = true;
  sheet.classList.remove("in");
  sheet.classList.add("out");
  hideTimer = setTimeout(() => invoke("hide_settings"), 150);
}
SB.listen("settings-open", (p) => playIn(p && p.from));
SB.listen("settings-close", close);
if (!DEMO)
  T.window.getCurrentWindow().onFocusChanged(({ payload: focused }) => {
    if (focused) return void (hadFocus = true);
    if (!keepOpen && hadFocus && Date.now() - openedAt > 350) close();
  });
$("#sh-close").addEventListener("click", close);
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") close();
});
$("#wrap").addEventListener("scroll", (e) => $(".sh-head").classList.toggle("scrolled", e.target.scrollTop > 40));
/** Pesan ke bar (terlihat walau pengaturan sudah tertutup) */
const notice = (text) => Store.set("notice", { text, at: Date.now() });
document.addEventListener("contextmenu", (e) => {
  if (e.target.tagName !== "INPUT") e.preventDefault();
});

/* ---------- Mulai ---------- */
(async function start() {
  await Store.init();
  fill();
  renderAccount();
  Store.on("settings", fill);
  Store.on("exts", renderToolList);
  Store.on("dockProfiles", () => (renderProfiles(), renderDockApps()));
  Store.on(["account", "googleClient"], () => (renderAccount(), renderGtasksPerm()));
  $("#about-ver").textContent = "Versi " + SB.APP_INFO.version;
  $("#upd-state").textContent = `Versi ${SB.APP_INFO.version}`;
  checkUpdate(false);
  SB.listen("settings-goto", (id) => {
    const t = document.getElementById(id);
    if (t) t.scrollIntoView({ behavior: "smooth", block: "start" });
  });
  const from = (location.hash.match(/from=(\w+)/) || [])[1];
  playIn(from || "right");
  if (location.hash === "#about") setTimeout(() => $("#about").scrollIntoView({ block: "start" }), 100);
  Store.on("syncMeta", renderSync);
  setInterval(renderSync, 30000);
  try {
    $("#opt-autostart").checked = await invoke("get_autostart");
  } catch (_) {}
})();
