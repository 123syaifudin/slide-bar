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
  const denied = new Set(); // alat yang izin internetnya ditolak selama jendela ini terbuka

  /* Pertanyaan izin: digambar oleh DeckCraft di luar iframe, jadi alat tidak bisa memalsukan atau menekannya. */
  let asking = Promise.resolve();
  function ask(id, title, html, yes) {
    const run = () => new Promise((res) => {
      const m = (Store.get("exts", {}) || {})[id] || {};
      const bg = el("div", "tgx-sheet", `<div class="tgx-box"><h3>${esc(title)}</h3><p><b data-raw>${esc(m.name || id)}</b></p><p>${html}</p><div class="acts"><button data-n>Batal</button><button data-y class="pri">${esc(yes)}</button></div></div>`);
      const end = (v) => (bg.remove(), res(v));
      bg.addEventListener("click", (e) => (e.target.closest("[data-y]") ? end(true) : e.target.closest("[data-n]") || e.target === bg ? end(false) : null));
      document.body.append(bg);
    });
    return (asking = asking.then(run, run));
  }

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
    openUrl: (url) => call("openUrl", { url: String(url) }),
    save: (name, dataUrl) => call("save", { name: String(name), data: String(dataUrl) }),
    pickFile: (accept) => call("pickFile", { accept: String(accept || "") }).then((r) => { const b = atob(r.b64), a = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) a[i] = b.charCodeAt(i); return { name: r.name, size: r.size, data: a.buffer }; }),
    fetch: (url, o) => call("fetch", { url: String(url), o: o || {} }),
    removeBg: (dataUrl) => call("removeBg", { data: String(dataUrl) }),
    ocr: () => call("ocr"),
    full: () => call("full"),
    background: (on) => call("background", { on: on !== false }),
    notify: (title, body) => call("notify", { title: String(title || ""), body: String(body || "") }),
    opened: () => call("opened"),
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
          if (["tg_status", "tg_items", "tg_folders", "thumbs", "view", "preview", "preview_page"].includes(cmd)) return reply(true, await lap(cmd, args));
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
          if (cmd === "import_drop") {
            const paths = drops.get(String(args.key || ""));
            drops.delete(String(args.key || ""));
            if (!paths) return reply(false, null, "File seretan sudah kedaluwarsa, seret lagi");
            return reply(true, await lap("import", { paths: paths.filter((p) => /\.(jpe?g|png|webp|bmp|tiff?)$/i.test(p)) }));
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
        case "openUrl": {
          // tautan dibuka di peramban, bukan di dalam alat. Pertama kali per alamat, pengguna ditanya.
          const url = String(a.url || "");
          let host = "";
          try { const u = new URL(url); if (u.protocol === "https:" && !u.username) host = u.hostname; } catch (_) {}
          if (!host) return reply(false, null, "Alamat harus https:// yang sah");
          const okd = Store.get("linkOk", {}) || {};
          if (!(okd[id] || []).includes(host)) {
            if (!(await ask(id, "Buka tautan di browser?", `<b data-raw>${esc(host)}</b>`, "Buka"))) return reply(false, null, "Dibatalkan");
            Store.set("linkOk", { ...okd, [id]: [...(okd[id] || []), host].slice(-60) });
          }
          await invoke("open_url", { url });
          return reply(true, true);
        }
        case "save": {
          const path = await invoke("ext_save", { id, name: String(a.name || ""), dataUrl: String(a.data || "") });
          allowed.add(path);
          return reply(true, path);
        }
        case "pickFile": {
          keepOpen(true);
          try {
            const r = await invoke("ext_pick", { accept: String(a.accept || "") });
            return r ? reply(true, r) : reply(false, null, "Dibatalkan");
          } finally {
            setTimeout(() => keepOpen(false), 400);
          }
        }
        case "fetch": {
          const o = a.o && typeof a.o === "object" ? a.o : {};
          const go = () => invoke("ext_fetch", { id, url: String(a.url || ""), method: o.method || null, body: o.body == null ? null : String(o.body), binary: !!o.binary });
          try {
            return reply(true, await go());
          } catch (e) {
            const m = String(e).match(/^IZIN:(.+)$/);
            if (!m) throw e;
            // semua alamat yang didaftarkan alat ditanyakan sekaligus, satu kali
            const net = (((Store.get("exts", {}) || {})[id] || {}).net || []).filter((x) => typeof x === "string").slice(0, 12);
            if (denied.has(id) || !(await ask(id, "Izinkan alat ini memakai internet?", `Alat ini hanya akan bisa menghubungi:<br>${net.map((x) => `<b data-raw>${esc(x)}</b>`).join("<br>")}<br><small>Izin bisa dicabut kapan saja di Shop.</small>`, "Izinkan"))) {
              denied.add(id);
              return reply(false, null, "Izin internet ditolak");
            }
            Store.set("netGrants", { ...(Store.get("netGrants", {}) || {}), [id]: net });
            // tunggu sampai izinnya tercatat di inti, lalu ulangi sekali
            await new Promise((r) => setTimeout(r, 120));
            return reply(true, await go());
          }
        }
        case "removeBg": {
          const st = await invoke("rmbg_status");
          if (!st.ready) {
            if (!(await ask(id, "Unduh mesin AI?", "Sekali saja, sekitar 2,3 MB. Setelah itu penghapus latar berjalan tanpa internet, dan gambar Anda tidak pernah dikirim ke mana pun.", "Unduh"))) return reply(false, null, "Dibatalkan");
            await invoke("rmbg_install");
          }
          return reply(true, await invoke("rmbg_run", { dataUrl: String(a.data || "") }));
        }
        case "background": {
          // tetap berjalan setelah panel ditutup (timer, hitungan panjang). Pengguna ditanya sekali per alat.
          if (!a.on) return bgStop(id), reply(true, true);
          if (window.SB_FULL || bg.has(id)) return reply(true, true); // jendela sendiri memang terus berjalan
          if (bg.size >= BG_MAX) return reply(false, null, "Sudah ada 3 alat yang berjalan di latar. Hentikan salah satu dulu.");
          if (!(Store.get("bgOk", {}) || {})[id]) {
            if (deniedBg.has(id) || !(await ask(id, "Izinkan alat ini tetap berjalan?", "Alat terus bekerja setelah panel ditutup dan boleh mengirim notifikasi. Memori DeckCraft lebih besar selama alat berjalan. Bisa dihentikan kapan saja di bagian atas alat.", "Izinkan"))) {
              deniedBg.add(id);
              return reply(false, null, "Izin berjalan di latar ditolak");
            }
            Store.set("bgOk", { ...(Store.get("bgOk", {}) || {}), [id]: true });
          }
          if (!frames.has(id)) return; // sempat ditutup saat ditanya
          bg.set(id, Date.now());
          bgSync();
          return reply(true, true);
        }
        case "notify": {
          if (!(Store.get("bgOk", {}) || {})[id]) return reply(false, null, "Panggil api.background() dulu");
          if (Date.now() - (noted.get(id) || 0) < 10e3) return reply(false, null, "Notifikasi terlalu sering");
          noted.set(id, Date.now());
          const m = (Store.get("exts", {}) || {})[id] || {};
          const title = `${m.name || id}: ${String(a.title).slice(0, 80)}`, body = String(a.body).slice(0, 200);
          if (!document.hidden) toast(title);
          await invoke("notify_show", { title, body, sound: true, long: false, dnd: true, data: { tool: "x-" + id } });
          return reply(true, true);
        }
        case "opened":
          return reply(true, null); // berkas dari aplikasi lain: hanya di HP
        case "ocr":
          await invoke("cap_start", { mode: "text", stamp: "" });
          return reply(true, true);
        case "photo":
          return reply(true, await invoke("ext_photo"));
        case "info": {
          const m = (Store.get("exts", {}) || {})[id] || {};
          return reply(true, { version: m.version || "", app: SB.APP_INFO.version, platform: "pc", mobile: false, mode: theme().mode, lang: SB.lang(), full: !!window.SB_FULL, canFull: !window.SB_FULL_OFF });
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
    const bar = sec && sec.querySelector(".dev-bar:not(.bg-bar)");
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
    await Store.load("ext:" + id);
    sec.innerHTML = `<div class="ext-load"><span class="ext-spin"></span>Memuat alat…</div>`;
    let html;
    const turn = (sec._turn = (sec._turn || 0) + 1);
    // sudah pindah alat, atau diklik lagi, selagi memuat: jangan membuat bingkai yang tidak terlihat
    const stale = () => sec._turn !== turn || (!window.SB_FULL && !sec.classList.contains("on"));
    try {
      html = await invoke("ext_source", { id });
      if (stale()) return;
    } catch (e) {
      if (stale()) return;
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
    const bb = el("div", "dev-bar bg-bar", '<span class="dev-tag run">BERJALAN DI LATAR</span><span class="dev-t">Tetap bekerja walau panel ditutup</span>');
    const stop = el("button", "dev-btn", "Hentikan");
    stop.addEventListener("click", () => bgStop(id, true));
    bb.append(stop);
    bb.hidden = true;
    if (isDev(id)) {
      sec.replaceChildren(...devBar(id), bb, f);
      drawDevBar(id);
    } else sec.replaceChildren(bb, f);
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
  const KEEP = 1, IDLE = 4 * 60 * 1000;
  const used = new Map(); // id → terakhir dilihat

  /* Alat di latar: paling banyak 3, paling lama 12 jam, dan dihentikan bila memori DeckCraft
     melewati BG_MEM. Selama ada satu saja, jendela panel disembunyikan tetapi tidak dihancurkan. */
  const BG_MAX = 3, BG_LONG = 12 * 3600e3, BG_MEM = 900 * 1048576;
  const bg = new Map(); // id → mulai
  const deniedBg = new Set(), noted = new Map();
  function bgSync() {
    invoke("panel_hold", { on: bg.size > 0 }).catch(() => {});
    frames.forEach((f, id) => {
      const b = f.parentElement && f.parentElement.querySelector(".bg-bar");
      if (b) b.hidden = !bg.has(id);
    });
    const m = Store.get("exts", {}) || {};
    Store.set("bgTools", [...bg.keys()].map((id) => ({ id, name: (m[id] || {}).name || id })));
  }
  /** `revoke`: pengguna sendiri yang menghentikan, jadi izinnya ikut dicabut dan alat dimuat ulang. */
  function bgStop(id, revoke, why) {
    if (revoke) {
      const o = { ...(Store.get("bgOk", {}) || {}) };
      delete o[id];
      Store.set("bgOk", o);
      deniedBg.add(id);
    }
    if (!bg.delete(id)) return;
    bgSync();
    const f = frames.get(id);
    if (f && f.contentWindow) f.contentWindow.postMessage({ sbxEvent: "background", data: { on: false, why: why || (revoke ? "user" : "tool") } }, "*");
    if (why && !visible(id)) unmount(id);
  }
  async function bgCheck() {
    if (!bg.size) return;
    for (const [id, t] of [...bg]) if (Date.now() - t > BG_LONG) bgStop(id, false, "time");
    if (!document.hidden) return;
    const m = await invoke("app_usage").catch(() => null);
    if (m && m.total > BG_MEM && bg.size) {
      const id = [...bg.keys()].pop(), name = ((Store.get("exts", {}) || {})[id] || {}).name || id;
      bgStop(id, false, "memory");
      invoke("notify_show", { title: `${name} dihentikan`, body: "DeckCraft memakai terlalu banyak memori.", sound: false, long: false, dnd: true, data: {} }).catch(() => {});
    }
  }
  const visible = (id) => {
    const sec = $(`.view[data-view="x-${id}"]`);
    return !!(sec && sec.classList.contains("on") && !document.hidden);
  };
  function trim(keep) {
    const ids = [...frames.keys()].filter((x) => x !== keep && !bg.has(x));
    ids.sort((a, b) => (used.get(b) || 0) - (used.get(a) || 0));
    ids.slice(KEEP - 1).forEach((x) => !visible(x) && unmount(x));
  }
  setInterval(() => {
    const t = Date.now();
    for (const id of [...frames.keys()]) {
      if (visible(id)) used.set(id, t);
      else if (!isDev(id) && !bg.has(id) && !window.SB_FULL && t - (used.get(id) || 0) > IDLE) unmount(id);
    }
    bgCheck();
  }, 60 * 1000);
  if (!window.SB_FULL) { Store.set("bgTools", []); invoke("panel_hold", { on: false }).catch(() => {}); }

  function unmount(id) {
    const f = frames.get(id);
    if (bg.delete(id)) bgSync();
    if (f) {
      f._off && f._off();
      f.srcdoc = "";
      f.remove();
      frames.delete(id);
      Store.unload("ext:" + id); // data alat ikut dilepas dari memori jendela ini
    }
  }

  // ikuti tema
  Store.on("settings", () => frames.forEach((f) => f.contentWindow && f.contentWindow.postMessage(theme(), "*")));

  /* Seret file dari Explorer ke alat berizin "telegram" */
  const wantsDrop = (id) => (hasPerm(id, "telegram") || hasPerm(id, "lapangan")) && frames.has(id);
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

  return { show, trim, unmount, reload, build, bgStop, wantsDrop, drag, drop, setKeepOpen: (fn) => (keepOpen = fn), logs: (id) => logs.get(id) || [], ids: () => [...frames.keys()] };
})();
