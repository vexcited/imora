"""on PYTHONPATH, hides every onnx runtime provider but the cpu one from gallery's service, like
`IMORA_ML_PROVIDERS=CPUExecutionProvider` does for imora's, so both run the same kernels."""

import onnxruntime

_available = onnxruntime.get_available_providers
onnxruntime.get_available_providers = lambda: [p for p in _available() if p == "CPUExecutionProvider"]
