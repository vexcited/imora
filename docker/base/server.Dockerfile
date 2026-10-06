FROM ubuntu:26.04 AS build
ARG DEBIAN_FRONTEND=noninteractive

WORKDIR /usr/src/app

ENV LD_LIBRARY_PATH=/usr/local/lib \
  LD_RUN_PATH=/usr/local/lib

RUN apt-get update && \
  apt-get install --no-install-recommends -yqq \
  aom-tools \
  autoconf \
  automake \
  build-essential \
  ca-certificates \
  cmake \
  git \
  jq \
  libaom-dev \
  libbrotli-dev \
  libdav1d-dev \
  libde265-dev \
  libexif-dev \
  libexpat1-dev \
  libglib2.0-dev \
  libgsf-1-dev \
  libhwy-dev \
  liblcms2-dev \
  libltdl-dev \
  libopenjp2-7-dev \
  librsvg2-dev \
  libspng-dev \
  libtool \
  libwebm-dev \
  libwebp-dev \
  libyuv-dev \
  meson \
  ninja-build \
  pkg-config \
  unzip && \
  rm -rf /var/lib/apt/lists

FROM build AS geodata

ADD https://download.geonames.org/export/dump/cities500.zip /build/geodata/cities500.zip
ADD --chmod=444 https://download.geonames.org/export/dump/admin1CodesASCII.txt /build/geodata/admin1CodesASCII.txt
ADD --chmod=444 https://download.geonames.org/export/dump/admin2Codes.txt /build/geodata/admin2Codes.txt
ADD --chmod=444 https://download.geonames.org/export/dump/countryInfo.txt /build/geodata/countryInfo.txt
ADD --chmod=444 --checksum=sha256:239eec57ac17f100a11e2536cffc56752c318b50ae765b0918ff7aab4ce8f255 \
  https://raw.githubusercontent.com/nvkelso/natural-earth-vector/v5.1.2/geojson/ne_10m_admin_0_countries.geojson \
  /build/geodata/ne_10m_admin_0_countries.geojson

RUN umask 0333 && unzip /build/geodata/cities500.zip -d /build/geodata/ && \
  rm /build/geodata/cities500.zip && date --iso-8601=seconds | tr -d "\n" > /build/geodata/geodata-date.txt

FROM build AS jpegli

COPY sources/jpegli.json sources/jpegli.sh ./
COPY sources/jpegli-patches/ ./jpegli-patches/
RUN ./jpegli.sh && \
  mkdir -p /usr/local/lib/pkgconfig && \
  printf '%s\n' 'prefix=/usr/local' 'Name: libjpeg' 'Description: jpegli' 'Version: 6.2' \
  'Libs: -L${prefix}/lib -ljpeg' 'Cflags: -I${prefix}/include' > /usr/local/lib/pkgconfig/libjpeg.pc

FROM build AS libheif

COPY sources/libheif.json sources/libheif.sh ./
RUN ./libheif.sh

FROM build AS libjxl

COPY sources/libjxl.json sources/libjxl.sh ./
RUN ./libjxl.sh

FROM jpegli AS libraw

COPY sources/libraw.json sources/libraw.sh ./
RUN ./libraw.sh

FROM libraw AS imagemagick

COPY --from=libheif /usr/local/lib/ /usr/local/lib/libheif/
COPY --from=libheif /usr/local/include/libheif/ /usr/local/include/libheif/

COPY --from=libjxl /usr/local/lib/ /usr/local/lib/libjxl/
COPY --from=libjxl /usr/local/include/jxl/ /usr/local/include/jxl/

