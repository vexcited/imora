ARG VARIANT=cpu

FROM ubuntu:26.04 AS fetch
RUN apt-get update && \
  apt-get install --no-install-recommends -yqq unzip && \
  rm -rf /var/lib/apt/lists
WORKDIR /fetch

FROM fetch AS onnxruntime-cpu
ARG TARGETARCH
ADD --checksum=sha256:a5ed5a3cac51fbb2e90da632ae43d19212faaa20e76484e62bcb7c23ddb3b3fd \
  https://github.com/microsoft/onnxruntime/releases/download/v1.30.0/onnxruntime-linux-x64-1.30.0.tgz amd64.tgz
ADD --checksum=sha256:e16a27a8ed330bbc698df7330b0cf56e722f354e3bcc92118682c74ef3c3e3da \
  https://github.com/microsoft/onnxruntime/releases/download/v1.30.0/onnxruntime-linux-aarch64-1.30.0.tgz arm64.tgz
RUN mkdir -p /opt/onnxruntime && \
  tar -xzf "$TARGETARCH.tgz" --strip-components=2 -C /opt/onnxruntime --wildcards '*/lib/*.so*'

FROM fetch AS onnxruntime-cuda
ADD --checksum=sha256:08b568bd69500c36606aff7c3896ee4fa7d3531719f6b00f43e6a34db41dc4bf \
  https://github.com/microsoft/onnxruntime/releases/download/v1.27.1/onnxruntime-linux-x64-gpu_cuda12-1.27.1.tgz onnxruntime.tgz
ADD --checksum=sha256:acb9cb7e44594a3512533497ea790d9f0b0e399abcc888584c157d1ffa080e41 \
  https://files.pythonhosted.org/packages/95/46/6361d45c7a6fe3b3bb8d5fa35eb43c1dcd12d14799a0dc6faef3d76eaf41/nvidia_cuda_runtime_cu12-12.2.140-py3-none-manylinux1_x86_64.whl cuda/
ADD --checksum=sha256:b1cdcae6443cb7cdcfb5d1bf51896a148c9f82f9e65b27db9ab095eaed689aa7 \
  https://files.pythonhosted.org/packages/cb/84/bb975ca63e3d4017824ad3d62e141db8492bc53cec6dc84705fb0650c22d/nvidia_cuda_nvrtc_cu12-12.2.140-py3-none-manylinux1_x86_64.whl cuda/
ADD --checksum=sha256:f448d8db463f9a2c7dd9a1e607c0961d3e95f825b86839c5882f7d073d406df0 \
  https://files.pythonhosted.org/packages/b6/6a/e8cca34f85b18a0280e3a19faca1923f6a04e7d587e9d8e33bc295a52b6d/nvidia_cublas_cu12-12.2.5.6-py3-none-manylinux1_x86_64.whl cuda/
ADD --checksum=sha256:72e961e578f9be9e316ccb4db8652c421dd0b57442624faa71061d452f449a67 \
  https://files.pythonhosted.org/packages/8f/86/311c32926aa321ebc169d6c910a1ecd30339ae198014e0d4a7cf448f6ce9/nvidia_cufft_cu12-11.0.8.103-py3-none-manylinux1_x86_64.whl cuda/
ADD --checksum=sha256:7b6bad6817b5df2a6f5ec221206fb895d9195fdd7d2443f3e86554108c141a0a \
  https://files.pythonhosted.org/packages/c1/2c/9677fd666335801f565505bf831891b6ac6f645fe9e7689acc7d09f9a7fb/nvidia_curand_cu12-10.3.3.141-py3-none-manylinux1_x86_64.whl cuda/
ADD --checksum=sha256:949452be657fa16687d0930933f032835951ef0892b37d2d53824d1a84dc97a8 \
  https://files.pythonhosted.org/packages/ba/51/e123d997aa098c61d029f76663dedbfb9bc8dcf8c60cbd6adbe42f76d049/nvidia_cudnn_cu12-9.10.2.21-py3-none-manylinux_2_27_x86_64.whl cuda/
ADD --checksum=sha256:221807b1797a6270f37dfd7981f66e25ca7483f3883bfe23ef2b6a4198fe2b10 \
  https://files.pythonhosted.org/packages/52/a6/1405069d40e2d6d37b21031e5dc2cc8b8197fbb2e3d4e4f65b9155c57e4f/onnxruntime_ep_nv_tensorrt_rtx_cu12-0.4.0-py3-none-manylinux_2_28_x86_64.whl tensorrt-rtx.whl
