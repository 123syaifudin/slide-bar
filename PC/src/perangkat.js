"use strict";
/* =========================================================
   DeckCraft — Manajer perangkat
   Satu tempat untuk melihat HP yang tersambung (Sambung HP) dan laptop lain di jaringan (LAN),
   serta memutus semua HP dengan mengganti kode QR.
   ========================================================= */

const PerangkatTool = (() => {
  const { invoke, esc, $, el, toast } = SB;
  const view = () => $('.view[data-view="perangkat"]');
  let armed = 0;

  async function render() {
    const v = view();
    if (!v) return;
    v.innerHTML = '<header class="vh"><h1>Manajer perangkat</h1><span class="vh-meta">HP dan laptop di jaringan</span></header>';
    const body = el("div", "tool-body");
    v.append(body);
    let ph = null, lan = null, peers = [];
    try { ph = await invoke("phone_info"); } catch (_) {}
    try { lan = await invoke("lan_info"); peers = (await invoke("lan_peers")) || []; } catch (_) {}

    body.append(el("div", "sub-head", "<span>HP (Sambung HP)</span>"));
    const l1 = el("div", "up-list");
    if (!ph || !ph.enabled) l1.innerHTML = '<div class="ln-empty">Sambung HP belum diaktifkan. Buka alat Sambung HP untuk menyalakannya.</div>';
    else if (!(ph.devices || []).length) l1.innerHTML = '<div class="ln-empty">Tidak ada HP yang aktif sekarang.</div>';
    else for (const d of ph.devices) l1.append(el("div", "nt-row", `<span class="nt-ic">📱</span><span class="nt-t"><b>${esc(d.name)}</b><small>${esc(d.ip)} · aktif</small></span>`));
    body.append(l1);
    if (ph && ph.enabled) {
      const b = el("button", "pill-btn", "Putuskan semua HP (ganti kode QR)");
      b.addEventListener("click", async () => {
        if (!armed || Date.now() - armed > 6000) {
          armed = Date.now();
          b.textContent = "Ketuk lagi — HP lama harus memindai kode baru";
          return;
        }
        armed = 0;
        try {
          await invoke("phone_reset");
          toast("Kode diganti. HP lama terputus.");
        } catch (e) {
          toast(String(e));
        }
        render();
      });
      body.append(b);
    }

    body.append(el("div", "sub-head", "<span>Laptop di jaringan (LAN)</span>"));
    const l2 = el("div", "up-list");
    if (!lan || !lan.enabled) l2.innerHTML = '<div class="ln-empty">Berbagi jaringan (LAN) belum aktif.</div>';
    else if (!peers.length) l2.innerHTML = '<div class="ln-empty">Belum ada laptop lain yang terlihat di jaringan ini.</div>';
    else for (const p of peers) l2.append(el("div", "nt-row", `<span class="nt-ic">💻</span><span class="nt-t"><b data-raw>${esc(p.name)}</b><small>${esc(p.ip || "")}</small></span>`));
    body.append(l2);
    if (lan) body.append(el("p", "ln-note", `Perangkat ini tampil sebagai <b>${esc(lan.name || "")}</b>. Gunakan LAN dan Sambung HP hanya di jaringan yang Anda percaya.`));
  }
  return { show: render };
})();
