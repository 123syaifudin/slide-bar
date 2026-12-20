"""
OptimasiExcel.py - Bersihkan & optimasi file .xlsx / .xlsm TANPA membuka Excel.

Yang dilakukan (bisa dipilih lewat checkbox):
  1. Hapus Named Range rusak (#REF!) / link eksternal
  2. Hapus link eksternal yatim (externalLinks yang sudah tidak dipakai rumus)
  3. Hapus calcChain.xml (dibangun ulang otomatis oleh Excel)
  4. Hapus printerSettings & thumbnail (data sampah)
  5. Hapus baris/sel kosong tanpa isi & tanpa format
  6. Kompres ulang ZIP level maksimum (selalu aktif)

File asli di-backup dulu (_backup). Chart, gambar, pivot, dan format tidak disentuh.

Kebutuhan: Python 3.8+ (tkinter bawaan). Jalankan: python OptimasiExcel.py
"""
import html
import os
import re
import shutil
import tempfile
import zipfile
import tkinter as tk
from tkinter import ttk, filedialog, messagebox

WB_XML = "xl/workbook.xml"
WB_RELS = "xl/_rels/workbook.xml.rels"
CT_XML = "[Content_Types].xml"
DN_RE = re.compile(r"<definedName\b([^>]*)>(.*?)</definedName>", re.S)
NAME_RE = re.compile(r'\bname="([^"]*)"')
SCOPE_RE = re.compile(r'\blocalSheetId="(\d+)"')
EXT_FILE = re.compile(r"\[[^\]]*\.xl[^\]]*\]", re.I)
EXT_IDX = re.compile(r"(^|[=,(+\-*/])\[\d+\][^!]*!")
SHEET_RE = re.compile(r"^xl/(worksheets|chartsheets|dialogsheets)/[^/]+\.xml$")
USES_EXT = re.compile(
    r"<(?:f|formula|formula1|formula2|c:f|definedName)\b[^>]*>[^<]*\[\d+\]")


def is_bad(ref):
    ref = html.unescape(ref)
    return "#REF!" in ref or bool(EXT_FILE.search(ref)) or bool(EXT_IDX.search(ref))


def fmt_size(n):
    return f"{n / 1024 / 1024:.2f} MB" if n >= 1024 * 1024 else f"{n / 1024:.0f} KB"


def scan_names(path):
    with zipfile.ZipFile(path) as z:
        xml = z.read(WB_XML).decode("utf-8")
    out = []
    for m in DN_RE.finditer(xml):
        if is_bad(m.group(2)):
            nm, sc = NAME_RE.search(m.group(1)), SCOPE_RE.search(m.group(1))
            out.append((m.group(1), m.group(2),
                        html.unescape(nm.group(1)) if nm else "?",
                        f"Sheet #{int(sc.group(1)) + 1}" if sc else "Workbook"))
    return out


def analyze(path):
    with zipfile.ZipFile(path) as z:
        names = z.namelist()
        total_names = len(DN_RE.findall(z.read(WB_XML).decode("utf-8")))
    return (f"{os.path.basename(path)}: {fmt_size(os.path.getsize(path))} | "
            f"nama total {total_names} | "
            f"link eksternal {sum(n.startswith('xl/externalLinks/') and n.endswith('.xml') for n in names)} | "
            f"calcChain {'ada' if 'xl/calcChain.xml' in names else '-'} | "
            f"printerSettings {sum(n.startswith('xl/printerSettings/') for n in names)}")


