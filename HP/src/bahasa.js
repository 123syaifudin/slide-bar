"use strict";
/* Bahasa antarmuka HP. Pilihan disimpan di "lite:lang"; pemasangan baru di HP berbahasa selain
   Indonesia/Melayu dimulai dalam bahasa Inggris. Mesinnya sama dengan PC (i18n.js). */
(() => {
  let l = null;
  try {
    l = JSON.parse(localStorage.getItem("lite:lang") || "null");
    if (!l) {
      const old = Object.keys(localStorage).some((k) => k.startsWith("lite:"));
      l = old || /^(id|ms|jv|su)\b/i.test(navigator.language || "id") ? "id" : "en";
      localStorage.setItem("lite:lang", JSON.stringify(l));
    }
  } catch (_) {}
  if (l !== "en") return;
  window.SB_LANG_ID = l;
  document.write('<script src="lang/en.js"><\/script><script src="i18n.js"><\/script>');
})();
