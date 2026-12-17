#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ARCH="${1:-aarch64}"
DIST_DIR="$ROOT_DIR/dist"
mkdir -p "$DIST_DIR"

case "$ARCH" in
  arm64|aarch64)
    PLATFORM="linux/arm64"
    RPM_ARCH="aarch64"
    ;;
  x64|amd64|x86_64)
    PLATFORM="linux/amd64"
    RPM_ARCH="x86_64"
    ;;
  *)
    echo "Usage: $0 [aarch64|x86_64]" >&2
    exit 1
    ;;
esac

IMAGE="registry.fedoraproject.org/fedora:44"

if [[ "$RPM_ARCH" == "$(uname -m)" && -x "$ROOT_DIR/target/release/figma" ]]; then
  echo "[build-rpm] Packaging prebuilt native $RPM_ARCH binary in $IMAGE..."
  podman run --rm --platform "$PLATFORM" \
    -v "$ROOT_DIR:/src:Z" \
    "$IMAGE" bash -euo pipefail -c '
      dnf install -y -q rpm-build
      mkdir -p /root/rpmbuild/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
      cp /src/target/release/figma /root/rpmbuild/SOURCES/figma
      cp /src/packaging/figma.desktop /root/rpmbuild/SOURCES/figma.desktop
      cp /src/assets/figma-icon.svg /root/rpmbuild/SOURCES/figma.svg
      cp /src/packaging/figma.spec /root/rpmbuild/SPECS/figma.spec
      rpmbuild -bb /root/rpmbuild/SPECS/figma.spec
      cp /root/rpmbuild/RPMS/'"$RPM_ARCH"'/figma-*.rpm /src/dist/
    '
else
  echo "[build-rpm] Building $RPM_ARCH binary and RPM in $IMAGE ($PLATFORM)..."
  podman run --rm --platform "$PLATFORM" \
    -v "$ROOT_DIR:/src:Z" \
    -v "$HOME/.cargo/registry:/root/.cargo/registry:Z" \
    "$IMAGE" bash -euo pipefail -c '
      dnf install -y -q rust cargo gcc pkgconf-pkg-config gtk3-devel webkit2gtk4.1-devel libsoup3-devel rpm-build
      cd /src
      CARGO_TARGET_DIR=/tmp/cargo-target cargo build --release -p figma
      mkdir -p /root/rpmbuild/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
      cp /tmp/cargo-target/release/figma /root/rpmbuild/SOURCES/figma
      cp /src/packaging/figma.desktop /root/rpmbuild/SOURCES/figma.desktop
      cp /src/assets/figma-icon.svg /root/rpmbuild/SOURCES/figma.svg
      cp /src/packaging/figma.spec /root/rpmbuild/SPECS/figma.spec
      rpmbuild -bb /root/rpmbuild/SPECS/figma.spec
      cp /root/rpmbuild/RPMS/'"$RPM_ARCH"'/figma-*.rpm /src/dist/
    '
fi

ls -lh "$DIST_DIR"/figma-*"$RPM_ARCH"*.rpm