RUN mkdir -p /opt/onnxruntime /opt/cuda && \
  tar -xzf onnxruntime.tgz --strip-components=2 -C /opt/onnxruntime --wildcards '*/lib/*.so*' && \
  for wheel in cuda/*.whl; do unzip -q -j -o "$wheel" 'nvidia/*/lib/*.so*' -d /opt/cuda; done && \
  unzip -q -o tensorrt-rtx.whl 'onnxruntime_ep_nv_tensorrt_rtx/*.so*' -d /opt/onnxruntime && \
  # imora-ml loads tensorrt rtx, never tensorrt.
  rm /opt/onnxruntime/libonnxruntime_providers_tensorrt.so

FROM fetch AS onnxruntime-openvino
ADD --checksum=sha256:2c3bb73e68ac27f4891af8a595c1faf574ec68b772e6583c90a0b997a1822782 \
  https://files.pythonhosted.org/packages/08/07/f225999919f56506b603aaa3ff837ad563ab26f86906ed7fa7e5abcd849e/onnxruntime_openvino-1.24.1-cp313-cp313-manylinux_2_28_x86_64.whl onnxruntime.whl
RUN unzip -q -j onnxruntime.whl 'onnxruntime/capi/*.so*' -x '*pybind11*' -d /opt/onnxruntime && \
  ln -s libonnxruntime.so.1.24.1 /opt/onnxruntime/libonnxruntime.so

FROM ubuntu:26.04 AS base
ARG DEBIAN_FRONTEND=noninteractive
RUN apt-get update && \
  apt-get install --no-install-recommends -yqq ca-certificates curl libgomp1 libmimalloc3 tini && \
  apt-get clean && \
  rm -rf /var/lib/apt/lists && \
  echo "hard core 0" >> /etc/security/limits.conf && \
  echo "fs.suid_dumpable 0" >> /etc/sysctl.conf
ENV IMORA_ONNXRUNTIME_PATH=/opt/onnxruntime/libonnxruntime.so \
  MACHINE_LEARNING_CACHE_FOLDER=/cache \
  CUDA_CACHE_PATH=/cache/jit/cuda \
  NEO_CACHE_DIR=/cache/jit/neo

FROM base AS base-cpu
COPY --from=onnxruntime-cpu /opt/onnxruntime/ /opt/onnxruntime/
ENV MACHINE_LEARNING_MODEL_ARENA=false
RUN echo "/usr/lib/$(uname -m)-linux-gnu/libmimalloc.so.3" > /etc/ld.so.preload

FROM base AS base-cuda
COPY --from=onnxruntime-cuda /opt/ /opt/
ENV MACHINE_LEARNING_MODEL_ARENA=false \
  IMORA_TENSORRT_RTX_PATH=/opt/onnxruntime/onnxruntime_ep_nv_tensorrt_rtx/libonnxruntime_providers_nv_tensorrt_rtx.so \
  NVIDIA_VISIBLE_DEVICES=all \
  NVIDIA_DRIVER_CAPABILITIES=compute,utility
RUN echo /opt/cuda > /etc/ld.so.conf.d/cuda.conf && \
  ldconfig && \
  echo "/usr/lib/$(uname -m)-linux-gnu/libmimalloc.so.3" > /etc/ld.so.preload

FROM base AS base-openvino
ARG DEBIAN_FRONTEND=noninteractive
COPY --from=onnxruntime-openvino /opt/onnxruntime/ /opt/onnxruntime/
COPY intel-runtime.sh /tmp/
RUN apt-get update && \
  apt-get install --no-install-recommends -yqq ocl-icd-libopencl1 && \
  /tmp/intel-runtime.sh && \
  apt-get clean && \
  rm -rf /tmp/intel-runtime.sh /var/lib/apt/lists

FROM base-${VARIANT}
RUN missing="$(find /opt -name '*.so*' -type f -exec ldd {} + 2>/dev/null | grep 'not found' \
  | grep -vE 'libcuda\.so|libnvidia-ml\.so|libtensorrt_(onnxparser_)?rtx\.so' | sort -u || true)" && \
  if [ -n "$missing" ]; then echo "$missing"; exit 1; fi
