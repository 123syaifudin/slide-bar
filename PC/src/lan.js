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

  const fmtBytes = (b) => (b >= 1e9 ? (b / 1e9).toFixed(1).replace(".", ",") + " GB" : b >= 1e6 ? (b / 1e6).toFixed(1).replace(".", ",") + " MB" : Math.max(1, Math.round((b || 0) / 1e3)) + " KB");
  const hue = (id) => [...String(id)].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);
  const avatar = (id, name, size = 44) => `<span class="ln-av" style="--h:${hue(id)};--z:${size}px">${esc((name || "?").trim().charAt(0).toUpperCase())}</span>`;
  const cfg = () => Store.get("lan", {}) || {};
  const setCfg = (patch) => Store.set("lan", { ...cfg(), ...patch });
  const chats = () => Store.get("lanChats", {});
  const groups = () => cfg().groups || [];
  /* Grup berlaku selama belum kedaluwarsa; peran "tamu" tidak dipercaya otomatis (file darinya tetap ditanya). */
  const gLive = (g) => !g.until || g.until > Date.now();
  const gTrusts = (g, id) => gLive(g) && (g.members || []).some((m) => m.id === id && m.role !== "tamu");
  const gUntilLabel = (g) => (!g.until ? "tanpa batas" : g.until > Date.now() ? "berlaku sampai " + new Date(g.until).toLocaleDateString("id-ID", { day: "numeric", month: "short" }) : "kedaluwarsa");
  const trusted = () => cfg().trusted || [];
  const isGroup = (id) => String(id || "").startsWith("g:");
  const groupOf = (id) => groups().find((g) => "g:" + g.id === id);
  const peerName = (id) => (isGroup(id) ? (groupOf(id) || {}).name || chats()[id]?.name || "Grup" : peers.find((p) => p.id === id)?.name || chats()[id]?.name || "Perangkat");
  const online = (id) => peers.some((p) => p.id === id);
  const peerLabel = (id) => (isGroup(id) ? (groupOf(id) || {}).name || "Grup" : null);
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

  /* ---------------- Halaman utama ---------------- */

  function render() {
    const v = view();
    if (!v) return;
    if (page) return renderCurrent();
    setOpen(null);
    const c = cfg();
    v.innerHTML = `<header class="vh"><h1>Berbagi</h1><span class="vh-meta">${c.enabled ? "Wi-Fi / LAN yang sama" : "Nonaktif"}</span></header>`;
    const body = el("div", "tool-body");
    v.append(body);

    if (!c.enabled) {
      body.innerHTML = `<div class="ln-hero"><div class="ln-radar"><i></i><i></i><i></i><span class="ln-me">📡</span></div>
        <b>Kirim file, buka folder, dan mengobrol antar komputer</b>
        <p>Bekerja langsung lewat Wi-Fi atau kabel LAN yang sama, tanpa internet dan tanpa server. Komputer lain juga perlu DeckCraft dengan fitur ini aktif.</p></div>`;
      const opts = el("div", "opts");
      const name = el("input", "txt");
      name.value = c.name || (info && info.name) || "";
      name.maxLength = 40;
      name.placeholder = "Nama komputer ini";
      name.addEventListener("change", () => setCfg({ name: name.value.trim() }));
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
      body.append(el("p", "ln-note", "🔒 Gunakan di jaringan yang Anda percaya (rumah / kantor). File masuk selalu ditanyakan dulu, dan folder Anda hanya bisa dibuka setelah Anda izinkan. Bila Windows menanyakan izin jaringan, pilih <b>Izinkan</b>."));
      return;
    }

    // perangkat di sekitar
    const sub = el("div", "sub-head", `<span>Perangkat di jaringan ini</span><span class="ln-mine" title="Nama komputer ini">${esc((info && info.name) || c.name || "")}${info && info.ip ? " · " + esc(info.ip) : ""}</span>`);
    body.append(sub);
    const grid = el("div", "ln-grid");
    const unread = Store.get("lanUnread", {});
    const known = Object.entries(chats()).filter(([id]) => !online(id));
    for (const p of peers) grid.append(peerTile(p.id, p.name, true, unread[p.id]));
    if (!peers.length) {
      grid.innerHTML = `<div class="ln-search"><div class="ln-radar sm"><i></i><i></i><i></i></div><span>Mencari komputer lain…<small>Pastikan DeckCraft terbuka di komputer itu dan fitur Berbagi aktif, di Wi-Fi yang sama.</small></span></div>`;
    }
    body.append(grid);
    if (known.length) {
      body.append(el("div", "sub-head", "<span>Riwayat obrolan</span>"));
      const g2 = el("div", "ln-grid");
      for (const [id, ch] of known) g2.append(peerTile(id, ch.name, false, unread[id]));
      body.append(g2);
    }

    // grup jaringan: anggota saling berbagi tanpa tanya-tanya lagi
    const gh = el("div", "sub-head", "<span>Grup</span>");
    const gnew = el("button", "add-more", "+ Grup baru");
    gnew.addEventListener("click", () => editGroup(null));
    gh.append(gnew);
    body.append(gh);
    const gg = el("div", "ln-grid");
    for (const g of groups()) {
      const t = el("button", "ln-peer");
      const on = (g.members || []).filter((m) => online(m.id)).length;
      t.innerHTML = `${avatar("g" + g.id, g.name)}<span class="ln-pn">${esc(g.name)}</span><span class="ln-ps">${(g.members || []).length} anggota · ${on} terhubung${g.until ? " · " + gUntilLabel(g) : ""}</span>`;
      t.addEventListener("click", () => openPeer("g:" + g.id));
      gg.append(t);
    }
    if (!groups().length) gg.innerHTML = `<div class="ln-empty">Belum ada grup. Anggota grup bisa saling kirim file & pesan, dan file dari sesama anggota diterima otomatis.</div>`;
    body.append(gg);

    // folder yang dibagikan
    body.append(el("div", "sub-head", "<span>Folder yang saya bagikan</span>"));
    const shares = c.shares || [];
    const box = el("div", "flist");
    if (!shares.length) box.append(el("div", "ln-empty", "Belum ada. Folder yang dibagikan bisa dibuka (hanya baca) oleh komputer lain setelah Anda izinkan."));
    shares.forEach((s, i) => {
      const r = el("div", "fl-row");
      r.innerHTML = `<span class="fl-ic">📁</span><span class="fl-t"><b>${esc(s.name)}</b><small title="${esc(s.path)}">${esc(s.path)}</small></span>`;
      const rm = el("button", "ib", '<svg viewBox="0 0 24 24"><path d="M7 7l10 10M17 7L7 17"/></svg>');
      rm.title = "Berhenti membagikan";
      rm.addEventListener("click", () => setCfg({ shares: shares.filter((_, k) => k !== i) }));
      const acts = el("span", "fl-a");
      acts.append(rm);
      r.append(acts);
      box.append(r);
    });
    body.append(box);
    const add = el("button", "add-more", "+ Bagikan folder");
    add.addEventListener("click", async () => {
      const picked = (await withDialog(() => invoke("pick_items", { kind: "folder" }))) || [];
      if (!picked.length) return;
      const cur = cfg().shares || [];
      const names = new Set(cur.map((x) => x.name));
      for (const p of picked) {
        if (cur.some((x) => x.path === p.path)) continue;
        let n = p.name;
        let k = 2;
        while (names.has(n)) n = `${p.name} (${k++})`;
        names.add(n);
        cur.push({ name: n, path: p.path });
      }
      setCfg({ shares: cur });
    });
    body.append(add);

    // perangkat yang selalu diizinkan
    const always = c.always || [];
    if (always.length) {
      body.append(el("div", "sub-head", "<span>Selalu diizinkan membuka folder</span>"));
      const ab = el("div", "flist");
      always.forEach((a) => {
        const r = el("div", "fl-row");
        r.innerHTML = `${avatar(a.id, a.name, 28)}<span class="fl-t"><b>${esc(a.name || a.id)}</b></span>`;
        const rm = el("button", "add-more danger-link", "Cabut");
        rm.addEventListener("click", () => {
          invoke("lan_forget", { id: a.id });
          setCfg({ always: always.filter((x) => x.id !== a.id) });
        });
        r.append(rm);
        ab.append(r);
      });
      body.append(ab);
    }

    if (trusted().length) {
      body.append(el("div", "sub-head", "<span>File dari perangkat ini diterima otomatis</span>"));
      const tb = el("div", "flist");
      trusted().forEach((a) => {
        const r = el("div", "fl-row");
        r.innerHTML = `${avatar(a.id, a.name, 28)}<span class="fl-t"><b>${esc(a.name || a.id)}</b></span>`;
        const rm = el("button", "add-more danger-link", "Cabut");
        rm.addEventListener("click", () => setCfg({ trusted: trusted().filter((x) => x.id !== a.id) }));
        r.append(rm);
        tb.append(r);
      });
      body.append(tb);
    }

    const foot = el("div", "ln-foot");
    const nameBtn = el("button", "add-more", "Ganti nama komputer");
    nameBtn.addEventListener("click", () => {
      const n = prompt("Nama yang terlihat di komputer lain:", (info && info.name) || "");
      if (n && n.trim()) setCfg({ name: n.trim().slice(0, 40) });
    });
    const off = el("button", "add-more danger-link", "Matikan berbagi");
    off.addEventListener("click", () => setCfg({ enabled: false }));
    foot.append(nameBtn, off);
    body.append(foot);
  }

  function peerTile(id, name, isOnline, unread) {
    const last = (chats()[id]?.msgs || []).slice(-1)[0];
    const t = el("button", "ln-peer" + (isOnline ? "" : " off"));
    t.innerHTML = `${avatar(id, name)}<span class="ln-pn">${esc(name)}</span><span class="ln-ps">${isOnline ? (last ? esc(last.kind === "file" ? "📎 File" : last.text).slice(0, 40) : "Terhubung") : "Tidak terhubung"}</span>${unread ? `<b class="ln-badge">${unread}</b>` : ""}${isOnline ? '<i class="ln-on"></i>' : ""}`;
    t.addEventListener("click", () => openPeer(id));
    return t;
  }

  function openPeer(id, t) {
    page = id;
    tab = t || "chat";
    nav = { share: "", path: "" };
    render();
  }

  /* ---------------- Halaman perangkat: obrolan & folder ---------------- */

  function renderCurrent() {
    return isGroup(page) ? renderGroup() : renderPeer();
  }

  function renderPeer() {
    const v = view();
    const id = page;
    const name = peerName(id);
    const on = online(id);
    v.innerHTML = "";
    const head = el("header", "vh ln-head");
    head.innerHTML = `<button class="ln-back" title="Kembali">‹</button>${avatar(id, name, 32)}<span class="ln-ht"><b>${esc(name)}</b><small class="${on ? "ok" : ""}">${on ? "Terhubung" : "Tidak terhubung"}</small></span>`;
    head.querySelector(".ln-back").addEventListener("click", () => {
      page = null;
      render();
    });
    v.append(head);
    const seg = el("div", "seg ln-tabs", `<button data-t="chat" class="${tab === "chat" ? "on" : ""}">Obrolan</button><button data-t="folder" class="${tab === "folder" ? "on" : ""}">Folder bersamanya</button>`);
    seg.querySelectorAll("button").forEach((b) =>
      b.addEventListener("click", () => {
        tab = b.dataset.t;
        renderPeer();
      })
    );
    v.append(seg);
    const isT = trusted().some((x) => x.id === id) || groups().some((g) => gTrusts(g, id));
    const tr = el("label", "ln-trust", `<input type="checkbox" ${isT ? "checked" : ""} ${groups().some((g) => gTrusts(g, id)) ? "disabled" : ""}> <span>Terima file dari ${esc(name)} tanpa bertanya${groups().some((g) => gTrusts(g, id)) ? " (anggota grup)" : ""}</span>`);
    tr.querySelector("input").addEventListener("change", (e) => {
      const rest = trusted().filter((x) => x.id !== id);
      setCfg({ trusted: e.target.checked ? [...rest, { id, name }] : rest });
    });
    v.append(tr);
    if (tab === "chat") renderChat(v, id, on);
    else renderFolder(v, id, on);
  }

  /* ---------------- Grup ---------------- */

  function editGroup(g) {
    const known = new Map();
    for (const p of peers) known.set(p.id, p.name);
    for (const [id, ch] of Object.entries(chats())) if (!isGroup(id)) known.set(id, known.get(id) || ch.name);
    for (const m of (g && g.members) || []) known.set(m.id, known.get(m.id) || m.name);
    const bg = el("div", "ln-sheet");
    const rows = [...known].map(([id, n]) => `<label class="chk"><input type="checkbox" value="${esc(id)}" data-n="${esc(n)}" ${g && (g.members || []).some((m) => m.id === id) ? "checked" : ""}> ${esc(n)}${online(id) ? "" : " <small>(tidak terhubung)</small>"}<select class="mrole" data-r="${esc(id)}" title="Peran"><option value="anggota">Anggota</option><option value="tamu" ${g && (g.members || []).some((m) => m.id === id && m.role === "tamu") ? "selected" : ""}>Tamu (file tetap ditanya)</option></select></label>`).join("");
    bg.innerHTML = `<div class="box"><h4>${g ? "Ubah grup" : "Grup baru"}</h4><div class="f"><label>Nama grup</label><input class="txt" id="lg-name" maxlength="40" value="${esc((g && g.name) || "")}" placeholder="mis. Tim Proyek"></div><div class="f"><label>Masa berlaku grup</label><select class="txt" id="lg-until"><option value="0">Tanpa batas</option><option value="1">1 hari</option><option value="7">7 hari</option><option value="30">30 hari</option>${g && g.until ? `<option value="keep" selected>${gUntilLabel(g)} (biarkan)</option>` : ""}</select></div><div class="grp">Anggota</div><div class="ln-members">${rows || '<p class="desc">Belum ada perangkat. Nyalakan Berbagi di komputer lain dulu.</p>'}</div><p class="desc">Sesama anggota boleh saling kirim file & pesan. File dari anggota diterima tanpa bertanya. Anggota juga perlu membuat grup yang sama di komputernya.</p><div class="acts" style="margin-bottom:0">${g ? '<button class="pill danger" data-x="del">Hapus</button>' : ""}<button class="pill" data-x="no">Batal</button><button class="pill pri" data-x="ok">Simpan</button></div></div>`;
    document.body.append(bg);
    bg.addEventListener("click", (e) => {
      const x = e.target.dataset && e.target.dataset.x;
      if (e.target === bg || x === "no") return bg.remove();
      if (x === "del" && g) {
        setCfg({ groups: groups().filter((q) => q.id !== g.id) });
        bg.remove();
        if (page === "g:" + g.id) page = null;
        return render();
      }
      if (x === "ok") {
        const name = bg.querySelector("#lg-name").value.trim().slice(0, 40);
        if (!name) return toast("Beri nama grup dulu");
        const members = [...bg.querySelectorAll("input[type=checkbox]:checked")].map((i) => {
          const r = bg.querySelector(`select[data-r="${CSS.escape(i.value)}"]`);
          return { id: i.value, name: i.dataset.n, ...(r && r.value === "tamu" ? { role: "tamu" } : {}) };
        });
        const uv = bg.querySelector("#lg-until").value;
        const until = uv === "keep" ? g.until : Number(uv) ? Date.now() + Number(uv) * 86400e3 : 0;
        if (!members.length) return toast("Pilih minimal satu anggota");
        const list = groups().filter((q) => !g || q.id !== g.id);
        list.push({ id: g ? g.id : uid(), name, members, ...(until ? { until } : {}) });
        setCfg({ groups: list });
        bg.remove();
        render();
      }
    });
  }

  function renderGroup() {
    const v = view();
    const id = page;
    const g = groupOf(id);
    if (!g) {
      page = null;
      return render();
    }
    const live = (g.members || []).filter((m) => online(m.id));
    v.innerHTML = "";
    const head = el("header", "vh ln-head");
    head.innerHTML = `<button class="ln-back" title="Kembali">‹</button>${avatar("g" + g.id, g.name, 32)}<span class="ln-ht"><b>${esc(g.name)}</b><small class="${live.length ? "ok" : ""}">${(g.members || []).length} anggota · ${live.length} terhubung</small></span><button class="ln-gedit" title="Ubah grup">⚙</button>`;
    head.querySelector(".ln-back").addEventListener("click", () => {
      page = null;
      render();
    });
    head.querySelector(".ln-gedit").addEventListener("click", () => editGroup(g));
    v.append(head);
    const list = el("div", "ln-chat");
    const msgs = chats()[id]?.msgs || [];
    list.innerHTML = msgs.length ? msgs.map((m) => (m.from && !m.me ? `<div class="ln-from">${esc(m.from)}</div>` : "") + msgHtml(m)).join("") : `<div class="ln-empty center">Belum ada pesan di grup ini.<br>Pesan dan file dikirim ke semua anggota yang terhubung.</div>`;
    list.addEventListener("click", (e) => {
      const o = e.target.closest("[data-open]");
      const r = e.target.closest("[data-reveal]");
      if (o) invoke("open_item", { path: o.dataset.open });
      if (r) invoke("reveal_item", { path: r.dataset.reveal });
    });
    v.append(list);
    requestAnimationFrame(() => (list.scrollTop = list.scrollHeight));
    const form = el("form", "ln-compose");
    form.innerHTML = `<button type="button" class="ln-attach" title="Kirim file ke semua anggota">📎</button><input placeholder="${live.length ? "Tulis pesan ke grup…" : "Tidak ada anggota yang terhubung"}" maxlength="2000" ${live.length ? "" : "disabled"} /><button type="submit" class="ln-send" title="Kirim">➤</button>`;
    const input = form.querySelector("input");
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      const text = input.value.trim();
      if (!text) return;
      input.value = "";
      const msg = { id: uid(), me: true, text, at: Date.now() };
      push(id, msg);
      let fail = 0;
      for (const m of live) {
        try {
          await invoke("lan_chat", { peer: m.id, text, group: { id: g.id, name: g.name } });
        } catch (_) {
          fail++;
        }
      }
      if (fail === live.length) update(id, msg.id, { failed: true });
      input.focus();
    });
    form.querySelector(".ln-attach").addEventListener("click", async () => {
      if (!live.length) return toast("Tidak ada anggota yang terhubung");
      const paths = (await withDialog(() => invoke("pick_files", { kind: "any", multiple: true }))) || [];
      if (paths.length) sendGroupFiles(g, paths);
    });
    v.append(form);
    setOpen(id);
    markRead(id);
  }

  async function sendGroupFiles(g, paths) {
    let meta = [];
    try {
      meta = await invoke("file_meta", { paths });
    } catch (_) {}
    const files = paths.map((p, i) => ({ name: p.split(/[\\/]/).pop(), size: (meta && meta[i] && meta[i].size) || 0 }));
    for (const m of (g.members || []).filter((x) => online(x.id))) {
      const tid = uid();
      push("g:" + g.id, { id: uid(), tid, me: true, kind: "file", files, total: files.reduce((a, f) => a + f.size, 0), state: "waiting", at: Date.now(), from: "→ " + m.name });
      invoke("lan_send", { peer: m.id, paths, tid }).catch((e) => {
        const all = chats();
        const mm = all["g:" + g.id]?.msgs.find((x) => x.tid === tid);
        if (mm) Object.assign(mm, { state: "failed", error: String(e) });
        Store.set("lanChats", all);
      });
    }
  }

  function msgHtml(m) {
    const time = new Date(m.at).toLocaleTimeString("id-ID", { hour: "2-digit", minute: "2-digit" }).replace(":", ".");
    if (m.kind !== "file") return `<div class="ln-msg ${m.me ? "me" : ""}"><div class="ln-bub">${esc(m.text).replace(/\n/g, "<br>")}</div><span class="ln-time">${time}${m.failed ? " · gagal terkirim" : ""}</span></div>`;
    const files = m.files || [];
    const p = live.get(m.tid);
    const states = {
      offer: "Menunggu Anda menerima (lihat pemberitahuan di bar)",
      waiting: "Menunggu diterima…",
      sending: "Mengirim…",
      receiving: "Menerima…",
      sent: "✓ Terkirim",
      received: "✓ Diterima · Downloads › Slide Bar",
      declined: "Ditolak penerima",
      rejected: "Anda tolak",
      failed: "Gagal" + (m.error ? ": " + m.error : ""),
    };
    const busy = ["waiting", "sending", "receiving"].includes(m.state);
    const pct = p && p.total ? Math.round((p.done / p.total) * 100) : 0;
    return `<div class="ln-msg ${m.me ? "me" : ""}" data-tid="${esc(m.tid || "")}"><div class="ln-bub ln-file">
      <div class="lf-top"><span class="lf-ic">📎</span><span class="lf-names">${files.slice(0, 3).map((f) => `<b>${esc(f.name)}</b>`).join("")}${files.length > 3 ? `<small>+${files.length - 3} file lainnya</small>` : ""}</span></div>
      <div class="lf-meta">${files.length} file · ${fmtBytes(m.total || files.reduce((a, f) => a + (f.size || 0), 0))}</div>
      ${busy ? `<div class="lf-bar"><i style="width:${pct}%"></i></div>` : ""}
      <div class="lf-st ${m.state}">${states[m.state] || ""}${busy && pct ? " " + pct + "%" : ""}</div>
      ${m.state === "received" && m.paths && m.paths.length ? `<div class="lf-acts"><button data-open="${esc(m.paths[0])}">${m.paths.length === 1 ? "Buka" : "Buka file pertama"}</button><button data-reveal="${esc(m.paths[0])}">Tampilkan di folder</button></div>` : ""}
    </div><span class="ln-time">${time}</span></div>`;
  }

  function renderChat(v, id, on) {
    const list = el("div", "ln-chat");
    const msgs = chats()[id]?.msgs || [];
    if (!msgs.length) list.innerHTML = `<div class="ln-empty center">Belum ada pesan.<br>Ketik pesan, atau seret file ke sini untuk mengirim.</div>`;
    else list.innerHTML = msgs.map(msgHtml).join("");
    list.addEventListener("click", (e) => {
      const o = e.target.closest("[data-open]");
      const r = e.target.closest("[data-reveal]");
      if (o) invoke("open_item", { path: o.dataset.open });
      if (r) invoke("reveal_item", { path: r.dataset.reveal });
    });
    v.append(list);
    requestAnimationFrame(() => (list.scrollTop = list.scrollHeight));
    const form = el("form", "ln-compose");
    form.innerHTML = `<button type="button" class="ln-attach" title="Kirim file">📎</button><input placeholder="${on ? "Tulis pesan…" : "Perangkat tidak terhubung"}" maxlength="2000" ${on ? "" : "disabled"} /><button class="ln-send" title="Kirim" ${on ? "" : "disabled"}><svg viewBox="0 0 24 24"><path d="M12 19V5M6 11l6-6 6 6"/></svg></button>`;
    const input = form.querySelector("input");
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      const text = input.value.trim();
      if (!text) return;
      input.value = "";
      const msg = { id: uid(), me: true, text, at: Date.now() };
      push(id, msg);
      try {
        await invoke("lan_chat", { peer: id, text });
      } catch (err) {
        update(id, msg.id, { failed: true });
        toast(String(err));
      }
      input.focus();
    });
    form.querySelector(".ln-attach").addEventListener("click", async () => {
      if (!online(id)) return toast("Perangkat sedang tidak terhubung");
      const paths = (await withDialog(() => invoke("pick_files", { kind: "any", multiple: true }))) || [];
      if (paths.length) sendFiles(id, paths);
    });
    v.append(form);
    setOpen(id);
    markRead(id);
    if (on) setTimeout(() => input.focus(), 80);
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

  /* Folder bersama milik perangkat lain */
  async function renderFolder(v, id, on) {
    const box = el("div", "ln-folder");
    v.append(box);
    if (!on) {
      box.innerHTML = `<div class="ln-empty center">Perangkat sedang tidak terhubung.</div>`;
      return;
    }
    const crumbs = el("div", "ln-crumbs");
    const parts = nav.path ? nav.path.split("/") : [];
    crumbs.innerHTML = `<button data-i="-1">Folder bersama</button>${nav.share ? `<span>›</span><button data-i="0">${esc(nav.share)}</button>` : ""}${parts.map((p, i) => `<span>›</span><button data-i="${i + 1}">${esc(p)}</button>`).join("")}`;
    crumbs.querySelectorAll("button").forEach((b) =>
      b.addEventListener("click", () => {
        const i = Number(b.dataset.i);
        if (i < 0) nav = { share: "", path: "" };
        else nav.path = parts.slice(0, i).join("/");
        renderPeer();
      })
    );
    box.append(crumbs);
    const list = el("div", "flist ln-files");
    list.innerHTML = `<div class="ln-empty"><span class="ln-spin"></span> Membuka… <small>Bila ini pertama kali, pemilik komputer perlu mengizinkan dulu.</small></div>`;
    box.append(list);
    const want = JSON.stringify([id, nav]);
    let r;
    try {
      r = await invoke("lan_list", { peer: id, share: nav.share, path: nav.path });
    } catch (e) {
      if (JSON.stringify([page, nav]) === want) list.innerHTML = `<div class="ln-empty">${esc(String(e))}</div>`;
      return;
    }
    if (JSON.stringify([page, nav]) !== want || tab !== "folder") return;
    list.replaceChildren();
    if (!nav.share) {
      const shares = r.shares || [];
      if (!shares.length) list.innerHTML = `<div class="ln-empty">${esc(peerName(id))} belum membagikan folder apa pun.</div>`;
      for (const s of shares) {
        const row = el("button", "fl-row ln-row", `<span class="fl-ic">📁</span><span class="fl-t"><b>${esc(s)}</b><small>Folder bersama</small></span><span class="ln-chev">›</span>`);
        row.addEventListener("click", () => {
          nav = { share: s, path: "" };
          renderPeer();
        });
        list.append(row);
      }
      return;
    }
    const entries = r.entries || [];
    if (!entries.length) list.innerHTML = `<div class="ln-empty">Folder kosong.</div>`;
    for (const e of entries) {
      const rel = (nav.path ? nav.path + "/" : "") + e.name;
      if (e.dir) {
        const row = el("button", "fl-row ln-row", `<span class="fl-ic">📁</span><span class="fl-t"><b>${esc(e.name)}</b></span><span class="ln-chev">›</span>`);
        row.addEventListener("click", () => {
          nav.path = rel;
          renderPeer();
        });
        list.append(row);
        continue;
      }
      const row = el("div", "fl-row", `<span class="fl-ic">📄</span><span class="fl-t"><b title="${esc(e.name)}">${esc(e.name)}</b><small>${fmtBytes(e.size)}</small></span>`);
      const btn = el("button", "ln-dl", "Unduh");
      btn.addEventListener("click", () => {
        if (btn.dataset.path) return invoke("open_item", { path: btn.dataset.path });
        const tid = uid();
        btn.dataset.tid = tid;
        btn.disabled = true;
        btn.textContent = "0%";
        invoke("lan_download", { peer: id, share: nav.share, path: rel, tid });
      });
      row.append(btn);
      list.append(row);
    }
  }

  /* ---------------- Peristiwa ---------------- */

  listen("lan-peers", (list) => {
    peers = list || [];
    if (visible()) render();
  });
  listen("lan-progress", (p) => {
    live.set(p.tid, p);
    const pct = p.total ? Math.round((p.done / p.total) * 100) : 0;
    const dl = $(`.ln-dl[data-tid="${CSS.escape(p.tid)}"]`);
    if (dl) dl.textContent = pct + "%";
    const box = $(`.ln-msg[data-tid="${CSS.escape(p.tid)}"]`);
    if (box) {
      let bar = box.querySelector(".lf-bar i");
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
  Store.on("lanChats", () => {
    if (!visible()) return;
    if (page && (tab === "chat" || isGroup(page))) {
      const list = $(".ln-chat");
      const atBottom = list && list.scrollHeight - list.scrollTop - list.clientHeight < 60;
      renderCurrent();
      const nl = $(".ln-chat");
      if (nl && !atBottom && list) nl.scrollTop = list.scrollTop;
      markRead(page);
    } else if (!page) render();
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
