# immich-model's derive and apply_rewrites for one model and target, the reference dev/onnx-parity/parity.sh compares against.
import sys, shutil
from pathlib import Path
from immich_model.onnx.f16 import derive
from immich_model.runtime import RewriteContext, apply_rewrites, plan_rewrites

source, directory, target, half = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3], sys.argv[4] == "1"
shutil.rmtree(directory, ignore_errors=True)
directory.mkdir(parents=True)
graph = source
if half:
    graph = directory / "model_fp16.onnx"
    derive(source, graph)
plan = plan_rewrites(RewriteContext(target=target, ort_version=(1, 24, 1)))
out = apply_rewrites(graph, plan, out_dir=directory if half else None)
print(out)
