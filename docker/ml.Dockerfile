ARG VARIANT=cpu

FROM code.vexcited.com/imora/base-ml:${VARIANT}

ARG TARGETARCH
ARG VARIANT

COPY --chmod=0755 bin/${TARGETARCH}/imora-ml /usr/local/bin/imora-ml
COPY --chmod=0755 ml-healthcheck.sh /usr/local/bin/imora-ml-healthcheck
COPY licenses/ /licenses/

ENV IMORA_ML_PORT=3003

ARG BUILD_ID
ARG BUILD_IMAGE
ARG BUILD_SOURCE_REF
ARG BUILD_SOURCE_COMMIT
ARG SERVER_URL=https://code.vexcited.com
ARG REPOSITORY=imora/imora

ENV IMORA_BUILD=${BUILD_ID} \
  IMORA_BUILD_URL=${SERVER_URL}/${REPOSITORY}/actions/runs/${BUILD_ID} \
  IMORA_BUILD_IMAGE=${BUILD_IMAGE} \
  IMORA_BUILD_IMAGE_URL=${SERVER_URL}/imora/-/packages/container/imora-ml \
  IMORA_REPOSITORY=${REPOSITORY} \
  IMORA_REPOSITORY_URL=${SERVER_URL}/${REPOSITORY} \
  IMORA_SOURCE_REF=${BUILD_SOURCE_REF} \
  IMORA_SOURCE_COMMIT=${BUILD_SOURCE_COMMIT} \
  IMORA_SOURCE_URL=${SERVER_URL}/${REPOSITORY}/commit/${BUILD_SOURCE_COMMIT}

LABEL org.opencontainers.image.title="imora-ml" \
  org.opencontainers.image.description="Imora's machine learning service, on onnx runtime (${VARIANT})." \
  org.opencontainers.image.source="https://code.vexcited.com/imora/imora" \
  org.opencontainers.image.url="https://code.vexcited.com/imora/imora" \
  org.opencontainers.image.licenses="AGPL-3.0-only" \
  org.opencontainers.image.version="${BUILD_IMAGE}" \
  org.opencontainers.image.revision="${BUILD_SOURCE_COMMIT}"

EXPOSE 3003
ENTRYPOINT ["tini", "--"]
CMD ["imora-ml"]

HEALTHCHECK CMD ["imora-ml-healthcheck"]
