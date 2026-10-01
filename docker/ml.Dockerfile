# syntax=docker/dockerfile:1

# imora-ml on Immich's machine learning images of v3.3, for their onnx runtime wheel and execution
# providers. VARIANT is cpu for amd64 and arm64, or cuda or openvino for amd64 only.
# The build context is this folder, with the prebuilt binary in bin/<arch>/imora-ml and the licenses
# to ship in licenses/, the release workflow puts them there.

ARG VARIANT=cpu

FROM ghcr.io/immich-app/immich-machine-learning:v3.3.0-rc.1@sha256:dc18da6b9d40c9cf284946e95ddae98f427cbebdb6589dc49d368048770f708a AS base-cpu

# Ubuntu 22.04, so imora-ml must not need a glibc newer than 2.35 here.
FROM ghcr.io/immich-app/immich-machine-learning:v3.3.0-rc.1-cuda@sha256:1a01996a5e9dd674b593f58709fe5fcecaf58c2d0757f8c1efb2f0d4de97bcd8 AS base-cuda
ENV IMORA_TENSORRT_RTX_PATH=/opt/venv/lib/python3.13/site-packages/onnxruntime_ep_nv_tensorrt_rtx/libonnxruntime_providers_nv_tensorrt_rtx.so

FROM ghcr.io/immich-app/immich-machine-learning:v3.3.0-rc.1-openvino@sha256:ad30e18e65e67fe9601b438c2b2c0ee139c0f42bc5e8aedfbd7661aea1afc589 AS base-openvino

FROM base-${VARIANT}

ARG TARGETARCH
ARG VARIANT

# the wheel's library is versioned, onnxruntime.so gives it a stable name next to its providers.
RUN set -eu; \
  capi=/opt/venv/lib/python3.13/site-packages/onnxruntime/capi; \
  library="$(ls "$capi"/libonnxruntime.so.* | head -n 1)"; \
  ln -s "$(basename "$library")" "$capi/libonnxruntime.so"; \
  if [ -n "${IMORA_TENSORRT_RTX_PATH:-}" ]; then test -f "$IMORA_TENSORRT_RTX_PATH"; fi

COPY --chmod=0755 bin/${TARGETARCH}/imora-ml /usr/local/bin/imora-ml
COPY --chmod=0755 ml-healthcheck.py /usr/local/bin/imora-ml-healthcheck
COPY licenses/ /licenses/

# Immich's own variables stay, its cache in /cache and MACHINE_LEARNING_* included.
ENV IMORA_ONNXRUNTIME_PATH=/opt/venv/lib/python3.13/site-packages/onnxruntime/capi/libonnxruntime.so \
  IMORA_ML_PORT=3003

ARG BUILD_ID
ARG BUILD_IMAGE
ARG BUILD_SOURCE_REF
ARG BUILD_SOURCE_COMMIT
ARG SERVER_URL=https://code.vexcited.com
ARG REPOSITORY=imora/imora

# Immich's build metadata describes its python service, this image runs imora-ml.
ENV IMMICH_BUILD= \
  IMMICH_BUILD_URL= \
  IMMICH_BUILD_IMAGE= \
  IMMICH_BUILD_IMAGE_URL= \
  IMMICH_REPOSITORY= \
  IMMICH_REPOSITORY_URL= \
  IMMICH_SOURCE_REF= \
  IMMICH_SOURCE_COMMIT= \
  IMMICH_SOURCE_URL= \
  IMORA_BUILD=${BUILD_ID} \
  IMORA_BUILD_URL=${SERVER_URL}/${REPOSITORY}/actions/runs/${BUILD_ID} \
  IMORA_BUILD_IMAGE=${BUILD_IMAGE} \
  IMORA_BUILD_IMAGE_URL=${SERVER_URL}/imora/-/packages/container/imora-ml \
  IMORA_REPOSITORY=${REPOSITORY} \
  IMORA_REPOSITORY_URL=${SERVER_URL}/${REPOSITORY} \
  IMORA_SOURCE_REF=${BUILD_SOURCE_REF} \
  IMORA_SOURCE_COMMIT=${BUILD_SOURCE_COMMIT} \
  IMORA_SOURCE_URL=${SERVER_URL}/${REPOSITORY}/commit/${BUILD_SOURCE_COMMIT}

LABEL org.opencontainers.image.title="imora-ml" \
  org.opencontainers.image.description="Imora's machine learning service, a Rust port of Immich's, on onnx runtime (${VARIANT})." \
  org.opencontainers.image.source="https://code.vexcited.com/imora/imora" \
  org.opencontainers.image.url="https://code.vexcited.com/imora/imora" \
  org.opencontainers.image.licenses="AGPL-3.0-only" \
  org.opencontainers.image.version="${BUILD_IMAGE}" \
  org.opencontainers.image.revision="${BUILD_SOURCE_COMMIT}"

EXPOSE 3003
ENTRYPOINT ["tini", "--"]
CMD ["imora-ml"]

HEALTHCHECK CMD ["imora-ml-healthcheck"]
