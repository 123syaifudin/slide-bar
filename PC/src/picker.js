"use strict";
/* Jendela layar penuh: pengambil warna, atau pemilih area untuk LiteCap. */
const { Store, invoke, listen } = SB;
const $id = (x) => document.getElementById(x);
const cv = $id("cv"), ctx = cv.getContext("2d", { willReadFrequently: true });
const lz = $id("lz").getContext("2d");
const loupe = $id("loupe"), sel = $id("sel"), dim = $id("dim"), shot = $id("shot"), hint = $id("hint");
let ready = false, cur = null, cap = null, from = null;
const N = 11; // piksel yang diperbesar (ganjil)

async function start() {
  ready = false;
  cap = from = null;
  loupe.classList.remove("on");
  sel.hidden = dim.hidden = shot.hidden = true;
  cv.hidden = false;
  cap = await invoke("cap_data").catch(() => null);
  if (cap) {
    cv.hidden = true;
    cv.width = cv.height = 1; // lepaskan memori kanvas warna
    shot.src = cap.url;
    shot.hidden = dim.hidden = false;
    hint.innerHTML = `${cap.mode === "text" ? "Seret untuk memilih teks yang ingin disalin" : "Seret untuk memilih area"} · <kbd>Shift</kbd> tanpa menyimpan file · <kbd>Esc</kbd> batal`;
    if (cap.mode === "text") hint.innerHTML = "Seret untuk memilih teks yang ingin disalin · <kbd>Esc</kbd> batal";
    ready = true;
    return;
  }
  hint.innerHTML = "Klik untuk mengambil warna · <kbd>Esc</kbd> batal";
  const url = await invoke("picker_data").catch(() => null);
  if (!url) return finish(); // tidak ada yang ditampilkan: jangan menutupi layar
  const img = new Image();
  img.onload = () => {
    cv.width = img.naturalWidth;
    cv.height = img.naturalHeight;
    ctx.drawImage(img, 0, 0);
    ready = true;
  };
  img.src = url;
}
const hex = (r, g, b) => "#" + [r, g, b].map((v) => v.toString(16).padStart(2, "0")).join("").toUpperCase();

/* ---------- pilih area ---------- */
const box = (e) => ({ x: Math.max(0, Math.min(from.x, e.clientX)), y: Math.max(0, Math.min(from.y, e.clientY)), r: Math.min(innerWidth, Math.max(from.x, e.clientX)), b: Math.min(innerHeight, Math.max(from.y, e.clientY)) });
const px = (k) => { const sx = cap.w / innerWidth, sy = cap.h / innerHeight; return { x: Math.round(k.x * sx), y: Math.round(k.y * sy), w: Math.round((k.r - k.x) * sx), h: Math.round((k.b - k.y) * sy) }; };
addEventListener("pointerdown", (e) => {
  if (!ready || !cap || e.button !== 0) return;
  from = { x: e.clientX, y: e.clientY };
  hint.hidden = true;
});
addEventListener("pointerup", async (e) => {
  if (!ready || !cap || !from) return;
  const p = px(box(e));
  hint.hidden = false;
  from = null;
  if (p.w < 4 || p.h < 4) return void ((sel.hidden = true), (dim.hidden = false)); // klik tanpa menyeret: ulangi
  ready = false;
  const d = new Date(), z = (n) => String(n).padStart(2, "0");
  const stamp = `${d.getFullYear()}-${z(d.getMonth() + 1)}-${z(d.getDate())} ${z(d.getHours())}.${z(d.getMinutes())}.${z(d.getSeconds())}`;
  try {
    const r = await invoke("cap_done", { ...p, copy: true, save: !e.shiftKey, stamp });
    Store.set("capResult", { ...r, at: Date.now() });
  } catch (err) {
    Store.set("capResult", { error: String(err), at: Date.now() });
  }
  shot.removeAttribute("src");
});

addEventListener("pointermove", (e) => {
  if (!ready) return;
  if (cap) {
    if (!from) return;
    const k = box(e), p = px(k);
    dim.hidden = true;
    sel.hidden = false;
    sel.classList.toggle("top", k.y < 30);
    Object.assign(sel.style, { left: k.x + "px", top: k.y + "px", width: k.r - k.x + "px", height: k.b - k.y + "px" });
    sel.firstChild.textContent = `${p.w} × ${p.h}`;
    return;
  }
  const sx = cv.width / innerWidth, sy = cv.height / innerHeight;
  const x = Math.floor(e.clientX * sx), y = Math.floor(e.clientY * sy);
  const h = (N - 1) / 2;
  const data = ctx.getImageData(x - h, y - h, N, N);
  const c = ctx.getImageData(x, y, 1, 1).data;
  cur = hex(c[0], c[1], c[2]);
  // gambar kaca pembesar
  const tmp = new OffscreenCanvas(N, N);
  tmp.getContext("2d").putImageData(data, 0, 0);
  lz.imageSmoothingEnabled = false;
  lz.clearRect(0, 0, 132, 132);
  lz.drawImage(tmp, 0, 0, 132, 132);
  const cell = 132 / N;
  lz.strokeStyle = "rgba(255,255,255,.12)";
  for (let i = 1; i < N; i++) { lz.beginPath(); lz.moveTo(i * cell, 0); lz.lineTo(i * cell, 132); lz.moveTo(0, i * cell); lz.lineTo(132, i * cell); lz.stroke(); }
  lz.lineWidth = 2; lz.strokeStyle = "#fff";
  lz.strokeRect(h * cell, h * cell, cell, cell);
  lz.lineWidth = 1;
  $id("lp-hex").textContent = cur;
  $id("lp-sw").style.background = cur;
  // posisi kaca pembesar, membalik di dekat tepi layar
  const ox = e.clientX + 170 > innerWidth ? -160 : 24;
  const oy = e.clientY + 190 > innerHeight ? -190 : 24;
  loupe.style.left = e.clientX + ox + "px";
  loupe.style.top = e.clientY + oy + "px";
  loupe.classList.add("on");
});

addEventListener("click", async () => {
  if (cap || !ready || !cur) return;
  const hist = Store.get("colorHistory", []).filter((c) => c.hex !== cur);
  Store.set("colorHistory", [{ hex: cur, at: Date.now() }, ...hist].slice(0, 32));
  await invoke("copy_text", { text: cur }).catch(() => {});
  finish();
});
addEventListener("keydown", (e) => e.key === "Escape" && finish());
addEventListener("contextmenu", (e) => (e.preventDefault(), finish()));
function finish() {
  ready = false;
  from = null;
  loupe.classList.remove("on");
  if (cap) {
    cap = null;
    shot.removeAttribute("src");
    return invoke("cap_cancel");
  }
  invoke("picker_done");
}
listen("picker-start", start);
Store.init().then(start);
