# runs two prepared graphs on onnx runtime's cpu provider with the same inputs, and compares them.
import sys, collections
import numpy as np, onnx, onnxruntime as ort

def ops(path):
    g = onnx.load(path, load_external_data=False).graph
    return collections.Counter((n.domain + "::" if n.domain else "") + n.op_type for n in g.node)

def session(path):
    so = ort.SessionOptions()
    so.log_severity_level = 3
    so.intra_op_num_threads = 4
    return ort.InferenceSession(path, so, providers=["CPUExecutionProvider"])

a, b = sys.argv[1], sys.argv[2]
oa, ob = ops(a), ops(b)
if oa != ob:
    print("ops differ:", {k: (oa.get(k, 0), ob.get(k, 0)) for k in set(oa) | set(ob) if oa.get(k, 0) != ob.get(k, 0)})
else:
    print("ops identical:", sum(oa.values()), "nodes")
sa, sb = session(a), session(b)
rng = np.random.default_rng(0)
feed = {}
for i in sa.get_inputs():
    shape = [d if isinstance(d, int) else {"batch": 2, "width": 320, "height": 640}.get(d, 2) for d in i.shape]
    if i.type == "tensor(uint8)":
        feed[i.name] = rng.integers(0, 256, shape, dtype=np.uint8)
    elif i.type == "tensor(int32)":
        feed[i.name] = rng.integers(0, 1000, shape, dtype=np.int32)
    else:
        feed[i.name] = rng.standard_normal(shape).astype(np.float32)
print("inputs", {k: v.shape for k, v in feed.items()})
ra, rb = sa.run(None, feed), sb.run(None, feed)
names_a, names_b = [o.name for o in sa.get_outputs()], [o.name for o in sb.get_outputs()]
print("outputs", names_a, [o.type for o in sa.get_outputs()], "vs", names_b, [o.type for o in sb.get_outputs()])
same = True
for x, y in zip(ra, rb):
    if x.dtype != y.dtype or x.shape != y.shape:
        print("  mismatch", x.dtype, x.shape, y.dtype, y.shape); same = False; continue
    equal = np.array_equal(x.view(np.uint8) if x.dtype.kind == "f" else x, y.view(np.uint8) if y.dtype.kind == "f" else y)
    diff = float(np.max(np.abs(x.astype(np.float64) - y.astype(np.float64)))) if x.size else 0.0
    print("  bitwise" if equal else "  differs", x.dtype, x.shape, "max abs diff", diff)
    same &= equal
print("RESULT", "IDENTICAL" if same else "DIFFERENT")
