# syntax=docker/dockerfile:1

# The imora server on Immich's server base image, the one Gallery 5.7.0 ships on: libvips with its
# heif, jxl and magick modules, jellyfin-ffmpeg, perl, tini and the geodata files.
# The build context is this folder, with the prebuilt binary in bin/<arch>/imora and the licenses
# to ship in licenses/, the release workflow puts them there.

FROM ghcr.io/immich-app/base-server-prod:202609281550@sha256:a97e8c52bb10c25b0bf2d7eb4c26da7e70088471886820f160e3f5f6f3c6c556 AS exiftool

# exiftool 13.59, the version exiftool-vendored.pl@13.59.0 vendors for Immich and Gallery.
ADD --checksum=sha256:1b7e30838d5d6feed926d102b69caf7af7beec062d1fececa3f91abd99180dcc \
  https://registry.npmjs.org/exiftool-vendored.pl/-/exiftool-vendored.pl-13.59.0.tgz /tmp/exiftool.tgz
RUN mkdir -p /opt/exiftool && \
  tar -xzf /tmp/exiftool.tgz -C /opt/exiftool --strip-components=2 package/bin/exiftool package/bin/lib package/bin/LICENSE && \
  /opt/exiftool/exiftool -ver | grep -qx 13.59

FROM ghcr.io/immich-app/base-server-prod:202609281550@sha256:a97e8c52bb10c25b0bf2d7eb4c26da7e70088471886820f160e3f5f6f3c6c556

ARG TARGETARCH

WORKDIR /usr/src/app

COPY --from=exiftool /opt/exiftool /opt/exiftool
COPY --chmod=0755 bin/${TARGETARCH}/imora /usr/local/bin/imora
COPY --chmod=0755 start.sh /usr/local/bin/imora-start
COPY --chmod=0755 healthcheck.sh /usr/local/bin/imora-healthcheck
COPY licenses/ /licenses/

ENV IMORA_EXIFTOOL=/opt/exiftool/exiftool \
  IMORA_MEDIA_LOCATION=/data \
  NVIDIA_DRIVER_CAPABILITIES=all \
  NVIDIA_VISIBLE_DEVICES=all

ARG BUILD_ID
ARG BUILD_IMAGE
ARG BUILD_SOURCE_REF
ARG BUILD_SOURCE_COMMIT
ARG SERVER_URL=https://code.vexcited.com
ARG REPOSITORY=imora/imora

ENV IMORA_BUILD=${BUILD_ID} \
  IMORA_BUILD_URL=${SERVER_URL}/${REPOSITORY}/actions/runs/${BUILD_ID} \
  IMORA_BUILD_IMAGE=${BUILD_IMAGE} \
  IMORA_BUILD_IMAGE_URL=${SERVER_URL}/imora/-/packages/container/imora \
  IMORA_REPOSITORY=${REPOSITORY} \
  IMORA_REPOSITORY_URL=${SERVER_URL}/${REPOSITORY} \
  IMORA_SOURCE_REF=${BUILD_SOURCE_REF} \
  IMORA_SOURCE_COMMIT=${BUILD_SOURCE_COMMIT} \
  IMORA_SOURCE_URL=${SERVER_URL}/${REPOSITORY}/commit/${BUILD_SOURCE_COMMIT}

LABEL org.opencontainers.image.title="imora" \
  org.opencontainers.image.description="An Immich and Noodle Gallery compatible server written in Rust." \
  org.opencontainers.image.source="https://code.vexcited.com/imora/imora" \
  org.opencontainers.image.url="https://code.vexcited.com/imora/imora" \
  org.opencontainers.image.licenses="AGPL-3.0-only" \
  org.opencontainers.image.version="${BUILD_IMAGE}" \
  org.opencontainers.image.revision="${BUILD_SOURCE_COMMIT}"

VOLUME /data
EXPOSE 2283
ENTRYPOINT ["tini", "--"]
CMD ["imora-start"]

HEALTHCHECK CMD ["imora-healthcheck"]