RUN cp -r /usr/local/lib/libheif/libheif* /usr/local/lib/libjxl/libjxl* /usr/local/lib && \
  mkdir -p /usr/local/lib/pkgconfig && \
  mv /usr/local/lib/libheif/pkgconfig/* /usr/local/lib/libjxl/pkgconfig/* /usr/local/lib/pkgconfig && \
  rm -r /usr/local/lib/libheif /usr/local/lib/libjxl

COPY sources/imagemagick.json sources/imagemagick.sh ./
RUN ./imagemagick.sh

FROM imagemagick AS libvips

COPY sources/libvips.json sources/libvips.sh ./
COPY sources/libvips-patches/ ./libvips-patches/
RUN ./libvips.sh

FROM ubuntu:26.04
ARG DEBIAN_FRONTEND=noninteractive
ARG TARGETARCH

ARG FFMPEG_VERSION=7.1.4-3
ARG FFMPEG_SHA256_AMD64=b79ccc65a75d48156669dcfd009a15ea5a598ffeba65daa6d4c872172938bda3
ARG FFMPEG_SHA256_ARM64=7fc353aa098066503810ddfc6f464c0c7da8ff308587547ea7bd7f3058565d70

WORKDIR /build

COPY intel-runtime.sh ./

RUN apt-get update && \
  apt-get install --no-install-recommends -yqq \
  ca-certificates \
  curl \
  libaom3 \
  libdav1d7 \
  libde265-0 \
  libexif12 \
  libexpat1 \
  libgcc-s1 \
  libglib2.0-0t64 \
  libgomp1 \
  libgsf-1-114 \
  libhwy1t64 \
  libio-compress-brotli-perl \
  liblcms2-2 \
  liblqr-1-0 \
  libltdl7 \
  libmimalloc3 \
  libopenexr-3-1-30 \
  libopenjp2-7 \
  librsvg2-2 \
  libspng0 \
  libwebp7 \
  libwebpdemux2 \
  libwebpmux3 \
  ocl-icd-libopencl1 \
  perl \
  tini \
  zlib1g && \
  deb="jellyfin-ffmpeg7_${FFMPEG_VERSION}-resolute_${TARGETARCH}.deb" && \
  curl -fsSL --retry 3 -o "$deb" "https://github.com/jellyfin/jellyfin-ffmpeg/releases/download/v${FFMPEG_VERSION}/$deb" && \
  if [ "$TARGETARCH" = amd64 ]; then sha="$FFMPEG_SHA256_AMD64"; else sha="$FFMPEG_SHA256_ARM64"; fi && \
  echo "$sha  $deb" | sha256sum -c --quiet && \
  apt-get install --no-install-recommends -yqq "./$deb" && \
  ln -s /usr/lib/jellyfin-ffmpeg/ffmpeg /usr/lib/jellyfin-ffmpeg/ffprobe /usr/bin/ && \
  ./intel-runtime.sh && \
  (cd /usr/lib/jellyfin-ffmpeg/lib && \
  rm -f libdav1d.so* libfontconfig.so* libfreetype.so* libfribidi.so* libharfbuzz.so* libigdgmm.so* libz.so*) && \
  apt-get autoremove -yqq && \
  apt-get clean && \
  rm -rf /build/* /var/lib/apt/lists

COPY --from=libvips /usr/local/lib/ /usr/local/lib/
COPY --from=libvips /usr/local/bin/ /usr/local/bin/
COPY --from=geodata /build/geodata/ /build/geodata/
COPY policy.xml /etc/ImageMagick/policy.xml

ENV LD_LIBRARY_PATH=/usr/lib/wsl/lib \
  XDG_DATA_DIRS=/usr/lib/jellyfin-ffmpeg/share:/usr/local/share:/usr/share \
  MAGICK_CONFIGURE_PATH=/etc/ImageMagick

RUN ldconfig /usr/local/lib /usr/lib/jellyfin-ffmpeg/lib && \
  missing="$(find /usr/local/lib /usr/local/bin /usr/lib/jellyfin-ffmpeg -type f \( -name '*.so*' -o -perm -u+x \) \
  -exec ldd {} + 2>/dev/null | grep 'not found' | sort -u || true)" && \
  if [ -n "$missing" ]; then echo "$missing"; exit 1; fi && \
  vips --vips-version && ffmpeg -hide_banner -version | head -n 1 && magick -version | head -n 1

WORKDIR /usr/src/app
