"use strict";
/* =========================================================
   DeckCraft — kode bersama untuk semua jendela
   (bar, panel alat, pengaturan).
   Di browser biasa berjalan sebagai "mode demo".
   ========================================================= */

/* Bahasa: dibaca sebelum apa pun tampil. Indonesia = tanpa kamus (tanpa memori tambahan). */
(() => {
  let l = "id";
  try { l = localStorage.getItem("sb_lang") || "id"; } catch (_) {}
  if (l === "id" || !/^[a-z]{2}$/.test(l)) return;
  window.SB_LANG_ID = l;
  if (document.readyState === "loading") document.write(`<script src="lang/${l}.js"><\/script><script src="i18n.js"><\/script>`);
})();

const SB = (() => {
  const T = window.__TAURI__;
  const DEMO = !T;
  const LABEL = DEMO ? location.pathname.split("/").pop().replace(".html", "").replace("index", "main") || "main" : T.window.getCurrentWindow().label;

  /* ---------- Bus event (Tauri, atau BroadcastChannel saat demo) ---------- */
  const bus = DEMO ? new BroadcastChannel("slidebar-demo") : null;
  const demoHandlers = new Map();
  if (bus) {
    bus.onmessage = (m) => fireDemo(m.data.event, m.data.payload, m.data.target);
  }
  function fireDemo(event, payload, target) {
    if (target && target !== LABEL) return;
    (demoHandlers.get(event) || []).forEach((fn) => fn(payload));
  }
  function listen(event, fn) {
    if (DEMO) {
      if (!demoHandlers.has(event)) demoHandlers.set(event, []);
      demoHandlers.get(event).push(fn);
      return;
    }
    T.event.listen(event, (e) => fn(e.payload));
  }
  function demoEmit(event, payload, target) {
    bus.postMessage({ event, payload, target });
    fireDemo(event, payload, target);
  }

  const invoke = DEMO ? (cmd, args) => demoInvoke(cmd, args || {}) : (cmd, args) => T.core.invoke(cmd, args);

  /* ---------- Penyimpanan bersama ---------- */
  const clone = (v) => (v === undefined ? undefined : JSON.parse(JSON.stringify(v)));
  /* Data besar hanya ada di bilah dan Pengaturan; jendela lain memuatnya saat perlu (Store.load). */
  const FULL_STATE = DEMO || LABEL === "main" || LABEL === "settings";
  const isLazy = (k) => k === "clipHistory" || String(k).startsWith("ext:");
  const loaded = new Set();
  const Store = {
    data: {},
    ready: (k) => FULL_STATE || !isLazy(k) || loaded.has(k),
    /** Muat data besar yang tidak ikut saat jendela dibuka. Aman dipanggil berulang. */
    async load(...keys) {
      for (const k of keys) {
        if (this.ready(k)) continue;
        const v = await invoke("state_get_key", { key: k });
        if (v !== null && v !== undefined) this.data[k] = v;
        loaded.add(k);
      }
    },
    unload(k) {
      if (FULL_STATE || !loaded.delete(k)) return;
      delete this.data[k];
    },
    subs: new Map(),
    async init() {
      this.data = (await invoke("state_get")) || {};
      syncExtTools();
      this.on("exts", syncExtTools);
      syncLang();
      this.on("settings", syncLang);
      listen("state-changed", (p) => {
        if (!p || p.origin === LABEL) return;
        if (!this.ready(p.key)) return; // tidak dipakai jendela ini
        this.data[p.key] = p.value;
        this.fire(p.key, p.value, p.origin);
      });
    },
    get(key, fallback) {
      const v = this.data[key];
      return v === undefined || v === null ? clone(fallback) : clone(v);
    },
    set(key, value, tag) {
      if (!this.ready(key)) return console.error("Data belum dimuat, tidak ditimpa:", key);
      this.data[key] = clone(value);
      invoke("state_set", { key, value, origin: LABEL }).catch((e) => console.warn("state_set", e));
      this.fire(key, value, tag || LABEL);
    },
    on(keys, fn) {
      for (const k of [].concat(keys)) {
        if (!this.subs.has(k)) this.subs.set(k, new Set());
        this.subs.get(k).add(fn);
      }
    },
    /** Dengarkan semua kunci (dipakai mesin sinkron untuk data alat "ext:*"). */
    onAny(fn) {
      if (!this.subs.has("*")) this.subs.set("*", new Set());
      this.subs.get("*").add(fn);
    },
    keys() {
      return Object.keys(this.data);
    },
    fire(key, value, origin) {
      (this.subs.get("*") || []).forEach((fn) => {
        try {
          fn(undefined, origin, key);
        } catch (e) {
          console.error(e);
        }
      });
      (this.subs.get(key) || []).forEach((fn) => {
        try {
          fn(clone(value), origin, key);
        } catch (e) {
          console.error(e);
        }
      });
    },
  };

  /* ---------- Bahasa ---------- */
  const LANGS = { id: ["Indonesia", "id-ID"], en: ["English", "en-GB"] };
  const lang = () => window.SB_LANG_ID || "id";
  const locale = () => (LANGS[lang()] || LANGS.id)[1];
  /** Tanda desimal bahasa yang dipakai: "," (Indonesia) atau "." (Inggris). */
  const DEC = (1.5).toLocaleString((LANGS[window.SB_LANG_ID || "id"] || LANGS.id)[1]).charAt(1);
  const tr = (t) => (window.SB_TR ? window.SB_TR(t) : t);
  /** Samakan salinan bahasa (dibaca sebelum halaman tampil) dengan Pengaturan; berbeda = muat ulang. */
  function syncLang() {
    const s = Store.data.settings || {};
    let want = s.lang;
    if (!LANGS[want]) {
      // pemasangan baru di Windows berbahasa selain Indonesia/Melayu dimulai dalam bahasa Inggris;
      // pengguna lama (sudah punya pengaturan) tidak pernah diubah bahasanya
      const fresh = !Object.keys(s).length && !(Store.data.items || []).length;
      want = fresh && !/^(id|ms|jv|su)\b/i.test(navigator.language || "id") ? "en" : "id";
      if (fresh && LABEL === "main") Store.set("settings", { ...s, lang: want });
    }
    let ok = false;
    try { localStorage.setItem("sb_lang", want); ok = localStorage.getItem("sb_lang") === want; } catch (_) {}
    if (ok && want !== lang()) location.reload();
  }

  /* ---------- Pengaturan bawaan ---------- */
  const DEFAULT_SETTINGS = {
    side: "right",
    reserve: true,
    size: "m",
    theme: "auto",
    transparency: 26,
    blur: true,
    widgets: { cal: true, sys: true, todo: true, note: true, media: true },
    gtasks: false,
    iconScale: 100,
    toolRows: 1,
    tools: null, // urutan & visibilitas alat: [{id, on}]
    calHijri: true,
    calPasaran: true,
    thickV: null,
    thickH: null,
    clipEnabled: true,
    clipMax: 50,
    pomodoro: { focus: 25, short: 5, long: 15, rounds: 4 },
    // Dock melayang ala Mac (opsional)
    dock: { enabled: false, pos: "auto", mode: "always", offset: 0, v2: true, size: 50, mag: 1.7, running: true, preview: true, minimized: true, bin: true, clock: false, battery: false, music: false, v3: true },
    appearanceAt: 0,
    lang: null, // "id" | "en"; null = belum dipilih
    // Pemberitahuan: tampil lewat notifikasi Windows, bisa diatur per sumber
    notif: { on: true, sound: true, long: false, dnd: true, off: [] },
    // Hemat: "auto" = saat baterai 25% ke bawah dan tidak dicas
    eco: "auto",
    keys: {},
  };
  function settings() {
    const s = Store.get("settings", {});
    return {
      ...DEFAULT_SETTINGS,
      ...s,
      widgets: { ...DEFAULT_SETTINGS.widgets, ...(s.widgets || {}) },
      pomodoro: { ...DEFAULT_SETTINGS.pomodoro, ...(s.pomodoro || {}) },
      dock: { ...DEFAULT_SETTINGS.dock, ...(s.dock || {}) },
      notif: { ...DEFAULT_SETTINGS.notif, ...(s.notif || {}) },
      keys: { ...(s.keys || {}) },
    };
  }
  /** Ubah sebagian pengaturan. Field tampilan ikut menandai waktu (untuk sinkron). */
  const APPEARANCE = ["theme", "transparency", "blur", "widgets", "pomodoro"];
  function patchSettings(patch) {
    const cur = settings();
    const next = { ...cur, ...patch };
    if (patch.widgets) next.widgets = { ...cur.widgets, ...patch.widgets };
    if (patch.pomodoro) next.pomodoro = { ...cur.pomodoro, ...patch.pomodoro };
    if (patch.notif) next.notif = { ...cur.notif, ...patch.notif };
    if (patch.dock) next.dock = { ...cur.dock, ...patch.dock };
    if (APPEARANCE.some((k) => k in patch)) next.appearanceAt = Date.now();
    Store.set("settings", next);
    return next;
  }

  /* ---------- Tema ---------- */
  const darkQuery = matchMedia("(prefers-color-scheme: dark)");
  function applyTheme(s, withAlpha = true) {
    s = s || settings();
    const dark = s.theme === "dark" || (s.theme === "auto" && darkQuery.matches);
    document.documentElement.dataset.mode = dark ? "dark" : "light";
    if (withAlpha) {
      const t = Math.max(0, Math.min(90, Number(s.transparency) || 0));
      document.documentElement.style.setProperty("--alpha", (1 - t / 100).toFixed(2));
    }
  }
  darkQuery.addEventListener("change", () => applyTheme());

  /* ---------- Utilitas ---------- */
  const uid = () => Date.now().toString(36) + Math.random().toString(36).slice(2, 7);
  const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
  const $ = (s, el = document) => el.querySelector(s);
  const $$ = (s, el = document) => [...el.querySelectorAll(s)];

  function timeAgo(ms) {
    const d = (Date.now() - ms) / 1000;
    if (d < 45) return "baru saja";
    if (d < 3600) return Math.round(d / 60) + " mnt lalu";
    if (d < 86400) return Math.round(d / 3600) + " jam lalu";
    if (d < 86400 * 7) return Math.round(d / 86400) + " hari lalu";
    return new Date(ms).toLocaleDateString(locale(), { day: "numeric", month: "short" });
  }

  function el(tag, cls, html) {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (html !== undefined) e.innerHTML = html;
    return e;
  }

  /* ---------- Toast ---------- */
  let toastTimer;
  function toast(msg, actionLabel, action) {
    let t = $("#toast");
    if (!t) {
      t = el("div", "toast");
      t.id = "toast";
      document.body.append(t);
    }
    t.replaceChildren(document.createTextNode(tr(String(msg))));
    if (actionLabel) {
      const b = el("button", "", esc(actionLabel));
      b.addEventListener("click", () => {
        t.classList.remove("on");
        action();
      });
      t.append(b);
    }
    t.classList.remove("on");
    void t.offsetWidth;
    t.classList.add("on");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => t.classList.remove("on"), actionLabel ? 5000 : 2000);
  }

  /* ---------- Animasi FLIP: item yang pindah tempat meluncur halus ---------- */
  const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)").matches;
  function flip(container, mutate) {
    if (!container || reduceMotion) return mutate();
    const before = new Map();
    container.querySelectorAll("[data-key]").forEach((n) => before.set(n.dataset.key, n.getBoundingClientRect()));
    mutate();
    container.querySelectorAll("[data-key]").forEach((n) => {
      const prev = before.get(n.dataset.key);
      if (!prev) {
        if (before.size) n.animate([{ opacity: 0, transform: "scale(.92)" }, { opacity: 1, transform: "none" }], { duration: 380, easing: "cubic-bezier(.32,.72,0,1)" });
        return;
      }
      const now = n.getBoundingClientRect();
      const dx = prev.left - now.left;
      const dy = prev.top - now.top;
      if (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) {
        n.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }], { duration: 420, easing: "cubic-bezier(.32,.72,0,1)" });
      }
    });
  }

  /* ---------- Alat (dipakai bar & panel) ---------- */
  const TOOLS = [
    {
      id: "search", name: "Cari (Ctrl+Alt+Spasi)", short: "Cari", g: ["#8e8e93", "#48484a"], window: true,
      svg: '<path d="M3 10a7 7 0 1 0 14 0a7 7 0 1 0 -14 0" /> <path d="M21 21l-6 -6" />',
    },
    {
      id: "store", name: "Shop · Toko Alat", short: "Shop", g: ["#5ac8fa", "#007aff"], wide: true,
      svg: '<path d="M3 21l18 0" /> <path d="M3 7v1a3 3 0 0 0 6 0v-1m0 1a3 3 0 0 0 6 0v-1m0 1a3 3 0 0 0 6 0v-1h-18l2 -4h14l2 4" /> <path d="M5 21l0 -10.15" /> <path d="M19 21l0 -10.15" /> <path d="M9 21v-4a2 2 0 0 1 2 -2h2a2 2 0 0 1 2 2v4" />',
    },
    {
      id: "dev", name: "Developer & donatur", short: "Developer", g: ["#ff9f6b", "#ff375f"],
      svg: '<path d="M7 8l-4 4l4 4" /> <path d="M17 8l4 4l-4 4" /> <path d="M14 4l-4 16" />',
    },
    {
      id: "calc", name: "Kalkulator", short: "Hitung", g: ["#ffb340", "#ff8a00"],
      svg: '<path d="M4 5a2 2 0 0 1 2 -2h12a2 2 0 0 1 2 2v14a2 2 0 0 1 -2 2h-12a2 2 0 0 1 -2 -2l0 -14" /> <path d="M8 8a1 1 0 0 1 1 -1h6a1 1 0 0 1 1 1v1a1 1 0 0 1 -1 1h-6a1 1 0 0 1 -1 -1l0 -1" /> <path d="M8 14l0 .01" /> <path d="M12 14l0 .01" /> <path d="M16 14l0 .01" /> <path d="M8 17l0 .01" /> <path d="M12 17l0 .01" /> <path d="M16 17l0 .01" />',
    },
    {
      id: "clip", name: "Clipboard", short: "Clipboard", g: ["#64d2ff", "#0a84ff"],
      svg: '<path d="M9 5h-2a2 2 0 0 0 -2 2v12a2 2 0 0 0 2 2h10a2 2 0 0 0 2 -2v-12a2 2 0 0 0 -2 -2h-2" /> <path d="M9 5a2 2 0 0 1 2 -2h2a2 2 0 0 1 2 2a2 2 0 0 1 -2 2h-2a2 2 0 0 1 -2 -2" />',
    },
    {
      id: "todo", name: "To-do", short: "To-do", g: ["#5de07c", "#28b44a"],
      svg: '<path d="M9.615 20h-2.615a2 2 0 0 1 -2 -2v-12a2 2 0 0 1 2 -2h8a2 2 0 0 1 2 2v8" /> <path d="M14 19l2 2l4 -4" /> <path d="M9 8h4" /> <path d="M9 12h2" />',
    },
    {
      id: "focus", name: "Fokus", short: "Fokus", g: ["#ff7a70", "#ff3b30"],
      svg: '<path d="M6.5 7h11" /> <path d="M6 20v-2a6 6 0 1 1 12 0v2a1 1 0 0 1 -1 1h-10a1 1 0 0 1 -1 -1" /> <path d="M6 4v2a6 6 0 1 0 12 0v-2a1 1 0 0 0 -1 -1h-10a1 1 0 0 0 -1 1" />',
    },
    {
      id: "work", name: "Workspace", short: "Workspace", g: ["#d38cff", "#9b4dff"],
      svg: '<path d="M5 4h4a1 1 0 0 1 1 1v6a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1v-6a1 1 0 0 1 1 -1" /> <path d="M5 16h4a1 1 0 0 1 1 1v2a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1v-2a1 1 0 0 1 1 -1" /> <path d="M15 12h4a1 1 0 0 1 1 1v6a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1v-6a1 1 0 0 1 1 -1" /> <path d="M15 4h4a1 1 0 0 1 1 1v2a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1v-2a1 1 0 0 1 1 -1" />',
    },
    {
      id: "color", name: "Ambil warna", short: "Warna", g: ["#ff9ad5", "#ff2d92"],
      svg: '<path d="M11 7l6 6" /> <path d="M4 16l11.7 -11.7a1 1 0 0 1 1.4 0l2.6 2.6a1 1 0 0 1 0 1.4l-11.7 11.7h-4v-4" />',
    },
    {
      id: "music", name: "Musik & volume", short: "Musik", g: ["#ff6b81", "#fa233b"],
      svg: '<path d="M3 17a3 3 0 1 0 6 0a3 3 0 0 0 -6 0" /> <path d="M13 17a3 3 0 1 0 6 0a3 3 0 0 0 -6 0" /> <path d="M9 17v-13h10v13" /> <path d="M9 8h10" />',
    },
    {
      id: "calendar", name: "Kalender", short: "Kalender", g: ["#ffffff", "#f2f2f7"], dark: true,
      svg: '<path d="M4 7a2 2 0 0 1 2 -2h12a2 2 0 0 1 2 2v12a2 2 0 0 1 -2 2h-12a2 2 0 0 1 -2 -2v-12" /> <path d="M16 3v4" /> <path d="M8 3v4" /> <path d="M4 11h16" />',
    },
    {
      id: "pdf", name: "Alat PDF", short: "PDF", g: ["#ff8a65", "#e53935"],
      svg: '<path d="M14 3v4a1 1 0 0 0 1 1h4" /> <path d="M5 12v-7a2 2 0 0 1 2 -2h7l5 5v4" /> <path d="M5 18h1.5a1.5 1.5 0 0 0 0 -3h-1.5v6" /> <path d="M17 18h2" /> <path d="M20 15h-3v6" /> <path d="M11 15v6h1a2 2 0 0 0 2 -2v-2a2 2 0 0 0 -2 -2h-1" />',
    },
    {
      id: "image", name: "Alat gambar", short: "Gambar", g: ["#5ee0c8", "#00a3a3"],
      svg: '<path d="M15 8h.01" /> <path d="M3 6a3 3 0 0 1 3 -3h12a3 3 0 0 1 3 3v12a3 3 0 0 1 -3 3h-12a3 3 0 0 1 -3 -3v-12" /> <path d="M3 16l5 -5c.928 -.893 2.072 -.893 3 0l5 5" /> <path d="M14 14l1 -1c.928 -.893 2.072 -.893 3 0l3 3" />',
    },
    {
      id: "rename", name: "Ganti nama massal", short: "Ganti nama", g: ["#ffd25e", "#f2a100"],
      svg: '<path d="M12 3a3 3 0 0 0 -3 3v12a3 3 0 0 0 3 3" /> <path d="M6 3a3 3 0 0 1 3 3v12a3 3 0 0 1 -3 3" /> <path d="M13 7h7a1 1 0 0 1 1 1v8a1 1 0 0 1 -1 1h-7" /> <path d="M5 7h-1a1 1 0 0 0 -1 1v8a1 1 0 0 0 1 1h1" /> <path d="M17 12h.01" /> <path d="M13 12h.01" />',
    },
    {
      id: "qr", name: "Pembuat QR", short: "QR", g: ["#7b86ff", "#3a46d8"],
      svg: '<path d="M4 5a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v4a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1l0 -4" /> <path d="M7 17l0 .01" /> <path d="M14 5a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v4a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1l0 -4" /> <path d="M7 7l0 .01" /> <path d="M4 15a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v4a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1l0 -4" /> <path d="M17 7l0 .01" /> <path d="M14 14l3 0" /> <path d="M20 14l0 .01" /> <path d="M14 14l0 3" /> <path d="M14 20l3 0" /> <path d="M17 17l3 0" /> <path d="M20 17l0 3" />',
    },
    {
      id: "lan", name: "Berbagi di jaringan", short: "Berbagi", g: ["#40d8c8", "#007aff"],
      svg: '<path d="M12 18l.01 0" /> <path d="M9.172 15.172a4 4 0 0 1 5.656 0" /> <path d="M6.343 12.343a8 8 0 0 1 11.314 0" /> <path d="M3.515 9.515c4.686 -4.687 12.284 -4.687 17 0" />',
    },
    {
      id: "phone", name: "Sambung HP", short: "HP", g: ["#b69cff", "#6d3df0"],
      svg: '<path d="M6 5a2 2 0 0 1 2 -2h8a2 2 0 0 1 2 2v14a2 2 0 0 1 -2 2h-8a2 2 0 0 1 -2 -2v-14" /> <path d="M11 4h2" /> <path d="M12 17v.01" />',
    },
    {
      id: "care", name: "Perawatan laptop", short: "Perawatan", g: ["#5ee0a0", "#0fa968"],
      svg: '<path d="M11.46 20.846a12 12 0 0 1 -7.96 -14.846a12 12 0 0 0 8.5 -3a12 12 0 0 0 8.5 3a12 12 0 0 1 -.09 7.06" /> <path d="M15 19l2 2l4 -4" />',
    },
    {
      id: "receipt", name: "Kuitansi & Terbilang", short: "Kuitansi", g: ["#ffcf5c", "#f59e0b"],
      svg: '<path d="M5 21v-16a2 2 0 0 1 2 -2h10a2 2 0 0 1 2 2v16l-3 -2l-2 2l-2 -2l-2 2l-2 -2l-3 2m4 -14h6m-6 4h6m-2 4h2" />',
    },
    {
      id: "cap", name: "LiteCap · Tangkap layar", short: "LiteCap", g: ["#5ac8fa", "#5856d6"],
      svg: '<path d="M4 8v-2a2 2 0 0 1 2 -2h2" /> <path d="M4 16v2a2 2 0 0 0 2 2h2" /> <path d="M16 4h2a2 2 0 0 1 2 2v2" /> <path d="M16 20h2a2 2 0 0 0 2 -2v-2" /> <path d="M9 12a3 3 0 1 0 6 0a3 3 0 1 0 -6 0" />',
    },
    {
      id: "asisten", name: "Asisten AI", short: "Asisten", g: ["#c084fc", "#6366f1"],
      svg: '<path d="M16 18a2 2 0 0 1 2 2a2 2 0 0 1 2 -2a2 2 0 0 1 -2 -2a2 2 0 0 1 -2 2z" /> <path d="M16 6a2 2 0 0 1 2 2a2 2 0 0 1 2 -2a2 2 0 0 1 -2 -2a2 2 0 0 1 -2 2z" /> <path d="M9 18a6 6 0 0 1 6 -6a6 6 0 0 1 -6 -6a6 6 0 0 1 -6 6a6 6 0 0 1 6 6z" />',
    },
    {
      id: "otomasi", name: "Otomasi", short: "Otomasi", g: ["#fbbf24", "#f97316"],
      svg: '<path d="M13 3l0 7l6 0l-8 11l0 -7l-6 0l8 -11" />',
    },
    {
      id: "notif", name: "Pusat notifikasi", short: "Notifikasi", g: ["#ff9f0a", "#ff453a"], defOff: true,
      svg: '<path d="M10 5a2 2 0 1 1 4 0a7 7 0 0 1 4 6v3a4 4 0 0 0 2 3h-16a4 4 0 0 0 2 -3v-3a7 7 0 0 1 4 -6" /> <path d="M9 17v1a3 3 0 0 0 6 0v-1" />',
    },
    {
      id: "perangkat", name: "Manajer perangkat", short: "Perangkat", g: ["#5e5ce6", "#0a84ff"], defOff: true,
      svg: '<path d="M3 5a1 1 0 0 1 1 -1h10a1 1 0 0 1 1 1v8a1 1 0 0 1 -1 1h-10a1 1 0 0 1 -1 -1z" /> <path d="M7 18h4" /> <path d="M9 14v4" /> <path d="M18 8h2a1 1 0 0 1 1 1v10a1 1 0 0 1 -1 1h-3a1 1 0 0 1 -1 -1v-8" />',
    },
    {
      id: "alat", name: "Semua alat", short: "Alat", g: ["#0a84ff", "#5ac8fa"], hidden: true,
      svg: '<path d="M4 4h6v6h-6z" /> <path d="M14 4h6v6h-6z" /> <path d="M4 14h6v6h-6z" /> <path d="M14 17h6m-3 -3v6" />',
    },
    {
      id: "update", name: "Pembaruan & catatan rilis", short: "Pembaruan", g: ["#34c759", "#0a84ff"], hidden: true,
      svg: '<path d="M20 11a8.1 8.1 0 0 0 -15.5 -2m-.5 -4v4h4" /> <path d="M4 13a8.1 8.1 0 0 0 15.5 2m.5 4v-4h-4" />',
    }
  ];
  /** Alat sesuai urutan & pilihan pengguna di Pengaturan. */
  function toolOrder(s) {
    const list = (s || settings()).tools;
    const byId = new Map(TOOLS.map((t) => [t.id, t]));
    const out = [];
    if (Array.isArray(list)) for (const e of list) if (byId.has(e.id)) out.push({ ...byId.get(e.id), on: e.on !== false }), byId.delete(e.id);
    for (const t of byId.values()) {
      // alat baru otomatis tampil; Shop & Developer selalu di dekat tombol Cari
      const near = { store: "search", dev: "store" }[t.id];
      let at = near ? out.findIndex((x) => x.id === near) + 1 : 0;
      if (near && at === 0 && t.id === "dev") at = out.findIndex((x) => x.id === "search") + 1;
      if (at > 0) out.splice(at, 0, { ...t, on: !t.defOff });
      else out.push({ ...t, on: !t.defOff });
    }
    return out.filter((t) => !t.hidden);
  }
  const PANEL_TOOLS = TOOLS.filter((t) => !t.window);

  /* ---------- Alat tambahan (Toko Alat) ikut tampil seperti alat bawaan ---------- */
  const plain = (x, n) => String(x || "").replace(/[<>&"]/g, "").slice(0, n);
  function cleanSvg(src) {
    try {
      const doc = new DOMParser().parseFromString(`<svg xmlns="http://www.w3.org/2000/svg">${src || ""}</svg>`, "image/svg+xml");
      const ok = new Set(["path", "circle", "rect", "ellipse", "line", "polyline", "polygon", "g"]);
      const attrs = new Set(["d", "cx", "cy", "r", "rx", "ry", "x", "y", "x1", "y1", "x2", "y2", "width", "height", "points", "stroke", "fill", "stroke-width", "transform", "opacity"]);
      const walk = (n) => {
        for (const c of [...n.children]) {
          if (!ok.has(c.tagName)) {
            c.remove();
            continue;
          }
          for (const a of [...c.attributes]) if (!attrs.has(a.name) || /url\(|javascript:/i.test(a.value)) c.removeAttribute(a.name);
          walk(c);
        }
      };
      walk(doc.documentElement);
      return doc.documentElement.innerHTML;
    } catch (_) {
      return "";
    }
  }
  const extId = (id) => "x-" + id;
  function syncExtTools() {
    const exts = Store.get("exts", {}) || {};
    for (const arr of [TOOLS, PANEL_TOOLS]) {
      for (let i = arr.length - 1; i >= 0; i--) if (arr[i].ext) arr.splice(i, 1);
      for (const [id, m] of Object.entries(exts)) {
        if (!/^[a-z0-9-]{1,48}$/.test(id) || !m) continue;
        const g = Array.isArray(m.g) && m.g.every((c) => /^#[0-9a-f]{3,8}$/i.test(c)) ? m.g.slice(0, 2) : ["#8e8e93", "#636366"];
        const name = plain(m.name, 40) || id;
        arr.push({ id: extId(id), ext: id, dev: !!m.dev, wide: m.wide === true, name: m.dev ? name + " (belum diperiksa)" : name, short: plain(m.short || m.name, 14), g, svg: cleanSvg(m.svg), version: plain(m.version, 16) });
      }
    }
  }

  /* ---------- Pengingat: baca waktu dari teks ("jam 3 sore", "besok jam 9", "30 menit lagi") ---------- */
  /** Bentuk Inggris: "at 3 pm", "at 15:30", "3:30pm". "at 3" saja hanya dianggap jam bila ada "tomorrow". */
  function enTime(t, dayGiven) {
    const m = t.match(/\s(?:at\s+)(\d{1,2})(?:[.:](\d{2}))?\s*(am|pm)?(?=\s)/i) || t.match(/\s(\d{1,2})(?:[.:](\d{2}))?\s*(am|pm)(?=\s)/i);
    return m && (m[2] || m[3] || dayGiven) ? m : null;
  }
  function parseReminder(text, nowMs = Date.now()) {
    let t = " " + text + " ";
    const now = new Date(nowMs);
    let at = null;
    const rel = t.match(/\s(\d+)\s*(menit|mnt|jam)\s+lagi(?=\s)/i) || t.match(/\sin\s+(\d+)\s*(minutes?|mins?|hours?|hrs?)(?=\s)/i);
    if (rel) {
      at = nowMs + Number(rel[1]) * (/^(jam|h)/i.test(rel[2]) ? 3600e3 : 60e3);
      t = t.replace(rel[0], " ");
    } else {
      let offset = 0;
      const day = t.match(/\s(besok|lusa|tomorrow)(?=\s)/i);
      if (day) {
        offset = day[1].toLowerCase() === "lusa" ? 2 : 1;
        t = t.replace(day[0], " ");
      }
      const tm = t.match(/\s(?:jam|pukul|pkl\.?)\s*(\d{1,2})(?:[.:](\d{2}))?(?:\s+(pagi|siang|sore|malam))?(?=\s)/i) || enTime(t, offset);
      if (tm) {
        let h = Number(tm[1]);
        const m = Number(tm[2] || 0);
        const part = (tm[3] || "").toLowerCase();
        if (part === "am" && h === 12) h = 0;
        if ((part === "sore" || part === "malam" || part === "pm") && h < 12) h += 12;
        if (part === "siang" && h < 11) h += 12;
        if (part === "pagi" && h === 12) h = 0;
        if (h <= 23 && m <= 59) {
          const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() + offset, h, m, 0, 0);
          if (!offset && d.getTime() <= nowMs) d.setDate(d.getDate() + 1);
          at = d.getTime();
          t = t.replace(tm[0], " ");
        }
      } else if (offset) {
        at = new Date(now.getFullYear(), now.getMonth(), now.getDate() + offset, 9, 0, 0, 0).getTime();
      }
    }
    const clean = t.replace(/\s+/g, " ").trim();
    return { text: clean || text.trim(), at };
  }
  function fmtRemind(at, nowMs = Date.now()) {
    const d = new Date(at);
    const n = new Date(nowMs);
    const hm = d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
    const dayDiff = Math.round((new Date(d.getFullYear(), d.getMonth(), d.getDate()) - new Date(n.getFullYear(), n.getMonth(), n.getDate())) / 864e5);
    if (dayDiff === 0) return hm;
    if (dayDiff === 1) return "Besok " + hm;
    if (dayDiff === -1) return "Kemarin " + hm;
    return d.toLocaleDateString(locale(), { day: "numeric", month: "short" }) + " " + hm;
  }
  /* ---------- Ikon alat dari folder Icon/ (satu tempat untuk PC, Shop & HP) ----------
     Taruh gambar PNG (latar transparan) di folder Icon/ pada repo dengan nama = id alat:
       Icon/calc.png, Icon/todo.png, Icon/tetris-retro.png, Icon/store.png ...
     Aplikasi mengunduhnya sekali, menyimpannya di perangkat, lalu memakainya otomatis
     (tanpa kotak warna). Bila gambar tidak ada, ikon garis bawaan tetap dipakai. */
  const IconStore = (() => {
    const KEY = "sb_icons_v2", TTL = 6 * 3600e3, MISS = 2 * 3600e3, PX = 160;
    const base = () => {
      try { return localStorage.getItem("sb_icon_base") || "https://raw.githubusercontent.com/123syaifudin/slide-bar/main/Icon/"; } catch (_) { return "https://raw.githubusercontent.com/123syaifudin/slide-bar/main/Icon/"; }
    };
    let cache = {};
    try { cache = JSON.parse(localStorage.getItem(KEY) || "{}") || {}; } catch (_) {}
    const busy = new Set();
    let saveT = 0;
    const persist = () => { clearTimeout(saveT); saveT = setTimeout(() => { try { localStorage.setItem(KEY, JSON.stringify(cache)); } catch (_) {} }, 400); };
    const idOf = (id) => String(id || "").replace(/^x-/, "").replace(/[^a-z0-9-]/gi, "").toLowerCase();
    const get = (id) => (cache[id] && cache[id].d) || null;
    async function load(id) {
      for (const ext of ["png", "svg"]) {
        let r;
        try { r = await fetch(base() + id + "." + ext + "?v=" + Math.floor(Date.now() / TTL), { cache: "no-cache" }); } catch (_) { return null; }
        if (!r.ok) continue;
        const blob = await r.blob();
        if (ext === "svg") return await new Promise((ok) => { const f = new FileReader(); f.onload = () => ok(String(f.result)); f.onerror = () => ok(null); f.readAsDataURL(blob); });
        try {
          const bmp = await createImageBitmap(blob);
          const k = Math.min(1, PX / Math.max(bmp.width, bmp.height));
          const c = document.createElement("canvas");
          c.width = Math.max(1, Math.round(bmp.width * k)); c.height = Math.max(1, Math.round(bmp.height * k));
          c.getContext("2d").drawImage(bmp, 0, 0, c.width, c.height);
          return c.toDataURL("image/png");
        } catch (_) { return null; }
      }
      return "";
    }
    /** Minta ikon (bila belum ada / sudah kedaluwarsa). Aman dipanggil berulang. */
    function want(id) {
      if (!id || busy.has(id)) return;
      const c = cache[id];
      if (c && Date.now() - c.at < (c.d ? TTL : MISS)) return;
      busy.add(id);
      load(id).then((d) => {
        if (d === null) { if (!c) cache[id] = { d: "", at: Date.now() - MISS + 60e3 }; return; }
        const changed = !c || c.d !== d;
        cache[id] = { d, at: Date.now() };
        persist();
        if (changed && d) apply(id);
      }).finally(() => busy.delete(id));
    }
    /** Ganti ikon garis yang sudah tampil dengan gambar dari folder Icon/. */
    function apply(id) {
      const d = get(id);
      if (!d) return;
      document.querySelectorAll(`[data-ic="${id}"]`).forEach((n) => {
        n.classList.add("png");
        n.classList.remove("light");
        n.innerHTML = `<img alt="" draggable="false" src="${d}">`;
      });
      window.dispatchEvent(new CustomEvent("sb-icons", { detail: id }));
    }
    // Ikon diperbarui di jendela lain (Shop, panel, bilah, dock): pakai hasil yang sama di sini.
    // Dulu tiap jendela memegang salinan lamanya sendiri, sehingga ikon di Shop dan di alat berbeda.
    addEventListener("storage", (e) => {
      if (e.key !== KEY && e.key !== "sb_icon_base") return;
      let next = {};
      try { next = JSON.parse(localStorage.getItem(KEY) || "{}") || {}; } catch (_) {}
      const old = cache;
      cache = next;
      for (const id of new Set([...document.querySelectorAll("[data-ic]")].map((n) => n.dataset.ic))) {
        if (next[id] && next[id].d && (!old[id] || old[id].d !== next[id].d)) apply(id);
        else if (!next[id]) want(id);
      }
    });
    const css = document.createElement("style");
    css.textContent = ".tool-ic.png,.aicon.png{background:none!important;box-shadow:none!important;border:0!important}.tool-ic.png::before,.tool-ic.png::after{display:none!important}.tool-ic.png img{width:100%;height:100%;object-fit:contain;display:block;pointer-events:none;filter:drop-shadow(0 1px 2px rgba(0,0,0,.22))}";
    (document.head || document.documentElement).append(css);
    return { get, want, apply, idOf, base, clear() { cache = {}; try { localStorage.removeItem(KEY); } catch (_) {} } };
  })();
  function toolIcon(t, size = 40) {
    const id = IconStore.idOf(t.id);
    if (id) IconStore.want(id);
    const url = id && IconStore.get(id);
    const attr = id ? ` data-ic="${id}"` : "";
    if (url) return `<span class="tool-ic png"${attr} style="--s:${size}px"><img alt="" draggable="false" src="${url}"></span>`;
    return `<span class="tool-ic${t.dark ? " light" : ""}"${attr} style="--g1:${t.g[0]};--g2:${t.g[1]};--s:${size}px"><svg viewBox="0 0 24 24">${t.svg}</svg></span>`;
  }

  /* ---------- Terbilang: angka → kata (Bahasa Indonesia) ---------- */
  /** Baca angka format Indonesia ("1.250.000,50") atau biasa ("1250000.5"). */
  function parseAngka(str) {
    let t = String(str || "").trim().replace(/^rp\.?\s*/i, "").replace(/\s/g, "").replace(/,-$/, "");
    const neg = t.startsWith("-");
    t = t.replace(/^[-+]/, "");
    let int = t;
    let frac = "";
    if (t.includes(",")) [int, frac] = [t.slice(0, t.lastIndexOf(",")), t.slice(t.lastIndexOf(",") + 1)];
    else if ((t.match(/\./g) || []).length === 1 && !/\.\d{3}$/.test(t)) [int, frac] = t.split(".");
    int = int.replace(/[.,]/g, "");
    if (!/^\d+$/.test(int || "0") || (frac && !/^\d+$/.test(frac))) return null;
    int = int.replace(/^0+(?=\d)/, "") || "0";
    return { neg, int, frac };
  }
  const SATUAN = ["", "satu", "dua", "tiga", "empat", "lima", "enam", "tujuh", "delapan", "sembilan", "sepuluh", "sebelas"];
  function ratusan(x) {
    if (x < 12) return SATUAN[x];
    if (x < 20) return SATUAN[x - 10] + " belas";
    if (x < 100) return SATUAN[Math.floor(x / 10)] + " puluh" + (x % 10 ? " " + SATUAN[x % 10] : "");
    if (x < 200) return "seratus" + (x > 100 ? " " + ratusan(x - 100) : "");
    return SATUAN[Math.floor(x / 100)] + " ratus" + (x % 100 ? " " + ratusan(x % 100) : "");
  }
  const SKALA = ["", "ribu", "juta", "miliar", "triliun", "kuadriliun", "kuintiliun"];
  function bulatKata(digits) {
    if (/^0+$/.test(digits)) return "nol";
    const groups = [];
    for (let i = digits.length; i > 0; i -= 3) groups.unshift(Number(digits.slice(Math.max(0, i - 3), i)));
    if (groups.length > SKALA.length) return null;
    const out = [];
    groups.forEach((g, k) => {
      const unit = SKALA[groups.length - 1 - k];
      if (!g) return;
      if (g === 1 && unit === "ribu") out.push("seribu");
      else out.push(ratusan(g) + (unit ? " " + unit : ""));
    });
    return out.join(" ");
  }
  /**
   * terbilang("1.250.000") → "satu juta dua ratus lima puluh ribu rupiah"
   * opts.style: "kecil" | "judul" (Huruf Awal Besar) | "kapital"; opts.rupiah: true/false
   */
  function terbilang(str, opts = {}) {
    const n = parseAngka(str);
    if (!n) return "";
    const { style = "kecil", rupiah = true } = opts;
    let words = bulatKata(n.int);
    if (words == null) return "Angka terlalu besar";
    if (rupiah) {
      words += " rupiah";
      const sen = n.frac ? Number((n.frac + "0").slice(0, 2)) : 0;
      if (sen) words += " " + ratusan(sen) + " sen";
    } else if (n.frac && !/^0+$/.test(n.frac)) {
      words += " koma " + [...n.frac].map((d) => (d === "0" ? "nol" : SATUAN[+d])).join(" ");
    }
    if (n.neg) words = "minus " + words;
    if (style === "kapital") return words.toUpperCase();
    if (style === "judul") return words.replace(/(^|\s)(\p{L})/gu, (m, a, b) => a + b.toUpperCase());
    return words;
  }
  /** "1250000" → "1.250.000" */
  function formatAngka(str) {
    const n = parseAngka(str);
    if (!n) return "";
    return (n.neg ? "-" : "") + n.int.replace(/\B(?=(\d{3})+(?!\d))/g, ".") + (n.frac ? "," + n.frac : "");
  }

  /* ---------- Timer fokus (Pomodoro) ---------- */
  const Timer = {
    MODES: { focus: "Fokus", short: "Istirahat", long: "Istirahat panjang" },
    today: () => new Date().toDateString(),
    get() {
      const p = settings().pomodoro;
      const t = Store.get("timer", null) || {};
      const mode = t.mode || "focus";
      const duration = t.duration || p[mode] * 60;
      const out = { mode, duration, running: !!t.running, endsAt: t.endsAt || 0, remaining: t.remaining ?? duration, round: t.round || 1, doneToday: t.day === Timer.today() ? t.doneToday || 0 : 0, day: Timer.today() };
      return out;
    },
    left(t = Timer.get()) {
      return t.running ? Math.max(0, Math.round((t.endsAt - Date.now()) / 1000)) : t.remaining;
    },
    save(t) {
      Store.set("timer", t);
    },
    start() {
      const t = Timer.get();
      const left = t.remaining > 0 ? t.remaining : t.duration;
      t.running = true;
      t.endsAt = Date.now() + left * 1000;
      Timer.save(t);
      invoke("schedule_alarm", { atMs: t.endsAt });
    },
    pause() {
      const t = Timer.get();
      t.remaining = Timer.left(t);
      t.running = false;
      t.endsAt = 0;
      Timer.save(t);
      invoke("schedule_alarm", { atMs: null });
    },
    setMode(mode, keepRound) {
      const p = settings().pomodoro;
      const t = Timer.get();
      t.mode = mode;
      t.duration = p[mode] * 60;
      t.remaining = t.duration;
      t.running = false;
      t.endsAt = 0;
      if (!keepRound && mode === "focus") t.round = t.round || 1;
      Timer.save(t);
      invoke("schedule_alarm", { atMs: null });
    },
    reset() {
      Timer.setMode(Timer.get().mode, true);
    },
    adjust(minutes) {
      const t = Timer.get();
      if (t.running) return;
      const m = Math.max(1, Math.min(180, Math.round(t.duration / 60) + minutes));
      t.duration = m * 60;
      t.remaining = t.duration;
      Timer.save(t);
      const p = settings().pomodoro;
      patchSettings({ pomodoro: { ...p, [t.mode]: m } });
    },
    /** Dipanggil saat waktu habis (oleh bar). Mengembalikan info sesi berikutnya. */
    finish() {
      const p = settings().pomodoro;
      const t = Timer.get();
      const was = t.mode;
      if (was === "focus") {
        t.doneToday = (t.doneToday || 0) + 1;
        t.mode = t.round >= p.rounds ? "long" : "short";
      } else {
        t.round = was === "long" ? 1 : (t.round || 1) + 1;
        t.mode = "focus";
      }
      t.day = Timer.today();
      t.duration = p[t.mode] * 60;
      t.remaining = t.duration;
      t.running = false;
      t.endsAt = 0;
      Timer.save(t);
      return { was, next: t.mode, minutes: p[t.mode] };
    },
    skip() {
      const t = Timer.get();
      if (t.running) invoke("schedule_alarm", { atMs: null });
      Timer.finish();
    },
    fmt(sec) {
      sec = Math.max(0, Math.round(sec));
      const m = Math.floor(sec / 60);
      const s = sec % 60;
      return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
    },
  };

  /* ---------- Mode demo (tanpa Tauri) ---------- */
  function demoSeed() {
    const now = Date.now();
    const q = new URLSearchParams(location.search);
    return {
      settings: {
        side: q.has("taskbar") ? "taskbar" : "right",
        theme: q.get("theme") || "light",
        size: q.get("size") || "m",
        transparency: Number(q.get("t") || 26),
      },
      note: "Rapat jam 3 sore\nKirim RAB ke Pak Budi",
      noteUpdatedAt: now,
      items: [
        ["app", "Chrome", "C:\\Program Files\\Google\\Chrome\\chrome.exe"],
        ["app", "VS Code", "C:\\Users\\Saya\\AppData\\Local\\Programs\\Code.exe"],
        ["app", "SketchUp", "C:\\Program Files\\SketchUp\\SketchUp.exe"],
        ["app", "Excel", "C:\\Program Files\\Microsoft Office\\EXCEL.EXE"],
        ["app", "Spotify", "C:\\Users\\Saya\\AppData\\Roaming\\Spotify\\Spotify.exe"],
        ["app", "WhatsApp", "C:\\Program Files\\WhatsApp\\WhatsApp.exe"],
        ["folder", "Proyek", "D:\\Kerja\\Proyek"],
        ["folder", "Download", "C:\\Users\\Saya\\Downloads"],
        ["folder", "Arsip Lama", "E:\\Arsip Lama"],
        ["file", "Laporan Desember.docx", "D:\\Kerja\\Laporan Desember.docx"],
        ["file", "Anggaran 2027.xlsx", "D:\\Kerja\\Anggaran 2027.xlsx"],
      ].map(([kind, name, path], i) => ({ id: "d" + i, kind, name, path })),
      todos: [
        { id: "t1", text: "Revisi RAB lantai 2", done: false, createdAt: now - 5e6, updatedAt: now - 5e6 },
        { id: "t2", text: "Kirim gambar kerja ke kontraktor", done: false, createdAt: now - 4e6, updatedAt: now - 4e6 },
        { id: "t3", text: "Cek harga besi beton", done: false, remindAt: now + 2 * 3600e3, createdAt: now - 3e6, updatedAt: now - 3e6 },
        { id: "t4", text: "Balas email dosen", done: true, doneAt: now - 1e6, createdAt: now - 6e6, updatedAt: now - 1e6 },
      ],
      snippets: [{ id: "s1", text: "Jl. Pulo Wonokromo 241, Surabaya", updatedAt: now }],
      clipHistory: [
        { id: "c1", text: "https://drive.google.com/drive/folders/1AbC", at: now - 60e3 },
        { id: "c2", text: "Volume beton K-225 = 12,48 m³", at: now - 600e3 },
        { id: "c3", text: "Terima kasih, Pak. Dokumen sudah saya kirim lewat email ya.", at: now - 3600e3 },
      ],
      workspaces: [
        { id: "w1", name: "Kerja RAB", emoji: "📐", paths: [
          { kind: "app", name: "Excel", path: "C:\\Program Files\\Microsoft Office\\EXCEL.EXE" },
          { kind: "folder", name: "Proyek", path: "D:\\Kerja\\Proyek" },
          { kind: "file", name: "Anggaran 2027.xlsx", path: "D:\\Kerja\\Anggaran 2027.xlsx" },
        ] },
      ],
      calcHistory: [{ expr: "12,5 × 4 + 10%", result: "55" }],
      colorHistory: [{ hex: "#0A84FF", at: now }, { hex: "#FF9F0A", at: now }, { hex: "#34C759", at: now }, { hex: "#AF52DE", at: now }, { hex: "#1D1D1F", at: now }],
    };
  }
  function demoState() {
    try {
      const s = JSON.parse(localStorage.getItem("sb-demo") || "null");
      if (s) return s;
    } catch (_) {}
    const s = demoSeed();
    localStorage.setItem("sb-demo", JSON.stringify(s));
    return s;
  }
  const DEMO_COLORS = ["#4285f4", "#2b7bd6", "#e8402f", "#1f7a45", "#1db954", "#25d366"];
  async function demoInvoke(cmd, a) {
    const st = demoState();
    switch (cmd) {
      case "state_get":
        return st;
      case "state_set":
        st[a.key] = a.value;
        localStorage.setItem("sb-demo", JSON.stringify(st));
        demoEmit("state-changed", { key: a.key, value: a.value, origin: a.origin });
        return;
      case "ext_catalog": {
        const cat = await fetch("../../katalog/katalog.json").then((r) => r.json());
        const inst = st.exts || {};
        return { tools: cat.tools.map((t) => ({ ...t, installed: inst[t.id] ? inst[t.id].version : null, compatible: true, update: !!(inst[t.id] && inst[t.id].version !== t.version) })) };
      }
      case "ext_install": {
        const cat = await fetch("../../katalog/katalog.json").then((r) => r.json());
        const t = cat.tools.find((x) => x.id === a.id);
        await new Promise((r) => setTimeout(r, 500));
        const exts = { ...(st.exts || {}), [a.id]: { ...t, installed_at: Date.now() } };
        await demoInvoke("state_set", { key: "exts", value: exts, origin: "rust" });
        return t;
      }
      case "ext_remove": {
        const exts = { ...(st.exts || {}) };
        delete exts[a.id];
        await demoInvoke("state_set", { key: "exts", value: exts, origin: "rust" });
        return;
      }
      case "ext_source": {
        const m = (st.exts || {})[a.id];
        if (!m) throw "Alat belum terpasang";
        if (m.dev) return await fetch(window.__devSrc || "../../Shop/_template-alat/index.html").then((r) => r.text());
        return await fetch("../../katalog/" + m.file).then((r) => r.text());
      }
      case "ext_pdf":
        window.__lastPdf = a.doc;
        return "C:\\Users\\Ahmad\\Documents\\Slide Bar\\Hitung Material\\" + (a.doc.file || a.doc.title || "Laporan") + ".pdf";
      case "ext_dev_add": {
        const id = "dev-" + (a.path.split(/[\\/]/).slice(-2, -1)[0] || "alat").toLowerCase().replace(/[^a-z0-9]+/g, "-");
        const meta = { id, name: "Kalkulator Zakat", short: "Zakat", desc: "Alat uji coba", version: "0.1.0", g: ["#5ee0c8", "#00a3a3"], svg: '<circle cx="12" cy="12" r="7"/>', dev: true, dev_path: a.path, has_manifest: true, size: 18000 };
        await demoInvoke("state_set", { key: "exts", value: { ...(st.exts || {}), [id]: meta }, origin: "rust" });
        return meta;
      }
      case "aset_list": {
        await new Promise((r) => setTimeout(r, 300));
        const dl = window.__asetDl || (window.__asetDl = {});
        const F = "C:\\Users\\Ahmad\\Downloads\\Slide Bar\\Aset";
        const mk = (cat, name, size, desc, extra) => {
          const id = `aset/${cat}/${name}`;
          const ext = extra && extra.kind === "folder" ? "folder" : (name.split(".").pop() || "").toLowerCase();
          return { id, name, title: name.replace(/\.[^.]+$/, "").replace(/[-_]/g, " "), desc, kind: "file", ext, size, count: 1, risky: /^(bat|cmd|ps1|vbs|reg|exe)$/.test(ext), status: dl[id] || "none", local: F + "\\" + cat + "\\" + name, ...extra };
        };
        return {
          folder: F,
          categories: [
            { id: "Skrip Windows", name: "Skrip Windows", icon: "skrip", desc: "Skrip .bat siap pakai untuk merawat Windows", items: [
              mk("Skrip Windows", "bersihkan_temp.bat", 1840, "Hapus file sementara & cache Windows dengan aman"),
              mk("Skrip Windows", "reset_jaringan.bat", 920, "Perbaiki internet yang bermasalah (flush DNS, reset Winsock)"),
              mk("Skrip Windows", "matikan_update_sementara.bat", 1210, "Tunda Windows Update saat presentasi"),
              mk("Skrip Windows", "cek_baterai.bat", 640, "Buat laporan kesehatan baterai laptop") ] },
            { id: "Skill Claude", name: "Skill Claude", icon: "", desc: "Skill siap pasang untuk Claude", items: [
              mk("Skill Claude", "rab-helper", 18400, "Bantu susun RAB dari AHSP", { kind: "folder", count: 4, ext: "folder" }),
              mk("Skill Claude", "notulen-rapat.skill", 9200, "Ubah rekaman rapat jadi notulen rapi") ] },
            { id: "Template", name: "Template", icon: "", desc: "", items: [
              mk("Template", "Kop Surat XYZ.docx", 48200, "Template kop surat resmi"),
              mk("Template", "RAB Rumah Tinggal.xlsx", 186000, "Format RAB dengan rumus otomatis"),
              mk("Template", "Presentasi Proyek.pptx", 2400000, "") ] },
            { id: "Font", name: "Font", icon: "", desc: "", items: [] },
            { id: "Gambar Kerja CAD", name: "Gambar Kerja CAD", icon: "", desc: "", items: [] },
            { id: "Lain-lain", name: "Lain-lain", icon: "", desc: "", items: [] },
          ],
        };
      }
      case "aset_download": {
        const steps = 6;
        for (let i = 0; i <= steps; i++) {
          demoEmit("aset-progress", { id: a.id, done: i, total: steps, end: i === steps, ok: true });
          await new Promise((r) => setTimeout(r, 120));
        }
        (window.__asetDl || (window.__asetDl = {}))[a.id] = "ok";
        const name = a.id.split("/").pop();
        return { path: "C:\\Users\\Ahmad\\Downloads\\Slide Bar\\Aset\\" + a.id.split("/")[1] + "\\" + name, risky: /\.(bat|cmd|ps1)$/i.test(name), folder: "C:\\x" };
      }
      case "aset_preview":
        return "@echo off\r\nREM Hapus file sementara Windows\r\necho Membersihkan %TEMP% ...\r\ndel /q /f /s \"%TEMP%\\*\" >nul 2>&1\r\necho Selesai.\r\npause\r\n";
      case "ext_shot":
        return "../../katalog/" + a.file;
      case "translate_text": {
        await new Promise((r) => setTimeout(r, 400));
        const dict = { "selamat pagi": "good morning", "terima kasih": "thank you", "balok": "beam", "plat lantai": "floor slab", "besok pagi kami akan survei lokasi proyek. tolong siapkan gambar kerja dan rab terbaru.": "Tomorrow morning we will survey the project site. Please prepare the latest working drawings and cost estimate." };
        const t = a.text.trim().toLowerCase();
        return { text: dict[t] || "[" + a.to + "] " + a.text, detected: a.from === "auto" ? "id" : null, chars: a.text.length };
      }
      case "lap": {
        // Catatan Lapangan demo: memakai data TeCloud demo bila sudah disambungkan
        await new Promise((r) => setTimeout(r, 120));
        const T = window.__tg;
        const x = a.args || {};
        const dataUrl = async (u) => { const b = await (await fetch(u)).blob(); return await new Promise((r) => { const f = new FileReader(); f.onload = () => r(f.result); f.readAsDataURL(b); }); };
        switch (a.cmd) {
          case "tg_status": return { ok: !!(T && T.token && T.chat), group: "Arsip Proyek XYZ" };
          case "tg_folders": return T ? [...new Set(T.items.filter((i) => i.folder).map((i) => i.folder.split("/")[0]))].map((n) => { const ph = T.items.filter((i) => i.type === "photo" && (i.folder === n || i.folder.startsWith(n + "/"))); return { name: n, count: ph.length, first: Math.min(...ph.map((i) => i.date)), last: Math.max(...ph.map((i) => i.date)), subs: [...new Set(ph.filter((i) => i.folder.includes("/")).map((i) => i.folder.split("/")[1]))] }; }) : [];
          case "view": { const id = (x.ref || "").slice(3); const it = T && T.items.find((i) => i.id === id); return it ? await dataUrl(it.img) : null; }
          case "tg_items": return T ? T.items.filter((i) => !i.gone && i.type === "photo" && (i.folder === x.folder || i.folder.startsWith(x.folder + "/"))).map((i) => ({ ref: "tg:" + i.id, date: i.date, cap: i.cap || "", pc: i.pc ?? null, from: i.from })) : [];
          case "thumbs": { const o = {}; for (const r of x.refs || []) { const id = r.slice(3); const it = T && T.items.find((i) => i.id === id); const u = r.startsWith("tg:") ? it && it.img : "/Shop/tecloud/demo/f" + String(+id % 18).padStart(2, "0") + ".jpg"; if (u) o[r] = await dataUrl(u); } return o; }
          case "import": return { photos: await Promise.all(x.paths.map(async (p, i) => ({ ref: "cl:" + (7 + i), thumb: await dataUrl("/Shop/tecloud/demo/f" + String(7 + i).padStart(2, "0") + ".jpg"), name: p.split(/[\\/]/).pop(), exif: null, mtime: Date.now() }))), failed: [] };
          case "pdf": window.__lastPdf = x; return "C:\\Users\\Ahmad\\Documents\\Slide Bar\\Catatan Lapangan\\" + x.project.name + "\\" + x.file + ".pdf";
        }
        throw "Perintah Catatan Lapangan tidak dikenal";
      }
      case "tg": {
        // TeCloud demo: bot & grup palsu, foto contoh dari Shop/tecloud/demo
        await new Promise((r) => setTimeout(r, 150));
        const T = (window.__tg = window.__tg || { token: false, chat: 0, items: [], folders: [], last: 0, emit: null });
        const st = () => ({ token: T.token, ok: T.token && !!T.chat, bot: "TeCloudDemoBot", group: T.chat ? "Arsip Proyek XYZ" : "", chat: T.chat, lastSync: T.last, error: "", count: T.items.filter((i) => !i.gone).length });
        const x = a.args || {};
        const dataUrl = async (u) => { const b = await (await fetch(u)).blob(); return await new Promise((r) => { const f = new FileReader(); f.onload = () => r(f.result); f.readAsDataURL(b); }); };
        const pick = () => T.items.filter((i) => (x.ids || []).includes(i.id));
        switch (a.cmd) {
          case "status": return st();
          case "set_token":
            if (!/^\d{5,15}:[\w-]{30,60}$/.test(x.token || "")) throw "Bentuk token tidak benar. Contoh: 123456789:AAH… (salin utuh dari @BotFather)";
            T.token = true; return { bot: "TeCloudDemoBot" };
          case "find_group": return [{ id: -1001234567890, title: "Arsip Proyek XYZ", cmd: true }, { id: -1009876, title: "Keluarga", cmd: false }];
          case "set_group": {
            T.chat = x.id; T.last = Date.now();
            localStorage.setItem("sb-demo-tgready", "1");
            const now = Date.now();
            T.items = Array.from({ length: 18 }, (_, i) => ({ id: String(100 + i), type: i === 4 ? "video" : "photo", name: "IMG_" + (4000 + i) + ".jpg", size: 2.1e6, date: now - Math.floor(i / 5) * 864e5 - i * 6e5, from: i % 3 ? "Ahmad" : "Budi", folder: i % 4 === 1 ? "Survei Lokasi" : "", fav: false, dur: i === 4 ? 42 : 0, w: 3024, h: 4032, thumb: true, img: "/Shop/tecloud/demo/f" + String(i).padStart(2, "0") + ".jpg" }));
            T.items.push({ id: "200", type: "doc", name: "RAB Ruko.xlsx", size: 84e3, date: now - 3e5, from: "Ahmad", folder: "", fav: false, dur: 0, thumb: false });
            T.folders = ["Survei Lokasi", "Ruko Sukun", "Ruko Sukun/45%"];
            T.items.slice(10, 14).forEach((it, k) => { it.folder = k < 2 ? "Ruko Sukun/45%" : "Ruko Sukun"; it.cap = ["Pengecoran kolom lantai 2", "Pembesian balok B2", "Bekisting balok as C", "Cek dimensi kolom"][k]; it.pc = k < 2 ? 45 : null; });
            return { admin: true, status: st(), warn: null };
          }
          case "list": return { items: T.items.filter((i) => !i.gone && !i.hid).map(({ img, ...r }) => r), folders: T.folders, status: st() };
          case "sync": T.last = Date.now(); return { changed: false, status: st() };
          case "thumbs": { const o = {}; for (const i of pick()) if (i.img) o[i.id] = await dataUrl(i.img); return o; }
          case "view": return await dataUrl(T.items.find((i) => i.id === x.id).img);
          case "set": pick().forEach((i) => { if (typeof x.cap === "string") i.cap = x.cap; if (typeof x.folder === "string") { i.folder = x.folder; const m = /\/(\d+(?:[.,]\d+)?)%$/.exec(x.folder); i.pc = m ? +m[1].replace(",", ".") : null; } if (typeof x.fav === "boolean") i.fav = x.fav; }); if (x.folder && !T.folders.includes(x.folder)) T.folders.push(x.folder); return pick().length;
          case "folder_add": if (T.folders.includes(x.name)) throw "Folder itu sudah ada"; T.folders.push(x.name); return true;
          case "folder_rename": T.folders = T.folders.map((f) => (f === x.name ? x.to : f)); T.items.forEach((i) => i.folder === x.name && (i.folder = x.to)); return true;
          case "folder_del": T.folders = T.folders.filter((f) => f !== x.name); T.items.forEach((i) => i.folder === x.name && (i.folder = "")); return true;
          case "delete": { let d = 0, h = 0; pick().forEach((i) => (Date.now() - i.date < 1728e5 ? ((i.gone = true), d++) : ((i.hid = true), h++))); return { deleted: d, hidden: h }; }
          case "upload": {
            for (const [n, p] of x.paths.entries()) {
              fireDemo("tg-progress", { kind: "upload", done: n, total: x.paths.length, name: p.split(/[\\/]/).pop(), folder: x.folder });
              await new Promise((r) => setTimeout(r, 250));
              T.items.push({ id: String(300 + T.items.length), type: "photo", name: p.split(/[\\/]/).pop(), size: 1.2e6, date: Date.now(), from: "TeCloudDemoBot", folder: x.folder || "", fav: false, dur: 0, thumb: true, img: "/Shop/tecloud/demo/f1" + (n % 8) + ".jpg" });
            }
            if (x.folder && !T.folders.includes(x.folder)) T.folders.push(x.folder);
            fireDemo("tg-progress", { kind: "upload", done: x.paths.length, total: x.paths.length, end: true });
            return { uploaded: x.paths.length, failed: [] };
          }
          case "open": return { path: "C:\\Users\\Ahmad\\AppData\\TeCloud\\" + x.id, risky: false };
          case "link": return "https://t.me/c/1234567890/" + x.id;
          case "save": return { saved: (x.ids || []).length, failed: [], last: "C:\\Users\\Ahmad\\Downloads\\Slide Bar\\TeCloud\\Pustaka\\IMG.jpg" };
          case "disconnect": window.__tg = null; return true;
        }
        throw "Perintah TeCloud tidak dikenal";
      }
      case "tool_window":
        window.__toolwin = window.open("toolwin.html#" + encodeURIComponent(a.id), "_blank");
        fireDemo("tool-window", { id: a.id, open: true });
        return null;
      case "tool_window_close":
        window.close();
        return null;
      case "panel_resize":
        window.__wide = a.wide;
        return;
      case "ext_check_updates":
        return;
      case "system_stats":
        return { cpu: 18 + Math.random() * 12, mem_used: 9.4e9, mem_total: 16e9 };
      case "paths_exist":
        return a.paths.map((p) => !p.startsWith("E:"));
      case "file_icon": {
        let i = (st.items || []).findIndex((x) => x.path === a.path);
        let name = i >= 0 ? st.items[i].name : "";
        if (i >= 0 && st.items[i].kind !== "app") return null;
        if (i < 0) {
          if (!/\.(exe|lnk)$/i.test(a.path)) return null;
          name = a.path.split(/[\\/]/).pop().replace(/\.[^.]+$/, "");
          i = [...name].reduce((h, ch) => h + ch.charCodeAt(0), 0);
        }
        const c = DEMO_COLORS[i % DEMO_COLORS.length];
        const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><rect x="2" y="2" width="44" height="44" rx="11" fill="${c}"/><text x="24" y="32" font-family="Segoe UI,Arial" font-size="22" font-weight="700" fill="#fff" text-anchor="middle">${name[0] || "?"}</text></svg>`;
        return "data:image/svg+xml," + encodeURIComponent(svg);
      }
      case "ai_status": { const k = JSON.parse(localStorage.getItem("sb-ai") || "{}"); return Object.fromEntries(["openai", "anthropic", "gemini", "groq", "openrouter", "ollama", "lmstudio"].map((p) => [p, { key: !!k[p], local: p === "ollama" || p === "lmstudio" }])); }
      case "ai_key_set": { const k = JSON.parse(localStorage.getItem("sb-ai") || "{}"); k[a.providerId] = a.key ? 1 : 0; localStorage.setItem("sb-ai", JSON.stringify(k)); return; }
      case "ai_models": return ["contoh-besar", "contoh-kecil"];
      case "ai_cancel": window.__aiStop = a.req; return;
      case "ai_image": return "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
      case "ai_chat": {
        window.__aiReq = a;
        for (const w of (window.__aiReply || "Berikut **ringkasannya**:\n\n1. Revisi RAB lantai 2\n2. Kirim gambar kerja\n\n| Item | Jumlah |\n|---|---|\n| Beton | 12,48 m³ |\n\n```js\nconst a = 1 < 2;\n```\nSaya siapkan pengingatnya.\n```deckcraft\n{\"do\":\"todo\",\"text\":\"Kirim RAB ke Pak Budi\",\"at\":\"2099-01-02T09:00\"}\n```").match(/[\s\S]{1,14}/g)) {
          if ((window.__aiStop || 0) >= a.req) return false;
          await new Promise((r) => setTimeout(r, 12));
          a.on.onmessage(w);
        }
        return true;
      }
      case "auto_move": window.__moved = a; return a.to + "/" + a.path.split(/[\\/]/).pop();
      case "care_disks":
        return [{ mount: "C:\\", name: "Windows", total: 476e9, free: 38e9, removable: false }, { mount: "D:\\", name: "Data", total: 1000e9, free: 412e9, removable: false }];
      case "care_scan":
        await new Promise((r) => setTimeout(r, 700));
        demoEmit("care-progress", { stage: "Mencari file kembar…" });
        await new Promise((r) => setTimeout(r, 500));
        return {
          caches: [
            { name: "File sementara Windows (Temp)", path: "C:\\Users\\Ahmad\\AppData\\Local\\Temp", size: 3.4e9, count: 18420 },
            { name: "Cache Chrome (Default) – Cache", path: "C:\\x\\Chrome\\Cache", size: 812e6, count: 4100 },
            { name: "Cache grafis DirectX", path: "C:\\x\\D3DSCache", size: 240e6, count: 60 },
            { name: "Laporan crash aplikasi", path: "C:\\x\\CrashDumps", size: 96e6, count: 7 },
          ],
          recycle: { count: 214, size: 2.1e9 },
          downloads: { total: 6.8e9, files: [{ path: "C:\\Users\\Ahmad\\Downloads\\SketchUp2023-x64.exe", size: 1.1e9, modified: Date.now() - 300 * 864e5 }, { path: "C:\\Users\\Ahmad\\Downloads\\Video survei lokasi.mp4", size: 920e6, modified: Date.now() - 140 * 864e5 }, { path: "C:\\Users\\Ahmad\\Downloads\\Office2021.iso", size: 4.2e9, modified: Date.now() - 400 * 864e5 }] },
          big: [{ path: "D:\\Proyek\\Render animasi BIEC.mp4", size: 5.6e9, modified: Date.now() - 30 * 864e5 }, { path: "C:\\Users\\Ahmad\\Documents\\Backup HP.zip", size: 3.2e9, modified: Date.now() - 90 * 864e5 }],
          dupes: { wasted: 1.3e9, groups: [{ size: 640e6, files: ["C:\\Users\\Ahmad\\Documents\\UNITA.skp", "C:\\Users\\Ahmad\\Downloads\\UNITA (1).skp", "C:\\Users\\Ahmad\\Desktop\\UNITA copy.skp"] }, { size: 22e6, files: ["C:\\Users\\Ahmad\\Pictures\\IMG_2041.jpg", "C:\\Users\\Ahmad\\Downloads\\IMG_2041.jpg"] }] },
        };
      case "care_clean_dirs":
        return { freed: a.paths.length * 1.1e9, skipped: 12 };
      case "care_recycle":
        return { moved: a.paths.length, size: a.paths.length * 8e8 };
      case "care_startup":
        return [
          { id: "HKCU|Run|Discord", name: "Discord", path: "C:\\x\\Discord.exe", enabled: true, admin: false, running: 412e6 },
          { id: "HKCU|Run|Spotify", name: "Spotify", path: "C:\\x\\Spotify.exe", enabled: true, admin: false, running: 288e6 },
          { id: "HKCU|Run|OneDrive", name: "OneDrive", path: "C:\\x\\OneDrive.exe", enabled: true, admin: false, running: 96e6 },
          { id: "HKCU|StartupFolder|Steam.lnk", name: "Steam", path: "C:\\x\\steam.exe", enabled: false, admin: false, running: 0 },
          { id: "HKLM|Run|SecurityHealth", name: "SecurityHealth", path: "C:\\Windows\\System32\\SecurityHealthSystray.exe", enabled: true, admin: true, running: 4e6 },
        ];
      case "care_startup_set":
        return;
      case "care_apps":
        return {
          total: 16e9,
          used: 13.2e9 + Math.random() * 2e8,
          apps: [
            { name: "Google Chrome", exe: "C:\\x\\chrome.exe", mem: 2.9e9, cpu: 6.2, count: 31, pids: [1, 2], system: false, own: false },
            { name: "SketchUp", exe: "C:\\x\\SketchUp.exe", mem: 1.8e9, cpu: 12.4, count: 1, pids: [3], system: false, own: false },
            { name: "Figma", exe: "C:\\x\\Figma.exe", mem: 1.1e9, cpu: 3.1, count: 7, pids: [4], system: false, own: false },
            { name: "Discord", exe: "C:\\x\\Discord.exe", mem: 412e6, cpu: 0.8, count: 6, pids: [5], system: false, own: false },
            { name: "Antimalware Service Executable", exe: "", mem: 290e6, cpu: 1.2, count: 1, pids: [6], system: true, own: false },
            { name: "DeckCraft", exe: "C:\\x\\Slide Bar.exe", mem: 245e6, cpu: 0.4, count: 6, pids: [7], system: false, own: true },
          ],
        };
      case "care_close":
        return { closed: 1 };
      case "image_fit":
        return { files: a.paths.map((p) => ({ path: p.replace(/\.[^.]+$/, "") + ` (pas ${a.opts.max_kb} KB).jpg`, size: a.opts.max_kb * 1000 * 0.92, w: a.opts.width || 1200, h: a.opts.height || 900, reached: true })), before: 3.2e6 * a.paths.length, after: a.opts.max_kb * 920 * a.paths.length };
      case "pdf_fit":
        return { files: [a.path.replace(/\.pdf$/i, "") + " (maks 1 MB).pdf"], before: 4.8e6, after: Math.min(a.maxBytes * 0.9, 4.8e6), reached: true };
      case "receipt_pdf":
        return { files: ["C:\\Users\\Ahmad\\Documents\\Slide Bar\\Kuitansi\\Kuitansi " + a.opts.number.replace(/\//g, "-") + " - " + a.opts.from + ".pdf"], folder: "C:\\Users\\Ahmad\\Documents\\Slide Bar\\Kuitansi" };
      case "update_check":
        await new Promise((r) => setTimeout(r, 400));
        return { available: true, current: APP_INFO.version, version: "0.16.3", notes: "• Dock lebih halus\n• Perbaikan kecil", size: 5.1e6, page: "https://github.com/123syaifudin/slide-bar/releases/latest" };
      case "dev_info": {
        const now = Date.now();
        await new Promise((r) => setTimeout(r, 300));
        return {
          profil: { nama: "Misterx", peran: "Pengembang Slide Bar · XYZ Institut", bio: "Orang yang senang terus belajar dan berkembang. Slide Bar saya bangun supaya pekerjaan sehari-hari di laptop dan di lapangan terasa lebih ringan.", github: "123syaifudin", donasi: "https://trakteer.id/", ajakan: "Traktir kopi lewat Trakteer — bisa QRIS, e-wallet, atau transfer bank. Namamu akan tampil di daftar donatur.", tautan: [{ label: "GitHub", url: "https://github.com/123syaifudin" }, { label: "Website", url: "https://www.misterx.web.id" }] },
          top: ["Budi Santoso", "Ani Wijaya", "Cak Nur", "Rina", "Dimas Arsitek", "Pak Joko", "Sinta", "Hendra", "Wawan", "Lia", "Tono", "Yuni"].map((n, i) => ({ nama: n, total: Math.round(250000 / (i + 1) / 1000) * 1000, kali: Math.max(1, 6 - i), terakhir: "" })),
          terbaru: [{ nama: "Rina", total: 15000, tanggal: new Date(now - 36e5).toISOString() }, { nama: "Anonim", total: 50000, tanggal: new Date(now - 864e5).toISOString() }],
          total: 1185000,
          donatur: 12,
          diperbarui: new Date(now - 18e5).toISOString(),
        };
      }
      case "update_releases_hp":
        return [
          { tag: "lite-v0.6.0", version: "0.6.0", name: "Slide Bar Lite 0.6.0", date: new Date().toISOString(), url: "https://github.com/123syaifudin/slide-bar/releases/tag/lite-v0.6.0", apk: "https://github.com/123syaifudin/slide-bar/releases/download/lite-v0.6.0/Slide-Bar-Lite-0.6.0.apk", size: 9.4e6, body: "**Slide Bar Lite 0.6.0**\n\n- Tampilan baru, tombol bergradasi\n- Shop di HP" },
          { tag: "lite-v0.5.1", version: "0.5.1", name: "Slide Bar Lite 0.5.1", date: new Date(Date.now() - 864e5).toISOString(), url: "https://github.com/123syaifudin/slide-bar/releases/tag/lite-v0.5.1", apk: "", size: 0, body: "- Katalog alat baru" },
        ];
      case "update_releases":
        return [
          { tag: "v0.9.1", name: "Slide Bar 0.9.1", date: new Date().toISOString(), url: "https://github.com/123syaifudin/slide-bar/releases/tag/v0.9.1", has_pkg: true, body: "• Menu GitHub, pembaruan & versi di dekat jam\n• Catatan rilis tanpa membuka Pengaturan" },
          { tag: "v0.9.0", name: "Slide Bar 0.9.0", date: new Date(Date.now() - 864e5).toISOString(), url: "https://github.com/123syaifudin/slide-bar/releases/tag/v0.9.0", has_pkg: true, body: "• Pembaruan otomatis\n• Perawatan laptop\n• Kuitansi & Terbilang, Pas berkas" },
        ];
      case "update_install_version":
      case "update_install":
        for (let i = 1; i <= 5; i++) setTimeout(() => demoEmit("update-progress", { stage: "download", done: i * 1e6, total: 5e6 }), i * 250);
        setTimeout(() => demoEmit("update-progress", { stage: "verified", done: 5e6, total: 5e6 }), 1400);
        return;
      case "battery_status":
        return { level: 76, charging: true, ac: true };
      case "lan_info": {
        const l = st.lan || {};
        return { id: "me01", name: l.name || "Ahmad (LAPTOP-AHMAD)", enabled: !!l.enabled, ip: "192.168.1.12", port: 47821, downloads: "C:\\Users\\Ahmad\\Downloads\\Slide Bar" };
      }
      case "phone_info":
      case "phone_config":
      case "phone_reset": {
        const ph = st.phone || {};
        const on = !!ph.enabled;
        window.__phOut = window.__phOut || [];
        return { enabled: on, listening: on, ip: "192.168.1.12", port: 47822, url: on ? "http://192.168.1.12:47822/#" + (cmd === "phone_reset" ? "9c1e44d07ab2f3e1c5d6a7b8" : "3f9a2b7c4d1e8f6a0b5c9d2e") : null, devices: on ? [{ id: "d1", name: "iPhone", ip: "192.168.1.40" }] : [], outbox: window.__phOut, clip: { seq: 0, text: "", at: 0 }, folder: ph.folder || "C:\\Users\\Ahmad\\Downloads\\Slide Bar\\Dari HP", autoclip: ph.autoclip !== false };
      }
      case "phone_offer":
        window.__phOut = [...a.paths.map((p, i) => ({ id: "o" + Date.now() + i, name: p.split(/[\\/]/).pop(), path: p, size: 1.8e6 + i * 7e5, at: Date.now() })), ...(window.__phOut || [])];
        return window.__phOut;
      case "phone_unoffer":
        window.__phOut = a.id ? (window.__phOut || []).filter((f) => f.id !== a.id) : [];
        return window.__phOut;
      case "phone_clip":
        return 1;
      case "lan_peers":
        return (st.lan || {}).enabled ? [{ secure: true, av: "e:🦊", id: "p-kantor", name: "PC Kantor", ip: "192.168.1.20", port: 47821 }, { id: "p-budi", name: "Budi (LAPTOP-BUDI)", ip: "192.168.1.31", port: 47821 }] : [];
      case "lan_config":
      case "lan_answer":
      case "lan_forget":
        return;
      case "lan_chat":
        setTimeout(() => demoEmit("lan-chat", { from: { id: a.peer, name: a.peer === "p-kantor" ? "PC Kantor" : "Budi (LAPTOP-BUDI)" }, text: "Oke, siap 👍", at: Date.now() }), 1200);
        return;
      case "lan_send": {
        const total = a.paths.length * 4.2e6;
        let done = 0;
        const t = setInterval(() => {
          done = Math.min(total, done + total / 6);
          demoEmit("lan-progress", { tid: a.tid, done, total, dir: "out" });
          if (done >= total) {
            clearInterval(t);
            demoEmit("lan-done", { tid: a.tid, ok: true, dir: "out", peer: a.peer });
          }
        }, 300);
        return;
      }
      case "lan_list":
        if (!a.share) return { ok: true, shares: ["Proyek", "Foto Lokasi"] };
        return { ok: true, entries: a.path ? [{ name: "Denah lantai 2.pdf", dir: false, size: 2.4e6, modified: Date.now() - 864e5 }] : [{ name: "Gambar Kerja", dir: true, size: 0, modified: Date.now() }, { name: "RAB Renovasi MTs.xlsx", dir: false, size: 1.2e6, modified: Date.now() - 36e5 }, { name: "Foto survei.jpg", dir: false, size: 3.8e6, modified: Date.now() - 72e5 }] };
      case "lan_download": {
        let d = 0;
        const t = setInterval(() => {
          d += 0.25;
          demoEmit("lan-progress", { tid: a.tid, done: d * 3e6, total: 3e6, dir: "get" });
          if (d >= 1) {
            clearInterval(t);
            demoEmit("lan-done", { tid: a.tid, ok: true, dir: "get", path: "C:\\Users\\Ahmad\\Downloads\\Slide Bar\\" + a.path.split("/").pop() });
          }
        }, 250);
        return;
      }
      case "state_get_key":
        return JSON.parse(localStorage.getItem("sb-demo") || "{}")[a.key] ?? null;
      case "lan_preview":
      case "preview_file": {
        const n = String(a.path || "").toLowerCase();
        if (/\.xlsx$/.test(n)) return { kind: "sheet", sheets: [{ name: "RAB", rows: [["No", "Uraian", "Volume", "Satuan"], ["1", "Galian tanah", "12.5", "m3"], ["2", "Pasangan batu kali", "8.2", "m3"], ["3", "Beton K-250", "4.75", "m3"]] }, { name: "Rekap", rows: [["Total", "148500000"]] }] };
        if (/\.docx$/.test(n)) return { kind: "doc", paras: [{ t: "Laporan Mingguan", s: "h1" }, { t: "Pekerjaan pondasi selesai 80%.", s: "" }, { t: "Pasang bekisting", s: "li" }] };
        if (/\.pdf$/.test(n)) return { kind: "pdf", pages: 3, url: (await demoInvoke("pdf_thumbs", { pages: [a.page || 0] }))[0].url };
        return { kind: "image", w: 800, h: 600, url: await demoInvoke("file_thumb", {}) };
      }
      case "lan_profile":
        return { photo: null };
      case "lan_code":
        return a.peer === "p-kantor" ? "4821 0937 5512" : null;
      case "ext_photo":
        return demoInvoke("file_thumb", {});
      case "rmbg_status":
        return { ready: false, size: 2.3e6 };
      case "cap_data":
        return window.__demoCap || null;
      case "cap_done":
        window.__capDone = a;
        return a.save ? { path: "C:\\Users\\Ahmad\\Pictures\\DeckCraft\\contoh.png", w: a.w, h: a.h, copied: a.copy } : { w: a.w, h: a.h, copied: a.copy };
      case "diag_report":
        return { version: "0.25.2", os: "Windows 11 24H2", arch: "x86_64", webview: "143.0", uptime: 5400, memTotal: 118e6, processes: [{ pid: 1, kind: "tampilan", mem: 61e6 }, { pid: 2, kind: "grafis", mem: 27e6 }, { pid: 3, kind: "inti Rust", mem: 11e6 }, { pid: 4, kind: "induk WebView2", mem: 12e6 }, { pid: 5, kind: "layanan", mem: 7e6 }], windows: [{ label: "main", visible: true, closing: false }, { label: "settings", visible: true, closing: false }], storeBytes: 220000, store: [["ext:catatan", 120000], ["clipHistory", 60000]], iconCache: 3e5, photoCache: 0, diskCache: 24e6, log: "" };
      case "notify_show":
        (window.__notes ||= []).push(a);
        return false;
      case "dock_config":
        return { top: a.pos === "top" };
      case "dock_debug":
        return { enabled: true, window: true, visible: true, shown: true, pos: [560, 24], size: [760, 150], monitor: { size: [1920, 1080], work: [0, 0, 1920, 1032], scale: 1 } };
      case "dock_layout":
      case "dock_show":
      case "dock_hide":
      case "dock_hold":
      case "dock_thumbs_clear":
      case "dock_minimize":
        return;
      case "dock_windows":
        return (window.__demoWins ||= [
          { hwnd: 101, title: "RAB Renovasi.xlsx - Excel", exe: "C:\\Program Files\\Microsoft Office\\EXCEL.EXE", min: false, active: true },
          { hwnd: 102, title: "Harga Satuan.xlsx - Excel", exe: "C:\\Program Files\\Microsoft Office\\EXCEL.EXE", min: true, active: false },
          { hwnd: 103, title: "UNITA.skp - SketchUp Pro 2024", exe: "C:\\Program Files\\SketchUp\\SketchUp.exe", min: false, active: false },
          { hwnd: 104, title: "WhatsApp", exe: "C:\\Program Files\\WindowsApps\\WhatsApp.exe", min: false, active: false },
        ]);
      case "dock_focus": {
        const w = (window.__demoWins || []).find((x) => x.hwnd === a.hwnd);
        if (w) {
          window.__demoWins.forEach((x) => (x.active = false));
          if (a.toggle && w.active === false && !w.min) w.active = true;
          w.min = false;
          w.active = true;
        }
        return;
      }
      case "dock_close":
        window.__demoWins = (window.__demoWins || []).filter((x) => x.hwnd !== a.hwnd);
        return;
      case "dock_resolve":
        return a.paths.map((p) => (/\.exe$/i.test(p) ? p : p.replace(/\.lnk$/i, ".exe")));
      case "dock_open_with":
        return;
      case "dock_thumbs":
        return a.items.map(() => null);
      case "dock_list_dir":
        return ["Laporan UAS.docx", "RAB Lantai 2.xlsx", "Foto lokasi 01.jpg", "Denah.pdf", "Referensi", "Kontrak.pdf", "Foto lokasi 02.jpg"].map((n, i) => ({ name: n, path: a.path + "\\" + n, dir: !n.includes("."), modified: Date.now() - i * 3600e3 }));
      case "dock_recycle_info":
        return { count: 12, size: 48e6 };
      case "dock_recycle":
      case "dock_recycle_empty":
        return;
      case "copy_text":
        try {
          await navigator.clipboard.writeText(a.text);
        } catch (_) {}
        return;
      case "schedule_alarm":
        clearTimeout(window.__demoAlarm);
        if (a.atMs) window.__demoAlarm = setTimeout(() => demoEmit("timer-done", null), Math.max(0, a.atMs - Date.now()));
        return;
      case "open_panel":
        window.open(`panel.html#${a.tool}:right`, "sbpanel", "width=392,height=580");
        return;
      case "open_settings":
        window.open("settings.html", "sbsettings", "width=440,height=720");
        return;
      case "google_login":
        await new Promise((r) => setTimeout(r, 900));
        demoInvoke("state_set", { key: "account", value: { email: "ahmad@gmail.com", name: "Ahmad", picture: "", scopes: "openid email profile https://www.googleapis.com/auth/drive.appdata" + (a.tasks ? " https://www.googleapis.com/auth/tasks" : "") }, origin: "rust" });
        return { email: "ahmad@gmail.com", name: "Ahmad", picture: "" };
      case "google_logout":
        demoInvoke("state_set", { key: "account", value: null, origin: "rust" });
        return;
      case "pair_code_new": return { code: "4K7M3-X9PQ2R", expires: 600 };
      case "pair_code_cancel": return true;
      case "tg_sync": {
        // "cloud" Telegram tiruan di localStorage (dipakai bersama semua tab demo)
        const x = a.args || {};
        const ready = localStorage.getItem("sb-demo-tgready") === "1";
        const doc = JSON.parse(localStorage.getItem("sb-demo-tgdoc") || '{"u":{}}');
        const bks = JSON.parse(localStorage.getItem("sb-demo-tgbk") || "[]");
        const mergeU = (dst, src) => (typeof SyncLogic !== "undefined" ? SyncLogic.merge(dst, src) : { ...dst, ...src });
        switch (a.cmd) {
          case "get":
          case "now":
            return { ready, doc, last: Date.now(), err: "", title: ready ? "Arsip Proyek XYZ" : "", bot: ready ? "TeCloudDemoBot" : "" };
          case "put":
            if (!ready) throw "SETUP: Bot Telegram belum disambungkan";
            doc.u = mergeU(doc.u || {}, x.u || {});
            localStorage.setItem("sb-demo-tgdoc", JSON.stringify(doc));
            return { doc };
          case "backups":
            return bks.map(({ m, at }) => ({ m, at }));
          case "backup_now":
            bks.unshift({ m: Date.now(), at: Date.now(), sb: doc });
            localStorage.setItem("sb-demo-tgbk", JSON.stringify(bks.slice(0, 5)));
            return true;
          case "backup": {
            const b = bks.find((k) => k.m === x.m);
            if (!b) throw "Cadangan tidak ditemukan";
            return b.sb;
          }
          case "diag":
            return [
              { k: "Bot", ok: true, msg: "@TeCloudDemoBot aktif" },
              { k: "Webhook", ok: true, msg: "Tidak ada webhook (bagus)" },
              { k: "Grup", ok: true, msg: "Arsip Proyek XYZ (supergroup)" },
              { k: "Izin bot", ok: true, msg: "Status: administrator" },
              { k: "Sematkan pesan", ok: true, msg: "Boleh menyematkan indeks" },
              { k: "Sinkron terakhir", ok: true, msg: "12 dtk lalu" },
              { k: "Ukuran data", ok: true, msg: "84 unit, 46 KB di indeks" },
              { k: "Cadangan", ok: true, msg: "5 cadangan tersimpan" },
            ];
          case "enc_status":
            return { on: false, unlocked: false, locked: 0 };
          case "enc_on":
          case "enc_unlock":
          case "enc_off":
            return true;
          case "pair":
            if (!ready) throw "SETUP: Grup belum dipilih";
            return "slidebar://pair?v=1&t=123456789:DEMO&c=-1001234567890";
        }
        throw "Perintah tidak dikenal";
      }
      case "backup_export": {
        const blob = new Blob([a.data], { type: "application/json" });
        window.__lastExport = a.data;
        const u = URL.createObjectURL(blob);
        const link = document.createElement("a");
        link.href = u;
        link.download = a.name;
        link.click();
        setTimeout(() => URL.revokeObjectURL(u), 1000);
        return a.name;
      }
      case "backup_import":
        return window.__nextImport || null;
      case "drive_pull":
        return localStorage.getItem("sb-demo-drive");
      case "drive_push":
        localStorage.setItem("sb-demo-drive", a.data);
        return;
      case "get_autostart":
        return true;
      case "media_info":
        return { title: "Laskar Pelangi", artist: "Nidji", app: "Spotify.exe", playing: !window.__demoPaused, thumb: a.withThumb ? "data:image/svg+xml," + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ffb340"/><stop offset="1" stop-color="#ff2d55"/></linearGradient></defs><rect width="100" height="100" fill="url(#g)"/><circle cx="50" cy="50" r="22" fill="none" stroke="#fff" stroke-width="5" opacity=".8"/></svg>') : null };
      case "media_control":
        if (a.action === "toggle") window.__demoPaused = !window.__demoPaused;
        return true;
      case "volume_get":
        return { level: window.__demoVol ?? 0.62, muted: !!window.__demoMute };
      case "volume_set":
        if (a.level != null) window.__demoVol = a.level;
        if (a.mute != null) window.__demoMute = a.mute;
        return true;
      case "app_usage":
        return { total: 96e6 + Math.random() * 4e6, core: 14e6, view: 82e6, processes: 6, cpu: 0.4 };
      case "pdf_info":
        return a.paths.map((p, i) => ({ path: p, name: p.split(/[\\/]/).pop(), pages: 3 + i * 2, size: 240000 + i * 90000 }));
      case "image_info":
        return a.paths.map((p, i) => ({ path: p, name: p.split(/[\\/]/).pop(), size: 3.4e6 - i * 4e5, w: 4000, h: 3000 }));
      case "file_meta":
        return a.paths.map((p, i) => ({ path: p, name: p.split(/[\\/]/).pop(), size: 1e6, modified: Date.now() - i * 6e4 }));
      case "pick_files":
        if (a.kind === "pdf") return ["D:\\Kerja\\RAB Lantai 1.pdf", "D:\\Kerja\\RAB Lantai 2.pdf", "D:\\Kerja\\Gambar Kerja.pdf"];
        if (a.kind === "image") return ["D:\\Foto\\IMG_2041.jpg", "D:\\Foto\\IMG_2042.jpg", "D:\\Foto\\IMG_2043.jpg"];
        if (a.kind === "office") return ["D:\\Kerja\\Laporan.docx"];
        if (a.kind === "html") return ["D:\\Proyek\\kalkulator-zakat\\index.html"];
        return ["D:\\Foto\\IMG_2041.jpg", "D:\\Foto\\IMG_2042.jpg", "D:\\Foto\\DSC_0007.jpg", "D:\\Foto\\WA0012.jpg"];
      case "pdf_thumbs":
        return a.pages.map((p) => ({ page: p, url: "data:image/svg+xml," + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 210 297"><rect width="210" height="297" fill="#fff"/><rect x="20" y="30" width="120" height="12" fill="#333"/><rect x="20" y="60" width="170" height="6" fill="#bbb"/><rect x="20" y="75" width="150" height="6" fill="#bbb"/><rect x="20" y="100" width="170" height="110" fill="#dfe7f5"/><text x="105" y="270" font-size="22" text-anchor="middle" fill="#888">${p + 1}</text></svg>`) }));
      case "pdf_merge": case "pdf_split": case "pdf_arrange": case "images_to_pdf": case "pdf_compress": case "pdf_stamp": case "pdf_to_images": case "office_to_pdf": case "image_process":
        for (let i = 1; i <= 4; i++) { await new Promise((r) => setTimeout(r, 120)); demoEmit("job-progress", { job: cmd, done: i, total: 4 }); }
        return { files: ["D:\\Kerja\\Hasil (gabungan).pdf"], folder: "D:\\Kerja\\Hasil (gambar)", before: 4.2e6, after: 9.1e5, pages: 8, size: 812000 };
      case "rename_files":
        return { done: a.pairs };
      case "qr_matrix": {
        const n = 29;
        const finder = (x, y) => {
          for (const [ox, oy] of [[0, 0], [n - 7, 0], [0, n - 7]]) {
            const dx = x - ox, dy = y - oy;
            if (dx >= 0 && dx < 7 && dy >= 0 && dy < 7) return dx === 0 || dx === 6 || dy === 0 || dy === 6 || (dx > 1 && dx < 5 && dy > 1 && dy < 5) ? 1 : 0;
          }
          return null;
        };
        const bits = [];
        for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) { const f = finder(x, y); bits.push(f !== null ? f : (x * 7 + y * 13 + a.text.length) % 3 === 0 ? 1 : 0); }
        return { size: n, bits };
      }
      case "file_thumb":
        return "data:image/svg+xml," + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 30"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#7ec8f5"/><stop offset="1" stop-color="#2f7fd6"/></linearGradient></defs><rect width="40" height="30" fill="url(#g)"/><path d="M0 24l12-9 9 7 7-5 12 9v4H0z" fill="#3c8d3c"/><circle cx="30" cy="8" r="3" fill="#ffe27a"/></svg>');
      case "search_sources":
        return { apps: [["Microsoft Edge", "C:\\x\\Edge.lnk"], ["Paint", "C:\\x\\Paint.lnk"], ["AutoCAD 2026", "C:\\x\\AutoCAD.lnk"], ["Word", "C:\\x\\Word.lnk"], ["PowerPoint", "C:\\x\\PowerPoint.lnk"]].map(([name, path]) => ({ name, path, at: 0 })), recent: [{ name: "RAB MTs Budi Dharma.xlsx", path: "C:\\r\\RAB.lnk", at: Date.now() - 3e5 }, { name: "Gambar kerja revisi.pdf", path: "C:\\r\\GK.lnk", at: Date.now() - 4e6 }] };
      case "open_search":
        window.open("search.html", "sbsearch", "width=680,height=520");
        return;
      case "pick_color":
        return;
      case "set_reminders":
        window.__demoReminders = a.list;
        return;
      case "google_request": {
        // Google Tasks palsu untuk mode demo/pengujian
        const db = JSON.parse(localStorage.getItem("sb-demo-tasks") || '{"lists":[],"tasks":{}}');
        const save = () => localStorage.setItem("sb-demo-tasks", JSON.stringify(db));
        const u = a.url.replace("https://tasks.googleapis.com/tasks/v1", "").split("?")[0];
        const stamp = () => new Date().toISOString();
        let m;
        if (u === "/users/@me/lists" && a.method === "GET") return { items: db.lists };
        if (u === "/users/@me/lists" && a.method === "POST") { const l = { id: "L" + Date.now(), title: a.body.title }; db.lists.push(l); db.tasks[l.id] = []; save(); return l; }
        if ((m = u.match(/^\/lists\/([^/]+)\/tasks$/))) {
          const arr = db.tasks[m[1]] || (db.tasks[m[1]] = []);
          if (a.method === "GET") return { items: arr };
          const t = { id: "T" + Math.random().toString(36).slice(2, 8), ...a.body, updated: stamp() }; arr.push(t); save(); return t;
        }
        if ((m = u.match(/^\/lists\/([^/]+)\/tasks\/([^/]+)$/))) {
          const arr = db.tasks[m[1]] || [];
          const i = arr.findIndex((x) => x.id === m[2]);
          if (a.method === "DELETE") { if (i >= 0) arr.splice(i, 1); save(); return null; }
          if (i >= 0) { Object.assign(arr[i], a.body, { updated: stamp() }); save(); return arr[i]; }
          throw "Not found";
        }
        throw "unknown " + u;
      }
      default:
        return null;
    }
  }

  const APP_INFO = { name: "DeckCraft", version: "0.25.2", maker: "XYZ Institut", links: { telegram: "", discord: "" }, site: "www.misterx.web.id", url: "https://www.misterx.web.id" };

  // beri tahu Rust bahwa pengguna aktif (dibatasi tiap 5 detik) — memori dikembalikan ke Windows saat diam
  if (!DEMO) {
    let lastTouch = 0;
    const touch = () => {
      const n = Date.now();
      if (n - lastTouch < 5000) return;
      lastTouch = n;
      invoke("mem_touch").catch(() => {});
    };
    for (const ev of ["pointermove", "pointerdown", "keydown", "wheel"]) addEventListener(ev, touch, { passive: true, capture: true });
  }
  // galat halaman dicatat di deckcraft.log (dipakai Laporan diagnostik), paling banyak 20 per jendela
  if (!DEMO) {
    let n = 0;
    const log = (m) => n++ < 20 && invoke("diag_log", { msg: String(m).slice(0, 500) }).catch(() => {});
    addEventListener("error", (e) => e.message && log(`${e.message} @${String(e.filename || "").split("/").pop()}:${e.lineno}`));
    addEventListener("unhandledrejection", (e) => log("Promise: " + ((e.reason && (e.reason.stack || e.reason.message)) || e.reason)));
  }
  return { LANGS, lang, locale, DEC, tr, DEMO, LABEL, T, invoke, listen, Store, settings, patchSettings, applyTheme, DEFAULT_SETTINGS, uid, esc, $, $$, el, timeAgo, toast, flip, TOOLS, PANEL_TOOLS, cleanSvg, toolOrder, toolIcon, IconStore, Timer, terbilang, parseAngka, formatAngka, parseReminder, fmtRemind, APP_INFO, reduceMotion, emitDemo: DEMO ? demoEmit : null };
})();
