"use strict";
/* Logika sinkron (salinan murni dari PC/src/sync.js, tanpa mesin Google)
   Harus tetap SAMA dengan versi PC supaya HP dan PC menggabungkan data dengan cara yang sama. */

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
    const when = new Date(older.at).toLocaleString("id-ID", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
    const v = `${newer.v}\n\n— Salinan dari perangkat lain (${when}) —\n${older.v}`;
    return { at: now, h: hash(v), v };
  }

  return { CATS, catOf, hash, collect, localUnits, merge, diff, rebuild, fromV1, noteConflict, TOMB_TTL };
})();

if (typeof module !== "undefined") module.exports = SyncLogic;
