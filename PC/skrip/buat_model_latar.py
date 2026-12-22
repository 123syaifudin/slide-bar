#!/usr/bin/env python3
"""Ubah u2netp.onnx (U2-Net kecil, Apache-2.0) menjadi Model/latar-u2netp.bin untuk rmbg.rs.

    python -I PC/skrip/buat_model_latar.py u2netp.onnx Model/latar-u2netp.bin

Sumber: https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2netp.onnx
Bobot disimpan sebagai angka 16-bit (setengah ukuran asli). Butuh: pip install onnx onnxruntime numpy
"""
import struct
import sys

import numpy as np
import onnx
from onnx import numpy_helper

src, dst = sys.argv[1:3]
m = onnx.load(src)
g = m.graph
init = {i.name: numpy_helper.to_array(i) for i in g.initializer}
# ukuran semua tensor pada masukan 320x320 (graf ini statis)
m2 = onnx.shape_inference.infer_shapes(m)
import onnxruntime as ort
names = [n.output[0] for n in g.node if n.op_type in ("Conv", "Relu", "MaxPool", "Resize", "Concat", "Add", "Sigmoid")]
m3 = onnx.load(src)
have = {o.name for o in m3.graph.output}
for n in names:
    if n not in have:
        m3.graph.output.append(onnx.helper.make_empty_tensor_value_info(n))
s = ort.InferenceSession(m3.SerializeToString(), providers=["CPUExecutionProvider"])
out = [o.name for o in s.get_outputs()]
shape = dict(zip(out, [r.shape for r in s.run(None, {g.input[0].name: np.zeros((1, 3, 320, 320), np.float32)})]))

real = [n for n in g.node if n.op_type in ("Conv", "Relu", "MaxPool", "Resize", "Concat", "Add", "Sigmoid") and len(shape[n.output[0]]) == 4]
goal = g.output[0].name
need, keep = {goal}, []
for n in reversed(real):
    if n.output[0] in need:
        keep.append(n)
        for i in n.input:
            if i in shape or i == g.input[0].name:
                need.add(i)
keep.reverse()
ids = {g.input[0].name: 0}
ops, w, count = b"", [], 0
for n in keep:
    if n.op_type == "Concat" and len(n.input) > 2:
        # gabungan banyak masukan dipecah menjadi gabungan dua-dua
        cur, ch = n.input[0], shape[n.input[0]][1]
        for j, x in enumerate(n.input[1:]):
            last = j == len(n.input) - 2
            name = n.output[0] if last else f"{n.output[0]}#{j}"
            ch += shape[x][1]
            o = ids.setdefault(name, len(ids))
            ops += struct.pack("<BHHHHHHBB", 5, o, ids[cur], ids[x], ch, *shape[x][2:], 0, 0)
            count += 1
            cur = name
        continue
    count += 1
    o = ids.setdefault(n.output[0], len(ids))
    a = ids[n.input[0]]
    c, h, wd = shape[n.output[0]][1:]
    if n.op_type == "Conv":
        at = {x.name: onnx.helper.get_attribute_value(x) for x in n.attribute}
        W, B = init[n.input[1]], init[n.input[2]]
        k, d = at["kernel_shape"][0], at["dilations"][0]
        assert at["group"] == 1 and at["strides"] == [1, 1] and at["pads"][0] == d * (k // 2)
        ops += struct.pack("<BHHHHHHBB", 1, o, a, 0, c, h, wd, k, d)
        w += [W.reshape(-1), B.reshape(-1)]
    else:
        t = {"Relu": 2, "MaxPool": 3, "Resize": 4, "Concat": 5, "Add": 6, "Sigmoid": 7}[n.op_type]
        b = ids[n.input[1]] if t in (5, 6) else 0
        ops += struct.pack("<BHHHHHHBB", t, o, a, b, c, h, wd, 0, 0)
w = np.concatenate(w).astype("<f2")
with open(dst, "wb") as f:
    f.write(b"DCNN1\0" + struct.pack("<HHI", count, len(ids), len(w)) + ops + w.tobytes())
print(count, "operasi,", len(w), "bobot,", 12 + len(ops) + 2 * len(w), "byte")
