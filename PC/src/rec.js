"use strict";
/* Bilah rekam layar. Video dikirim ke inti Rust tiap detik dan langsung ditulis ke disk,
   jadi rekaman satu jam pun tidak menumpuk di memori. */
const { Store, invoke, T, toast } = SB;
const $id = (x) => document.getElementById(x);
let mr = null, streams = [], ac = null, t0 = 0, held = 0, pausedAt = 0, tick = 0, queue = Promise.resolve(), failed = "";
const opt = { snd: true, mic: false };

$id("grip").addEventListener("pointerdown", () => T && T.window.getCurrentWindow().startDragging());
for (const k of ["snd", "mic"]) $id(k).addEventListener("click", () => { if (mr) return; opt[k] = !opt[k]; $id(k).classList.toggle("off", !opt[k]); });
$id("x").addEventListener("click", async () => { if (mr) await stop(); invoke("rec_close"); });
$id("go").addEventListener("click", () => (mr ? stop() : begin()));
$id("pause").addEventListener("click", () => {
  if (!mr) return;
  if (mr.state === "recording") { mr.pause(); pausedAt = Date.now(); } else { mr.resume(); held += Date.now() - pausedAt; pausedAt = 0; }
  $id("pause").textContent = pausedAt ? "▶" : "⏸";
});
function ui() {
  const on = !!mr;
  $id("bar").classList.toggle("live", on);
  $id("go").classList.toggle("on", on);
  $id("lbl").textContent = on ? "Selesai" : "Rekam";
  $id("pause").hidden = !on;
  for (const k of ["snd", "mic", "q"]) $id(k).hidden = on;
}
const show = () => { const s = Math.floor(((pausedAt || Date.now()) - t0 - held) / 1000); $id("time").textContent = `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`; };

async function begin() {
  failed = "";
  try {
    const scr = await navigator.mediaDevices.getDisplayMedia({ video: { frameRate: { ideal: 30, max: 60 } }, audio: opt.snd });
    streams = [scr];
    const audio = scr.getAudioTracks();
    if (opt.mic) {
      // mikrofon ditolak = tetap merekam tanpa mikrofon
      const m = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true } }).catch(() => null);
      if (m) (streams.push(m), audio.push(...m.getAudioTracks()));
    }
    let tracks = scr.getVideoTracks();
    if (audio.length > 1) {
      ac = new AudioContext();
      const d = ac.createMediaStreamDestination();
      for (const a of audio) ac.createMediaStreamSource(new MediaStream([a])).connect(d);
      tracks = [...tracks, ...d.stream.getAudioTracks()];
    } else tracks = [...tracks, ...audio];
    const mime = ["video/mp4;codecs=avc1.640028,mp4a.40.2", "video/webm;codecs=vp9,opus", "video/webm;codecs=vp8,opus", "video/webm"].find((x) => MediaRecorder.isTypeSupported(x)) || "";
    const d = new Date(), z = (n) => String(n).padStart(2, "0");
    await invoke("rec_begin", { stamp: `${d.getFullYear()}-${z(d.getMonth() + 1)}-${z(d.getDate())} ${z(d.getHours())}.${z(d.getMinutes())}.${z(d.getSeconds())}`, ext: mime.startsWith("video/mp4") ? "mp4" : "webm" });
    mr = new MediaRecorder(new MediaStream(tracks), { ...(mime ? { mimeType: mime } : {}), videoBitsPerSecond: Number($id("q").value) * 1e6 });
    mr.ondataavailable = (e) => {
      if (!e.data.size) return;
      // berurutan: potongan berikutnya menunggu yang sebelumnya selesai ditulis
      queue = queue.then(async () => { if (!failed) await invoke("rec_chunk", new Uint8Array(await e.data.arrayBuffer())); }).catch((x) => { failed = String(x); if (mr) stop(); });
    };
    scr.getVideoTracks()[0].addEventListener("ended", () => mr && stop()); // "Berhenti berbagi" dari Windows
    mr.start(1000);
    t0 = Date.now();
    held = pausedAt = 0;
    tick = setInterval(show, 500);
    ui();
  } catch (e) {
    cleanup();
    if (e && e.name !== "NotAllowedError") toast(String((e && e.message) || e));
  }
}
function cleanup() {
  clearInterval(tick);
  streams.forEach((s) => s.getTracks().forEach((t) => t.stop()));
  streams = [];
  if (ac) (ac.close(), (ac = null));
  mr = null;
  pausedAt = 0;
  ui();
}
async function stop() {
  const m = mr;
  if (!m) return;
  mr = null;
  await new Promise((r) => { m.onstop = r; m.state === "inactive" ? r() : m.stop(); });
  await queue;
  cleanup();
  const r = await invoke("rec_end", { discard: false }).catch((e) => ((failed = failed || String(e)), null));
  if (failed) return void Store.set("capResult", { error: failed, at: Date.now() });
  if (r && r.path) (Store.set("capResult", { path: r.path, video: true, at: Date.now() }), invoke("rec_close"));
}
Store.init().then(ui);