def optimize(path, opt, keys):
    log = []
    with zipfile.ZipFile(path) as z:
        order = z.infolist()
        data = {i.filename: z.read(i.filename) for i in order}

    def txt(n):
        return data[n].decode("utf-8")

    def put(n, s):
        data[n] = s.encode("utf-8")

    def del_override(part_regex):
        if CT_XML in data:
            put(CT_XML, re.sub(r'<Override\b[^>]*PartName="%s"[^>]*/>' % part_regex, "", txt(CT_XML)))

    def del_rel(rels_name, type_suffix):
        if rels_name in data:
            put(rels_name, re.sub(r'<Relationship\b[^>]*Type="[^"]*/%s"[^>]*/>' % type_suffix,
                                  "", txt(rels_name)))

    wb = txt(WB_XML)

    # 1. nama bermasalah
    if opt["names"] and keys:
        cnt = 0

        def repl(m):
            nonlocal cnt
            if (m.group(1), m.group(2)) in keys:
                cnt += 1
                return ""
            return m.group(0)

        wb = DN_RE.sub(repl, wb)
        wb = re.sub(r"<definedNames>\s*</definedNames>", "", wb)
        log.append(f"{cnt} nama dihapus")

    # 2. link eksternal yatim
    if opt["links"] and any(n.startswith("xl/externalLinks/") for n in data):
        used = bool(USES_EXT.search(wb))
        if not used:
            for n, b in data.items():
                if (SHEET_RE.match(n) or n.startswith(("xl/charts/", "xl/drawings/"))) and n.endswith(".xml"):
                    if USES_EXT.search(b.decode("utf-8", "ignore")):
                        used = True
                        break
        if used:
            log.append("link eksternal MASIH dipakai rumus/chart -> dilewati")
        else:
            gone = [n for n in data if n.startswith("xl/externalLinks/")]
            for n in gone:
                data.pop(n)
            del_override(r"/xl/externalLinks/[^\"]*")
            del_rel(WB_RELS, "externalLink")
            wb = re.sub(r"<externalReferences>.*?</externalReferences>", "", wb, flags=re.S)
            log.append(f"{sum(n.endswith('.xml') for n in gone)} link eksternal yatim dihapus")

    put(WB_XML, wb)

    # 3. calcChain
    if opt["calc"] and "xl/calcChain.xml" in data:
        data.pop("xl/calcChain.xml")
        del_override(r"/xl/calcChain\.xml")
        del_rel(WB_RELS, "calcChain")
        log.append("calcChain dihapus")

    # 4. printerSettings & thumbnail
    if opt["junk"]:
        ps = [n for n in data if n.startswith("xl/printerSettings/")]
        for n in ps:
            data.pop(n)
        if ps:
            for n in [n for n in data if re.match(r"^xl/(worksheets|chartsheets|dialogsheets)/_rels/.+\.rels$", n)]:
                put(n, re.sub(r'<Relationship\b[^>]*Type="[^"]*/printerSettings"[^>]*/>', "", txt(n)))
            for n in [n for n in data if SHEET_RE.match(n)]:
                put(n, re.sub(r'(<pageSetup\b[^>]*?)\s+r:id="[^"]*"', r"\1", txt(n)))
            log.append(f"{len(ps)} printerSettings dihapus")
        th = [n for n in data if n.startswith("docProps/thumbnail")]
        for n in th:
            data.pop(n)
        if th:
            del_rel("_rels/.rels", "thumbnail")
            log.append("thumbnail dihapus")

    # 5. baris/sel kosong
    if opt["empty"]:
        cells = rows = 0
        row_pat = re.compile(
            r'<row\b(?![^>]*\b(?:ht|hidden|customFormat|outlineLevel|collapsed|s)=)[^>]*?(?:/>|>\s*</row>)')
        for n in [n for n in data if re.match(r"^xl/worksheets/[^/]+\.xml$", n)]:
            s = txt(n)
            s, c = re.subn(r'<c r="[A-Z]+\d+"\s*/>', "", s)
            s, r = row_pat.subn("", s)
            cells += c
            rows += r
            if c or r:
                put(n, s)
        if cells or rows:
            log.append(f"{cells} sel kosong & {rows} baris kosong dihapus")

    # tulis ulang ZIP (level kompresi maksimum)
    fd, tmp = tempfile.mkstemp(suffix=os.path.splitext(path)[1], dir=os.path.dirname(path))
    os.close(fd)
    try:
        with zipfile.ZipFile(tmp, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as zout:
            for i in order:
                if i.filename in data:
                    zout.writestr(i, data[i.filename], zipfile.ZIP_DEFLATED, 9)
        with zipfile.ZipFile(tmp) as zt:
            if zt.testzip() is not None:
                raise RuntimeError("hasil ZIP gagal verifikasi, file asli tidak diubah")
        old = os.path.getsize(path)
        base, ext = os.path.splitext(path)
        shutil.copy2(path, f"{base}_backup{ext}")
        os.replace(tmp, path)
    except Exception:
        if os.path.exists(tmp):
            os.remove(tmp)
        raise
    new = os.path.getsize(path)
    log.append(f"ukuran {fmt_size(old)} -> {fmt_size(new)}")
    return log


class App(tk.Tk):
    def __init__(self):
        super().__init__()
        self.title("Optimasi File Excel")
        self.geometry("960x640")
        self.rows, self.files = {}, []

        top = ttk.Frame(self, padding=8)
        top.pack(fill="x")
        ttk.Button(top, text="Pilih File...", command=self.pick).pack(side="left")
        ttk.Button(top, text="Pilih Folder...", command=self.pick_folder).pack(side="left", padx=4)
        ttk.Button(top, text="Pilih Semua Nama", command=self.select_all).pack(side="left")
        self.btn_run = ttk.Button(top, text="Optimasi && Simpan".replace("&&", "&"),
                                  command=self.run, state="disabled")
        self.btn_run.pack(side="right")

        opts = ttk.LabelFrame(self, text="Opsi", padding=6)
        opts.pack(fill="x", padx=8)
        self.v = {}
        for key, label, default in (
                ("names", "Hapus nama rusak/eksternal (baris terpilih)", True),
                ("links", "Hapus link eksternal yatim", True),
                ("calc", "Hapus calcChain", True),
                ("junk", "Hapus printerSettings & thumbnail", True),
                ("empty", "Hapus baris/sel kosong", True)):
            self.v[key] = tk.BooleanVar(value=default)
            ttk.Checkbutton(opts, text=label, variable=self.v[key]).pack(side="left", padx=6)

        cols = ("file", "nama", "scope", "ref")
        self.tree = ttk.Treeview(self, columns=cols, show="headings",
                                 selectmode="extended", height=10)
        for c, t, w in (("file", "File", 170), ("nama", "Nama bermasalah", 170),
                        ("scope", "Lingkup", 80), ("ref", "RefersTo", 460)):
            self.tree.heading(c, text=t)
            self.tree.column(c, width=w, anchor="w")
        self.tree.pack(fill="both", expand=True, padx=8, pady=6)

        self.log = tk.Text(self, height=10, state="disabled", wrap="word")
        self.log.pack(fill="both", expand=True, padx=8, pady=(0, 8))
        self.write("Pilih file .xlsx / .xlsm. Pastikan file tidak sedang dibuka di Excel.")

    def write(self, s):
        self.log.config(state="normal")
        self.log.insert("end", s + "\n")
        self.log.see("end")
        self.log.config(state="disabled")

    def pick(self):
        f = filedialog.askopenfilenames(
            filetypes=[("Excel", "*.xlsx *.xlsm"), ("Semua file", "*.*")])
        if f:
            self.load(f)

    def pick_folder(self):
        d = filedialog.askdirectory()
        if d:
            self.load([os.path.join(r, f) for r, _, fs in os.walk(d) for f in fs
                       if f.lower().endswith((".xlsx", ".xlsm"))
                       and "_backup" not in f and not f.startswith("~$")])

    def load(self, files):
        self.tree.delete(*self.tree.get_children())
        self.rows.clear()
        self.files = []
        for p in files:
            try:
                self.write(analyze(p))
                for attrs, ref, name, scope in scan_names(p):
                    iid = self.tree.insert("", "end", values=(
                        os.path.basename(p), name, scope, html.unescape(ref)))
                    self.rows[iid] = (p, attrs, ref)
                self.files.append(p)
            except Exception as e:
                self.write(f"GAGAL baca {os.path.basename(p)}: {e}")
        self.select_all()
        self.btn_run.config(state="normal" if self.files else "disabled")

    def select_all(self):
        self.tree.selection_set(self.tree.get_children())

    def run(self):
        opt = {k: v.get() for k, v in self.v.items()}
        if not messagebox.askyesno(
                "Konfirmasi",
                f"Proses {len(self.files)} file?\nBackup (_backup) dibuat otomatis."):
            return
        per_file = {p: set() for p in self.files}
        for iid in self.tree.selection():
            p, attrs, ref = self.rows[iid]
            per_file[p].add((attrs, ref))
        self.config(cursor="watch")
        self.update_idletasks()
        for p, keys in per_file.items():
            try:
                res = optimize(p, opt, keys)
                self.write(f"OK  {os.path.basename(p)}: " + "; ".join(res))
            except PermissionError:
                self.write(f"GAGAL {os.path.basename(p)}: file terkunci (tutup di Excel)")
            except Exception as e:
                self.write(f"GAGAL {os.path.basename(p)}: {e}")
        self.config(cursor="")
        self.tree.delete(*self.tree.get_children())
        self.rows.clear()
        self.write("Selesai.")


if __name__ == "__main__":
    App().mainloop()
