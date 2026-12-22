"use strict";
/* Alat lanjutan Telegram: diagnostik bot, antrean, riwayat konflik, enkripsi, pindah bot. */
(() => {
  const out = () => $("#adv-out");
  const tgs = (cmd, args) => invoke("tg_sync", { cmd, args: args || {} });
  const note = (t, cls) => mk("small", cls ? { class: cls } : {}, t);
  const errMsg = (e) => String((e && e.message) || e).replace(/^SETUP:\s*/, "");

  /* ---------- Diagnostik + antrean ---------- */
  $("#btn-diag").addEventListener("click", async (ev) => {
    const b = ev.currentTarget;
    b.disabled = true;
    out().replaceChildren(note("Memeriksa…"));
    try {
      const list = await tgs("diag");
      const rows = list.map((c) => mk("div", { class: "chk " + (c.ok ? "ok" : "bad") }, mk("i", {}, c.ok ? "✓" : "!"), mk("div", {}, mk("b", {}, c.k), document.createTextNode(c.msg))));
      let q = 0;
      try { q = SyncEngine.pending(); } catch (_) {}
      rows.push(mk("div", { class: "chk " + (q ? "bad" : "ok") }, mk("i", {}, q ? "!" : "✓"), mk("div", {}, mk("b", {}, "Antrean offline"), document.createTextNode(q ? q + " perubahan menunggu dikirim (otomatis terkirim saat terhubung)" : "Tidak ada yang menunggu"))));
      out().replaceChildren(...rows);
    } catch (e) {
      out().replaceChildren(note(errMsg(e), "warn"));
    } finally {
      b.disabled = false;
    }
  });

  /* ---------- Riwayat konflik ---------- */
  $("#btn-conf").addEventListener("click", () => {
    const list = Store.get("syncConflicts", []) || [];
    if (!list.length) return out().replaceChildren(note("Belum ada konflik. Bila dua perangkat mengubah hal yang sama, versi yang kalah disimpan di sini selama 30 hari."));
    const rows = list.map((c) => {
      const when = new Date(c.at).toLocaleString(SB.locale(), { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
      const prev = typeof c.lose.v === "string" ? c.lose.v : JSON.stringify(c.lose.v);
      const btn = mk("button", { class: "pill ghost" }, "Pulihkan versi ini");
      btn.addEventListener("click", async () => {
        btn.disabled = true;
        try {
          await SyncEngine.restore({ [c.p]: { at: Date.now(), h: c.lose.h, v: c.lose.v } });
          Store.set("syncConflicts", (Store.get("syncConflicts", []) || []).filter((x) => x !== c && !(x.p === c.p && x.at === c.at)), "sync");
          toast("Versi lama dipulihkan");
          $("#btn-conf").click();
        } catch (e) {
          toast(errMsg(e));
          btn.disabled = false;
        }
      });
      return mk("div", { class: "chk" }, mk("i", {}, "↺"), mk("div", {}, mk("b", {}, c.p.replace(/^[a-z]+#?/i, (m) => m) + " · " + when), document.createTextNode("Versi " + c.where + " yang kalah: " + prev.slice(0, 120)), mk("div", { class: "btns" }, btn)));
    });
    out().replaceChildren(...rows);
  });

  /* ---------- Enkripsi ---------- */
  function passRow(label, cb, confirm) {
    const a = mk("input", { type: "password", placeholder: "Kata sandi (min. 8 karakter)", autocomplete: "off" });
    const b = confirm ? mk("input", { type: "password", placeholder: "Ulangi kata sandi", autocomplete: "off" }) : null;
    const go = mk("button", { class: "pill" }, label);
    go.addEventListener("click", async () => {
      if (b && a.value !== b.value) return toast("Kata sandi tidak sama");
      go.disabled = true;
      try {
        await cb(a.value);
      } catch (e) {
        toast(errMsg(e));
      } finally {
        go.disabled = false;
      }
    });
    return [a, ...(b ? [b] : []), go];
  }
  $("#btn-enc").addEventListener("click", async () => {
    let st;
    try { st = await tgs("enc_status"); } catch (e) { return out().replaceChildren(note(errMsg(e), "warn")); }
    const done = (m) => { toast(m); Store.set("syncRequest", Date.now()); $("#btn-enc").click(); };
    if (!st.on) {
      return out().replaceChildren(
        note("Mengenkripsi isi data sinkron (to-do, catatan, pin, progres alat) di JSON Telegram dengan AES-256. Kata sandi disimpan hanya di perangkat; HP meminta sekali. Aktifkan HANYA setelah semua PC dan HP sudah diperbarui ke versi ini — aplikasi lama tidak bisa membaca data terenkripsi. Lupa kata sandi = data sinkron tidak bisa dibuka (cadangan juga). File TeCloud tidak terpengaruh.", ""),
        ...passRow("Aktifkan enkripsi", async (p) => (await tgs("enc_on", { pass: p }), done("Enkripsi aktif. Di HP: Pengaturan › masukkan kata sandi.")), true)
      );
    }
    if (!st.unlocked || st.locked > 0) {
      return out().replaceChildren(note("Enkripsi aktif, tetapi perangkat ini belum punya kata sandi. Sinkron dijeda supaya data tidak rusak.", "warn"), ...passRow("Buka kunci", async (p) => (await tgs("enc_unlock", { pass: p }), done("Kunci terbuka"))));
    }
    out().replaceChildren(note("Enkripsi aktif dan terbuka di perangkat ini."), ...passRow("Matikan enkripsi", async (p) => (await tgs("enc_unlock", { pass: p }), await tgs("enc_off"), done("Enkripsi dimatikan"))));
  });

  /* ---------- Wizard pindah bot ---------- */
  $("#btn-migr").addEventListener("click", async () => {
    const box = out();
    const step = (...k) => box.replaceChildren(...k);
    let units = null;
    const s1 = async () => {
      step(note("Mengambil data sinkron…"));
      try {
        const r = await tgs("now");
        if (r.locked > 0) return step(note("Data terenkripsi dan terkunci — buka kunci dulu (tombol Enkripsi data).", "warn"));
        units = (r.doc && r.doc.u) || {};
      } catch (e) {
        return step(note(errMsg(e), "warn"));
      }
      const n = Object.keys(units).length;
      const go = mk("button", { class: "pill" }, "Lanjut: bot baru");
      go.addEventListener("click", s2);
      step(note(`Langkah 1/3 — ${n} unit data sinkron siap dipindahkan (to-do, catatan, pin, progres alat). Yang TIDAK ikut: foto & dokumen TeCloud tetap di grup lama (milik bot lama); cadangan lama juga tetap di sana.`), go);
    };
    const s2 = () => {
      const tok = mk("input", { type: "password", placeholder: "Token bot baru 123456789:AAH…", autocomplete: "off", spellcheck: "false" });
      const go = mk("button", { class: "pill" }, "Sambungkan bot baru");
      go.addEventListener("click", async () => {
        const token = tok.value.trim();
        if (!token) return tok.focus();
        go.disabled = true;
        try {
          const r = await invoke("tg", { cmd: "set_token", args: { token } });
          tok.value = "";
          toast("Bot @" + r.bot + " tersambung");
          s3();
        } catch (e) {
          toast(errMsg(e));
          go.disabled = false;
        }
      });
      step(note("Langkah 2/3 — buat bot baru di @BotFather, tambahkan ke grup (grup lama atau baru), kirim /tecloud di grup itu, lalu tempel tokennya."), tok, go);
    };
    const s3 = async () => {
      step(note("Langkah 3/3 — pilih grup untuk bot baru…"));
      let list = [];
      try { list = await invoke("tg", { cmd: "find_group", args: {} }); } catch (e) { return step(note(errMsg(e), "warn")); }
      if (!list.length) return step(note("Belum ada grup. Tambahkan bot ke grup, kirim /tecloud di grup itu, lalu ulangi “Pindah bot…” dari awal (data Anda masih aman di memori jendela ini selama jendela tidak ditutup — jangan tutup)."));
      const btns = list.map((g) => {
        const b = mk("button", { class: "pill ghost" }, g.title || "Grup");
        b.addEventListener("click", async () => {
          b.disabled = true;
          try {
            await invoke("tg", { cmd: "set_group", args: { id: g.id } });
            Store.set("syncShadow", {}, "sync");
            const chunk = Object.entries(units || {});
            for (let i = 0; i < chunk.length; i += 200) await tgs("put", { u: Object.fromEntries(chunk.slice(i, i + 200)) });
            await renderTg();
            Store.set("syncRequest", Date.now());
            step(note(`Selesai: ${chunk.length} unit dipindahkan ke bot baru. Sambungkan ulang HP dengan Sambung HP (token berubah).`));
          } catch (e) {
            toast(errMsg(e));
            b.disabled = false;
          }
        });
        return b;
      });
      step(note("Pilih grup:"), mk("div", { class: "btns" }, ...btns));
    };
    s1();
  });
})();
