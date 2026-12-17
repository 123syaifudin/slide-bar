"use strict";
/* =========================================================
   Slide Bar — Terbilang & Kuitansi
   ========================================================= */

const ReceiptTool = (() => {
  const { Store, invoke, esc, $, el, toast, terbilang, formatAngka, parseAngka } = SB;
  const view = () => $('.view[data-view="receipt"]');
  const ROMAWI = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII"];
  const BULAN = ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus", "September", "Oktober", "November", "Desember"];
  let tb = { value: "", style: "judul", rupiah: true };
  let form = null;
  let keepOpen = () => {};

  const saved = () => Store.get("receipt", {}) || {};
  const save = (patch) => Store.set("receipt", { ...saved(), ...patch });
  function nextNumber() {
    const s = saved();
    const now = new Date();
    const n = s.year === now.getFullYear() ? (s.counter || 0) + 1 : 1;
    return `${String(n).padStart(3, "0")}/KW/${ROMAWI[now.getMonth()]}/${now.getFullYear()}`;
  }
  const today = () => {
    const d = new Date();
    return `${d.getDate()} ${BULAN[d.getMonth()]} ${d.getFullYear()}`;
  };

  function render() {
    const v = view();
    if (!v) return;
    const s = saved();
    if (!form) form = { number: nextNumber(), from: "", amount: "", purpose: "", date: today() };
    v.innerHTML = `<header class="vh"><h1>Kuitansi</h1><span class="vh-meta">Terbilang & kuitansi PDF</span></header>`;
    const body = el("div", "tool-body");
    v.append(body);

    /* Terbilang cepat */
    const tbc = el("div", "rc-tb");
    tbc.innerHTML = `<div class="sub-head"><span>Terbilang</span></div>
      <div class="rc-in"><span>Rp</span><input id="tb-in" inputmode="decimal" placeholder="mis. 1.250.000" value="${esc(tb.value)}" /></div>
      <div class="rc-out" id="tb-out"></div>
      <div class="rc-opts"></div>`;
    const opts = tbc.querySelector(".rc-opts");
    const seg = el("div", "seg mini", ["kecil", "judul", "kapital"].map((k) => `<button data-v="${k}" class="${tb.style === k ? "on" : ""}">${{ kecil: "huruf kecil", judul: "Awal Kapital", kapital: "KAPITAL" }[k]}</button>`).join(""));
    seg.querySelectorAll("button").forEach((b) =>
      b.addEventListener("click", () => {
        tb.style = b.dataset.v;
        seg.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b));
        upd();
      })
    );
    const rp = el("label", "rc-chk", `<input type="checkbox" ${tb.rupiah ? "checked" : ""} /> rupiah`);
    rp.querySelector("input").addEventListener("change", (e) => ((tb.rupiah = e.target.checked), upd()));
    const copy = el("button", "pill-btn primary", "Salin");
    copy.addEventListener("click", () => {
      const t = $("#tb-out").textContent;
      if (!t || $("#tb-out").classList.contains("ph")) return;
      invoke("copy_text", { text: t }).then(() => toast("Terbilang disalin"));
    });
    opts.append(seg, rp, copy);
    body.append(tbc);
    const inp = tbc.querySelector("#tb-in");
    function upd() {
      tb.value = inp.value;
      const out = $("#tb-out");
      const w = inp.value.trim() ? terbilang(inp.value, { style: tb.style, rupiah: tb.rupiah }) : "";
      out.textContent = w || (inp.value.trim() ? "Angka tidak dikenali" : "Ketik angka di atas");
      out.classList.toggle("ph", !w);
    }
    inp.addEventListener("input", upd);
    upd();

    /* Kuitansi */
    body.append(el("div", "sub-head", "<span>Buat kuitansi PDF</span>"));
    const f = el("div", "opts rc-form");
    const field = (label, key, ph, attrs = "") => {
      const r = el("div", "opt");
      r.innerHTML = `<span class="opt-l">${label}</span><input class="txt" data-k="${key}" placeholder="${ph}" ${attrs} />`;
      const i = r.querySelector("input");
      i.value = key in form ? form[key] : s[key] || "";
      i.addEventListener("input", () => {
        if (key in form) form[key] = i.value;
        else save({ [key]: i.value });
        if (key === "amount") amountHint();
      });
      return r;
    };
    f.append(
      field("Nomor", "number", "001/KW/I/2026"),
      field("Telah terima dari", "from", "mis. Bapak Budi Santoso"),
      field("Jumlah (Rp)", "amount", "mis. 1.250.000", 'inputmode="decimal"')
    );
    const hint = el("div", "rc-hint");
    f.append(hint);
    function amountHint() {
      const w = form.amount.trim() ? terbilang(form.amount, { style: "judul" }) : "";
      hint.textContent = w ? "“" + w + "”" : "";
    }
    amountHint();
    const pr = el("div", "opt");
    pr.innerHTML = `<span class="opt-l">Untuk pembayaran</span><textarea class="txt" rows="2" placeholder="mis. Jasa perencanaan RAB renovasi gedung"></textarea>`;
    pr.querySelector("textarea").value = form.purpose;
    pr.querySelector("textarea").addEventListener("input", (e) => (form.purpose = e.target.value));
    f.append(pr, field("Kota", "city", "mis. Surabaya"), field("Tanggal", "date", "15 Desember 2026"), field("Nama penerima", "receiver", "Nama yang menandatangani"));
    body.append(f);

    body.append(el("div", "sub-head", "<span>Kop & tanda tangan (diingat)</span>"));
    const f2 = el("div", "opts");
    f2.append(field("Nama usaha / instansi", "org", "opsional, mis. XYZ Institut"), field("Alamat / kontak", "address", "opsional"));
    const sig = el("div", "opt");
    sig.innerHTML = `<span class="opt-l">Tanda tangan<small>${s.signature ? esc(s.signature.split(/[\\/]/).pop()) : "Gambar PNG, sebaiknya latar transparan"}</small></span>`;
    const pick = el("button", "pill-btn", s.signature ? "Ganti" : "Pilih gambar…");
    pick.addEventListener("click", async () => {
      keepOpen(true);
      try {
        const p = await invoke("pick_files", { kind: "image", multiple: false });
        if (p && p[0]) {
          save({ signature: p[0] });
          render();
        }
      } finally {
        setTimeout(() => keepOpen(false), 400);
      }
    });
    sig.append(pick);
    if (s.signature) {
      const rm = el("button", "ib", '<svg viewBox="0 0 24 24"><path d="M7 7l10 10M17 7L7 17"/></svg>');
      rm.title = "Tanpa tanda tangan";
      rm.addEventListener("click", () => (save({ signature: "" }), render()));
      sig.append(rm);
    }
    const mat = el("label", "opt", `<span class="opt-l">Kotak tempat materai</span>`);
    const sw = el("input", "switch sm");
    sw.type = "checkbox";
    sw.checked = !!s.stampBox;
    sw.addEventListener("change", () => save({ stampBox: sw.checked }));
    mat.append(sw);
    f2.append(sig, mat);
    body.append(f2);

    const act = el("div", "act");
    const btn = el("button", "act-btn", '<span class="act-lbl">Buat kuitansi PDF</span>');
    btn.addEventListener("click", make);
    act.append(btn);
    body.append(act);

    const hist = (s.history || []).slice(0, 5);
    if (hist.length) {
      body.append(el("div", "sub-head", "<span>Kuitansi terakhir</span>"));
      const hb = el("div", "flist");
      for (const h of hist) {
        const r = el("div", "fl-row", `<span class="fl-ic">🧾</span><span class="fl-t"><b>${esc(h.number)} · ${esc(h.from)}</b><small>Rp ${esc(h.amount)} · ${esc(h.date)}</small></span>`);
        const o = el("button", "ln-dl", "Buka");
        o.addEventListener("click", () => invoke("open_item", { path: h.path }).catch(() => toast("File tidak ditemukan")));
        r.append(o);
        hb.append(r);
      }
      body.append(hb);
    }
  }

  async function make() {
    const s = saved();
    const n = parseAngka(form.amount);
    if (!form.from.trim()) return toast("Isi “Telah terima dari”");
    if (!n || n.int === "0") return toast("Isi jumlah uang");
    if (!form.purpose.trim()) return toast("Isi “Untuk pembayaran”");
    if (!(s.receiver || "").trim()) return toast("Isi nama penerima");
    const amount = formatAngka(form.amount);
    const words = terbilang(form.amount, { style: "judul" });
    try {
      const r = await invoke("receipt_pdf", {
        opts: {
          number: form.number.trim() || nextNumber(),
          from: form.from.trim(),
          amount,
          words,
          purpose: form.purpose.trim(),
          place_date: `${(s.city || "").trim() ? s.city.trim() + ", " : ""}${form.date.trim() || today()}`,
          receiver: s.receiver.trim(),
          org: s.org || "",
          address: s.address || "",
          signature: s.signature || null,
          stamp_box: !!s.stampBox,
        },
      });
      const path = r.files[0];
      const now = new Date();
      const num = parseInt(form.number, 10);
      const history = [{ number: form.number, from: form.from.trim(), amount, date: form.date, path }, ...(s.history || [])].slice(0, 30);
      save({ year: now.getFullYear(), counter: Number.isFinite(num) && s.year === now.getFullYear() ? Math.max(num, s.counter || 0) : Number.isFinite(num) ? num : (s.counter || 0) + 1, history });
      form = null;
      render();
      const v = view();
      const res = el("div", "res", `<div class="res-h"><span class="res-ok">✓</span><b>Kuitansi dibuat</b></div><div class="res-files"><div>${esc(path.split(/[\\/]/).pop())}</div></div><div class="res-acts"><button data-a="open">Buka</button><button data-a="reveal">Tampilkan di folder</button></div>`);
      res.querySelector('[data-a="open"]').addEventListener("click", () => invoke("open_item", { path }));
      res.querySelector('[data-a="reveal"]').addEventListener("click", () => invoke("reveal_item", { path }));
      v.querySelector(".tool-body").prepend(res);
      v.scrollTop = 0;
    } catch (e) {
      toast(String(e));
    }
  }

  return {
    show: render,
    setKeepOpen(fn) {
      keepOpen = fn;
    },
  };
})();
