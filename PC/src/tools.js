"use strict";
/* =========================================================
   DeckCraft — alat dokumen di panel:
   PDF · Gambar · Ganti nama massal · QR · Kalender
   ========================================================= */

const DocTools = (() => {
  const { Store, invoke, listen, settings, uid, esc, $, $$, el, toast, DEMO, T } = SB;
  const fmtSize = (b) => (b >= 1e6 ? (b / 1e6).toFixed(1).replace(".", SB.DEC) + " MB" : Math.max(1, Math.round(b / 1e3)) + " KB");
  const base = (p) => p.split(/[\\/]/).pop();
  const dirOf = (p) => p.slice(0, Math.max(p.lastIndexOf("\\"), p.lastIndexOf("/")));
  const extOf = (p) => (base(p).includes(".") ? base(p).split(".").pop().toLowerCase() : "");
  const stemOf = (p) => base(p).replace(/\.[^.]+$/, "");
  const ICONS = {
    up: '<svg viewBox="0 0 24 24"><path d="M6 15l6-6 6 6"/></svg>',
    down: '<svg viewBox="0 0 24 24"><path d="M6 9l6 6 6-6"/></svg>',
    x: '<svg viewBox="0 0 24 24"><path d="M7 7l10 10M17 7L7 17"/></svg>',
    rot: '<svg viewBox="0 0 24 24"><path d="M20 12a8 8 0 1 1-2.3-5.6M20 4v4h-4"/></svg>',
    left: '<svg viewBox="0 0 24 24"><path d="M15 6l-6 6 6 6"/></svg>',
    right: '<svg viewBox="0 0 24 24"><path d="M9 6l6 6-6 6"/></svg>',
    file: '<svg viewBox="0 0 32 32"><path d="M8 3.5h11l7 7v17a1.5 1.5 0 0 1-1.5 1.5h-16A1.5 1.5 0 0 1 7 27.5V5A1.5 1.5 0 0 1 8 3.5z" fill="#fff" stroke="#c7c7cc"/><rect x="9" y="17" width="14" height="7" rx="1.5" fill="#e53935"/><text x="16" y="22.6" font-size="5.6" font-weight="700" text-anchor="middle" fill="#fff" font-family="Segoe UI,Arial">PDF</text></svg>',
  };

  /* ---------- Kerangka bersama: area seret, daftar file, tombol aksi, progres, hasil ---------- */
  let keep = () => {};
  function setKeepOpen(fn) {
    keep = fn;
  }
  async function pick(kind, multiple) {
    keep(true);
    try {
      return (await invoke("pick_files", { kind, multiple })) || [];
    } finally {
      setTimeout(() => keep(false), 400);
    }
  }
  function dropZone(label, hint, onPick) {
    const z = el("button", "dz", `<svg viewBox="0 0 24 24"><path d="M12 15V4M7.5 8.5L12 4l4.5 4.5"/><path d="M4 14v4.5A1.5 1.5 0 0 0 5.5 20h13a1.5 1.5 0 0 0 1.5-1.5V14"/></svg><b>${label}</b><span>${hint}</span>`);
    z.addEventListener("click", onPick);
    return z;
  }
  let job = null;
  listen("job-progress", (p) => {
    if (!job) return;
    const pct = p.total ? Math.round((p.done / p.total) * 100) : 0;
    job.bar.style.width = Math.max(4, pct) + "%";
    if (p.total > 1) job.label.textContent = `${job.text} ${Math.min(p.done + 1, p.total)}/${p.total}`;
  });
  /** Tombol aksi utama dengan progres; `run` mengembalikan hasil Rust. */
  function actionButton(text, run, onDone) {
    const wrap = el("div", "act");
    const b = el("button", "act-btn", `<span class="act-lbl">${esc(text)}</span><i class="act-bar"></i>`);
    wrap.append(b);
    b.addEventListener("click", async () => {
      if (b.classList.contains("busy")) return;
      b.classList.add("busy");
      job = { bar: b.querySelector(".act-bar"), label: b.querySelector(".act-lbl"), text: "Memproses…" };
      job.label.textContent = "Memproses…";
      job.bar.style.width = "4%";
      try {
        const res = await run();
        if (res === undefined) return;
        job.bar.style.width = "100%";
        onDone && onDone(res);
      } catch (e) {
        toast(String(e && e.message ? e.message : e).slice(0, 140));
      } finally {
        setTimeout(() => {
          b.classList.remove("busy");
          job = null;
          b.querySelector(".act-bar").style.width = "0";
          b.querySelector(".act-lbl").textContent = text;
        }, 350);
      }
    });
    return { wrap, button: b, setText: (t) => ((text = t), (b.querySelector(".act-lbl").textContent = t)) };
  }
  /** Kartu hasil: daftar file + tombol Buka / Tampilkan di folder */
  function resultCard(box, res, extra) {
    const files = (res.files || []).map((f) => (typeof f === "string" ? f : f.path));
    const card = el("div", "res");
    const first = files[0] || res.folder;
    card.innerHTML = `<div class="res-h"><span class="res-ok">✓</span><b>Selesai</b>${extra ? `<span class="res-x">${extra}</span>` : ""}</div>
      <div class="res-files">${files.slice(0, 4).map((f) => `<div title="${esc(f)}">${esc(base(f))}</div>`).join("")}${files.length > 4 ? `<div class="more">+${files.length - 4} file lainnya</div>` : ""}</div>
      <div class="res-acts"><button data-a="open">${files.length === 1 ? "Buka" : "Buka folder"}</button><button data-a="reveal">Tampilkan di folder</button></div>`;
    card.querySelector('[data-a="open"]').addEventListener("click", () => invoke("open_item", { path: files.length === 1 ? files[0] : res.folder || dirOf(first) }).catch(() => toast("Tidak bisa dibuka")));
    card.querySelector('[data-a="reveal"]').addEventListener("click", () => invoke("reveal_item", { path: first }).catch(() => {}));
    box.querySelectorAll(".res").forEach((r) => r.remove());
    box.append(card);
    card.scrollIntoView({ behavior: "smooth", block: "nearest" });
  }
  function seg(items, value, onChange, cls = "") {
    const s = el("div", "seg mini " + cls);
    for (const [v, label] of items) {
      const b = el("button", v === value ? "on" : "", esc(label));
      b.addEventListener("click", () => {
        s.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b));
        onChange(v);
      });
      s.append(b);
    }
    return s;
  }
  function row(label, control, hint) {
    const r = el("div", "opt");
    r.append(el("span", "opt-l", esc(label) + (hint ? `<small>${esc(hint)}</small>` : "")), control);
    return r;
  }
  function thumbInto(node, path, size = 96) {
    invoke("file_thumb", { path, size })
      .then((u) => {
        if (!u) return;
        const img = new Image();
        img.src = u;
        img.onload = () => node.replaceChildren(img);
      })
      .catch(() => {});
  }
  /** Daftar file yang bisa diurutkan (naik/turun) & dihapus. */
  function fileList(files, meta, onChange, opts = {}) {
    const box = el("div", "flist");
    files.forEach((f, i) => {
      const r = el("div", "fl-row");
      const ic = el("span", "fl-ic", opts.thumbs ? "" : ICONS.file);
      if (opts.thumbs) thumbInto(ic, f, 64);
      const m = meta[f] || {};
      const info = m.error ? `<span class="err">${esc(m.error)}</span>` : [m.pages ? `${m.pages} hal` : "", m.w ? `${m.w}×${m.h}` : "", m.size ? fmtSize(m.size) : ""].filter(Boolean).join(" · ");
      r.append(ic, el("span", "fl-t", `<b title="${esc(f)}">${esc(base(f))}</b><small>${info}</small>`));
      const acts = el("span", "fl-a");
      if (opts.reorder && files.length > 1) {
        const up = el("button", "ib", ICONS.up);
        up.disabled = i === 0;
        up.title = "Naikkan";
        up.addEventListener("click", () => {
          [files[i - 1], files[i]] = [files[i], files[i - 1]];
          onChange();
        });
        const dn = el("button", "ib", ICONS.down);
        dn.disabled = i === files.length - 1;
        dn.title = "Turunkan";
        dn.addEventListener("click", () => {
          [files[i + 1], files[i]] = [files[i], files[i + 1]];
          onChange();
        });
        acts.append(up, dn);
      }
      const rm = el("button", "ib", ICONS.x);
      rm.title = "Keluarkan";
      rm.addEventListener("click", () => {
        files.splice(i, 1);
        onChange();
      });
      acts.append(rm);
      r.append(acts);
      box.append(r);
    });
    return box;
  }

  /* =========================================================
     PDF
     ========================================================= */
  const PDF_MODES = [
    ["merge", "Gabung"],
    ["split", "Pisah"],
    ["arrange", "Atur halaman"],
    ["toimg", "PDF → Gambar"],
    ["fromimg", "Gambar → PDF"],
    ["compress", "Kecilkan"],
    ["stamp", "Nomor & tanda"],
    ["office", "Office → PDF"],
  ];
  const pdf = { mode: "merge", files: [], images: [], office: [], meta: {}, opts: {} };

  async function addPdfs(paths) {
    const list = paths.filter((p) => extOf(p) === "pdf");
    if (!list.length) return toast("Pilih file PDF");
    const single = !["merge"].includes(pdf.mode);
    pdf.files = single ? [list[0]] : pdf.files.concat(list.filter((p) => !pdf.files.includes(p)));
    const info = await invoke("pdf_info", { paths: list }).catch(() => []);
    for (const i of info || []) pdf.meta[i.path] = i;
    if (pdf.mode === "arrange") pdf.pages = null;
    renderPdf();
  }
  async function addImages(paths) {
    const list = paths.filter((p) => ["jpg", "jpeg", "png", "webp", "bmp", "gif", "tif", "tiff"].includes(extOf(p)));
    if (!list.length) return toast("Pilih file gambar (JPG/PNG/WebP…)");
    pdf.images = pdf.images.concat(list.filter((p) => !pdf.images.includes(p)));
    const info = await invoke("image_info", { paths: list }).catch(() => []);
    for (const i of info || []) pdf.meta[i.path] = i;
    renderPdf();
  }
  async function addOffice(paths) {
    const ok = paths.filter((p) => ["doc", "docx", "rtf", "odt", "xls", "xlsx", "csv", "ods", "ppt", "pptx", "odp"].includes(extOf(p)));
    if (!ok.length) return toast("Pilih file Word, Excel, atau PowerPoint");
    pdf.office = pdf.office.concat(ok.filter((p) => !pdf.office.includes(p)));
    renderPdf();
  }

  function renderPdf() {
    const v = $('.view[data-view="pdf"]');
    v.innerHTML = `<header class="vh"><h1>PDF</h1><span class="vh-meta">Diproses di laptop · tanpa internet</span></header>`;
    const chips = el("div", "chips scroll-x");
    for (const [m, label] of PDF_MODES) {
      const c = el("button", "chip" + (m === pdf.mode ? " on" : ""), label);
      c.addEventListener("click", () => {
        if (pdf.mode === m) return;
        // pindah dari "gabung" ke mode satu-file: pakai file pertama
        if (m !== "merge" && pdf.files.length > 1) pdf.files = [pdf.files[0]];
        pdf.mode = m;
        pdf.pages = null;
        renderPdf();
      });
      chips.append(c);
    }
    v.append(chips);
    requestAnimationFrame(() => {
      const on = chips.querySelector(".on");
      if (on) on.scrollIntoView({ inline: "center", block: "nearest" });
    });
    const body = el("div", "tool-body");
    v.append(body);
    const m = pdf.mode;
    const desc = {
      merge: "Gabungkan beberapa PDF menjadi satu. Atur urutannya dengan tombol ▲▼.",
      split: "Pecah PDF per rentang halaman, atau setiap halaman jadi file sendiri.",
      arrange: "Putar, hapus, dan pindahkan halaman, lalu simpan sebagai PDF baru.",
      toimg: "Ubah setiap halaman menjadi gambar PNG atau JPG.",
      fromimg: "Susun foto atau hasil scan menjadi satu PDF.",
      compress: "Perkecil ukuran PDF supaya mudah dikirim lewat WhatsApp atau email.",
      stamp: "Tambahkan nomor halaman, watermark, dan tanda tangan/stempel.",
      office: "Ubah Word, Excel, atau PowerPoint ke PDF (butuh Microsoft Office).",
    }[m];
    body.append(el("p", "tool-desc", desc));

    if (m === "fromimg") return renderFromImg(body);
    if (m === "office") return renderOffice(body);

    const multi = m === "merge";
    if (!pdf.files.length) {
      body.append(dropZone(multi ? "Pilih atau seret beberapa PDF" : "Pilih atau seret satu PDF", "Klik di sini, atau seret file dari File Explorer ke panel ini", async () => addPdfs(await pick("pdf", multi))));
      return;
    }
    body.append(
      fileList(pdf.files, pdf.meta, renderPdf, { reorder: multi })
    );
    const add = el("button", "add-more", multi ? "+ Tambah PDF" : "Ganti file");
    add.addEventListener("click", async () => addPdfs(await pick("pdf", multi)));
    body.append(add);
    const f = pdf.files[0];
    const pages = (pdf.meta[f] || {}).pages || 0;
    const o = pdf.opts;

    if (m === "merge") {
      const total = pdf.files.reduce((a, p) => a + ((pdf.meta[p] || {}).pages || 0), 0);
      const act = actionButton(pdf.files.length < 2 ? "Tambahkan minimal 2 PDF" : `Gabungkan ${pdf.files.length} PDF (${total} halaman)`, () => (pdf.files.length < 2 ? toast("Tambahkan minimal 2 PDF") : invoke("pdf_merge", { paths: pdf.files })), (r) => resultCard(body, r, r.size ? fmtSize(r.size) : ""));
      body.append(act.wrap);
    }
    if (m === "split") {
      o.splitMode = o.splitMode || "ranges";
      const opts = el("div", "opts");
      const input = el("input", "txt");
      input.placeholder = `mis. 1-3, 5, 8-${pages || 10}`;
      input.value = o.spec || "";
      input.addEventListener("input", () => (o.spec = input.value));
      opts.append(row("Cara memisah", seg([["ranges", "Per rentang"], ["each", "Setiap halaman"]], o.splitMode, (x) => ((o.splitMode = x), renderPdf()))));
      if (o.splitMode === "ranges") opts.append(row("Halaman", input, `Dokumen ini ${pages} halaman. Pisahkan dengan koma.`));
      body.append(opts);
      body.append(actionButton(o.splitMode === "each" ? `Pisah jadi ${pages} file` : "Pisahkan PDF", () => invoke("pdf_split", { path: f, spec: o.spec || "", mode: o.splitMode }), (r) => resultCard(body, r, `${r.files.length} file`)).wrap);
    }
    if (m === "arrange") renderArrange(body, f, pages);
    if (m === "toimg") {
      o.fmt = o.fmt || "png";
      o.dpi = o.dpi || 150;
      o.which = o.which || "all";
      const opts = el("div", "opts");
      opts.append(row("Format", seg([["png", "PNG"], ["jpg", "JPG"]], o.fmt, (x) => (o.fmt = x))));
      opts.append(row("Kualitas", seg([[96, "Layar"], [150, "Cetak"], [300, "Tinggi"]], o.dpi, (x) => (o.dpi = x)), "96 / 150 / 300 dpi"));
      const input = el("input", "txt");
      input.placeholder = "Semua halaman (atau mis. 1-3, 6)";
      input.value = o.range || "";
      input.addEventListener("input", () => (o.range = input.value));
      opts.append(row("Halaman", input));
      body.append(opts);
      body.append(
        actionButton("Ubah ke gambar", () => {
          let list = [];
          if ((o.range || "").trim()) {
            try {
              list = parseRanges(o.range, pages).map((n) => n - 1);
            } catch (e) {
              toast(e.message);
              return undefined;
            }
          }
          return invoke("pdf_to_images", { path: f, pages: list, format: o.fmt, dpi: o.dpi });
        }, (r) => resultCard(body, r, `${r.files.length} gambar`)).wrap
      );
    }
    if (m === "compress") {
      o.level = o.level || "sedang";
      o.cmode = o.cmode || "level";
      o.targetKb = o.targetKb || 1024;
      const opts = el("div", "opts");
      opts.append(row("Cara", seg([["level", "Tingkat"], ["target", "Target ukuran"]], o.cmode, (x) => ((o.cmode = x), renderPdf()))));
      if (o.cmode === "target") {
        const chips = el("div", "chips");
        for (const [kb, label] of [[200, "200 KB"], [500, "500 KB"], [1024, "1 MB"], [2048, "2 MB"], [5120, "5 MB"]]) {
          const c = el("button", "chip" + (o.targetKb === kb ? " on" : ""), label);
          c.addEventListener("click", () => ((o.targetKb = kb), renderPdf()));
          chips.append(c);
        }
        opts.append(row("Maksimal", chips, "Untuk syarat unggah pendaftaran / email"));
        body.append(opts);
        body.append(
          actionButton(`Kecilkan sampai ≤ ${o.targetKb >= 1024 ? o.targetKb / 1024 + " MB" : o.targetKb + " KB"}`, () => invoke("pdf_fit", { path: f, maxBytes: o.targetKb * 1024 }), (r) => {
            resultCard(body, r, `${fmtSize(r.before)} → ${fmtSize(r.after)}`);
            if (!r.reached) toast("Sudah dikecilkan semaksimal mungkin, tapi belum di bawah target — isinya kebanyakan teks/vektor");
          }).wrap
        );
        return;
      }
      opts.append(row("Tingkat", seg([["ringan", "Ringan"], ["sedang", "Sedang"], ["kuat", "Kuat"]], o.level, (x) => (o.level = x)), "Makin kuat, makin kecil (gambar sedikit buram)"));
      body.append(opts);
      body.append(
        actionButton("Kecilkan PDF", () => invoke("pdf_compress", { path: f, level: o.level }), (r) => {
          const saved = r.before ? Math.round((1 - r.after / r.before) * 100) : 0;
          resultCard(body, r, `${fmtSize(r.before)} → ${fmtSize(r.after)}${saved > 0 ? ` · hemat ${saved}%` : ""}`);
          if (saved <= 0) toast("PDF ini sudah kecil — isinya kebanyakan teks/vektor");
        }).wrap
      );
    }
    if (m === "stamp") renderStamp(body, f, pages);
  }

  function parseRanges(spec, total) {
    const out = [];
    for (const part of spec.split(/[,;]/)) {
      const p = part.trim();
      if (!p) continue;
      const mm = p.match(/^(\d*)\s*-\s*(\d*)$/);
      const [a, b] = mm ? [Number(mm[1] || 1), Number(mm[2] || total)] : [Number(p), Number(p)];
      if (!a || !b || a > b || b > total) throw new Error(`Halaman "${p}" di luar 1–${total}`);
      for (let i = a; i <= b; i++) out.push(i);
    }
    if (!out.length) throw new Error("Tulis nomor halaman, mis. 1-3, 5");
    return out;
  }

  /* ---- Atur halaman (thumbnail) ---- */
  function renderArrange(body, f, pages) {
    if (!pdf.pages || pdf.pagesFor !== f) {
      pdf.pages = Array.from({ length: pages }, (_, i) => ({ page: i + 1, rotate: 0, key: uid() }));
      pdf.pagesFor = f;
      pdf.thumbs = {};
    }
    const grid = el("div", "pgrid");
    const draw = () => {
      grid.replaceChildren();
      pdf.pages.forEach((pg, i) => {
        const c = el("div", "pg");
        c.dataset.key = pg.key;
        const im = el("div", "pg-im");
        im.style.transform = `rotate(${pg.rotate}deg)`;
        if (pdf.thumbs[pg.page]) im.innerHTML = `<img src="${pdf.thumbs[pg.page]}" alt="" />`;
        else im.innerHTML = `<span class="pg-load"></span>`;
        const bar = el("div", "pg-bar");
        const mk = (ic, title, fn) => {
          const b = el("button", "", ic);
          b.title = title;
          b.addEventListener("click", fn);
          return b;
        };
        bar.append(
          mk(ICONS.left, "Geser ke kiri", () => i > 0 && (([pdf.pages[i - 1], pdf.pages[i]] = [pdf.pages[i], pdf.pages[i - 1]]), SB.flip(grid, draw))),
          mk(ICONS.rot, "Putar 90°", () => ((pg.rotate = (pg.rotate + 90) % 360), (im.style.transform = `rotate(${pg.rotate}deg)`))),
          mk(ICONS.x, "Hapus halaman", () => (pdf.pages.splice(i, 1), SB.flip(grid, draw), upd())),
          mk(ICONS.right, "Geser ke kanan", () => i < pdf.pages.length - 1 && (([pdf.pages[i + 1], pdf.pages[i]] = [pdf.pages[i], pdf.pages[i + 1]]), SB.flip(grid, draw)))
        );
        c.append(im, el("span", "pg-n", String(pg.page)), bar);
        grid.append(c);
      });
    };
    draw();
    body.append(grid);
    const act = actionButton("", () => (pdf.pages.length ? invoke("pdf_arrange", { path: f, pages: pdf.pages.map((p) => ({ page: p.page, rotate: p.rotate })) }) : (toast("Semua halaman terhapus"), undefined)), (r) => resultCard(body, r, `${r.pages} halaman`));
    const upd = () => act.setText(`Simpan susunan (${pdf.pages.length} dari ${pages} halaman)`);
    upd();
    const reset = el("button", "add-more", "↺ Kembalikan susunan awal");
    reset.addEventListener("click", () => ((pdf.pages = null), renderPdf()));
    body.append(reset, act.wrap);
    // muat pratinjau bertahap (6 halaman sekali panggil)
    (async () => {
      const need = Array.from({ length: pages }, (_, i) => i + 1).filter((n) => !pdf.thumbs[n]);
      for (let i = 0; i < need.length; i += 6) {
        if (pdf.pagesFor !== f || pdf.mode !== "arrange") return;
        try {
          const res = await invoke("pdf_thumbs", { path: f, pages: need.slice(i, i + 6).map((n) => n - 1), width: 150 });
          for (const t of res || []) pdf.thumbs[t.page + 1] = t.url;
          grid.querySelectorAll(".pg").forEach((c, idx) => {
            const pg = pdf.pages[idx];
            if (pg && pdf.thumbs[pg.page] && !c.querySelector("img")) c.querySelector(".pg-im").innerHTML = `<img src="${pdf.thumbs[pg.page]}" alt="" />`;
          });
        } catch (e) {
          grid.querySelectorAll(".pg-load").forEach((x) => (x.outerHTML = "<span class='pg-ph'>📄</span>"));
          return;
        }
      }
    })();
  }

  /* ---- Nomor halaman, watermark, tanda tangan ---- */
  function renderStamp(body, f, pages) {
    const o = pdf.opts;
    o.numbers ??= true;
    o.numberPos ||= "bottom-center";
    o.numberFormat ||= "n";
    o.wm ??= "";
    o.wmOpacity ??= 15;
    o.imgPages ||= "last";
    o.imgPos ||= "bottom-right";
    o.imgW ??= 40;
    const opts = el("div", "opts");
    const sw = (checked, fn) => {
      const c = el("input", "switch sm");
      c.type = "checkbox";
      c.checked = checked;
      c.addEventListener("change", () => fn(c.checked));
      return c;
    };
    opts.append(row("Nomor halaman", sw(o.numbers, (x) => ((o.numbers = x), renderPdf()))));
    if (o.numbers) {
      opts.append(row("Posisi", seg([["bottom-center", "Bawah tengah"], ["bottom-right", "Bawah kanan"], ["top-right", "Atas kanan"]], o.numberPos, (x) => (o.numberPos = x))));
      opts.append(row("Format", seg([["n", "1"], ["n/total", `1 / ${pages}`], ["Halaman n", "Halaman 1"]], o.numberFormat, (x) => (o.numberFormat = x))));
    }
    const wm = el("input", "txt");
    wm.placeholder = "mis. DRAFT, RAHASIA, nama institut";
    wm.value = o.wm;
    wm.maxLength = 40;
    wm.addEventListener("input", () => (o.wm = wm.value));
    opts.append(row("Watermark", wm, "Kosongkan bila tidak perlu"));
    const op = el("input", "rng");
    op.type = "range";
    op.min = 5;
    op.max = 60;
    op.value = o.wmOpacity;
    op.addEventListener("input", () => (o.wmOpacity = Number(op.value)));
    opts.append(row("Ketebalan watermark", op));
    const imgBtn = el("button", "pill-btn", o.img ? "Ganti gambar" : "Pilih gambar…");
    imgBtn.addEventListener("click", async () => {
      const p = await pick("image", false);
      if (p[0]) {
        o.img = p[0];
        renderPdf();
      }
    });
    const imgRow = row("Tanda tangan / stempel", imgBtn, o.img ? base(o.img) : "PNG transparan paling bagus");
    if (o.img) {
      const rm = el("button", "ib", ICONS.x);
      rm.title = "Hapus";
      rm.addEventListener("click", () => ((o.img = null), renderPdf()));
      imgRow.append(rm);
    }
    opts.append(imgRow);
    if (o.img) {
      opts.append(row("Di halaman", seg([["first", "Pertama"], ["last", "Terakhir"], ["all", "Semua"]], o.imgPages, (x) => (o.imgPages = x))));
      opts.append(row("Posisi", seg([["bottom-left", "Kiri bawah"], ["bottom-center", "Tengah"], ["bottom-right", "Kanan bawah"]], o.imgPos, (x) => (o.imgPos = x))));
      const w = el("input", "rng");
      w.type = "range";
      w.min = 15;
      w.max = 120;
      w.value = o.imgW;
      const lbl = row(`Lebar ${o.imgW} mm`, w);
      w.addEventListener("input", () => ((o.imgW = Number(w.value)), (lbl.querySelector(".opt-l").textContent = `Lebar ${o.imgW} mm`)));
      opts.append(lbl);
    }
    body.append(opts);
    body.append(
      actionButton("Terapkan ke PDF", () =>
        invoke("pdf_stamp", {
          path: f,
          opts: {
            numbers: o.numbers,
            number_pos: o.numberPos,
            number_start: 1,
            number_format: o.numberFormat,
            watermark: o.wm,
            watermark_opacity: o.wmOpacity / 100,
            image: o.img || null,
            image_pages: o.imgPages,
            image_pos: o.imgPos,
            image_width_mm: o.imgW,
          },
        }), (r) => resultCard(body, r)).wrap
    );
  }

  /* ---- Gambar → PDF ---- */
  function renderFromImg(body) {
    const o = pdf.opts;
    o.paper ||= "A4";
    o.orient ||= "auto";
    o.margin ??= 10;
    if (!pdf.images.length) {
      body.append(dropZone("Pilih atau seret foto / scan", "JPG, PNG, WebP, BMP, GIF, TIFF", async () => addImages(await pick("image", true))));
      return;
    }
    body.append(fileList(pdf.images, pdf.meta, renderPdf, { reorder: true, thumbs: true }));
    const add = el("button", "add-more", "+ Tambah gambar");
    add.addEventListener("click", async () => addImages(await pick("image", true)));
    body.append(add);
    const opts = el("div", "opts");
    opts.append(row("Kertas", seg([["A4", "A4"], ["F4", "F4"], ["Letter", "Letter"], ["fit", "Pas gambar"]], o.paper, (x) => ((o.paper = x), renderPdf()))));
    if (o.paper !== "fit") {
      opts.append(row("Orientasi", seg([["auto", "Otomatis"], ["portrait", "Tegak"], ["landscape", "Mendatar"]], o.orient, (x) => (o.orient = x))));
      const mg = el("input", "rng");
      mg.type = "range";
      mg.min = 0;
      mg.max = 25;
      mg.value = o.margin;
      const r = row(`Margin ${o.margin} mm`, mg);
      mg.addEventListener("input", () => ((o.margin = Number(mg.value)), (r.querySelector(".opt-l").textContent = `Margin ${o.margin} mm`)));
      opts.append(r);
    }
    const nm = el("input", "txt");
    nm.placeholder = stemOf(pdf.images[0]) + (pdf.images.length > 1 ? " dkk" : "");
    nm.value = o.name || "";
    nm.addEventListener("input", () => (o.name = nm.value));
    opts.append(row("Nama file", nm));
    body.append(opts);
    body.append(actionButton(`Buat PDF (${pdf.images.length} halaman)`, () => invoke("images_to_pdf", { paths: pdf.images, opts: { paper: o.paper, orientation: o.orient, margin_mm: o.margin, name: o.name || null } }), (r) => resultCard(body, r, fmtSize(r.size || 0))).wrap);
  }

  /* ---- Office → PDF ---- */
  function renderOffice(body) {
    if (!pdf.office.length) {
      body.append(dropZone("Pilih atau seret dokumen Office", "Word (.docx), Excel (.xlsx), PowerPoint (.pptx)", async () => addOffice(await pick("office", true))));
      return;
    }
    body.append(fileList(pdf.office, {}, renderPdf));
    const add = el("button", "add-more", "+ Tambah dokumen");
    add.addEventListener("click", async () => addOffice(await pick("office", true)));
    body.append(add);
    body.append(actionButton(`Ubah ${pdf.office.length} dokumen ke PDF`, () => invoke("office_to_pdf", { paths: pdf.office }), (r) => resultCard(body, r, `${r.files.length} PDF`)).wrap);
  }

  /* =========================================================
     GAMBAR
     ========================================================= */
  const img = { files: [], meta: {}, size: "max", maxSide: 1920, percent: 50, format: "jpg", quality: 80, mode: "resize", preset: "foto34", maxKb: 200, fw: 300, fh: 400 };
  const FIT_PRESETS = [
    ["foto34", "Pas foto 3×4", 200, 300, 400],
    ["foto46", "Pas foto 4×6", 300, 400, 600],
    ["scan", "Scan KTP / ijazah", 500, 0, 0],
    ["mb1", "Maks 1 MB", 1024, 0, 0],
    ["custom", "Atur sendiri", 0, 0, 0],
  ];
  async function addImgFiles(paths) {
    const list = paths.filter((p) => ["jpg", "jpeg", "png", "webp", "bmp", "gif", "tif", "tiff"].includes(extOf(p)));
    if (!list.length) return toast("Pilih file gambar");
    img.files = img.files.concat(list.filter((p) => !img.files.includes(p)));
    const info = await invoke("image_info", { paths: list }).catch(() => []);
    for (const i of info || []) img.meta[i.path] = i;
    renderImage();
  }
  function renderImage() {
    const v = $('.view[data-view="image"]');
    v.innerHTML = `<header class="vh"><h1>Gambar</h1><span class="vh-meta">Ubah ukuran · format · pas berkas</span></header>`;
    const body = el("div", "tool-body");
    v.append(body);
    body.append(seg([["resize", "Ubah ukuran & format"], ["fit", "Pas berkas pendaftaran"]], img.mode, (x) => ((img.mode = x), renderImage()), "cr-tabs"));
    body.append(el("p", "tool-desc", img.mode === "fit" ? "Untuk CPNS, beasiswa, lamaran, atau daftar kuliah: foto diperkecil sampai pas di bawah batas ukuran file, dan bisa dipotong ke ukuran pas foto." : "Perkecil foto sekaligus banyak sebelum dikirim, ubah formatnya, dan hapus data lokasi (EXIF) dari foto."));
    if (!img.files.length) {
      body.append(dropZone("Pilih atau seret foto", "Bisa banyak sekaligus · JPG, PNG, WebP, BMP, GIF, TIFF", async () => addImgFiles(await pick("image", true))));
      return;
    }
    const total = img.files.reduce((a, p) => a + ((img.meta[p] || {}).size || 0), 0);
    body.append(el("div", "sum", `${img.files.length} gambar · ${fmtSize(total)}`));
    body.append(fileList(img.files, img.meta, renderImage, { thumbs: true }));
    const add = el("button", "add-more", "+ Tambah gambar");
    add.addEventListener("click", async () => addImgFiles(await pick("image", true)));
    body.append(add);
    if (img.mode === "fit") return renderFit(body);
    const opts = el("div", "opts");
    opts.append(row("Ukuran", seg([["none", "Tetap"], ["max", "Sisi terpanjang"], ["percent", "Persen"]], img.size, (x) => ((img.size = x), renderImage()))));
    if (img.size === "max") opts.append(row("Maksimal", seg([[1080, "1080 px"], [1600, "1600 px"], [1920, "1920 px"], [2560, "2560 px"]], img.maxSide, (x) => (img.maxSide = x)), "Cocok untuk WhatsApp/email: 1600–1920"));
    if (img.size === "percent") {
      const r = el("input", "rng");
      r.type = "range";
      r.min = 10;
      r.max = 90;
      r.step = 5;
      r.value = img.percent;
      const rr = row(`Skala ${img.percent}%`, r);
      r.addEventListener("input", () => ((img.percent = Number(r.value)), (rr.querySelector(".opt-l").textContent = `Skala ${img.percent}%`)));
      opts.append(rr);
    }
    opts.append(row("Format", seg([["same", "Sama"], ["jpg", "JPG"], ["png", "PNG"], ["webp", "WebP"]], img.format, (x) => ((img.format = x), renderImage()))));
    if (img.format === "jpg" || img.format === "same") {
      const q = el("input", "rng");
      q.type = "range";
      q.min = 40;
      q.max = 95;
      q.step = 5;
      q.value = img.quality;
      const qr = row(`Kualitas JPG ${img.quality}%`, q, "80% sudah sangat bagus untuk dikirim");
      q.addEventListener("input", () => ((img.quality = Number(q.value)), (qr.querySelector(".opt-l").firstChild.textContent = `Kualitas JPG ${img.quality}%`)));
      opts.append(qr);
    }
    body.append(opts);
    body.append(
      actionButton(`Proses ${img.files.length} gambar`, () =>
        invoke("image_process", { paths: img.files, opts: { max_side: img.size === "max" ? img.maxSide : null, percent: img.size === "percent" ? img.percent : null, format: img.format, quality: img.quality } }), (r) => {
          const saved = r.before ? Math.round((1 - r.after / r.before) * 100) : 0;
          resultCard(body, r, `${fmtSize(r.before)} → ${fmtSize(r.after)}${saved > 0 ? ` · hemat ${saved}%` : ""}`);
        }).wrap
    );
  }

  function renderFit(body) {
    const opts = el("div", "opts");
    const chips = el("div", "chips");
    for (const [id, label, kb, w, h] of FIT_PRESETS) {
      const c = el("button", "chip" + (img.preset === id ? " on" : ""), esc(label) + (kb ? ` <small>≤${kb >= 1024 ? kb / 1024 + " MB" : kb + " KB"}</small>` : ""));
      c.addEventListener("click", () => {
        img.preset = id;
        if (kb) Object.assign(img, { maxKb: kb, fw: w, fh: h });
        renderImage();
      });
      chips.append(c);
    }
    opts.append(chips);
    if (img.preset === "custom") {
      const kb = el("input", "txt short");
      kb.type = "number";
      kb.min = 20;
      kb.value = img.maxKb;
      kb.addEventListener("input", () => (img.maxKb = Math.max(20, Number(kb.value) || 200)));
      opts.append(row("Maks ukuran file (KB)", kb));
      const w = el("input", "txt short");
      const h = el("input", "txt short");
      w.type = h.type = "number";
      w.placeholder = "lebar";
      h.placeholder = "tinggi";
      w.value = img.fw || "";
      h.value = img.fh || "";
      w.addEventListener("input", () => (img.fw = Number(w.value) || 0));
      h.addEventListener("input", () => (img.fh = Number(h.value) || 0));
      const wh = el("span", "rc-wh");
      wh.append(w, el("span", "", "×"), h);
      opts.append(row("Ukuran tepat (px)", wh, "Kosongkan bila tidak perlu dipotong"));
    } else {
      opts.append(el("div", "rc-hint", img.fw ? `Dipotong dari tengah ke ${img.fw}×${img.fh} px, ukuran file ≤ ${img.maxKb} KB` : `Ukuran file ≤ ${img.maxKb >= 1024 ? img.maxKb / 1024 + " MB" : img.maxKb + " KB"}, gambar diperkecil seperlunya`));
    }
    body.append(opts);
    body.append(
      actionButton(`Pas-kan ${img.files.length} gambar`, () => invoke("image_fit", { paths: img.files, opts: { max_kb: img.maxKb, width: img.fw || null, height: img.fh || null } }), (r) => {
        const miss = (r.files || []).filter((f) => !f.reached).length;
        resultCard(body, r, (r.files || []).map((f) => fmtSize(f.size)).slice(0, 3).join(", ") + (miss ? " · ada yang belum tercapai" : ""));
      }).wrap
    );
  }

  /* =========================================================
     GANTI NAMA MASSAL
     ========================================================= */
  const rn = { files: [], meta: {}, mode: "number", base: "", start: 1, digits: 3, find: "", repl: "", prefix: "", suffix: "", caseMode: "title", sort: "name", undo: null };
  async function addRenameFiles(paths) {
    if (!paths.length) return;
    rn.files = rn.files.concat(paths.filter((p) => !rn.files.includes(p)));
    const info = await invoke("file_meta", { paths }).catch(() => []);
    for (const i of info || []) rn.meta[i.path] = i;
    if (!rn.base) rn.base = "File";
    renderRename();
  }
  function sortedFiles() {
    const arr = [...rn.files];
    if (rn.sort === "name") arr.sort((a, b) => base(a).localeCompare(base(b), "id", { numeric: true }));
    if (rn.sort === "date") arr.sort((a, b) => ((rn.meta[a] || {}).modified || 0) - ((rn.meta[b] || {}).modified || 0));
    return arr;
  }
  function newName(p, i) {
    const ext = base(p).includes(".") ? "." + base(p).split(".").pop() : "";
    let stem = stemOf(p);
    if (rn.mode === "number") stem = `${rn.base.trim() || "File"} ${String(rn.start + i).padStart(rn.digits, "0")}`;
    if (rn.mode === "replace" && rn.find) stem = stem.split(rn.find).join(rn.repl);
    if (rn.mode === "affix") stem = rn.prefix + stem + rn.suffix;
    if (rn.mode === "case") stem = rn.caseMode === "upper" ? stem.toUpperCase() : rn.caseMode === "lower" ? stem.toLowerCase() : stem.toLowerCase().replace(/(^|[\s_\-.])(\p{L})/gu, (m, a, b) => a + b.toUpperCase());
    return stem + ext;
  }
  function renderRename() {
    const v = $('.view[data-view="rename"]');
    v.innerHTML = `<header class="vh"><h1>Ganti nama</h1><span class="vh-meta">Banyak file sekaligus</span></header>`;
    const body = el("div", "tool-body");
    v.append(body);
    if (!rn.files.length) {
      body.append(el("p", "tool-desc", "Mis. ubah IMG_2041.jpg, IMG_2042.jpg… menjadi “Foto Proyek 001, 002…” dalam satu klik. Bisa diurungkan."));
      body.append(dropZone("Pilih atau seret file", "Jenis file apa saja", async () => addRenameFiles(await pick("any", true))));
      if (rn.undo) body.append(undoBtn(body));
      return;
    }
    const opts = el("div", "opts");
    opts.append(row("Cara", seg([["number", "Penomoran"], ["replace", "Cari & ganti"], ["affix", "Awalan/akhiran"], ["case", "Huruf"]], rn.mode, (x) => ((rn.mode = x), renderRename()))));
    const inp = (val, ph, fn, w) => {
      const i = el("input", "txt" + (w ? " " + w : ""));
      i.value = val;
      i.placeholder = ph;
      i.addEventListener("input", () => (fn(i.value), preview()));
      return i;
    };
    if (rn.mode === "number") {
      opts.append(row("Nama dasar", inp(rn.base, "mis. Foto Proyek", (x) => (rn.base = x))));
      const st = inp(String(rn.start), "1", (x) => (rn.start = Math.max(0, parseInt(x) || 0)), "short");
      opts.append(row("Mulai dari", st));
      opts.append(row("Digit", seg([[1, "1"], [2, "01"], [3, "001"], [4, "0001"]], rn.digits, (x) => ((rn.digits = x), preview()))));
    }
    if (rn.mode === "replace") {
      opts.append(row("Cari", inp(rn.find, "teks yang dicari", (x) => (rn.find = x))));
      opts.append(row("Ganti dengan", inp(rn.repl, "(kosong = hapus)", (x) => (rn.repl = x))));
    }
    if (rn.mode === "affix") {
      opts.append(row("Awalan", inp(rn.prefix, "mis. 2026-12 ", (x) => (rn.prefix = x))));
      opts.append(row("Akhiran", inp(rn.suffix, "mis.  (revisi)", (x) => (rn.suffix = x))));
    }
    if (rn.mode === "case") opts.append(row("Ubah menjadi", seg([["title", "Judul Kalimat"], ["upper", "BESAR"], ["lower", "kecil"]], rn.caseMode, (x) => ((rn.caseMode = x), preview()))));
    opts.append(row("Urutkan menurut", seg([["name", "Nama"], ["date", "Tanggal"], ["added", "Urutan pilih"]], rn.sort, (x) => ((rn.sort = x), preview()))));
    body.append(opts);
    const pv = el("div", "rn-prev");
    body.append(el("div", "sub-head", `<span>Pratinjau (${rn.files.length} file)</span>`), pv);
    function preview() {
      const files = sortedFiles();
      pv.innerHTML = files
        .map((p, i) => {
          const n = newName(p, i);
          const same = n === base(p);
          return `<div class="rn-row${same ? " same" : ""}"><span class="o" title="${esc(p)}">${esc(base(p))}</span><span class="ar">→</span><span class="n">${esc(n)}</span></div>`;
        })
        .join("");
    }
    preview();
    const bar = el("div", "row-btns");
    const clear = el("button", "add-more", "Kosongkan daftar");
    clear.addEventListener("click", () => ((rn.files = []), renderRename()));
    const add = el("button", "add-more", "+ Tambah file");
    add.addEventListener("click", async () => addRenameFiles(await pick("any", true)));
    bar.append(add, clear);
    body.append(bar);
    body.append(
      actionButton(`Ganti nama ${rn.files.length} file`, () => {
        const pairs = sortedFiles()
          .map((p, i) => ({ from: p, to: dirOf(p) + (p.includes("\\") ? "\\" : "/") + newName(p, i) }))
          .filter((x) => x.from !== x.to);
        if (!pairs.length) return toast("Tidak ada nama yang berubah"), undefined;
        return invoke("rename_files", { pairs });
      }, (r) => {
        rn.undo = r.done;
        rn.files = [];
        toast(`${r.done.length} file berhasil diganti namanya`);
        renderRename();
      }).wrap
    );
    if (rn.undo) body.append(undoBtn(body));
  }
  function undoBtn() {
    const b = el("button", "undo-btn", `↶ Urungkan ganti nama terakhir (${rn.undo.length} file)`);
    b.addEventListener("click", async () => {
      try {
        await invoke("rename_files", { pairs: rn.undo.map((p) => ({ from: p.to, to: p.from })) });
        toast("Nama file dikembalikan");
        rn.undo = null;
        renderRename();
      } catch (e) {
        toast(String(e));
      }
    });
    return b;
  }

  /* =========================================================
     QR
     ========================================================= */
  const qr = { type: "text", text: "https://www.misterx.web.id", wa: "", waMsg: "", ssid: "", pass: "", color: "#1d1d1f" };
  const QR_COLORS = ["#1d1d1f", "#0a84ff", "#e53935", "#2e7d32", "#7b1fa2", "#ef6c00"];
  function qrPayload() {
    if (qr.type === "wa") {
      let n = qr.wa.replace(/\D/g, "");
      if (n.startsWith("0")) n = "62" + n.slice(1);
      return n ? `https://wa.me/${n}${qr.waMsg ? "?text=" + encodeURIComponent(qr.waMsg) : ""}` : "";
    }
    if (qr.type === "wifi") {
      const e = (s) => s.replace(/([\\;,:"])/g, "\\$1");
      return qr.ssid ? `WIFI:T:${qr.pass ? "WPA" : "nopass"};S:${e(qr.ssid)};P:${e(qr.pass)};;` : "";
    }
    return qr.text;
  }
  let qrTimer = 0;
  function renderQr() {
    const v = $('.view[data-view="qr"]');
    v.innerHTML = `<header class="vh"><h1>Kode QR</h1><span class="vh-meta">Arahkan kamera HP</span></header>`;
    const body = el("div", "tool-body");
    v.append(body);
    body.append(seg([["text", "Teks / link"], ["wa", "WhatsApp"], ["wifi", "Wi-Fi"]], qr.type, (x) => ((qr.type = x), renderQr()), "qr-type"));
    const f = el("div", "opts");
    const inp = (val, ph, fn, type) => {
      const i = el(type === "area" ? "textarea" : "input", "txt");
      i.value = val;
      i.placeholder = ph;
      if (type === "pw") i.type = "password";
      i.addEventListener("input", () => {
        fn(i.value);
        clearTimeout(qrTimer);
        qrTimer = setTimeout(drawQr, 120);
      });
      return i;
    };
    if (qr.type === "text") f.append(inp(qr.text, "Tempel link atau ketik teks", (x) => (qr.text = x), "area"));
    if (qr.type === "wa") {
      f.append(row("Nomor WhatsApp", inp(qr.wa, "08xx atau 62xx", (x) => (qr.wa = x))));
      f.append(row("Pesan awal", inp(qr.waMsg, "(opsional)", (x) => (qr.waMsg = x))));
    }
    if (qr.type === "wifi") {
      f.append(row("Nama Wi-Fi", inp(qr.ssid, "SSID", (x) => (qr.ssid = x))));
      f.append(row("Kata sandi", inp(qr.pass, "(kosong bila terbuka)", (x) => (qr.pass = x), "pw")));
    }
    body.append(f);
    const colors = el("div", "qr-colors");
    for (const c of QR_COLORS) {
      const b = el("button", "qr-c" + (c === qr.color ? " on" : ""));
      b.style.background = c;
      b.addEventListener("click", () => {
        qr.color = c;
        colors.querySelectorAll(".qr-c").forEach((x) => x.classList.toggle("on", x === b));
        drawQr();
      });
      colors.append(b);
    }
    const canvas = el("canvas", "qr-cv");
    canvas.width = canvas.height = 600;
    const stage = el("div", "qr-stage");
    stage.append(canvas);
    body.append(stage, colors);
    const btns = el("div", "row-btns");
    const copyB = el("button", "pill-btn primary", "Salin gambar");
    copyB.addEventListener("click", async () => {
      if (!qrPayload()) return toast("Isi dulu teks/link-nya");
      await invoke("copy_png", { dataUrl: canvas.toDataURL("image/png") }).then(() => toast("Gambar QR disalin — tinggal tempel")).catch((e) => toast(String(e)));
    });
    const saveB = el("button", "pill-btn", "Simpan PNG…");
    saveB.addEventListener("click", async () => {
      if (!qrPayload()) return toast("Isi dulu teks/link-nya");
      keep(true);
      try {
        const p = await invoke("save_png", { dataUrl: canvas.toDataURL("image/png"), name: "Kode QR" });
        if (p) toast("Tersimpan: " + base(p));
      } catch (e) {
        toast(String(e));
      } finally {
        setTimeout(() => keep(false), 400);
      }
    });
    btns.append(copyB, saveB);
    body.append(btns);
    drawQr();
  }
  async function drawQr() {
    const canvas = $(".qr-cv");
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    const text = qrPayload();
    ctx.fillStyle = "#fff";
    ctx.fillRect(0, 0, 600, 600);
    if (!text) {
      ctx.fillStyle = "#c7c7cc";
      ctx.font = "600 26px Segoe UI, sans-serif";
      ctx.textAlign = "center";
      ctx.fillText("Isi teks untuk membuat QR", 300, 305);
      return;
    }
    let m;
    try {
      m = await invoke("qr_matrix", { text });
    } catch (e) {
      ctx.fillStyle = "#ff3b30";
      ctx.font = "600 24px Segoe UI, sans-serif";
      ctx.textAlign = "center";
      ctx.fillText(String(e), 300, 305);
      return;
    }
    const n = m.size;
    const quiet = 3;
    const cell = 600 / (n + quiet * 2);
    const at = (x, y) => x >= 0 && y >= 0 && x < n && y < n && m.bits[y * n + x] === 1;
    const isFinder = (x, y) => (x < 7 && y < 7) || (x >= n - 7 && y < 7) || (x < 7 && y >= n - 7);
    ctx.fillStyle = qr.color;
    // modul membulat (bukan finder)
    for (let y = 0; y < n; y++)
      for (let x = 0; x < n; x++) {
        if (!at(x, y) || isFinder(x, y)) continue;
        const px = (x + quiet) * cell;
        const py = (y + quiet) * cell;
        ctx.beginPath();
        ctx.roundRect(px + cell * 0.06, py + cell * 0.06, cell * 0.88, cell * 0.88, cell * 0.32);
        ctx.fill();
      }
    // mata QR membulat
    for (const [fx, fy] of [[0, 0], [n - 7, 0], [0, n - 7]]) {
      const px = (fx + quiet) * cell;
      const py = (fy + quiet) * cell;
      ctx.beginPath();
      ctx.roundRect(px, py, cell * 7, cell * 7, cell * 1.8);
      ctx.roundRect(px + cell, py + cell, cell * 5, cell * 5, cell * 1.2);
      ctx.fill("evenodd");
      ctx.beginPath();
      ctx.roundRect(px + cell * 2, py + cell * 2, cell * 3, cell * 3, cell * 0.9);
      ctx.fill();
    }
  }

  /* =========================================================
     Seret & lepas file ke panel
     ========================================================= */
  function onDrop(view, paths) {
    if (view === "pdf") {
      if (pdf.mode === "fromimg") return addImages(paths);
      if (pdf.mode === "office") return addOffice(paths);
      const pdfs = paths.filter((p) => extOf(p) === "pdf");
      if (!pdfs.length && paths.some((p) => ["jpg", "jpeg", "png", "webp"].includes(extOf(p)))) {
        pdf.mode = "fromimg";
        return addImages(paths);
      }
      if (pdfs.length > 1 && pdf.mode !== "merge") pdf.mode = "merge";
      return addPdfs(paths);
    }
    if (view === "image") return addImgFiles(paths);
    if (view === "rename") return addRenameFiles(paths);
    toast("Buka alat PDF, Gambar, atau Ganti nama untuk memproses file");
  }

  return {
    render: { pdf: renderPdf, image: renderImage, rename: renderRename, qr: renderQr },
    onDrop,
    setKeepOpen,
    openPdfWith(paths) {
      pdf.files = [];
      return addPdfs(paths);
    },
  };
})();
