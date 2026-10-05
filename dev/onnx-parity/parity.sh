#!/usr/bin/env bash
# imora-onnx's prepared graphs against immich-model's, per model and provider: the same operators, and
# the same outputs bit for bit on onnx runtime's cpu provider. `WORK` holds the models, as
# `<repo>/<submodel>/model.onnx` with its safetensors from the `v2` revision, and a venv with the
# immich-model release immich 3.3 pins:
#   uv venv -p 3.13 "$WORK/venv" && VIRTUAL_ENV="$WORK/venv" uv pip install onnxruntime \
#     'immich-model @ git+https://github.com/immich-app/ml-models@20a8ec79a1e6414d311f0e28b6e6082968a31ad7'
# `MODELS` and `TARGETS` narrow it down, a target is `<provider>:<1 for fp16>`.
set -u
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
work=${WORK:-$root/.dev/onnx-parity}
cargo build -q --release -p imora-onnx --example prepare --manifest-path "$root/Cargo.toml" || exit 1
bin=$root/target/release/examples/prepare
cd "$work" || exit 1
targets=${TARGETS:-"CPUExecutionProvider:0 CUDAExecutionProvider:1 OpenVINOExecutionProvider:1 MIGraphXExecutionProvider:1 CoreMLExecutionProvider:1 NvTensorRTRTXExecutionProvider:1"}
for model in ${MODELS:-$(ls -d */*/model.onnx | xargs -n1 dirname)}; do
  for entry in $targets; do
    target=${entry%:*}; half=${entry#*:}
    label="$model $target half=$half"
    ref=$(venv/bin/python "$here/reference.py" "$model/model.onnx" "ref/$model/$target" "$target" "$half" 2>ref.err | tail -1) || { echo "$label: reference failed"; tail -3 ref.err; continue; }
    ours=$("$bin" "$model/model.onnx" "rs/$model/$target" "$target" "$half" 2>rs.err) || { echo "$label: imora failed"; cat rs.err; continue; }
    result=$(venv/bin/python "$here/compare.py" "$ref" "$ours" 2>&1)
    echo "$label: $(echo "$result" | grep RESULT) | $(echo "$result" | head -1)"
    echo "$result" | grep -q IDENTICAL || echo "$result" | sed 's/^/    /'
  done
done
