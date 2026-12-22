"use strict";
/* =========================================================
   DeckCraft — Berbagi di jaringan yang sama
   Obrolan, kirim file, dan folder bersama antar komputer
   di Wi-Fi / LAN yang sama (tanpa internet, tanpa server).
   ========================================================= */

const LanTool = (() => {
  const { Store, invoke, listen, uid, esc, $, $$, el, toast, DEMO } = SB;

  let peers = [];
  let info = null;
  let page = null; // id perangkat yang sedang dibuka
  let tab = "chat";
  let nav = { share: "", path: "" };
  let keepOpen = () => {};
  const live = new Map(); // tid → {done,total}

  const fmtBytes = (b) => (b >= 1e9 ? (b / 1e9).toFixed(1).replace(".", SB.DEC) + " GB" : b >= 1e6 ? (b / 1e6).toFixed(1).replace(".", SB.DEC) + " MB" : Math.max(1, Math.round((b || 0) / 1e3)) + " KB");
  const hue = (id) => [...String(id)].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);
  const cfg = () => Store.get("lan", {}) || {};
  const setCfg = (patch) => Store.set("lan", { ...cfg(), ...patch });
  const chats = () => Store.get("lanChats", {});
  const groups = () => cfg().groups || [];
  /* Grup berlaku selama belum kedaluwarsa; peran "tamu" tidak dipercaya otomatis (file darinya tetap ditanya). */
  const gLive = (g) => !g.until || g.until > Date.now();
  const gTrusts = (g, id) => gLive(g) && (g.members || []).some((m) => m.id === id && m.role !== "tamu");
  const gUntilLabel = (g) => (!g.until ? "tanpa batas" : g.until > Date.now() ? "berlaku sampai " + new Date(g.until).toLocaleDateString(SB.locale(), { day: "numeric", month: "short" }) : "kedaluwarsa");
  const trusted = () => cfg().trusted || [];
  const isGroup = (id) => String(id || "").startsWith("g:");
  const groupOf = (id) => groups().find((g) => "g:" + g.id === id);
  const peerName = (id) => (isGroup(id) ? (groupOf(id) || {}).name || chats()[id]?.name || "Grup" : peers.find((p) => p.id === id)?.name || chats()[id]?.name || "Perangkat");
  const online = (id) => peers.some((p) => p.id === id);
  const view = () => $('.view[data-view="lan"]');
  const visible = () => view() && view().classList.contains("on");

  function setKeepOpen(fn) {
    keepOpen = fn;
  }
  async function withDialog(fn) {
    keepOpen(true);
    try {
      return await fn();
    } finally {
      setTimeout(() => keepOpen(false), 400);
    }
  }

  async function refresh() {
    try {
      info = await invoke("lan_info");
      peers = (await invoke("lan_peers")) || [];
    } catch (_) {}
  }

  function markRead(id) {
    const u = Store.get("lanUnread", {});
    if (u[id]) {
      u[id] = 0;
      Store.set("lanUnread", u);
    }
  }
  function setOpen(id) {
    if (Store.get("lanOpen", null) !== id) Store.set("lanOpen", id);
  }

  /* ---------------- Tampilan (gaya aplikasi pesan) ---------------- */

  const FULL = !!window.SB_FULL;
  const EMOJI = [..."🦊🐼🐯🦁🐸🐵🐧🦉🐳🐙🦋🌵🌻🍉🍋🚀⚽🎸🎧💡🔧🏗👷🧑‍💻🎓☕🔥⭐🌈🎯"].filter((x) => x !== "\u200d" && x !== "\u{1f3fb}");
  const I = {
    back: '<svg viewBox="0 0 24 24"><path d="M15 5l-7 7 7 7"/></svg>', gear: '<svg viewBox="0 0 24 24"><path d="M4 7h10M18 7h2M4 17h2M10 17h10"/><circle cx="16" cy="7" r="2"/><circle cx="8" cy="17" r="2"/></svg>',
    group: '<svg viewBox="0 0 24 24"><circle cx="9" cy="8" r="3.2"/><path d="M3 19c.5-3.4 2.8-5 6-5s5.5 1.6 6 5M18 8v6M15 11h6"/></svg>', folder: '<svg viewBox="0 0 24 24"><path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/></svg>',
    info: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8.5"/><path d="M12 11v5M12 8v.01"/></svg>', clip: '<svg viewBox="0 0 24 24"><path d="M20 11.5l-7.8 7.8a4.6 4.6 0 0 1-6.5-6.5L14 4.5a3.1 3.1 0 0 1 4.400 4.400L10.300 17a1.5 1.5 0 0 1-2.200-2.100l7.200-7.200"/></svg>',
    send: '<svg viewBox="0 0 24 24"><path d="M5 12h13M12 5.5l6.5 6.5-6.5 6.5"/></svg>', file: '<svg viewBox="0 0 24 24"><path d="M7 3.5h7l4.5 4.5v11a1.5 1.5 0 0 1-1.5 1.5H7A1.5 1.5 0 0 1 5.5 19V5A1.5 1.5 0 0 1 7 3.5zM14 3.5V8h4.5"/></svg>',
    full: '<svg viewBox="0 0 24 24"><path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/></svg>',
  };
  const drafts = new Map(); // id → teks yang belum dikirim (tidak hilang saat ada pesan masuk)
  const photos = new Map(); // id → foto profil ("" = tidak punya)
  const alarms = new Set(); // id → kunci keamanannya berubah
  let q = "";
  let packs = null; // avatar dari folder Icon/profil/

  const profil = (n) => SB.IconStore.base() + "profil/" + encodeURIComponent(n);
  const safePack = (n) => /^[\w .-]{1,40}\.(png|webp|jpg)$/i.test(n);
  function face(id, name, av, size = 44, on = false) {
    const dot = on ? "<i></i>" : "";
    const st = `style="--h:${hue(id)};--z:${size}px"`;
    if (av === "f" && photos.get(id)) return `<span class="tgx-av" ${st}><img src="${photos.get(id)}" alt="">${dot}</span>`;
    if (av && av.startsWith("p:") && safePack(av.slice(2))) return `<span class="tgx-av" ${st}><img src="${profil(av.slice(2))}" alt="">${dot}</span>`;
    if (av && av.startsWith("e:")) return `<span class="tgx-av em" ${st}>${esc([...av.slice(2)].slice(0, 3).join(""))}${dot}</span>`;
    return `<span class="tgx-av" ${st}>${esc((name || "?").trim().charAt(0).toUpperCase())}${dot}</span>`;
  }
  function faceOf(id, size, dot) {
    if (isGroup(id)) return face(id, peerName(id), "", size);
    const p = peers.find((x) => x.id === id);
    const av = p ? p.av : (chats()[id] || {}).av;
    if (p && p.av === "f" && !photos.has(id)) {
      photos.set(id, "");
      invoke("lan_profile", { peer: id }).then((r) => r && r.photo && (photos.set(id, r.photo), visible() && render())).catch(() => {});
    }
    return face(id, peerName(id), av, size, dot && !!p);
  }
  const myFace = (size) => { const c = cfg(); if (c.photo) photos.set("me", c.photo); return face("me", (info && info.name) || c.name, c.avatar, size); };

  const hm = (t) => new Date(t).toLocaleTimeString(SB.locale(), { hour: "2-digit", minute: "2-digit" });
  function when(t) {
    if (!t) return "";
    const d = new Date(t), n = new Date();
    if (d.toDateString() === n.toDateString()) return hm(t);
    if (n - d < 6 * 864e5) return d.toLocaleDateString(SB.locale(), { weekday: "short" });
    return d.toLocaleDateString(SB.locale(), { day: "numeric", month: "short" });
  }
  function dayName(t) {
    const d = new Date(t), n = new Date();
    if (d.toDateString() === n.toDateString()) return "Hari ini";
    if (d.toDateString() === new Date(n - 864e5).toDateString()) return "Kemarin";
    return d.toLocaleDateString(SB.locale(), { day: "numeric", month: "long", year: d.getFullYear() === n.getFullYear() ? undefined : "numeric" });
  }
  const linkify = (h) => h.replace(/https:\/\/[^\s<]+/g, (u) => `<a href="#" data-link="${u}">${u}</a>`);

  function render() {
    const v = view();
    if (!v) return;
    const ta = v.querySelector(".tgx-cp textarea");
    const focus = ta && document.activeElement === ta ? [ta.selectionStart, ta.selectionEnd] : null;
    const qf = document.activeElement && document.activeElement.classList.contains("tgx-q");
    const ls = v.querySelector(".tgx-list");
    const lt = ls ? ls.scrollTop : 0;
    if (!cfg().enabled) return renderOff(v);
    if (page && isGroup(page) && !groupOf(page)) page = null;
    if (!page) setOpen(null);
    v.innerHTML = "";
    const root = el("div", "tgx" + (FULL ? " two" : ""));
    root.append(sidebar(), page ? conversation() : blank());
    v.append(root);
    const nl = v.querySelector(".tgx-list");
    if (nl) nl.scrollTop = lt;
    if (focus) { const n = v.querySelector(".tgx-cp textarea"); if (n) (n.focus(), n.setSelectionRange(...focus)); }
    if (qf) { const n = v.querySelector(".tgx-q"); n.focus(); n.setSelectionRange(q.length, q.length); }
  }
  const renderCurrent = render, renderPeer = render;

  function renderOff(v) {
    const c = cfg();
    v.innerHTML = `<header class="vh"><h1>Berbagi</h1><span class="vh-meta">Nonaktif</span></header>`;
    const body = el("div", "tool-body");
    v.append(body);
    body.innerHTML = `<div class="ln-hero"><div class="ln-radar"><i></i><i></i><i></i><span class="ln-me">📡</span></div>
      <b>Kirim file, buka folder, dan mengobrol antar komputer</b>
      <p>Bekerja langsung lewat Wi-Fi atau kabel LAN yang sama, tanpa internet dan tanpa server. Komputer lain juga perlu DeckCraft dengan fitur ini aktif.</p></div>`;
    const opts = el("div", "opts");
    const name = el("input", "txt");
    name.value = c.name || (info && info.name) || "";
    name.maxLength = 40;
    name.placeholder = "Nama komputer ini";
    const r = el("div", "opt");
    r.append(el("span", "opt-l", "Nama yang terlihat<small>Ditampilkan di komputer lain</small>"), name);
    opts.append(r);
    body.append(opts);
    const on = el("button", "act-btn", '<span class="act-lbl">Aktifkan berbagi</span>');
    on.addEventListener("click", () => {
      setCfg({ enabled: true, name: name.value.trim() || (info && info.name) });
      setTimeout(async () => (await refresh(), render()), 600);
    });
    body.append(on);
    body.append(el("p", "ln-note", "🔒 Pesan dan file antar DeckCraft versi ini terenkripsi. File masuk ditanyakan dulu, dan folder Anda hanya bisa dibuka setelah Anda izinkan. Bila Windows menanyakan izin jaringan, pilih <b>Izinkan</b>."));
  }

  function sidebar() {
    const s = el("aside", "tgx-side" + (page ? " hide" : ""));
    const top = el("div", "tgx-top");
    const me = el("button", "", myFace(36));
    me.title = "Profil saya";
    me.addEventListener("click", profileSheet);
    const inp = el("input", "tgx-q");
    inp.placeholder = "Cari";
    inp.value = q;
    inp.addEventListener("input", () => ((q = inp.value), render()));
    const mk = (ic, t, fn) => { const b = el("button", "tgx-ib", ic); b.title = t; b.addEventListener("click", fn); return b; };
    top.append(me, inp, mk(I.group, "Grup baru", () => editGroup(null)), mk(I.gear, "Pengaturan berbagi", settingsSheet));
    s.append(top);
    const all = chats();
    const unread = Store.get("lanUnread", {});
    const ids = new Set([...groups().map((g) => "g:" + g.id), ...peers.map((p) => p.id), ...Object.keys(all).filter((k) => !isGroup(k) || groupOf(k))]);
    const at = (id) => ((all[id] || {}).msgs || []).slice(-1)[0];
    const rows = [...ids].map((id) => ({ id, name: peerName(id), last: at(id), on: isGroup(id) ? (groupOf(id).members || []).some((m) => online(m.id)) : online(id) }))
      .filter((x) => !q.trim() || (x.name + " " + ((all[x.id] || {}).msgs || []).map((m) => m.text || "").join(" ")).toLowerCase().includes(q.trim().toLowerCase()))
      .sort((a, b) => ((b.last && b.last.at) || 0) - ((a.last && a.last.at) || 0) || b.on - a.on || a.name.localeCompare(b.name));
    const list = el("div", "tgx-list");
    for (const x of rows) {
      const p = peers.find((k) => k.id === x.id);
      const m = x.last;
      const sub = m ? (m.me ? "Anda: " : m.from ? m.from + ": " : "") + (m.kind === "file" ? "📎 " + ((m.files[0] || {}).name || "File") : m.text) : isGroup(x.id) ? `${(groupOf(x.id).members || []).length} anggota` : x.on ? "Terhubung" : "Tidak terhubung";
      const b = el("button", "tgx-row" + (x.id === page ? " on" : ""), `${faceOf(x.id, 46, true)}<span class="tgx-rt"><div><b data-raw>${esc(x.name)}</b>${p && p.secure ? '<span class="lk" title="Terenkripsi">🔒</span>' : ""}<time>${m ? when(m.at) : ""}</time></div><div><small ${m ? "data-raw" : ""}>${esc(sub).slice(0, 90)}</small>${unread[x.id] ? `<span class="tgx-n">${unread[x.id]}</span>` : ""}</div></span>`);
      b.addEventListener("click", () => openPeer(x.id));
      list.append(b);
    }
    if (!peers.length) list.append(el("div", "ln-search", `<div class="ln-radar sm"><i></i><i></i><i></i></div><span>Mencari komputer lain…<small>Pastikan DeckCraft terbuka di komputer itu dan fitur Berbagi aktif, di Wi-Fi yang sama.</small></span>`));
    s.append(list);
    return s;
  }

  const blank = () => el("main", "tgx-main hide", `<div class="tgx-empty"><b>Pilih obrolan</b>Pilih komputer atau grup di sebelah kiri untuk mulai mengobrol, mengirim file, atau membuka folder bersama.</div>`);

  function openPeer(id, t) {
    page = id;
    tab = t || "chat";
    nav = { share: "", path: "" };
    render();
    const n = view() && view().querySelector(".tgx-cp textarea");
    if (n && !n.disabled) setTimeout(() => n.focus(), 60);
  }

  function conversation() {
    const id = page, g = isGroup(id) ? groupOf(id) : null, name = peerName(id);
    const p = peers.find((x) => x.id === id);
    const liveM = g ? (g.members || []).filter((m) => online(m.id)) : [];
    const on = g ? liveM.length > 0 : !!p;
    const m = el("main", "tgx-main");
    const hd = el("header", "tgx-hd");
    const back = el("button", "tgx-ib", I.back);
    back.title = "Kembali";
    back.addEventListener("click", () => ((page = null), render()));
    const who = el("button", "who", `<b data-raw>${esc(name)}</b><small class="${on ? "ok" : ""}">${g ? `${(g.members || []).length} anggota · ${liveM.length} terhubung` : on ? (p.secure ? "Terhubung · terenkripsi" : "Terhubung · tanpa enkripsi (DeckCraft lama)") : "Tidak terhubung"}</small>`);
    who.addEventListener("click", () => (g ? editGroup(g) : infoSheet(id)));
    const fo = el("button", "tgx-ib" + (tab === "folder" ? " on" : ""), I.folder);
    fo.title = "Folder bersama";
    fo.addEventListener("click", () => ((tab = tab === "folder" ? "chat" : "folder"), (nav = { share: "", path: "" }), render()));
    const inf = el("button", "tgx-ib", I.info);
    inf.title = g ? "Ubah grup" : "Info perangkat";
    inf.addEventListener("click", () => who.click());
    if (!FULL) hd.append(back);
    hd.append(el("span", "", faceOf(id, 38, false)), who, fo, inf);
    m.append(hd);
    if (alarms.has(id)) m.append(el("div", "tgx-warn", "Kunci keamanan perangkat ini berubah (mis. DeckCraft dipasang ulang di sana). Sambungan ditahan sampai Anda mencocokkan kodenya di Info perangkat."));
    if (tab === "folder") {
      const f = el("div", "tgx-fold");
      m.append(f);
      renderFolder(f, id, on, liveM);
      return m;
    }
    // pesan
    const box = el("div", "tgx-msgs");
    const msgs = (chats()[id] || {}).msgs || [];
    let day = "", html = "";
    msgs.forEach((x, i) => {
      const d = dayName(x.at);
      if (d !== day) html += `<span class="tgx-day">${esc((day = d))}</span>`;
      const nx = msgs[i + 1], pv = msgs[i - 1];
      const same = (a, b) => a && b && !!a.me === !!b.me && (a.from || "") === (b.from || "") && Math.abs(a.at - b.at) < 10 * 6e4;
      html += msgHtml(x, !same(x, nx), g && x.from && !x.me && !same(pv, x));
    });
    box.innerHTML = html || `<div class="tgx-empty"><b data-raw>${esc(name)}</b>${g ? "Pesan dan file dikirim ke semua anggota yang terhubung." : "Belum ada pesan. Tulis pesan, tekan 📎, atau seret file ke sini."}</div>`;
    box.addEventListener("click", (e) => {
      const b = e.target.closest("[data-open],[data-reveal],[data-pv],[data-link]");
      if (!b) return;
      e.preventDefault();
      const d = b.dataset;
      if (d.open) invoke("open_item", { path: d.open });
      else if (d.reveal) invoke("reveal_item", { path: d.reveal });
      else if (d.link) invoke("open_url", { url: d.link }).catch(() => {});
      else if (d.pv) Preview.file(d.pv, [["Buka", () => invoke("open_item", { path: d.pv })]]);
    });
    m.append(box);
    requestAnimationFrame(() => (box.scrollTop = box.scrollHeight));
    // tulis
    const cp = el("div", "tgx-cp");
    const at = el("button", "tgx-ib", I.clip);
    at.title = "Kirim file";
    at.addEventListener("click", async () => {
      if (!on) return toast(g ? "Tidak ada anggota yang terhubung" : "Perangkat sedang tidak terhubung");
      const paths = (await withDialog(() => invoke("pick_files", { kind: "any", multiple: true }))) || [];
      if (paths.length) g ? sendGroupFiles(g, paths) : sendFiles(id, paths);
    });
    const ta = el("textarea");
    ta.rows = 1;
    ta.maxLength = 4000;
    ta.placeholder = on ? "Tulis pesan" : g ? "Tidak ada anggota yang terhubung" : "Perangkat sedang tidak terhubung";
    ta.disabled = !on;
    ta.value = drafts.get(id) || "";
    const send = el("button", "tgx-ib tgx-send", I.send);
    send.title = "Kirim (Enter)";
    const fit = () => { ta.style.height = "auto"; ta.style.height = Math.min(120, ta.scrollHeight) + "px"; send.disabled = !ta.value.trim() || !on; };
    ta.addEventListener("input", () => (drafts.set(id, ta.value), fit()));
    const go = async () => {
      const text = ta.value.trim();
      if (!text || !on) return;
      ta.value = "";
      drafts.delete(id);
      const msg = { id: uid(), me: true, text, at: Date.now() };
      push(id, msg);
      render();
      const to = g ? liveM.map((x) => x.id) : [id];
      let fail = 0, why = "";
      for (const peer of to) await invoke("lan_chat", { peer, text, ...(g ? { group: { id: g.id, name: g.name } } : {}) }).catch((e) => (fail++, (why = String(e))));
      if (fail === to.length) (update(id, msg.id, { failed: true }), toast(why));
    };
    send.addEventListener("click", go);
    ta.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey && !e.isComposing) (e.preventDefault(), go()); });
    cp.append(at, ta, send);
    m.append(cp);
    requestAnimationFrame(fit);
    setOpen(id);
    markRead(id);
    return m;
  }

  function msgHtml(m, last, from) {
    const cls = `tgx-m${m.me ? " me" : ""}${last ? " last" : ""}`;
    const tm = `<span class="tm${m.failed ? " bad" : ""}">${m.failed ? "gagal terkirim" : hm(m.at) + (m.me && m.kind !== "file" ? " ✓" : "")}</span>`;
    const fr = from ? `<span class="fr" data-raw style="--h:${hue(m.from)}">${esc(m.from)}</span>` : "";
    if (m.kind !== "file") return `<div class="${cls}">${fr}<span data-raw>${linkify(esc(m.text)).replace(/\n/g, "<br>")}</span>${tm}</div>`;
    const files = m.files || [];
    const p = live.get(m.tid);
    const pct = p && p.total ? Math.round((p.done / p.total) * 100) : 0;
    const st = { offer: "Menunggu Anda menerima", waiting: "Menunggu diterima…", sending: "Mengirim…", receiving: "Menerima…", sent: "Terkirim ✓", received: "Diterima", declined: "Ditolak penerima", rejected: "Anda tolak", failed: "Gagal" }[m.state] || "";
    const busy = ["waiting", "sending", "receiving"].includes(m.state);
    const path = (m.paths || [])[0];
    const acts = path ? `<div class="tgx-fa">${m.paths.length === 1 ? `<button data-pv="${esc(path)}">Pratinjau</button><button data-open="${esc(path)}">Buka</button>` : ""}<button data-reveal="${esc(path)}">Tampilkan di folder</button></div>` : "";
    return `<div class="${cls} tgx-f" data-tid="${esc(m.tid || "")}">${fr}<div class="tgx-ft"><span class="tgx-fi">${I.file}</span><div class="tgx-fn"><b data-raw title="${esc(files.map((f) => f.name).join("\n"))}">${esc((files[0] || {}).name || "File")}${files.length > 1 ? ` +${files.length - 1}` : ""}</b><small>${fmtBytes(m.total || files.reduce((a, f) => a + (f.size || 0), 0))} · <span class="lf-st">${st}</span>${m.me && m.from ? ` <span data-raw>${esc(m.from)}</span>` : ""}</small></div></div>${busy ? `<div class="tgx-bar"><i style="width:${pct}%"></i></div>` : ""}${m.state === "failed" && m.error ? `<small style="color:var(--red)">${esc(m.error)}</small>` : ""}${acts}${tm}</div>`;
  }

  /* ---------------- Lembar: profil, info, pengaturan, grup ---------------- */

  function sheet(html) {
    const bg = el("div", "tgx-sheet", `<div class="tgx-box">${html}</div>`);
    bg.addEventListener("mousedown", (e) => e.target === bg && bg.remove());
    bg.addEventListener("click", (e) => e.target.closest("[data-x]") && bg.remove());
    document.body.append(bg);
    return bg;
  }

  async function profileSheet() {
    const c = cfg();
    let av = c.avatar || "", photo = c.photo || "";
    if (!packs) {
      // daftar avatar dari folder Icon/profil/ (berkas daftar.json berisi nama-nama gambarnya)
      packs = [];
      try { const r = await fetch(profil("daftar.json"), { cache: "no-cache" }); if (r.ok) packs = ((await r.json()) || []).filter((n) => typeof n === "string" && safePack(n)).slice(0, 80); } catch (_) {}
    }
    const bg = sheet(`<h3>Profil saya</h3><div class="hero" id="pf-face"></div>
      <div class="tgx-opt"><span>Nama yang terlihat</span><input class="txt" id="pf-name" maxlength="40" value="${esc((info && info.name) || c.name || "")}"></div>
      <div class="acts"><button id="pf-photo">Pilih foto…</button><button id="pf-none">Huruf awal nama</button></div>
      ${packs.length ? `<h5>Avatar</h5><div class="tgx-avs">${packs.map((n) => `<button data-av="p:${esc(n)}"><img src="${profil(n)}" alt="" loading="lazy"></button>`).join("")}</div>` : ""}
      <h5>Emoji</h5><div class="tgx-avs">${EMOJI.map((e) => `<button data-av="e:${e}">${e}</button>`).join("")}</div>
      <div class="acts"><button data-x>Batal</button><button class="pri" id="pf-ok">Simpan</button></div>`);
    const draw = () => {
      photos.set("me", photo);
      bg.querySelector("#pf-face").innerHTML = face("me", bg.querySelector("#pf-name").value, av, 84);
      bg.querySelectorAll("[data-av]").forEach((b) => b.classList.toggle("on", b.dataset.av === av));
    };
    draw();
    bg.addEventListener("click", async (e) => {
      const b = e.target.closest("[data-av]");
      if (b) { av = b.dataset.av; draw(); }
      if (e.target.id === "pf-none") { av = ""; draw(); }
      if (e.target.id === "pf-photo") {
        const url = await withDialog(() => invoke("ext_photo")).catch((x) => (toast(String(x)), null));
        if (!url) return;
        const im = new Image();
        im.onload = () => {
          const k = Math.min(im.width, im.height), cv = document.createElement("canvas");
          cv.width = cv.height = 192;
          cv.getContext("2d").drawImage(im, (im.width - k) / 2, (im.height - k) / 2, k, k, 0, 0, 192, 192);
          photo = cv.toDataURL("image/jpeg", 0.82);
          av = "f";
          draw();
        };
        im.src = url;
      }
      if (e.target.id === "pf-ok") {
        const name = bg.querySelector("#pf-name").value.trim().slice(0, 40);
        setCfg({ avatar: av, photo: av === "f" ? photo : "", ...(name ? { name } : {}) });
        bg.remove();
        await refresh();
        render();
      }
    });
    bg.querySelector("#pf-name").addEventListener("input", draw);
  }

  async function infoSheet(id) {
    const name = peerName(id), p = peers.find((x) => x.id === id);
    const code = await invoke("lan_code", { peer: id }).catch(() => null);
    const inG = groups().some((g) => gTrusts(g, id));
    const isT = trusted().some((x) => x.id === id) || inG;
    const alw = (cfg().always || []).some((x) => x.id === id);
    const ver = (cfg().verified || {})[id] === code && !!code;
    const bg = sheet(`<div class="hero">${faceOf(id, 76, false)}<h3 data-raw>${esc(name)}</h3><p>${p ? esc(p.ip) : "Tidak terhubung"}</p></div>
      ${code ? `<h5>Kode keamanan</h5><div class="code" data-raw>${esc(code)}</div><p>${ver ? "✓ Sudah Anda cocokkan. " : ""}Buka info yang sama di komputer itu. Bila angkanya sama persis, sambungan Anda aman dan tidak ada yang menyadap di tengah.</p>
        <div class="acts">${ver ? "" : '<button id="in-ver" class="pri">Kodenya sama</button>'}<button id="in-key">${alarms.has(id) ? "Terima kunci baru" : "Atur ulang kunci"}</button></div>` : `<p>${p && !p.secure ? "Komputer ini memakai DeckCraft lama, jadi sambungannya belum terenkripsi. Perbarui DeckCraft di sana." : "Kode keamanan muncul setelah pertama kali terhubung."}</p>`}
      <label class="tgx-opt"><span>Terima file tanpa bertanya${inG ? "<small>Anggota grup</small>" : ""}</span><input type="checkbox" class="switch" id="in-tr" ${isT ? "checked" : ""} ${inG ? "disabled" : ""}></label>
      <label class="tgx-opt"><span>Selalu izinkan membuka folder bersama saya</span><input type="checkbox" class="switch" id="in-al" ${alw ? "checked" : ""}></label>
      <div class="acts"><button class="bad" id="in-clr">Hapus riwayat obrolan</button><button data-x>Tutup</button></div>`);
    bg.addEventListener("change", (e) => {
      if (e.target.id === "in-tr") setCfg({ trusted: [...trusted().filter((x) => x.id !== id), ...(e.target.checked ? [{ id, name }] : [])] });
      if (e.target.id === "in-al") {
        if (!e.target.checked) invoke("lan_forget", { id }).catch(() => {});
        setCfg({ always: [...(cfg().always || []).filter((x) => x.id !== id), ...(e.target.checked ? [{ id, name }] : [])] });
      }
    });
    bg.addEventListener("click", async (e) => {
      if (e.target.id === "in-ver") { setCfg({ verified: { ...(cfg().verified || {}), [id]: code } }); bg.remove(); toast("Kode dicatat sebagai cocok"); }
      if (e.target.id === "in-key") {
        if (e.target.dataset.sure !== "1") return void ((e.target.dataset.sure = "1"), (e.target.textContent = "Klik lagi untuk yakin"));
        await invoke("lan_rekey", { peer: id });
        alarms.delete(id);
        const vr = { ...(cfg().verified || {}) };
        delete vr[id];
        setCfg({ verified: vr });
        bg.remove();
        toast("Kunci lama dihapus. Kunci baru dicatat saat terhubung lagi.");
      }
      if (e.target.id === "in-clr") {
        if (e.target.dataset.sure !== "1") return void ((e.target.dataset.sure = "1"), (e.target.textContent = "Klik lagi untuk yakin"));
        const all = chats();
        delete all[id];
        Store.set("lanChats", all);
        if (!online(id)) page = null;
        bg.remove();
        render();
      }
    });
  }

  function settingsSheet() {
    const draw = () => {
      const c = cfg(), shares = c.shares || [];
      box.innerHTML = `<h3>Pengaturan berbagi</h3><p><span data-raw>${esc((info && info.name) || "")}${info && info.ip ? " · " + esc(info.ip) : ""}</span></p>
        <h5>Folder yang saya bagikan</h5>${shares.map((s, i) => `<div class="tgx-opt"><span data-raw><b>${esc(s.name)}</b><small title="${esc(s.path)}">${esc(s.path)}</small></span><button class="tgx-ib" data-rm="${i}" title="Berhenti membagikan">✕</button></div>`).join("") || "<p>Belum ada. Folder yang dibagikan bisa dilihat (hanya baca) oleh komputer lain setelah Anda izinkan, dan langsung terlihat oleh anggota grup.</p>"}
        <div class="acts"><button id="st-add">+ Bagikan folder</button></div>
        <label class="tgx-opt"><span>Layani DeckCraft versi lama<small>Komputer yang belum diperbarui terhubung tanpa enkripsi. Matikan setelah semua komputer diperbarui.</small></span><input type="checkbox" class="switch" id="st-old" ${c.legacy === false ? "" : "checked"}></label>
        <div class="acts"><button class="bad" id="st-off">Matikan berbagi</button><button data-x class="pri">Selesai</button></div>`;
    };
    const bg = sheet("");
    const box = bg.firstChild;
    draw();
    bg.addEventListener("change", (e) => e.target.id === "st-old" && setCfg({ legacy: e.target.checked }));
    bg.addEventListener("click", async (e) => {
      const rm = e.target.closest("[data-rm]");
      if (rm) { setCfg({ shares: (cfg().shares || []).filter((_, k) => k !== Number(rm.dataset.rm)) }); draw(); }
      if (e.target.id === "st-off") { setCfg({ enabled: false }); bg.remove(); }
      if (e.target.id === "st-add") {
        const picked = (await withDialog(() => invoke("pick_items", { kind: "folder" }))) || [];
        const cur = cfg().shares || [];
        const names = new Set(cur.map((x) => x.name));
        for (const p of picked) {
          if (cur.some((x) => x.path === p.path)) continue;
          let n = p.name, k = 2;
          while (names.has(n)) n = `${p.name} (${k++})`;
          names.add(n);
          cur.push({ name: n, path: p.path });
        }
        setCfg({ shares: cur });
        draw();
      }
    });
  }

  function editGroup(g) {
    const known = new Map();
    for (const p of peers) known.set(p.id, p.name);
    for (const [id, ch] of Object.entries(chats())) if (!isGroup(id)) known.set(id, known.get(id) || ch.name);
    for (const m of (g && g.members) || []) known.set(m.id, known.get(m.id) || m.name);
    const mem = (id) => ((g && g.members) || []).find((m) => m.id === id);
    const bg = sheet(`<h3>${g ? "Ubah grup" : "Grup baru"}</h3><div class="tgx-opt"><span>Nama grup</span><input class="txt" id="lg-name" maxlength="40" value="${esc((g && g.name) || "")}" placeholder="mis. Tim Proyek"></div>
      <div class="tgx-opt"><span>Masa berlaku</span><select class="txt" id="lg-until"><option value="0">Tanpa batas</option><option value="1">1 hari</option><option value="7">7 hari</option><option value="30">30 hari</option>${g && g.until ? `<option value="keep" selected>${gUntilLabel(g)}</option>` : ""}</select></div>
      <h5>Anggota</h5>${[...known].map(([id, n]) => `<label class="tgx-opt"><input type="checkbox" value="${esc(id)}" data-n="${esc(n)}" ${mem(id) ? "checked" : ""}><span data-raw>${esc(n)}</span><select class="txt" data-r="${esc(id)}"><option value="anggota">Anggota</option><option value="tamu" ${(mem(id) || {}).role === "tamu" ? "selected" : ""}>Tamu (file ditanya)</option></select></label>`).join("") || "<p>Belum ada perangkat. Nyalakan Berbagi di komputer lain dulu.</p>"}
      <p>Sesama anggota saling melihat folder yang dibagikan, dan file dari anggota diterima tanpa bertanya. Buat grup yang sama di komputer anggota.</p>
      <div class="acts">${g ? '<button class="bad" id="lg-del">Hapus grup</button>' : ""}<button data-x>Batal</button><button class="pri" id="lg-ok">Simpan</button></div>`);
    bg.addEventListener("click", (e) => {
      if (e.target.id === "lg-del") {
        setCfg({ groups: groups().filter((x) => x.id !== g.id) });
        page = null;
        bg.remove();
        return render();
      }
      if (e.target.id !== "lg-ok") return;
      const name = bg.querySelector("#lg-name").value.trim().slice(0, 40);
      if (!name) return toast("Beri nama grup dulu");
      const members = [...bg.querySelectorAll("input[type=checkbox]:checked")].map((i) => ({ id: i.value, name: i.dataset.n, ...(bg.querySelector(`select[data-r="${CSS.escape(i.value)}"]`).value === "tamu" ? { role: "tamu" } : {}) }));
      if (!members.length) return toast("Pilih minimal satu anggota");
      const uv = bg.querySelector("#lg-until").value;
      const until = uv === "keep" ? g.until : Number(uv) ? Date.now() + Number(uv) * 86400e3 : 0;
      setCfg({ groups: [...groups().filter((x) => !g || x.id !== g.id), { id: g ? g.id : uid(), name, members, ...(until ? { until } : {}) }] });
      bg.remove();
      render();
    });
  }

  async function sendGroupFiles(g, paths) {
    let meta = [];
    try { meta = await invoke("file_meta", { paths }); } catch (_) {}
    const files = paths.map((p, i) => ({ name: p.split(/[\\/]/).pop(), size: (meta && meta[i] && meta[i].size) || 0 }));
    for (const m of (g.members || []).filter((x) => online(x.id))) {
      const tid = uid();
      push("g:" + g.id, { id: uid(), tid, me: true, kind: "file", files, total: files.reduce((a, f) => a + f.size, 0), state: "waiting", at: Date.now(), from: "→ " + m.name });
      invoke("lan_send", { peer: m.id, paths, tid }).catch((e) => {
        const all = chats();
        const mm = ((all["g:" + g.id] || {}).msgs || []).find((x) => x.tid === tid);
        if (mm) Object.assign(mm, { state: "failed", error: String(e) });
        Store.set("lanChats", all);
      });
    }
    render();
  }

  function push(peer, msg) {
    const all = chats();
    const c = all[peer] || { name: peerName(peer), msgs: [] };
    c.name = peerName(peer);
    c.msgs.push(msg);
    if (c.msgs.length > 300) c.msgs = c.msgs.slice(-300);
    all[peer] = c;
    Store.set("lanChats", all);
  }
  function update(peer, mid, patch) {
    const all = chats();
    const m = all[peer]?.msgs.find((x) => x.id === mid);
    if (m) {
      Object.assign(m, patch);
      Store.set("lanChats", all);
    }
  }

  async function sendFiles(peer, paths) {
    let meta = [];
    try {
      meta = await invoke("file_meta", { paths });
    } catch (_) {}
    const files = paths.map((p, i) => ({ name: p.split(/[\\/]/).pop(), size: (meta && meta[i] && meta[i].size) || 0 }));
    const tid = uid();
    push(peer, { id: uid(), tid, me: true, kind: "file", files, total: files.reduce((a, f) => a + f.size, 0), state: "waiting", at: Date.now() });
    try {
      await invoke("lan_send", { peer, paths, tid });
    } catch (e) {
      const all = chats();
      const m = all[peer]?.msgs.find((x) => x.tid === tid);
      if (m) Object.assign(m, { state: "failed", error: String(e) });
      Store.set("lanChats", all);
    }
  }

  /* Folder bersama milik perangkat lain, atau gabungan semua anggota grup */
  async function renderFolder(box, id, on, members) {
    const group = isGroup(id);
    if (!on) return void (box.innerHTML = `<div class="tgx-empty">${group ? "Tidak ada anggota yang terhubung" : "Perangkat sedang tidak terhubung"}</div>`);
    const crumbs = el("div", "ln-crumbs");
    const parts = nav.path ? nav.path.split("/") : [];
    crumbs.innerHTML = `<button data-i="-1">Folder bersama</button>${nav.share ? `<span>›</span><button data-i="0" data-raw>${esc(nav.share)}</button>` : ""}${parts.map((p, i) => `<span>›</span><button data-i="${i + 1}" data-raw>${esc(p)}</button>`).join("")}`;
    crumbs.querySelectorAll("button").forEach((b) => b.addEventListener("click", () => {
      const i = Number(b.dataset.i);
      if (i < 0) nav = { share: "", path: "" };
      else nav.path = parts.slice(0, i).join("/");
      render();
    }));
    const list = el("div", "flist ln-files");
    list.innerHTML = `<div class="ln-empty"><span class="ln-spin"></span> Membuka… <small>Bila ini pertama kali, pemilik komputer perlu mengizinkan dulu.</small></div>`;
    box.append(crumbs, list);
    const mine = () => box.isConnected;
    const row = (ic, name, sub, fn) => {
      const r = el(fn ? "button" : "div", "fl-row ln-row", `<span class="fl-ic">${ic}</span><span class="fl-t"><b data-raw title="${esc(name)}">${esc(name)}</b><small>${sub}</small></span>`);
      if (fn) r.addEventListener("click", fn);
      return r;
    };
    if (!nav.share) {
      const who = group ? members.map((m) => m.id) : [id];
      const res = await Promise.all(who.map((p) => invoke("lan_list", { peer: p, share: "", path: "" }).then((r) => ({ p, s: r.shares || [] }), (e) => ({ p, s: [], e: String(e) }))));
      if (!mine()) return;
      list.replaceChildren();
      for (const r of res) for (const s of r.s) list.append(row("📁", s, group ? `<span data-raw>${esc(peerName(r.p))}</span>` : "Folder bersama", () => ((nav = { share: s, path: "", peer: r.p }), render())));
      for (const r of res) if (r.e) list.append(el("div", "ln-empty", `<span data-raw>${group ? esc(peerName(r.p)) + ": " : ""}</span>${esc(r.e)}`));
      if (!list.children.length) list.innerHTML = `<div class="ln-empty">Belum ada folder yang dibagikan.</div>`;
      return;
    }
    const peer = nav.peer || id, share = nav.share;
    let r;
    try {
      r = await invoke("lan_list", { peer, share, path: nav.path });
    } catch (e) {
      if (mine()) list.innerHTML = `<div class="ln-empty">${esc(String(e))}</div>`;
      return;
    }
    if (!mine()) return;
    list.replaceChildren();
    if (!(r.entries || []).length) list.innerHTML = `<div class="ln-empty">Folder kosong.</div>`;
    for (const e of r.entries || []) {
      const rel = (nav.path ? nav.path + "/" : "") + e.name;
      if (e.dir) {
        list.append(row("📁", e.name, "", () => ((nav = { ...nav, path: rel }), render())));
        continue;
      }
      const x = row("📄", e.name, fmtBytes(e.size) + (e.modified ? " · " + when(e.modified) : ""));
      const get = (btn) => {
        if (btn.dataset.path) return invoke("open_item", { path: btn.dataset.path });
        const tid = uid();
        btn.dataset.tid = tid;
        btn.classList.add("ln-dl");
        btn.disabled = true;
        btn.textContent = "0%";
        invoke("lan_download", { peer, share, path: rel, tid }).catch(() => {});
      };
      x.style.cursor = "pointer";
      x.title = "Klik untuk melihat isinya";
      x.addEventListener("click", (ev) => {
        if (ev.target.closest(".ln-dl")) return;
        Preview.open(e.name, (p) => invoke("lan_preview", { peer, share, path: rel, page: p }), [["Unduh", get]]);
      });
      const btn = el("button", "ln-dl", "Unduh");
      btn.addEventListener("click", () => get(btn));
      x.append(btn);
      list.append(x);
    }
  }

  /* ---------------- Peristiwa ---------------- */

  listen("lan-peers", (list) => {
    peers = list || [];
    // simpan avatar terakhir supaya tetap tampil saat perangkatnya mati
    const all = chats();
    let ch = false;
    for (const p of peers) if (all[p.id] && p.av && p.av !== "f" && all[p.id].av !== p.av) (all[p.id].av = p.av), (ch = true);
    if (ch) Store.set("lanChats", all);
    if (visible() && tab !== "folder") render();
  });
  listen("lan-progress", (p) => {
    live.set(p.tid, p);
    const pct = p.total ? Math.round((p.done / p.total) * 100) : 0;
    const dl = $(`.ln-dl[data-tid="${CSS.escape(p.tid)}"]`);
    if (dl) dl.textContent = pct + "%";
    const box = $(`.tgx-m[data-tid="${CSS.escape(p.tid)}"]`);
    if (box) {
      let bar = box.querySelector(".tgx-bar i");
      if (bar) bar.style.width = pct + "%";
      const st = box.querySelector(".lf-st");
      if (st) st.textContent = (p.dir === "in" ? "Menerima… " : "Mengirim… ") + pct + "%";
    }
    // status "menunggu" → "mengirim" saat penerima menerima
    if (p.dir === "out" && p.done === 0) {
      const all = chats();
      for (const k of Object.keys(all)) {
        const m = all[k].msgs.find((x) => x.tid === p.tid);
        if (m && m.state === "waiting") {
          m.state = "sending";
          Store.set("lanChats", all);
        }
      }
    }
  });
  listen("lan-done", (d) => {
    live.delete(d.tid);
    if (d.dir !== "get") return;
    const dl = $(`.ln-dl[data-tid="${CSS.escape(d.tid)}"]`);
    if (!dl) return d.ok && toast("File tersimpan di Downloads › Slide Bar");
    dl.disabled = false;
    if (d.ok) {
      dl.textContent = "Buka";
      dl.dataset.path = d.path;
      dl.classList.add("done");
    } else {
      dl.textContent = "Ulangi";
      toast(d.error || "Gagal mengunduh");
    }
  });
  listen("lan-keychange", (k) => (alarms.add(k.id), visible() && render()));
  Store.on("lanChats", () => {
    if (!visible() || tab === "folder") return;
    const list = $(".tgx-msgs");
    const keep = list && list.scrollHeight - list.scrollTop - list.clientHeight > 80 ? list.scrollTop : null;
    render();
    const nl = $(".tgx-msgs");
    if (nl && keep !== null) requestAnimationFrame(() => (nl.scrollTop = keep));
  });
  Store.on("lan", () => visible() && (refresh().then(render)));
  Store.on("lanOpenReq", (r) => {
    if (r && r.peer && Date.now() - r.at < 5000) openPeer(r.peer, "chat");
  });
  window.addEventListener("panel-hidden", () => setOpen(null));

  return {
    async show() {
      await refresh();
      const req = Store.get("lanOpenReq", null);
      if (req && req.peer && Date.now() - req.at < 5000) {
        page = req.peer;
        tab = "chat";
        Store.set("lanOpenReq", null);
      }
      render();
    },
    onDrop(paths) {
      if (!cfg().enabled) return toast("Aktifkan Berbagi dulu");
      if (!page) return toast("Pilih perangkat tujuan dulu, lalu seret file ke obrolannya");
      if (isGroup(page)) {
        const g = groupOf(page);
        if (g) sendGroupFiles(g, paths);
        return;
      }
      if (!online(page)) return toast("Perangkat sedang tidak terhubung");
      tab = "chat";
      sendFiles(page, paths);
      renderPeer();
    },
    setKeepOpen,
    hidden: () => setOpen(null),
    trustedIds: () => new Set([...trusted().map((x) => x.id), ...groups().filter(gLive).flatMap((g) => (g.members || []).filter((m) => m.role !== "tamu").map((m) => m.id))]),
  };
})();
