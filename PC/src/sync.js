"use strict";
/* Sinkronisasi Google Drive: penggabungan data (murni, bisa diuji)
   dan mesin sinkron yang berjalan di jendela bar. */

const SyncLogic = (() => {
  const TOMB_TTL = 30 * 86400e3; // item terhapus diingat 30 hari supaya tidak "hidup lagi"

  /* ---------- Model data sinkron v2 ----------
     Semua data dipecah menjadi "unit" kecil dengan jalur unik, mis.
       todos#<id>, todos~o (urutan), note, items#<id>, set.theme, tool#<id>, ext:<alat>#<kolom>
     Setiap unit: { at: waktu diubah, h: sidik, v: isi } atau tanda hapus { at, h:"", d:true }.
     Gabung = per unit, yang paling baru menang. Hasilnya sama di semua perangkat,
     berapa pun urutan sinkronnya — jadi tidak ada data yang saling timpa. */

  const LISTS = ["todos", "snippets", "items", "workspaces"];
  const SET_FIELDS = ["side", "size", "reserve", "theme", "transparency", "blur", "widgets", "iconScale", "toolRows", "tools", "calHijri", "calPasaran", "clipEnabled", "clipMax", "pomodoro", "dock"];
  const HIST = ["calcHistory", "colorHistory"];
  const CATS = {
    catatan: "To-do, catatan & snippet",
    pin: "Pin aplikasi, folder, file, workspace & Dock",
    tampilan: "Tema, posisi bar & widget",
    alat: "Alat terpasang & datanya (termasuk Catatan Lapangan)",
    riwayat: "Riwayat kalkulator & warna",
  };

  function catOf(p) {
    if (p === "note" || p.startsWith("todos") || p.startsWith("snippets")) return "catatan";
    if (p.startsWith("items") || p.startsWith("workspaces") || p.startsWith("dock#") || p === "dock~o") return "pin";
    if (p.startsWith("set.")) return "tampilan";
    if (p.startsWith("tool#") || p.startsWith("ext:")) return "alat";
    if (HIST.includes(p)) return "riwayat";
    return "";
  }

  /** Sidik singkat (cyrb53) — cukup untuk mendeteksi perubahan. */
  function hash(v) {
    const str = JSON.stringify(v === undefined ? null : v);
    let h1 = 0xdeadbeef, h2 = 0x41c6ce57;
    for (let i = 0; i < str.length; i++) {
      const ch = str.charCodeAt(i);
      h1 = Math.imul(h1 ^ ch, 2654435761);
      h2 = Math.imul(h2 ^ ch, 1597334677);
    }
    h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507) ^ Math.imul(h2 ^ (h2 >>> 13), 3266489909);
    h2 = Math.imul(h2 ^ (h2 >>> 16), 2246822507) ^ Math.imul(h1 ^ (h1 >>> 13), 3266489909);
    return (h2 >>> 0).toString(16).padStart(8, "0") + (h1 >>> 0).toString(16).padStart(8, "0");
  }

  const okId = (id) => typeof id === "string" && id.length > 0 && id.length < 120;

  /** Ambil unit dari isi penyimpanan. `data`: objek kunci→nilai. `cats`: kategori aktif. */
  function collect(data, cats) {
    const out = {};
    const on = (c) => cats[c] !== false;
    const list = (key, arr, pre) => {
      const ids = [];
      for (const it of Array.isArray(arr) ? arr : []) {
        if (!it || !okId(it.id) || out[`${pre}#${it.id}`]) continue;
        out[`${pre}#${it.id}`] = it;
        ids.push(it.id);
      }
      if (ids.length) out[`${pre}~o`] = ids;
    };
    if (on("catatan")) {
      const t = data.note;
      if (typeof t === "string" && t.length) out.note = t;
      list("todos", data.todos, "todos");
      list("snippets", data.snippets, "snippets");
    }
    if (on("pin")) {
      list("items", data.items, "items");
      list("workspaces", data.workspaces, "workspaces");
      const dp = data.dockProfiles;
      if (dp && Array.isArray(dp.list)) list("dock", dp.list, "dock");
    }
    if (on("tampilan")) {
      const s = data.settings || {};
      for (const f of SET_FIELDS) if (s[f] !== undefined && s[f] !== null) out["set." + f] = s[f];
    }
    if (on("alat")) {
      const exts = data.exts || {};
      for (const [id, m] of Object.entries(exts)) {
        if (!m || m.dev || !m.sha256 || !okId(id)) continue;
        out["tool#" + id] = { id, name: m.name || id };
      }
      for (const k of Object.keys(data)) {
        if (!k.startsWith("ext:")) continue;
        const obj = data[k];
        if (!obj || typeof obj !== "object") continue;
        for (const [f, v] of Object.entries(obj)) if (f.length < 200 && v !== null && v !== undefined) out[`${k}#${f}`] = v;
      }
    }
    if (on("riwayat")) for (const k of HIST) if (Array.isArray(data[k]) && data[k].length) out[k] = data[k];
    return out;
  }

  /** Unit lokal + waktu ubahnya, dibanding "bayangan" (keadaan saat sinkron terakhir). */
  function localUnits(cur, shadow, cats, now) {
    const first = !shadow || !Object.keys(shadow).length;
    shadow = shadow || {};
    const u = {};
    for (const [p, v] of Object.entries(cur)) {
      const h = hash(v);
      const sh = shadow[p];
      // sinkron pertama di perangkat ini: data lokal dianggap paling lama,
      // supaya pengaturan bawaan laptop baru tidak menimpa data dari laptop lain
      const at = sh && !sh.d && sh.h === h ? sh.at : first ? 1 : now;
      u[p] = { at, h, v };
    }
    for (const [p, sh] of Object.entries(shadow)) {
      if (u[p] || cats[catOf(p)] === false || !catOf(p)) continue;
      u[p] = sh.d ? { at: sh.at, h: "", d: true } : { at: now, h: "", d: true };
    }
    return u;
  }

  /** Sama persis dengan sb_merge di Rust. Mengembalikan objek unit baru. */
  function merge(a, b, now = Date.now()) {
    const out = { ...(a || {}) };
    for (const [k, r] of Object.entries(b || {})) {
      if (!r || typeof r !== "object" || !k) continue;
      if (r.d && now - (r.at || 0) > TOMB_TTL) continue;
      const l = out[k];
      if (!l || (r.at || 0) > (l.at || 0) || ((r.at || 0) === (l.at || 0) && String(r.h || "") > String(l.h || ""))) out[k] = r;
    }
    for (const [k, v] of Object.entries(out)) if (v.d && now - (v.at || 0) > TOMB_TTL) delete out[k];
    return out;
  }

  /** Unit yang berbeda dari dokumen jarak jauh (yang perlu dikirim). */
  function diff(units, remote) {
    const out = {};
    for (const [k, v] of Object.entries(units)) {
      const r = remote && remote[k];
      if (!r || r.at !== v.at || r.h !== v.h || !!r.d !== !!v.d) out[k] = v;
    }
    return out;
  }

  /** Bangun kembali isi penyimpanan dari unit gabungan. Hanya kunci yang berubah dikembalikan. */
  function rebuild(units, data, cats) {
    const on = (c) => cats[c] !== false;
    const out = {};
    const live = (p) => units[p] && !units[p].d;
    const pick = (pre) => {
      const els = {};
      for (const [k, v] of Object.entries(units)) if (k.startsWith(pre + "#") && !v.d) els[k.slice(pre.length + 1)] = v;
      const order = live(pre + "~o") && Array.isArray(units[pre + "~o"].v) ? units[pre + "~o"].v : [];
      const seen = new Set();
      const res = [];
      for (const id of order) if (els[id] && !seen.has(id)) (seen.add(id), res.push(els[id].v));
      Object.keys(els)
        .filter((id) => !seen.has(id))
        .sort((x, y) => els[x].at - els[y].at)
        .forEach((id) => res.push(els[id].v));
      return res;
    };
    const put = (key, val) => {
      if (JSON.stringify(data[key] === undefined ? null : data[key]) !== JSON.stringify(val)) out[key] = val;
    };
    if (on("catatan")) {
      put("note", live("note") ? units.note.v : "");
      for (const k of ["todos", "snippets"]) put(k, pick(k));
    }
    if (on("pin")) {
      for (const k of ["items", "workspaces"]) put(k, pick(k));
      const list = pick("dock");
      const cur = data.dockProfiles || null;
      if (list.length || cur) {
        const active = cur && list.some((p) => p.id === cur.active) ? cur.active : list[0] ? list[0].id : cur && cur.active;
        if (list.length) put("dockProfiles", { ...(cur || {}), active, list });
      }
    }
    if (on("tampilan")) {
      const s = { ...(data.settings || {}) };
      let ch = false;
      for (const f of SET_FIELDS) {
        const p = "set." + f;
        if (!live(p)) continue;
        if (JSON.stringify(s[f]) !== JSON.stringify(units[p].v)) (s[f] = units[p].v), (ch = true);
      }
      if (ch) out.settings = s;
    }
    if (on("alat")) {
      const byExt = {};
      for (const [k, v] of Object.entries(units)) {
        if (!k.startsWith("ext:")) continue;
        const i = k.indexOf("#");
        if (i < 0) continue;
        const key = k.slice(0, i);
        byExt[key] ||= {};
        if (!v.d) byExt[key][k.slice(i + 1)] = v.v;
      }
      for (const [key, obj] of Object.entries(byExt)) {
        const cur = data[key] || {};
        if (JSON.stringify(Object.keys(obj).sort().map((f) => [f, obj[f]])) !== JSON.stringify(Object.keys(cur).sort().map((f) => [f, cur[f]]))) out[key] = obj;
      }
    }
    if (on("riwayat")) for (const k of HIST) if (live(k)) put(k, units[k].v);
    return out;
  }

  /** Ubah dokumen sinkron lama (v1, Google Drive 0.15) menjadi unit. */
  function fromV1(doc) {
    const u = {};
    if (!doc || doc.app !== "slidebar" || doc.u) return doc && doc.u ? doc.u : u;
    const add = (p, v, at) => (u[p] = { at: at || 1, h: hash(v), v });
    if (doc.note && doc.note.text) add("note", doc.note.text, doc.note.updatedAt);
    for (const k of ["todos", "snippets"]) {
      const ids = [];
      for (const it of doc[k] || []) if (it && okId(it.id)) (add(`${k}#${it.id}`, it, it.updatedAt), ids.push(it.id));
      if (ids.length) add(`${k}~o`, ids, 1);
    }
    const a = doc.appearance || {};
    for (const f of ["theme", "transparency", "blur", "widgets", "pomodoro"]) if (a[f] !== undefined) add("set." + f, a[f], a.at);
    return u;
  }

  /** Catatan diubah di dua perangkat sejak sinkron terakhir → simpan keduanya. */
  function noteConflict(local, remote, lastSync, now) {
    const l = local && local.note, r = remote && remote.note;
    if (!l || !r || l.d || r.d || l.v === r.v) return null;
    if (!(l.at > lastSync && r.at > lastSync && l.at !== 1)) return null;
    const [newer, older] = l.at >= r.at ? [l, r] : [r, l];
    const when = new Date(older.at).toLocaleString(SB.locale(), { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
    const v = `${newer.v}\n\n— Salinan dari perangkat lain (${when}) —\n${older.v}`;
    return { at: now, h: hash(v), v };
  }

  /** Unit yang diubah di dua perangkat sejak sinkron terakhir dengan isi berbeda.
      Yang lebih baru menang; yang kalah dikembalikan supaya bisa dipulihkan pengguna. (Catatan sudah digabung sendiri.) */
  function conflictsOf(local, remote, lastSync) {
    const out = [];
    for (const [p, l] of Object.entries(local || {})) {
      const r = remote && remote[p];
      if (!r || p === "note" || l.d || r.d || l.h === r.h) continue;
      if (!(l.at > lastSync && r.at > lastSync && l.at !== 1 && r.at !== 1)) continue;
      const [win, lose, where] = l.at >= r.at ? [l, r, "dari perangkat lain"] : [r, l, "dari perangkat ini"];
      out.push({ p, at: Date.now(), where, lose: { at: lose.at, h: lose.h, v: lose.v }, winAt: win.at });
    }
    return out;
  }

  return { CATS, catOf, hash, collect, localUnits, merge, diff, rebuild, fromV1, noteConflict, conflictsOf, TOMB_TTL };
})();

if (typeof module !== "undefined") module.exports = SyncLogic;

/* ---------------- Google Tasks (to-do muncul di HP) ---------------- */
const TasksSync = (() => {
  if (typeof SB === "undefined") return null;
  const { Store, invoke, uid } = SB;
  const API = "https://tasks.googleapis.com/tasks/v1";
  const LIST_NAME = "Slide Bar";
  const req = (method, url, body) => invoke("google_request", { method, url: API + url, body: body === undefined ? null : body });

  function dueOf(remindAt) {
    if (!remindAt) return undefined;
    const d = new Date(remindAt);
    const p = (n) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T00:00:00.000Z`;
  }
  const body = (t) => ({ title: t.text, status: t.done ? "completed" : "needsAction", ...(t.remindAt ? { due: dueOf(t.remindAt) } : t.due ? { due: t.due + "T00:00:00.000Z" } : {}) });

  async function listId() {
    const meta = Store.get("gtasksMeta", {});
    const lists = (await req("GET", "/users/@me/lists?maxResults=100")).items || [];
    let l = lists.find((x) => x.id === meta.listId) || lists.find((x) => x.title === LIST_NAME);
    if (!l) l = await req("POST", "/users/@me/lists", { title: LIST_NAME });
    if (l.id !== meta.listId) Store.set("gtasksMeta", { ...meta, listId: l.id });
    return l.id;
  }

  async function fetchAll(list) {
    let out = [];
    let token = "";
    for (let i = 0; i < 20; i++) {
      const r = await req("GET", `/lists/${list}/tasks?showCompleted=true&showHidden=true&maxResults=100${token ? "&pageToken=" + encodeURIComponent(token) : ""}`);
      out = out.concat(r.items || []);
      if (!r.nextPageToken) break;
      token = r.nextPageToken;
    }
    return out.filter((t) => !t.deleted);
  }

  async function run() {
    const list = await listId();
    const remote = await fetchAll(list);
    const rmap = new Map(remote.map((r) => [r.id, r]));
    const local = Store.get("todos", []);
    const byG = new Map(local.filter((l) => l.gtaskId).map((l) => [l.gtaskId, l]));
    const now = Date.now();
    let changed = false;

    // 1) Perubahan dari Google Tasks (mis. dicentang di HP) → lokal
    for (const r of remote) {
      const rUpd = Date.parse(r.updated) || now;
      const done = r.status === "completed";
      let l = byG.get(r.id);
      if (!l) {
        l = local.find((x) => !x.gtaskId && !x.deleted && x.text.trim() === (r.title || "").trim());
        if (l) {
          Object.assign(l, { gtaskId: r.id, gSyncedAt: now, updatedAt: now });
          changed = true;
          continue;
        }
        if (!(r.title || "").trim()) continue;
        local.push({ id: uid(), gtaskId: r.id, text: r.title, done, doneAt: done ? Date.parse(r.completed) || rUpd : 0, createdAt: rUpd, updatedAt: rUpd, gSyncedAt: rUpd });
        changed = true;
        continue;
      }
      if (l.deleted) continue;
      if (rUpd > (l.gSyncedAt || 0) && rUpd > (l.updatedAt || 0) && (l.text !== r.title || !!l.done !== done)) {
        Object.assign(l, { text: r.title, done, doneAt: done ? Date.parse(r.completed) || now : 0, updatedAt: rUpd, gSyncedAt: rUpd });
        changed = true;
      }
    }

    // 2) Perubahan lokal → Google Tasks
    for (const l of local) {
      if (l.deleted) {
        if (l.gtaskId) {
          if (rmap.has(l.gtaskId)) await req("DELETE", `/lists/${list}/tasks/${l.gtaskId}`).catch(() => {});
          delete l.gtaskId;
          changed = true;
        }
        continue;
      }
      if (!l.gtaskId || (!rmap.has(l.gtaskId) && (l.updatedAt || 0) > (l.gSyncedAt || 0))) {
        const r = await req("POST", `/lists/${list}/tasks`, body(l));
        Object.assign(l, { gtaskId: r.id, gSyncedAt: Math.max(Date.parse(r.updated) || now, l.updatedAt || 0) });
        changed = true;
      } else if (!rmap.has(l.gtaskId)) {
        // dihapus di HP dan tidak diubah di sini sejak itu → ikut dihapus
        Object.assign(l, { deleted: true, text: "", updatedAt: now });
        delete l.gtaskId;
        changed = true;
      } else if ((l.updatedAt || 0) > (l.gSyncedAt || 0)) {
        const r = rmap.get(l.gtaskId);
        const want = body(l);
        if (r.title !== want.title || r.status !== want.status || (want.due && r.due !== want.due)) {
          const res = await req("PATCH", `/lists/${list}/tasks/${l.gtaskId}`, want);
          l.gSyncedAt = Math.max(Date.parse(res.updated) || now, l.updatedAt || 0);
        } else l.gSyncedAt = l.updatedAt;
        changed = true;
      }
    }
    if (changed) Store.set("todos", local, "tasks");
  }

  const hasScope = () => String((Store.get("account", {}) || {}).scopes || "").includes("auth/tasks");
  return { run, hasScope };
})();

/* ---------------- Mesin sinkron (hanya di jendela bar) ----------------
   Jalur: "telegram" (bot TeCloud — utama, juga untuk HP), "google" (Drive), atau "off". */
const SyncEngine = (() => {
  if (typeof SB === "undefined") return null;
  const { Store, invoke, settings } = SB;
  const WATCH = ["note", "todos", "snippets", "items", "workspaces", "dockProfiles", "settings", "exts", "calcHistory", "colorHistory"];
  let timer = null;
  let running = false;
  let again = false;
  let applying = false;
  let installing = new Set();

  const via = () => {
    const s = settings().sync || {};
    if (s.via) return s.via;
    return Store.get("account", null) ? "google" : "telegram";
  };
  const cats = () => ({ ...(settings().sync || {}).cats });

  function status(state, message, extra) {
    const meta = Store.get("syncMeta", {});
    const next = { ...meta, ...(extra || {}), state, via: via(), message: message || "", at: Date.now() };
    if (state === "ok") next.lastSyncAt = Date.now();
    Store.set("syncMeta", next);
  }

  function snapshot() {
    const data = {};
    for (const k of WATCH) data[k] = Store.get(k, null);
    for (const k of Store.keys()) if (k.startsWith("ext:")) data[k] = Store.get(k, null);
    return data;
  }

  /** Terapkan unit gabungan ke penyimpanan lokal. */
  function apply(units, data, c) {
    const out = SyncLogic.rebuild(units, data, c);
    applying = true;
    try {
      for (const [k, v] of Object.entries(out)) {
        Store.set(k, v, "sync");
        if (k === "note") Store.set("noteUpdatedAt", (units.note && units.note.at) || Date.now(), "sync");
      }
    } finally {
      applying = false;
    }
    // alat yang terpasang di perangkat lain → pasang juga di sini
    if (c.alat !== false) {
      const exts = Store.get("exts", {}) || {};
      for (const [p, u] of Object.entries(units)) {
        if (!p.startsWith("tool#") || u.d) continue;
        const id = p.slice(5);
        if (exts[id] || installing.has(id)) continue;
        installing.add(id);
        invoke("ext_install", { id })
          .then(() => SB.toast(`Alat “${(u.v && u.v.name) || id}” dipasang dari perangkat lain`))
          .catch(() => {})
          .finally(() => setTimeout(() => installing.delete(id), 10 * 60e3));
      }
    }
    return Object.keys(out).length;
  }

  function newShadow(units, c) {
    const sh = {};
    for (const [p, u] of Object.entries(units)) {
      const cat = SyncLogic.catOf(p);
      if (!cat || c[cat] === false) continue;
      sh[p] = u.d ? { at: u.at, d: true } : { at: u.at, h: u.h };
    }
    return sh;
  }

  /* ---- jalur ---- */
  const backends = {
    telegram: {
      async pull(force) {
        const r = await invoke("tg_sync", { cmd: force ? "now" : "get", args: {} });
        if (r.ready === false) throw new Error("SETUP: Sambungkan bot Telegram dulu");
        // data terenkripsi yang belum bisa dibuka tidak boleh digabung (bisa menghapus data lokal)
        if (r.locked > 0) throw new Error("SETUP: Data sinkron terenkripsi — buka kunci di Pengaturan › Telegram › Enkripsi");
        return (r.doc && r.doc.u) || {};
      },
      async push(changed) {
        if (Object.keys(changed).length) await invoke("tg_sync", { cmd: "put", args: { u: changed } });
      },
    },
    google: {
      async pull() {
        if (!Store.get("account", null)) throw new Error("SETUP: Masuk dengan Google dulu");
        const text = await invoke("drive_pull");
        if (!text) return {};
        try {
          return SyncLogic.fromV1(JSON.parse(text));
        } catch (_) {
          return {};
        }
      },
      async push(changed, merged) {
        if (Object.keys(changed).length) await invoke("drive_push", { data: JSON.stringify({ app: "slidebar", v: 2, at: Date.now(), u: merged }) });
      },
    },
  };

  async function run(force) {
    const v = via();
    if (v === "off" || !backends[v]) {
      status("off");
      return;
    }
    if (running) {
      again = true;
      return;
    }
    running = true;
    clearTimeout(timer);
    status("syncing");
    try {
      const be = backends[v];
      const c = cats();
      const now = Date.now();
      const meta = Store.get("syncMeta", {});
      const lastSync = meta.lastSyncAt || 0;
      const remote = await be.pull(force);
      const data = snapshot();
      const local = SyncLogic.localUnits(SyncLogic.collect(data, c), Store.get("syncShadow", {}), c, now);
      // sinkron pertama di perangkat ini: data cloud didahulukan seluruhnya
      // (pengaturan bawaan laptop baru tidak boleh menimpa data dari laptop lain)
      const first = !Object.keys(Store.get("syncShadow", {}) || {}).length;
      let merged = first ? SyncLogic.merge({}, { ...local, ...remote }, now) : SyncLogic.merge(local, remote, now);
      const conflict = SyncLogic.noteConflict(local, remote, lastSync, now);
      if (conflict) merged = { ...merged, note: conflict };
      if (!first) {
        const cf = SyncLogic.conflictsOf(local, remote, lastSync);
        if (cf.length) {
          // simpan versi yang kalah (maks 40, dibuang setelah 30 hari) — bisa dipulihkan di Pengaturan
          const old = (Store.get("syncConflicts", []) || []).filter((x) => Date.now() - x.at < 30 * 86400e3);
          Store.set("syncConflicts", [...cf, ...old].slice(0, 40), "sync");
        }
      }
      apply(merged, data, c);
      const changed = SyncLogic.diff(merged, remote);
      // hanya unit kategori aktif yang dikirim (kategori nonaktif tetap utuh di cloud)
      for (const p of Object.keys(changed)) if (c[SyncLogic.catOf(p)] === false) delete changed[p];
      await be.push(changed, merged);
      Store.set("syncShadow", newShadow(merged, c), "sync");
      if (settings().gtasks && Store.get("account", null) && TasksSync && TasksSync.hasScope()) {
        try {
          await TasksSync.run();
        } catch (e) {
          const m = String(e && e.message ? e.message : e);
          if (!m.startsWith("OFFLINE")) throw new Error("Google Tasks: " + m);
          throw e;
        }
      }
      status("ok", "", { units: Object.keys(merged).length });
      if (conflict) SB.toast("Catatan diubah di dua perangkat — kedua versi disimpan");
    } catch (e) {
      const msg = String(e && e.message ? e.message : e);
      if (msg.startsWith("SETUP")) status("setup", msg.replace(/^SETUP:\s*/, ""));
      else if (msg.startsWith("OFFLINE") || /network|jaringan|internet|timed out|dns/i.test(msg)) (status("offline", "Tidak ada internet — akan dicoba lagi"), schedule(60e3));
      else (status("error", msg), schedule(60e3));
    } finally {
      running = false;
      if (again) {
        again = false;
        schedule(1500);
      }
    }
  }

  function schedule(ms) {
    if (via() === "off") return;
    clearTimeout(timer);
    timer = setTimeout(() => run(false), ms);
  }

  /** Pulihkan dari dokumen cadangan: nilai cadangan dijadikan perubahan terbaru. */
  async function restore(units) {
    const now = Date.now();
    const fresh = {};
    for (const [p, u] of Object.entries(units || {})) if (u && !u.d) fresh[p] = { ...u, at: now };
    const c = cats();
    const data = snapshot();
    const local = SyncLogic.localUnits(SyncLogic.collect(data, c), Store.get("syncShadow", {}), c, now);
    const merged = SyncLogic.merge(local, fresh, now);
    const n = apply(merged, data, c);
    Store.set("syncShadow", newShadow(SyncLogic.merge({}, local, now), c), "sync");
    Store.set("syncRequest", Date.now()); // jendela bar yang menjalankan sinkron
    return n;
  }

  /** Semua data (untuk ekspor file). */
  function exportDoc() {
    const all = { catatan: true, pin: true, tampilan: true, alat: true, riwayat: true };
    const units = SyncLogic.localUnits(SyncLogic.collect(snapshot(), all), Store.get("syncShadow", {}), all, Date.now());
    return { app: "slidebar", kind: "backup", v: 2, at: Date.now(), u: units };
  }

  function start() {
    Store.on(WATCH, (_v, origin, key) => {
      if (applying || origin === "sync" || origin === "tasks-skip") return;
      if (key === "settings") {
        // perubahan jalur sinkron → bayangan lama tidak berlaku
        const v = via();
        if (Store.get("syncMeta", {}).via && Store.get("syncMeta", {}).via !== v) Store.set("syncShadow", {}, "sync");
      }
      schedule(4000);
    });
    Store.onAny((_v, origin, key) => {
      if (!key || !key.startsWith("ext:") || applying || origin === "sync") return;
      schedule(5000);
    });
    Store.on("account", (acc) => {
      if (acc && via() === "google") run(false);
    });
    Store.on("syncRequest", () => run(true));
    SB.listen("sb-changed", () => via() === "telegram" && schedule(300));
    setInterval(() => schedule(0), 5 * 60e3);
    addEventListener("online", () => schedule(500));
    schedule(2500);
  }

  /** Jumlah perubahan lokal yang belum terkirim (antrean offline): selisih data sekarang vs bayangan terakhir. */
  function pending() {
    try {
      const c = cats();
      const cur = SyncLogic.localUnits(SyncLogic.collect(snapshot(), c), Store.get("syncShadow", {}), c, Date.now());
      const sh = Store.get("syncShadow", {}) || {};
      return Object.entries(cur).filter(([p, u]) => !sh[p] || sh[p].h !== u.h || !!sh[p].d !== !!u.d).length;
    } catch (_) {
      return 0;
    }
  }

  return { start, run, restore, exportDoc, pending };
})();
