"use strict";
/* =========================================================
   DeckCraft — Perawatan laptop
   Penyimpanan · Aplikasi startup · Aplikasi berat
   ========================================================= */

const CareTool = (() => {
  const { Store, invoke, listen, esc, $, $$, el, toast } = SB;
  const fmt = (b) => (b >= 1e9 ? (b / 1e9).toFixed(1).replace(".", SB.DEC) + " GB" : b >= 1e6 ? Math.round(b / 1e6) + " MB" : Math.max(0, Math.round((b || 0) / 1e3)) + " KB");
  const base = (p) => String(p).split(/[\\/]/).pop();
  const dirOf = (p) => String(p).slice(0, Math.max(String(p).lastIndexOf("\\"), String(p).lastIndexOf("/")));
  const ago = (ms) => {
    const d = Math.round((Date.now() - ms) / 864e5);
    return d > 60 ? Math.round(d / 30) + " bulan lalu" : d + " hari lalu";
  };
  const view = () => $('.view[data-view="care"]');
  const visible = () => view() && view().classList.contains("on");

  let tab = "disk";
  let scan = null; // hasil pindai
  let sel = new Set(); // kunci yang dipilih: "c:<path>", "bin", "f:<path>"
  let scanning = false;
  let stageText = "";
  let disks = [];
  let freedMsg = "";
  let appsTimer = 0;
  const icons = new Map();

  function icon(path, fallback = "📄") {
    const k = String(path || "");
    if (!k) return `<span class="cr-ph">${fallback}</span>`;
    if (icons.get(k)) return `<img src="${icons.get(k)}" alt="" />`;
    if (!icons.has(k)) {
      icons.set(k, null);
      invoke("file_icon", { path: k })
        .then((u) => {
          if (!u) return;
          icons.set(k, u);
          $$(`[data-ic="${CSS.escape(k)}"]`).forEach((n) => (n.innerHTML = `<img src="${u}" alt="" />`));
        })
        .catch(() => {});
    }
    return `<span class="cr-ph">${fallback}</span>`;
  }

  /* ---------------- Kerangka ---------------- */

  function render() {
    const v = view();
    if (!v) return;
    clearInterval(appsTimer);
    v.innerHTML = `<header class="vh"><h1>Perawatan</h1><span class="vh-meta">Laptop lebih lega & ringan</span></header>`;
    const seg = el("div", "seg cr-tabs", `<button data-t="disk">Penyimpanan</button><button data-t="startup">Startup</button><button data-t="apps">Aplikasi berat</button>`);
    seg.querySelectorAll("button").forEach((b) => {
      b.classList.toggle("on", b.dataset.t === tab);
      b.addEventListener("click", () => {
        tab = b.dataset.t;
        render();
      });
    });
    v.append(seg);
    const body = el("div", "tool-body cr-body");
    v.append(body);
    if (tab === "disk") renderDisk(body);
    else if (tab === "startup") renderStartup(body);
    else renderApps(body);
  }

  /* ---------------- Penyimpanan ---------------- */

  async function loadDisks() {
    try {
      disks = (await invoke("care_disks")) || [];
    } catch (_) {
      disks = [];
    }
  }

  function diskCard() {
    const box = el("div", "cr-disks");
    for (const d of disks.slice(0, 3)) {
      const used = d.total - d.free;
      const pct = d.total ? Math.round((used / d.total) * 100) : 0;
      const r = el("div", "cr-disk" + (pct >= 90 ? " full" : pct >= 75 ? " warn" : ""));
      r.innerHTML = `<div class="cd-top"><b>${esc(d.mount.replace(/\\$/, ""))} ${esc(d.name && d.name !== d.mount ? d.name : "")}</b><span>${fmt(d.free)} kosong dari ${fmt(d.total)}</span></div><div class="cd-bar"><i style="width:${pct}%"></i></div>`;
      box.append(r);
    }
    return box;
  }

  function cats() {
    if (!scan) return [];
    const out = [];
    const cacheSize = scan.caches.reduce((a, c) => a + c.size, 0);
    if (cacheSize) out.push({ id: "cache", icon: "🧹", title: "File sementara & cache", note: "Dihapus permanen — aman, aplikasi membuatnya ulang sendiri", items: scan.caches.map((c) => ({ key: "c:" + c.path, name: c.name, sub: `${c.count.toLocaleString(SB.locale())} file`, size: c.size })) });
    if (scan.recycle && scan.recycle.size > 0) out.push({ id: "bin", icon: "🗑️", title: "Recycle Bin", note: `${scan.recycle.count} item · dikosongkan permanen`, items: [{ key: "bin", name: "Isi Recycle Bin", sub: `${scan.recycle.count} item`, size: scan.recycle.size }], single: true });
    if (scan.downloads && scan.downloads.files.length) out.push({ id: "dl", icon: "⬇️", title: "Downloads lama (> 3 bulan)", note: "Dipindah ke Recycle Bin — masih bisa dipulihkan", personal: true, items: scan.downloads.files.map((f) => ({ key: "f:" + f.path, name: base(f.path), sub: ago(f.modified), size: f.size, path: f.path })) });
    if (scan.big && scan.big.length) out.push({ id: "big", icon: "📦", title: "File besar (> 200 MB)", note: "Periksa dulu — dipindah ke Recycle Bin", personal: true, items: scan.big.map((f) => ({ key: "f:" + f.path, name: base(f.path), sub: dirOf(f.path), size: f.size, path: f.path })) });
    if (scan.dupes && scan.dupes.groups.length) {
      const items = [];
      scan.dupes.groups.forEach((g, gi) =>
        g.files.forEach((p, i) => items.push({ key: "f:" + p, name: base(p), sub: dirOf(p), size: g.size, path: p, group: gi, keep: i === 0 }))
      );
      out.push({ id: "dup", icon: "👯", title: "File kembar", note: "Satu salinan disimpan, sisanya ke Recycle Bin", personal: true, items, dupes: true, wasted: scan.dupes.wasted });
    }
    return out;
  }
  const catSize = (c) => (c.dupes ? c.wasted : c.items.reduce((a, x) => a + x.size, 0));
  const selSize = () => {
    let n = 0;
    const seen = new Set();
    for (const c of cats()) for (const it of c.items) if (sel.has(it.key) && !seen.has(it.key)) (seen.add(it.key), (n += it.size));
    return n;
  };

  async function startScan() {
    scanning = true;
    stageText = "Memulai…";
    freedMsg = "";
    render();
    try {
      scan = await invoke("care_scan");
      sel = new Set();
      // otomatis dipilih: yang aman saja (cache & Recycle Bin)
      for (const c of cats()) if (!c.personal) c.items.forEach((it) => sel.add(it.key));
    } catch (e) {
      toast(String(e));
    }
    scanning = false;
    await loadDisks();
    if (visible() && tab === "disk") render();
  }

  async function renderDisk(body) {
    if (!disks.length) await loadDisks();
    body.append(diskCard());
    if (freedMsg) body.append(el("div", "res", `<div class="res-h"><span class="res-ok">✓</span><b>${esc(freedMsg)}</b></div>`));
    if (scanning) {
      body.append(el("div", "cr-scan", `<span class="ln-spin"></span><span><b>Memindai…</b><small id="cr-stage">${esc(stageText)}</small></span>`));
      return;
    }
    if (!scan) {
      body.append(el("p", "tool-desc", "Cari tahu apa yang memenuhi disk: file sementara, cache aplikasi, Recycle Bin, isi Downloads yang sudah lama, file besar, dan file kembar. Tidak ada yang dihapus sebelum Anda memilih dan menyetujuinya."));
      const b = el("button", "act-btn", '<span class="act-lbl">Pindai sekarang</span>');
      b.addEventListener("click", startScan);
      body.append(b);
      return;
    }
    const list = cats();
    if (!list.length) body.append(el("div", "ln-empty center", "Bersih! Tidak ada yang perlu dibersihkan."));
    for (const c of list) body.append(catCard(c));
    const again = el("button", "add-more", "↻ Pindai ulang");
    again.addEventListener("click", startScan);
    body.append(again);
    const n = selSize();
    const act = el("div", "act");
    const btn = el("button", "act-btn", `<span class="act-lbl">${n ? "Bersihkan " + fmt(n) : "Pilih yang mau dibersihkan"}</span>`);
    btn.disabled = !n;
    btn.addEventListener("click", confirmClean);
    act.append(btn);
    body.append(act);
  }

  function catCard(c) {
    const card = el("div", "cr-cat");
    const keys = c.items.filter((it) => !it.keep).map((it) => it.key);
    const on = keys.filter((k) => sel.has(k)).length;
    const head = el("div", "cr-head");
    head.innerHTML = `<input type="checkbox" class="cr-chk" ${on === keys.length && on ? "checked" : ""} /><span class="cr-ic">${c.icon}</span><span class="cr-t"><b>${esc(c.title)}</b><small>${esc(c.note)}</small></span><span class="cr-sz">${fmt(catSize(c))}</span>${c.single ? "" : '<button class="cr-more" title="Lihat isi">›</button>'}`;
    const chk = head.querySelector(".cr-chk");
    chk.indeterminate = on > 0 && on < keys.length;
    chk.addEventListener("change", () => {
      keys.forEach((k) => (chk.checked ? sel.add(k) : sel.delete(k)));
      render();
    });
    card.append(head);
    if (!c.single) {
      const list = el("div", "cr-list" + (openCats.has(c.id) ? " open" : ""));
      const more = head.querySelector(".cr-more");
      more.classList.toggle("open", openCats.has(c.id));
      more.addEventListener("click", () => {
        openCats.has(c.id) ? openCats.delete(c.id) : openCats.add(c.id);
        render();
      });
      if (openCats.has(c.id)) {
        let lastGroup = -1;
        for (const it of c.items.slice(0, 120)) {
          if (c.dupes && it.group !== lastGroup) {
            lastGroup = it.group;
            list.append(el("div", "cr-group", `Salinan identik · ${fmt(it.size)} masing-masing`));
          }
          const r = el("label", "cr-item" + (it.keep ? " keep" : ""));
          r.innerHTML = `<input type="checkbox" ${sel.has(it.key) ? "checked" : ""} ${it.keep ? "disabled" : ""} /><span class="cr-it"><b title="${esc(it.path || it.name)}">${esc(it.name)}</b><small>${esc(it.keep ? "Disimpan · " + it.sub : it.sub)}</small></span><span class="cr-sz">${fmt(it.size)}</span>`;
          r.querySelector("input").addEventListener("change", (e) => {
            e.target.checked ? sel.add(it.key) : sel.delete(it.key);
            render();
          });
          if (it.path) {
            const show = el("button", "cr-show", "Tampilkan");
            show.addEventListener("click", (e) => {
              e.preventDefault();
              invoke("reveal_item", { path: it.path });
            });
            r.append(show);
          }
          list.append(r);
        }
        if (c.items.length > 120) list.append(el("div", "cr-group", `+${c.items.length - 120} lainnya`));
      }
      card.append(list);
    }
    return card;
  }
  const openCats = new Set();

  function confirmClean() {
    const list = cats();
    const cacheDirs = [];
    let cacheSize = 0;
    let bin = false;
    const files = [];
    let fileSize = 0;
    for (const c of list)
      for (const it of c.items) {
        if (!sel.has(it.key)) continue;
        if (it.key.startsWith("c:")) (cacheDirs.push(it.key.slice(2)), (cacheSize += it.size));
        else if (it.key === "bin") bin = true;
        else if (it.key.startsWith("f:") && !files.includes(it.path)) (files.push(it.path), (fileSize += it.size));
      }
    const sheet = el("div", "cr-sheet");
    sheet.innerHTML = `<div class="cr-box"><b>Bersihkan sekarang?</b><ul>
      ${cacheSize ? `<li>Hapus permanen file sementara & cache: <b>${fmt(cacheSize)}</b><small>Aman — dibuat ulang otomatis. File yang sedang dipakai dilewati.</small></li>` : ""}
      ${bin ? `<li>Kosongkan Recycle Bin: <b>${fmt(scan.recycle.size)}</b><small>Permanen. Windows akan meminta konfirmasi sekali lagi.</small></li>` : ""}
      ${files.length ? `<li>Pindahkan ${files.length} file pribadi ke Recycle Bin: <b>${fmt(fileSize)}</b><small>Masih bisa dipulihkan dari Recycle Bin.</small></li>` : ""}
    </ul><div class="cr-btns"><button class="pill-btn">Batal</button><button class="pill-btn primary">Ya, bersihkan</button></div></div>`;
    sheet.querySelector(".pill-btn").addEventListener("click", () => sheet.remove());
    sheet.querySelector(".primary").addEventListener("click", async () => {
      sheet.remove();
      await runClean(cacheDirs, bin, files);
    });
    document.body.append(sheet);
  }

  async function runClean(cacheDirs, bin, files) {
    const freeBefore = disks.reduce((a, d) => a + d.free, 0);
    scanning = true;
    stageText = "Membersihkan…";
    render();
    const errors = [];
    try {
      // Recycle Bin dikosongkan DULU, supaya file pribadi yang baru dipindah tidak ikut terhapus permanen.
      if (bin) await invoke("dock_recycle_empty").catch(() => errors.push("Recycle Bin tidak dikosongkan"));
      if (cacheDirs.length) await invoke("care_clean_dirs", { paths: cacheDirs });
      if (files.length) await invoke("care_recycle", { paths: files }).catch((e) => errors.push(String(e)));
    } catch (e) {
      errors.push(String(e));
    }
    await loadDisks();
    const gained = Math.max(0, disks.reduce((a, d) => a + d.free, 0) - freeBefore);
    freedMsg = gained > 1e6 ? `Ruang kosong bertambah ${fmt(gained)}` : "Selesai dibersihkan";
    if (errors.length) toast(errors[0]);
    scanning = false;
    scan = null;
    sel = new Set();
    render();
  }

  listen("care-progress", (p) => {
    stageText = p.stage;
    const s = $("#cr-stage");
    if (s) s.textContent = p.stage;
  });

  /* ---------------- Startup ---------------- */

  async function renderStartup(body) {
    body.append(el("p", "tool-desc", "Aplikasi yang ikut menyala setiap Windows hidup. Mematikannya membuat laptop lebih cepat siap dan RAM lebih lega. Aplikasinya tidak dihapus dan tetap bisa dibuka seperti biasa."));
    const box = el("div", "flist");
    box.innerHTML = `<div class="ln-empty"><span class="ln-spin"></span> Memuat…</div>`;
    body.append(box);
    let list = [];
    try {
      list = (await invoke("care_startup")) || [];
    } catch (e) {
      box.innerHTML = `<div class="ln-empty">${esc(String(e))}</div>`;
      return;
    }
    if (tab !== "startup") return;
    box.replaceChildren();
    if (!list.length) box.append(el("div", "ln-empty", "Tidak ada aplikasi yang ikut menyala."));
    const on = list.filter((x) => x.enabled).length;
    body.insertBefore(el("div", "cr-sum", `<b>${on}</b> dari ${list.length} aplikasi ikut menyala saat Windows hidup`), box);
    for (const it of list) {
      const r = el("div", "fl-row cr-st" + (it.enabled ? "" : " off"));
      r.innerHTML = `<span class="fl-ic" data-ic="${esc(it.path)}">${icon(it.path, "⚙️")}</span><span class="fl-t"><b>${esc(it.name)}</b><small>${it.running ? "Sedang memakai " + fmt(it.running) + " RAM" : it.enabled ? "Tidak sedang berjalan" : "Tidak ikut menyala"}${it.admin ? " · perlu hak admin" : ""}</small></span>`;
      const sw = el("input", "switch");
      sw.type = "checkbox";
      sw.checked = it.enabled;
      sw.disabled = it.admin;
      if (it.admin) sw.title = "Untuk semua pengguna — atur lewat Task Manager › Startup (perlu admin)";
      sw.addEventListener("change", async () => {
        try {
          await invoke("care_startup_set", { id: it.id, enabled: sw.checked });
          it.enabled = sw.checked;
          r.classList.toggle("off", !sw.checked);
          r.querySelector("small").textContent = sw.checked ? (it.running ? "Sedang memakai " + fmt(it.running) + " RAM" : "Akan ikut menyala") : "Tidak ikut menyala (mulai nyala Windows berikutnya)";
        } catch (e) {
          sw.checked = !sw.checked;
          toast(String(e));
        }
      });
      r.append(sw);
      box.append(r);
    }
  }

  /* ---------------- Aplikasi berat ---------------- */

  async function renderApps(body) {
    const head = el("div", "cr-ram");
    const box = el("div", "flist cr-apps");
    box.innerHTML = `<div class="ln-empty"><span class="ln-spin"></span> Mengukur…</div>`;
    body.append(head, box, el("p", "ln-note", "“Tutup” sama seperti menekan ✕ — aplikasi masih bisa menanyakan untuk menyimpan. Proses Windows tidak bisa ditutup dari sini."));
    const draw = async () => {
      if (!visible() || tab !== "apps") return clearInterval(appsTimer);
      let d;
      try {
        d = await invoke("care_apps");
      } catch (e) {
        box.innerHTML = `<div class="ln-empty">${esc(String(e))}</div>`;
        return;
      }
      const pct = d.total ? Math.round((d.used / d.total) * 100) : 0;
      head.className = "cr-ram" + (pct >= 90 ? " full" : pct >= 75 ? " warn" : "");
      head.innerHTML = `<div class="cd-top"><b>RAM terpakai ${pct}%</b><span>${fmt(d.used)} dari ${fmt(d.total)}</span></div><div class="cd-bar"><i style="width:${pct}%"></i></div>`;
      const top = d.apps[0] ? d.apps[0].mem : 1;
      box.replaceChildren();
      for (const a of d.apps) {
        const r = el("div", "fl-row cr-app" + (a.system ? " sys" : ""));
        const share = d.total ? Math.round((a.mem / d.total) * 100) : 0;
        r.innerHTML = `<span class="fl-ic" data-ic="${esc(a.exe)}">${icon(a.exe, a.system ? "🪟" : "📦")}</span><span class="fl-t"><b>${esc(a.name)}</b><small>${fmt(a.mem)} · ${share}% RAM${a.cpu >= 0.5 ? " · CPU " + a.cpu.toFixed(1).replace(".", SB.DEC) + "%" : ""}${a.count > 1 ? " · " + a.count + " proses" : ""}</small><i class="cr-mb"><i style="width:${Math.max(3, (a.mem / top) * 100)}%"></i></i></span>`;
        if (a.own) r.append(el("span", "cr-tag", "DeckCraft"));
        else if (a.system) r.append(el("span", "cr-tag", "Windows"));
        else {
          const close = el("button", "ln-dl", "Tutup");
          close.addEventListener("click", async () => {
            try {
              const res = await invoke("care_close", { pids: a.pids, force: false });
              if (res && res.closed === 0) {
                // tidak punya jendela: tawarkan hentikan paksa
                if (confirm(`${a.name} berjalan di latar belakang (tanpa jendela).\n\nHentikan paksa? Pekerjaan yang belum disimpan di aplikasi itu bisa hilang.`)) await invoke("care_close", { pids: a.pids, force: true });
              } else toast(`${a.name} diminta menutup`);
              setTimeout(draw, 1200);
            } catch (e) {
              toast(String(e));
            }
          });
          close.addEventListener("contextmenu", async (e) => {
            e.preventDefault();
            if (!confirm(`Paksa tutup ${a.name}?\n\nPekerjaan yang belum disimpan akan hilang.`)) return;
            try {
              await invoke("care_close", { pids: a.pids, force: true });
              setTimeout(draw, 800);
            } catch (err) {
              toast(String(err));
            }
          });
          close.title = "Tutup (klik kanan: paksa tutup)";
          r.append(close);
        }
        box.append(r);
      }
    };
    await draw();
    clearInterval(appsTimer);
    appsTimer = setInterval(draw, 3000);
  }

  Store.on("careTab", (t) => {
    if (t && t.tab) {
      tab = t.tab;
      if (visible()) render();
    }
  });

  return {
    show() {
      const req = Store.get("careTab", null);
      if (req && req.tab && Date.now() - req.at < 5000) {
        tab = req.tab;
        Store.set("careTab", null);
      }
      render();
    },
  };
})();
