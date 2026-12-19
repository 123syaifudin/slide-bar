"use strict";
/* =========================================================
   DeckCraft — tuan rumah alat tambahan (kotak pasir)
   Alat berjalan di iframe tertutup: tanpa akses Tauri, tanpa internet,
   tanpa membaca file. Hanya boleh memakai fungsi kecil di bawah.
   ========================================================= */

const ExtHost = (() => {
  const { Store, invoke, $, el, esc, toast, settings, DEMO } = SB;
  const frames = new Map(); // id → iframe
  const allowed = new Set(); // path yang dibuat/diunduh alat (boleh dibuka)
  const risky = new Map(); // path → skrip/program (hanya boleh ditampilkan di folder)
  const hasPerm = (id, p) => {
    const m = (Store.get("exts", {}) || {})[id] || {};
    return Array.isArray(m.perms) && m.perms.includes(p);
  };
  // TeCloud: kabar sinkron/progres ke alat berizin "telegram"
  for (const ev of ["tg-changed", "tg-progress"])
    SB.listen(ev, (data) => frames.forEach((f, id) => hasPerm(id, "telegram") && f.contentWindow && f.contentWindow.postMessage({ sbxEvent: ev, data }, "*")));
  const drops = new Map(); // kunci → path yang diseret pengguna ke alat
  let keepOpen = () => {};
  // teruskan progres unduhan ke alat yang berizin
  SB.listen("aset-progress", (data) => {
    frames.forEach((f, id) => hasPerm(id, "aset") && f.contentWindow && f.contentWindow.postMessage({ sbxEvent: "aset-progress", data }, "*"));
  });
  const MAX_DATA = 4 * 1024 * 1024;

  const CSP = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; connect-src 'none'; media-src 'none'; frame-src 'none'; form-action 'none'; base-uri 'none'";

  // Jembatan di dalam alat: window.SBX
  const BRIDGE = `(function(){
  try { for (const k of ["__TAURI__","__TAURI_INTERNALS__","__TAURI_IPC__","ipc"]) { try { delete window[k]; } catch(_){} try { window[k] = undefined; } catch(_){} } } catch(_){}
  let n = 0; const wait = new Map(); const themeFns = []; const evFns = {};
  function applyTheme(t){ const r = document.documentElement; r.dataset.mode = t.mode; r.style.setProperty("--accent", t.accent || "#0a84ff"); themeFns.forEach(f => { try { f(t); } catch(_){} }); }
  addEventListener("message", (e) => {
    if (e.source !== parent) return;
    const d = e.data || {};
    if (d.sbxr) { const w = wait.get(d.sbxr); if (!w) return; wait.delete(d.sbxr); d.ok ? w.res(d.v) : w.rej(new Error(d.err || "Gagal")); }
    else if (d.sbxEvent === "theme") applyTheme(d);
    else if (d.sbxEvent) (evFns[d.sbxEvent] || []).forEach((f) => { try { f(d.data); } catch (_) {} });
  });
  const log = (msg, at) => { try { parent.postMessage({ sbxLog: 1, msg: String(msg).slice(0, 400), at: at || "" }, "*"); } catch (_) {} };
  addEventListener("error", (e) => log(e.message || "Error", e.lineno ? "baris " + e.lineno : ""));
  addEventListener("unhandledrejection", (e) => log("Promise gagal: " + ((e.reason && e.reason.message) || e.reason)));
  addEventListener("securitypolicyviolation", (e) => log("Diblokir (" + e.violatedDirective.split("-")[0] + "): " + (e.blockedURI || "kode inline")));
  const ce = console.error.bind(console); console.error = (...a) => { log(a.map(String).join(" ")); ce(...a); };
  const call = (m, a) => new Promise((res, rej) => { const id = ++n; wait.set(id, { res, rej }); parent.postMessage({ sbx: id, m, a: a || {} }, "*"); });
  window.SBX = {
    get: (k) => call("get", { k }),
    set: (k, v) => call("set", { k, v }),
    toast: (t) => call("toast", { t: String(t) }),
    badge: (n) => call("badge", { n: Number(n) || 0 }),
    remind: (id, text, at) => call("remind", { id: String(id), text: String(text || ""), at: Number(at) || 0 }),
    copy: (t) => call("copy", { t: String(t) }),
    pdf: (doc) => call("pdf", { doc }),
    open: (path) => call("open", { path }),
    reveal: (path) => call("reveal", { path }),
    info: () => call("info"),
    photo: () => call("photo"),
    full: () => call("full"),
    onTheme: (f) => themeFns.push(f),
    assets: (force) => call("assets", { force: !!force }),
    download: (id) => call("download", { id }),
    preview: (id) => call("preview", { id }),
    translate: (text, from, to, email) => call("translate", { text, from, to, email }),
    tg: (cmd, args) => call("tg", { cmd, args: args || {} }),
    lap: (cmd, args) => call("lap", { cmd, args: args || {} }),
    on: (name, f) => (evFns[name] = evFns[name] || []).push(f),
  };
})();`;

  function theme() {
    const s = settings();
    const dark = s.theme === "dark" || (s.theme === "auto" && matchMedia("(prefers-color-scheme: dark)").matches);
    return { sbxEvent: "theme", mode: dark ? "dark" : "light", accent: "#0a84ff" };
  }

  function build(html) {
    // satu baris saja supaya nomor baris error sama dengan file aslinya
    const boot = `<meta http-equiv="Content-Security-Policy" content="${CSP}"><script>${BRIDGE.replace(/\n\s*/g, " ")}<\/script>`;
    const t = theme();
    const pre = `<html data-mode="${t.mode}">`;
    // sisipkan sebelum isi alat apa pun supaya jembatan & CSP berlaku dulu
    if (/<head[^>]*>/i.test(html)) return html.replace(/<html[^>]*>/i, pre).replace(/<head[^>]*>/i, (m) => m + boot);
    return `<!doctype html>${pre}<head>${boot}</head><body>${html}</body></html>`;
  }

  async function handle(id, f, e) {
    if (e.source !== f.contentWindow) return;
    const d = e.data || {};
    if (d.sbxLog) return addLog(id, d);
    if (!d.sbx) return;
    const reply = (ok, v, err) => f.contentWindow && f.contentWindow.postMessage({ sbxr: d.sbx, ok, v, err }, "*");
    const a = d.a || {};
    const key = "ext:" + id;
    try {
      switch (d.m) {
        case "get": {
          const all = Store.get(key, {}) || {};
          return reply(true, all[String(a.k)] ?? null);
        }
        case "set": {
          const all = Store.get(key, {}) || {};
          if (a.v === null || a.v === undefined) delete all[String(a.k)];
          else all[String(a.k)] = a.v;
          if (JSON.stringify(all).length > MAX_DATA) return reply(false, null, "Data alat terlalu besar (maks 4 MB)");
          Store.set(key, all);
          return reply(true, true);
        }
        case "toast":
          toast(String(a.t || "").slice(0, 160));
          return reply(true, true);
        case "remind": {
          // Pengingat dari alat (mis. Catatan): masuk daftar To-do dengan penanda, jadi
          // memakai notifikasi pengingat yang sama dan ikut tersinkron.
          const rid = "note-" + id + "-" + String(a.id || "").replace(/[^\w-]/g, "").slice(0, 40);
          if (rid.endsWith("-")) return reply(false, null, "ID pengingat kosong");
          const at = Number(a.at) || 0;
          if (at && at <= Date.now()) return reply(false, null, "Pilih waktu yang akan datang");
          const list = Store.get("todos", []);
          const i = list.findIndex((t) => t.id === rid);
          const now = Date.now();
          if (!at) {
            if (i >= 0) list[i] = { ...list[i], deleted: true, text: "", updatedAt: now };
          } else {
            const rec = { id: rid, text: ("📝 " + String(a.text || "Catatan")).slice(0, 300), done: false, remindAt: at, reminded: false, createdAt: i >= 0 ? list[i].createdAt || now : now, updatedAt: now };
            if (i < 0 && list.filter((t) => !t.deleted && String(t.id).startsWith("note-" + id + "-")).length >= 200) return reply(false, null, "Terlalu banyak pengingat dari alat ini");
            if (i >= 0) list[i] = rec; else list.unshift(rec);
          }
          Store.set("todos", list);
          return reply(true, true);
        }
        case "badge": {
          // lencana angka di ikon alat (hanya jumlah pemberitahuan, 0 = hapus)
          const n = Math.max(0, Math.min(999, Math.floor(Number(a.n) || 0)));
          const b = { ...(Store.get("badges", {}) || {}) };
          if (n) b["x-" + id] = n; else delete b["x-" + id];
          Store.set("badges", b);
          return reply(true, true);
        }
        case "copy":
          await invoke("copy_text", { text: String(a.t || "").slice(0, 200000) });
          return reply(true, true);
        case "pdf": {
          const path = await invoke("ext_pdf", { id, doc: a.doc || {} });
          allowed.add(path);
          return reply(true, path);
        }
        case "assets":
        case "download":
        case "preview": {
          if (!hasPerm(id, "aset")) return reply(false, null, "Alat ini tidak punya izin aset");
          if (d.m === "assets") {
            const v = await invoke("aset_list", { force: !!a.force });
            allowed.add(v.folder);
            for (const c of v.categories || []) {
              allowed.add(v.folder + "\\" + c.id);
              for (const it of c.items || []) if (it.status !== "none") (allowed.add(it.local), risky.set(it.local, it.risky));
            }
            return reply(true, v);
          }
          if (d.m === "download") {
            const r = await invoke("aset_download", { id: String(a.id || "") });
            allowed.add(r.path);
            risky.set(r.path, r.risky);
            if (r.folder) allowed.add(r.folder);
            return reply(true, r);
          }
          return reply(true, await invoke("aset_preview", { id: String(a.id || "") }));
        }
        case "translate":
          if (!hasPerm(id, "translate")) return reply(false, null, "Alat ini tidak punya izin terjemahan");
          return reply(true, await invoke("translate_text", { text: String(a.text || ""), from: String(a.from || "auto"), to: String(a.to || "en"), email: a.email ? String(a.email) : null }));
        case "lap": {
          if (!hasPerm(id, "lapangan")) return reply(false, null, "Alat ini tidak punya izin Catatan Lapangan");
          const cmd = String(a.cmd || "");
          const args = a.args && typeof a.args === "object" ? a.args : {};
          const lap = (c, x) => invoke("lap", { cmd: c, args: x || {} });
          if (["tg_status", "tg_items", "tg_folders", "thumbs", "view"].includes(cmd)) return reply(true, await lap(cmd, args));
          if (cmd === "import_pick" || cmd === "import_phone") {
            keepOpen(true);
            let paths = [];
            try {
              paths = await invoke("pick_files", { kind: "image", multiple: args.multiple !== false, dir: cmd === "import_phone" ? "phone" : null });
            } finally {
              keepOpen(false);
            }
            if (!paths.length) return reply(true, { photos: [], failed: [], cancelled: true });
            return reply(true, await lap("import", { paths }));
          }
          if (cmd === "pdf") {
            const path = await lap("pdf", args);
            if (args.open !== false) await invoke("open_item", { path });
            return reply(true, path);
          }
          if (cmd === "reveal") {
            // hanya PDF yang dibuat alat ini (dicek ulang di Rust lewat folder Dokumen)
            const p = String(args.path || "");
            if (!/[\\/]Slide Bar[\\/]Catatan Lapangan[\\/].+\.pdf$/i.test(p)) return reply(false, null, "Lokasi tidak diizinkan");
            await invoke("reveal_item", { path: p });
            return reply(true, true);
          }
          return reply(false, null, "Perintah Catatan Lapangan tidak dikenal");
        }
        case "full": {
          // alat lebar dibuka di jendela sendiri seukuran layar (seperti File Explorer)
          const m = (Store.get("exts", {}) || {})[id] || {};
          if (window.SB_FULL) { await invoke("tool_window_close", { id }); return reply(true, false); }
          await invoke("tool_window", { id, title: m.name || id });
          return reply(true, true);
        }
        case "tg": {
          if (!hasPerm(id, "telegram")) return reply(false, null, "Alat ini tidak punya izin Telegram");
          const cmd = String(a.cmd || "");
          const args = a.args && typeof a.args === "object" ? a.args : {};
          const tg = (c, x) => invoke("tg", { cmd: c, args: x || {} });
          const DIRECT = ["status", "set_token", "find_group", "set_group", "disconnect", "sync", "list", "thumbs", "view", "set", "folder_add", "folder_rename", "folder_del", "delete"];
          if (DIRECT.includes(cmd)) return reply(true, await tg(cmd, args));
          const folder = String(args.folder || "");
          if (cmd === "upload_pick") {
            // pengguna sendiri yang memilih file lewat jendela Windows
            keepOpen(true);
            let paths = [];
            try {
              paths = await invoke("pick_files", { kind: "any", multiple: true });
            } finally {
              keepOpen(false);
            }
            if (!paths.length) return reply(true, { uploaded: 0, failed: [], cancelled: true });
            return reply(true, await tg("upload", { paths, folder }));
          }
          if (cmd === "upload_drop") {
            const paths = drops.get(String(args.key || ""));
            drops.delete(String(args.key || ""));
            if (!paths) return reply(false, null, "File seretan sudah kedaluwarsa, seret lagi");
            return reply(true, await tg("upload", { paths, folder }));
          }
          if (cmd === "open") {
            const r = await tg("open", { id: args.id });
            // program/skrip dari grup tidak pernah dijalankan: hanya ditampilkan di folder
            await invoke(r.risky ? "reveal_item" : "open_item", { path: r.path });
            return reply(true, r.risky ? "revealed" : "opened");
          }
          if (cmd === "telegram") {
            const url = await tg("link", { id: args.id });
            await invoke("open_item", { path: url });
            return reply(true, true);
          }
          if (cmd === "save") {
            const r = await tg("save", { ids: args.ids || [] });
            if (r.saved && r.last) await invoke("reveal_item", { path: r.last });
            return reply(true, r);
          }
          return reply(false, null, "Perintah TeCloud tidak dikenal");
        }
        case "open":
        case "reveal":
          if (!allowed.has(a.path)) return reply(false, null, "Tidak diizinkan");
          // skrip/program tidak pernah dijalankan dari alat: hanya ditampilkan di folder
          if (d.m === "open" && risky.get(a.path)) {
            await invoke("reveal_item", { path: a.path });
            return reply(true, "revealed");
          }
          await invoke(d.m === "open" ? "open_item" : "reveal_item", { path: a.path });
          return reply(true, true);
        case "photo":
          return reply(true, await invoke("ext_photo"));
        case "info": {
          const m = (Store.get("exts", {}) || {})[id] || {};
          return reply(true, { version: m.version || "", app: SB.APP_INFO.version, platform: "pc", mobile: false, mode: theme().mode, full: !!window.SB_FULL, canFull: !window.SB_FULL_OFF });
        }
        default:
          return reply(false, null, "Fungsi tidak dikenal");
      }
    } catch (err) {
      reply(false, null, String(err && err.message ? err.message : err));
    }
  }

  /* ---------- Mode pengembang: label, muat ulang, daftar error ---------- */
  const logs = new Map();
  const isDev = (id) => !!((Store.get("exts", {}) || {})[id] || {}).dev;
  function addLog(id, d) {
    if (!isDev(id)) return;
    const l = logs.get(id) || [];
    l.push({ msg: d.msg, at: d.at, t: Date.now() });
    logs.set(id, l.slice(-50));
    drawDevBar(id);
  }
  function drawDevBar(id) {
    const sec = $(`.view[data-view="x-${id}"]`);
    const bar = sec && sec.querySelector(".dev-bar");
    if (!bar) return;
    const l = logs.get(id) || [];
    const eb = bar.querySelector(".dev-err");
    eb.hidden = !l.length;
    eb.textContent = `${l.length} error`;
    const box = sec.querySelector(".dev-log");
    box.innerHTML = l.map((x) => `<div><b>${esc(x.at || "")}</b> ${esc(x.msg)}</div>`).join("") || "<div>Tidak ada error.</div>";
  }
  function devBar(id) {
    const m = (Store.get("exts", {}) || {})[id] || {};
    const bar = el("div", "dev-bar");
    bar.innerHTML = `<span class="dev-tag">BELUM DIPERIKSA</span><span class="dev-t" title="${esc(m.dev_path || "")}">Uji coba · hanya di laptop ini</span>`;
    const err = el("button", "dev-err", "");
    err.hidden = true;
    err.title = "Lihat error dari alat";
    err.addEventListener("click", () => bar.nextElementSibling.classList.toggle("on"));
    const re = el("button", "dev-btn", '<svg viewBox="0 0 24 24"><path d="M20 11a8 8 0 1 0-2.3 5.7M20 5v6h-6"/></svg>Muat ulang');
    re.title = "Baca ulang file index.html & manifest.json";
    re.addEventListener("click", () => reload(id));
    bar.append(err, re);
    const log = el("div", "dev-log");
    return [bar, log];
  }
  async function reload(id) {
    const m = (Store.get("exts", {}) || {})[id] || {};
    if (m.dev && m.dev_path) {
      try {
        await invoke("ext_dev_add", { path: m.dev_path });
      } catch (e) {
        toast(String(e));
      }
    }
    logs.delete(id);
    unmount(id);
    const sec = $(`.view[data-view="x-${id}"]`);
    if (sec) mount(sec, id);
    toast("Alat dimuat ulang");
  }

  async function mount(sec, id) {
    sec.innerHTML = `<div class="ext-load"><span class="ext-spin"></span>Memuat alat…</div>`;
    let html;
    try {
      html = await invoke("ext_source", { id });
    } catch (e) {
      sec.innerHTML = `<div class="ext-err"><b>Alat tidak bisa dibuka</b><p>${esc(String(e))}</p></div>`;
      const b = el("button", "pill-btn primary", "Buka Toko Alat");
      b.addEventListener("click", () => window.dispatchEvent(new CustomEvent("open-tool", { detail: "store" })));
      sec.querySelector(".ext-err").append(b);
      return;
    }
    const f = document.createElement("iframe");
    f.className = "ext-frame";
    f.setAttribute("sandbox", "allow-scripts");
    f.setAttribute("referrerpolicy", "no-referrer");
    f.title = id;
    const onMsg = (e) => handle(id, f, e);
    window.addEventListener("message", onMsg);
    f._off = () => window.removeEventListener("message", onMsg);
    f._ver = ((Store.get("exts", {}) || {})[id] || {}).version;
    f.addEventListener("load", () => f.contentWindow && f.contentWindow.postMessage(theme(), "*"));
    f.srcdoc = build(html);
    if (isDev(id)) {
      sec.replaceChildren(...devBar(id), f);
      drawDevBar(id);
    } else sec.replaceChildren(f);
    frames.set(id, f);
  }

  const fullOpen = new Set();
  SB.listen("tool-window", (d) => {
    if (!d || window.SB_FULL) return;
    if (d.open) {
      fullOpen.add(d.id);
      unmount(d.id);
      const sec = $(`.view[data-view="x-${d.id}"]`);
      if (sec) fullNote(sec, d.id);
    } else {
      fullOpen.delete(d.id);
      const sec = $(`.view[data-view="x-${d.id}"]`);
      if (sec && sec.classList.contains("on")) mount(sec, d.id);
      else if (sec) sec.replaceChildren();
    }
  });
  function fullNote(sec, id) {
    const m = (Store.get("exts", {}) || {})[id] || {};
    sec.innerHTML = `<div class="ext-err"><b>${esc(m.name || id)} sedang dibuka di layar penuh</b><p>Satu alat hanya dibuka di satu tempat supaya datanya tidak bentrok.</p></div>`;
    const b = el("button", "pill-btn primary", "Tampilkan jendelanya");
    b.addEventListener("click", () => invoke("tool_window", { id, title: m.name || id }));
    sec.querySelector(".ext-err").append(b);
  }
  function show(id) {
    const sec = $(`.view[data-view="x-${id}"]`);
    if (!sec) return;
    if (fullOpen.has(id) && !window.SB_FULL) { used.set(id, Date.now()); return fullNote(sec, id); }
    const f = frames.get(id);
    const ver = ((Store.get("exts", {}) || {})[id] || {}).version;
    used.set(id, Date.now());
    if (f && f.isConnected && (f._ver === ver || isDev(id))) return trim(id);
    if (f) unmount(id);
    mount(sec, id);
    trim(id);
  }

  /* Hemat memori: hanya KEEP alat terakhir yang tetap hidup; alat yang tidak
     dilihat selama IDLE ms ditutup. Data alat aman (tersimpan lewat SBX.set),
     dan alat dibuka ulang otomatis saat diklik lagi. */
  const KEEP = 3, IDLE = 10 * 60 * 1000;
  const used = new Map(); // id → terakhir dilihat
  const visible = (id) => {
    const sec = $(`.view[data-view="x-${id}"]`);
    return !!(sec && sec.classList.contains("on") && !document.hidden);
  };
  function trim(keep) {
    const ids = [...frames.keys()].filter((x) => x !== keep && !isDev(x));
    ids.sort((a, b) => (used.get(b) || 0) - (used.get(a) || 0));
    ids.slice(KEEP - 1).forEach((x) => !visible(x) && unmount(x));
  }
  setInterval(() => {
    const t = Date.now();
    for (const id of [...frames.keys()]) {
      if (visible(id)) used.set(id, t);
      else if (!isDev(id) && !window.SB_FULL && t - (used.get(id) || 0) > IDLE) unmount(id);
    }
  }, 60 * 1000);

  function unmount(id) {
    const f = frames.get(id);
    if (f) {
      f._off && f._off();
      f.remove();
      frames.delete(id);
    }
  }

  // ikuti tema
  Store.on("settings", () => frames.forEach((f) => f.contentWindow && f.contentWindow.postMessage(theme(), "*")));

  /* Seret file dari Explorer ke alat berizin "telegram" */
  const wantsDrop = (id) => hasPerm(id, "telegram") && frames.has(id);
  function drag(id, on) {
    const f = frames.get(id);
    if (f && f.contentWindow) f.contentWindow.postMessage({ sbxEvent: "drag", data: { on } }, "*");
  }
  function drop(id, paths) {
    const f = frames.get(id);
    if (!f || !f.contentWindow) return;
    const key = Math.random().toString(36).slice(2);
    drops.set(key, paths.slice(0, 50));
    setTimeout(() => drops.delete(key), 120000);
    f.contentWindow.postMessage({ sbxEvent: "drop", data: { key, count: paths.length, names: paths.slice(0, 50).map((p) => p.split(/[\\/]/).pop()) } }, "*");
  }

  return { show, unmount, reload, build, wantsDrop, drag, drop, setKeepOpen: (fn) => (keepOpen = fn), logs: (id) => logs.get(id) || [], ids: () => [...frames.keys()] };
})();
