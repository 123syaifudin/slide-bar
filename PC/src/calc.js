"use strict";
/* Kalkulator & konversi satuan (tanpa eval, aman).
   Contoh: "12,5 × 4 + 10%", "(3+4)^2", "1.250.000 x 3", "250 cm ke m", "2 ha ke m2". */

const Calc = (() => {
  /* ---------- Satuan ---------- */
  const CATS = {
    length: {
      label: "Panjang",
      units: { mm: ["Milimeter", 0.001], cm: ["Sentimeter", 0.01], dm: ["Desimeter", 0.1], m: ["Meter", 1], km: ["Kilometer", 1000], in: ["Inci", 0.0254], ft: ["Kaki (feet)", 0.3048], yd: ["Yard", 0.9144], mi: ["Mil", 1609.344] },
    },
    area: {
      label: "Luas",
      units: { mm2: ["mm²", 1e-6], cm2: ["cm²", 1e-4], m2: ["m²", 1], are: ["Are", 100], ha: ["Hektare", 1e4], km2: ["km²", 1e6], ft2: ["ft²", 0.09290304], in2: ["in²", 0.00064516] },
    },
    volume: {
      label: "Volume",
      units: { ml: ["Mililiter", 1e-6], cm3: ["cm³", 1e-6], l: ["Liter", 1e-3], dm3: ["dm³", 1e-3], m3: ["m³", 1], gal: ["Galon (US)", 0.003785411784] },
    },
    mass: {
      label: "Berat",
      units: { mg: ["Miligram", 1e-6], g: ["Gram", 1e-3], ons: ["Ons", 0.1], kg: ["Kilogram", 1], kw: ["Kuintal", 100], ton: ["Ton", 1000], lb: ["Pon (lb)", 0.45359237] },
    },
    temp: {
      label: "Suhu",
      units: { c: ["Celsius", null], f: ["Fahrenheit", null], k: ["Kelvin", null] },
    },
  };
  const ALIAS = {
    milimeter: "mm", millimeter: "mm", sentimeter: "cm", centimeter: "cm", senti: "cm", meter: "m", mtr: "m", kilometer: "km", inch: "in", inci: "in", feet: "ft", foot: "ft", kaki: "ft", yard: "yd", mile: "mi", mil: "mi",
    hektar: "ha", hektare: "ha", hectare: "ha", a: "are",
    liter: "l", litre: "l", ltr: "l", cc: "ml", mililiter: "ml", galon: "gal", gallon: "gal",
    gram: "g", gr: "g", kilogram: "kg", kilo: "kg", kuintal: "kw", kwintal: "kw", t: "ton", pon: "lb", lbs: "lb", pound: "lb", miligram: "mg",
    "°c": "c", celsius: "c", "°f": "f", fahrenheit: "f", kelvin: "k",
  };
  function normUnit(u) {
    let s = String(u).toLowerCase().replace(/²/g, "2").replace(/³/g, "3").replace(/\^/g, "").trim();
    s = ALIAS[s] || s;
    for (const [cat, def] of Object.entries(CATS)) if (s in def.units) return { cat, unit: s };
    return null;
  }
  function convert(value, from, to) {
    const a = normUnit(from);
    const b = normUnit(to);
    if (!a || !b) throw new Error("Satuan tidak dikenal");
    if (a.cat !== b.cat) throw new Error(`Tidak bisa mengubah ${CATS[a.cat].label.toLowerCase()} ke ${CATS[b.cat].label.toLowerCase()}`);
    if (a.cat === "temp") {
      const toC = { c: (v) => v, f: (v) => ((v - 32) * 5) / 9, k: (v) => v - 273.15 }[a.unit](value);
      return { c: (v) => v, f: (v) => (v * 9) / 5 + 32, k: (v) => v + 273.15 }[b.unit](toC);
    }
    return (value * CATS[a.cat].units[a.unit][1]) / CATS[b.cat].units[b.unit][1];
  }
  const unitSym = (u) => {
    const n = normUnit(u);
    if (!n) return u;
    if (n.cat === "temp") return "°" + n.unit.toUpperCase();
    if (n.unit === "l") return "L";
    if (n.unit === "ml") return "mL";
    return n.unit.replace(/2$/, "²").replace(/3$/, "³");
  };

  /* ---------- Angka ---------- */
  function parseNumber(s) {
    if (s.includes(",") && s.includes(".")) {
      // 1.250.000,5 (Indonesia) atau 1,250,000.5 (Inggris): yang terakhir muncul = desimal
      return s.lastIndexOf(",") > s.lastIndexOf(".") ? Number(s.replace(/\./g, "").replace(",", ".")) : Number(s.replace(/,/g, ""));
    }
    if (typeof SB !== "undefined" && SB.DEC === ".") {
      // antarmuka Inggris: 1,250 = seribu dua ratus lima puluh, 1.250 = satu seperempat
      return Number(/^\d{1,3}(,\d{3})+$/.test(s) ? s.replace(/,/g, "") : s.replace(",", "."));
    }
    if (s.includes(",")) {
      if (/^\d{1,3}(,\d{3}){2,}$/.test(s)) return Number(s.replace(/,/g, ""));
      return Number(s.replace(",", "."));
    }
    if (/^\d{1,3}(\.\d{3})+$/.test(s)) return Number(s.replace(/\./g, "")); // 1.250 = seribu dua ratus lima puluh
    return Number(s);
  }

  /* ---------- Pengurai ekspresi ---------- */
  function tokenize(src) {
    const s = src.replace(/[×xX✕]/g, "*").replace(/[÷:]/g, "/").replace(/[−–—]/g, "-").replace(/\s+/g, "");
    const out = [];
    let i = 0;
    while (i < s.length) {
      const c = s[i];
      if (/[0-9.,]/.test(c)) {
        let j = i;
        while (j < s.length && /[0-9.,]/.test(s[j])) j++;
        const raw = s.slice(i, j);
        const v = parseNumber(raw);
        if (!/\d/.test(raw) || Number.isNaN(v)) throw new Error("Angka tidak valid");
        out.push({ t: "n", v });
        i = j;
      } else if ("+-*/^%()√".includes(c)) {
        out.push({ t: c });
        i++;
      } else {
        throw new Error("Karakter tidak dikenal: " + c);
      }
    }
    return out;
  }

  function evaluate(src) {
    const tk = tokenize(src);
    let p = 0;
    const peek = () => tk[p];
    const take = (t) => (tk[p] && tk[p].t === t ? tk[p++] : null);

    function expr() {
      let left = term();
      let lv = left.v;
      for (;;) {
        const op = take("+") || take("-");
        if (!op) break;
        const r = term();
        const delta = r.pct ? lv * r.v : r.v; // 200 + 10% = 220
        lv = op.t === "+" ? lv + delta : lv - delta;
        left = { v: lv };
      }
      return left;
    }
    function term() {
      let left = power();
      for (;;) {
        const op = take("*") || take("/");
        if (!op) {
          // perkalian tersirat: 2(3+4)
          if (peek() && (peek().t === "(" || peek().t === "√")) {
            const r = power();
            left = { v: left.v * r.v };
            continue;
          }
          break;
        }
        const r = power();
        if (op.t === "/" && r.v === 0) throw new Error("Tidak bisa dibagi nol");
        left = { v: op.t === "*" ? left.v * r.v : left.v / r.v };
      }
      return left;
    }
    function power() {
      const base = unary();
      if (take("^")) {
        const e = power();
        return { v: Math.pow(base.v, e.v) };
      }
      return base;
    }
    function unary() {
      if (take("-")) {
        const u = unary();
        return { v: -u.v, pct: u.pct };
      }
      if (take("+")) return unary();
      if (take("√")) {
        const u = unary();
        if (u.v < 0) throw new Error("Akar bilangan negatif");
        return { v: Math.sqrt(u.v) };
      }
      return postfix();
    }
    function postfix() {
      let n = primary();
      if (take("%")) n = { v: n.v / 100, pct: true };
      return n;
    }
    function primary() {
      const t = peek();
      if (!t) throw new Error("Belum lengkap");
      if (t.t === "n") {
        p++;
        return { v: t.v };
      }
      if (take("(")) {
        const v = expr();
        take(")"); // kurung tutup boleh lupa
        return { v: v.v };
      }
      throw new Error("Belum lengkap");
    }

    const r = expr();
    if (p < tk.length) throw new Error("Rumus tidak valid");
    if (!Number.isFinite(r.v)) throw new Error("Hasil tidak terhingga");
    return r.v;
  }

  /* ---------- Format ---------- */
  function clean(v) {
    return Number(Number(v).toPrecision(12));
  }
  function fmt(v, maxFrac = 8) {
    v = clean(v);
    if (Math.abs(v) >= 1e15 || (Math.abs(v) < 1e-6 && v !== 0)) return v.toExponential(4).replace(".", SB.DEC);
    return v.toLocaleString(SB.locale(), { maximumFractionDigits: maxFrac });
  }
  function rupiah(v) {
    return "Rp " + Math.round(clean(v)).toLocaleString(SB.locale());
  }

  /* ---------- Masukan utama ---------- */
  const CONV_RE = /^(.+?)\s*([a-zA-Z°µ][a-zA-Z°µ²³23^]*)\s*(?:ke|to|in|=|→|->)\s*([a-zA-Z°µ][a-zA-Z°µ²³23^]*)\s*$/i;

  /** Hitung masukan. Mengembalikan {ok, value, text, kind, unit?} atau {ok:false, error}. */
  function run(input) {
    const src = String(input || "").trim();
    if (!src) return { ok: false, empty: true };
    try {
      const m = src.match(CONV_RE);
      if (m && normUnit(m[2]) && normUnit(m[3])) {
        const v = evaluate(m[1]);
        const out = convert(v, m[2], m[3]);
        return { ok: true, kind: "conv", value: clean(out), text: fmt(out) + " " + unitSym(m[3]), unit: unitSym(m[3]) };
      }
      const v = evaluate(src);
      return { ok: true, kind: "calc", value: clean(v), text: fmt(v) };
    } catch (e) {
      return { ok: false, error: e.message };
    }
  }

  return { run, evaluate, convert, fmt, rupiah, CATS, normUnit, unitSym, parseNumber };
})();

if (typeof module !== "undefined") module.exports = Calc;
