"use strict";
/* Sinkronisasi Google Drive: penggabungan data (murni, bisa diuji)
   dan mesin sinkron yang berjalan di jendela bar. */

const SyncLogic = (() => {
  const TOMB_TTL = 30 * 86400e3; // item terhapus diingat 30 hari supaya tidak "hidup lagi"

  /** Gabung daftar ber-id: versi yang paling baru diubah yang menang. Urutan lokal dipertahankan. */
  function mergeList(local = [], remote = [], now = Date.now()) {
    const byId = new Map();
    const order = [];
    for (const it of local) {
      if (!it || !it.id) continue;
      byId.set(it.id, it);
      order.push(it.id);
    }
    for (const it of remote) {
      if (!it || !it.id) continue;
      const mine = byId.get(it.id);
      if (!mine) {
        byId.set(it.id, it);
        order.push(it.id);
      } else if ((it.updatedAt || 0) > (mine.updatedAt || 0)) {
        byId.set(it.id, it);
      }
    }
    return order.map((id) => byId.get(id)).filter((it) => !(it.deleted && now - (it.updatedAt || 0) > TOMB_TTL));
  }

  /** Gabung catatan. Bila keduanya berubah sejak sinkron terakhir, tidak ada yang ditimpa. */
  function mergeNote(local, remote, lastSync, now = Date.now()) {
    local = local || { text: "", updatedAt: 0 };
    if (!remote) return { note: local, conflict: false };
    if (local.text === remote.text) return { note: { text: local.text, updatedAt: Math.max(local.updatedAt || 0, remote.updatedAt || 0) }, conflict: false };
    if (!local.text.trim()) return { note: remote, conflict: false };
    if (!remote.text.trim()) return { note: local, conflict: false };
    const lc = (local.updatedAt || 0) > lastSync;
    const rc = (remote.updatedAt || 0) > lastSync;
    if (lc && rc) {
      const [newer, older] = (local.updatedAt || 0) >= (remote.updatedAt || 0) ? [local, remote] : [remote, local];
      const when = new Date(older.updatedAt || now).toLocaleString("id-ID", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
      return { note: { text: `${newer.text}\n\n— Salinan dari perangkat lain (${when}) —\n${older.text}`, updatedAt: now }, conflict: true };
    }
    if (rc) return { note: remote, conflict: false };
    if (lc) return { note: local, conflict: false };
    return { note: (remote.updatedAt || 0) > (local.updatedAt || 0) ? remote : local, conflict: false };
  }

  function mergeAppearance(local, remote) {
    if (!remote) return local;
    return (remote.at || 0) > (local.at || 0) ? remote : local;
  }

  /** Gabung seluruh muatan. `local`/`remote` berbentuk payload (lihat build). */
  function merge(local, remote, lastSync, now = Date.now()) {
    if (!remote || remote.app !== "slidebar") return { data: local, conflict: false };
    const n = mergeNote(local.note, remote.note, lastSync, now);
    return {
      data: {
        app: "slidebar",
        v: 1,
        note: n.note,
        todos: mergeList(local.todos, remote.todos, now),
        snippets: mergeList(local.snippets, remote.snippets, now),
        appearance: mergeAppearance(local.appearance, remote.appearance),
      },
      conflict: n.conflict,
    };
  }

  const strip = (p) => (p ? JSON.stringify({ ...p, at: undefined }) : "");
  return { mergeList, mergeNote, merge, strip };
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

/* ---------------- Mesin sinkron (hanya di jendela bar) ---------------- */
const SyncEngine = (() => {
  if (typeof SB === "undefined") return null;
  const { Store, invoke, settings } = SB;
  const SYNC_KEYS = ["note", "todos", "snippets", "settings"];
  let timer = null;
  let running = false;
  let again = false;
  let applying = false;

  function status(state, message) {
    const meta = Store.get("syncMeta", {});
    const next = { ...meta, state, message: message || "", at: Date.now() };
    if (state === "ok") next.lastSyncAt = Date.now();
    Store.set("syncMeta", next);
  }

  function payload() {
    const s = settings();
    return {
      app: "slidebar",
      v: 1,
      at: Date.now(),
      note: { text: Store.get("note", ""), updatedAt: Store.get("noteUpdatedAt", 0) },
      todos: Store.get("todos", []),
      snippets: Store.get("snippets", []),
      appearance: { at: s.appearanceAt || 0, theme: s.theme, transparency: s.transparency, blur: s.blur, widgets: s.widgets, pomodoro: s.pomodoro },
    };
  }

  function applyLocal(local, merged) {
    applying = true;
    try {
      if (JSON.stringify(local.note) !== JSON.stringify(merged.note)) {
        Store.set("note", merged.note.text, "sync");
        Store.set("noteUpdatedAt", merged.note.updatedAt, "sync");
      }
      if (JSON.stringify(local.todos) !== JSON.stringify(merged.todos)) Store.set("todos", merged.todos, "sync");
      if (JSON.stringify(local.snippets) !== JSON.stringify(merged.snippets)) Store.set("snippets", merged.snippets, "sync");
      if (JSON.stringify(local.appearance) !== JSON.stringify(merged.appearance)) {
        const a = merged.appearance;
        const s = settings();
        Store.set("settings", { ...s, theme: a.theme, transparency: a.transparency, blur: a.blur, widgets: { ...s.widgets, ...a.widgets }, pomodoro: { ...s.pomodoro, ...a.pomodoro }, appearanceAt: a.at }, "sync");
      }
    } finally {
      applying = false;
    }
  }

  async function run() {
    if (!Store.get("account", null)) {
      Store.set("syncMeta", { ...Store.get("syncMeta", {}), state: "off" });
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
      const lastSync = Store.get("syncMeta", {}).lastSyncAt || 0;
      const text = await invoke("drive_pull");
      let remote = null;
      if (text) {
        try {
          remote = JSON.parse(text);
        } catch (_) {
          remote = null; // file rusak: timpa dengan data lokal
        }
      }
      const local = payload();
      const { data, conflict } = SyncLogic.merge(local, remote, lastSync);
      applyLocal(local, data);
      if (!remote || SyncLogic.strip({ ...data, at: 0 }) !== SyncLogic.strip({ ...remote, at: 0 })) {
        await invoke("drive_push", { data: JSON.stringify({ ...data, at: Date.now() }) });
      }
      if (settings().gtasks && TasksSync && TasksSync.hasScope()) {
        try {
          await TasksSync.run();
        } catch (e) {
          const m = String(e && e.message ? e.message : e);
          if (!m.startsWith("OFFLINE")) throw new Error("Google Tasks: " + m);
          throw e;
        }
      }
      status("ok");
      if (conflict) SB.toast("Catatan diubah di dua perangkat — kedua versi disimpan");
    } catch (e) {
      const msg = String(e && e.message ? e.message : e);
      if (msg.startsWith("OFFLINE")) status("offline", "Tidak ada internet — akan dicoba lagi");
      else status("error", msg);
      schedule(60e3);
    } finally {
      running = false;
      if (again) {
        again = false;
        schedule(1500);
      }
    }
  }

  function schedule(ms) {
    if (!Store.get("account", null)) return;
    clearTimeout(timer);
    timer = setTimeout(run, ms);
  }

  function start() {
    Store.on(SYNC_KEYS, (_v, origin) => {
      if (applying || origin === "sync" || origin === "tasks-skip") return;
      schedule(4000);
    });
    Store.on("account", (acc) => {
      if (acc) run();
      else {
        clearTimeout(timer);
        Store.set("syncMeta", { state: "off" });
      }
    });
    Store.on("syncRequest", () => run());
    setInterval(() => schedule(0), 5 * 60e3);
    addEventListener("online", () => schedule(500));
    if (Store.get("account", null)) schedule(1500);
  }

  return { start, run };
})();
