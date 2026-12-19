FROM mcr.microsoft.com/playwright:v1.65.1-noble@sha256:1507cbfc550a63a6b7396791ca4f00df17beb56342d2447b3f106c306f525579
ENV DEBIAN_FRONTEND=noninteractive
RUN sed -i -e 's|http://azure.archive.ubuntu.com/ubuntu|https://mirrors.aliyun.com/ubuntu|g' \
    -e 's|http://security.ubuntu.com/ubuntu|https://mirrors.aliyun.com/ubuntu|g' /etc/apt/sources.list.d/ubuntu.sources \
    && printf 'Acquire::Retries "1"; Acquire::https::Timeout "20"; Acquire::http::Timeout "20";\n' >/etc/apt/apt.conf.d/80fury-verification \
    && apt-get update && apt-get install -y --no-install-recommends \
    build-essential pkg-config curl ca-certificates libssl-dev \
    libgtk-3-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev \
    libsecret-1-dev dbus-x11 gnome-keyring python3-gi python3-pyatspi python3-cryptography \
    gir1.2-atspi-2.0 at-spi2-core xauth openbox unzip xz-utils \
    && mkdir /tmp/fury-docker-cli && cd /tmp/fury-docker-cli \
    && apt-get download docker.io \
    && dpkg-deb -x ./*.deb /tmp/fury-docker-cli/extract \
    && cp /tmp/fury-docker-cli/extract/usr/bin/docker /usr/local/bin/docker \
    && cd / && rm -rf /tmp/fury-docker-cli /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo
RUN curl --fail --silent --show-error --location \
    https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init \
    --output /tmp/rustup-init \
    && chmod 755 /tmp/rustup-init \
    && /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.100.0 \
    --component rustfmt --component clippy \
    && rm /tmp/rustup-init
ENV PATH=/opt/cargo/bin:$PATH CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target \
    CARGO_BUILD_JOBS=6 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 \
    PYTHONDONTWRITEBYTECODE=1
WORKDIR /workspace
