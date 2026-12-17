#!/usr/bin/env bash
set -euo pipefail

# Build crates/figma-ohos (Rust N-API library) for OpenHarmony 6.1+ and copy into ohos/entry/libs/
#
# Prerequisites:
#   - Rust target: rustup target add aarch64-unknown-linux-ohos
#   - OpenHarmony 6.1+ NDK (OHOS_NDK_HOME) OR ohos-rs CLI (`cargo install ohrs`)
#   - DevEco Studio / hvigorw to assemble the final .hap package

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ARCH="${1:-arm64}"

case "$ARCH" in
  arm64|aarch64)
    RUST_TARGET="aarch64-unknown-linux-ohos"
    OHOS_ABI="arm64-v8a"
    CLANG_TRIPLE="aarch64-linux-ohos"
    ;;
  x86_64|x64)
    RUST_TARGET="x86_64-unknown-linux-ohos"
    OHOS_ABI="x86_64"
    CLANG_TRIPLE="x86_64-linux-ohos"
    ;;
  *)
    echo "Usage: $0 [arm64|x86_64]" >&2
    exit 1
    ;;
esac

OUT_DIR="$ROOT_DIR/ohos/entry/libs/$OHOS_ABI"
mkdir -p "$OUT_DIR"

if command -v ohrs >/dev/null 2>&1; then
  echo "[build-ohos] Building with ohrs for $RUST_TARGET..."
  (cd "$ROOT_DIR/crates/figma-ohos" && ohrs build --release --arch "$ARCH" -- --features ohos-napi)
  cp "$ROOT_DIR/target/$RUST_TARGET/release/libfigma_ohos.so" "$OUT_DIR/libfigma_ohos.so"
elif [[ -n "${OHOS_NDK_HOME:-}" ]]; then
  echo "[build-ohos] Building with OHOS_NDK_HOME=$OHOS_NDK_HOME for $RUST_TARGET..."
  LLVM_BIN="$OHOS_NDK_HOME/llvm/bin"
  SYSROOT="$OHOS_NDK_HOME/sysroot"
  LINKER_WRAPPER="$(mktemp)"
  trap 'rm -f "$LINKER_WRAPPER"' EXIT
  cat > "$LINKER_WRAPPER" <<EOF
#!/usr/bin/env bash
exec "$LLVM_BIN/clang" --target=$CLANG_TRIPLE --sysroot="$SYSROOT" -D__MUSL__ "\$@"
EOF
  chmod +x "$LINKER_WRAPPER"

  TARGET_ENV="CARGO_TARGET_${RUST_TARGET^^}"
  TARGET_ENV="${TARGET_ENV//-/_}"

  env \
    "${TARGET_ENV}_LINKER=$LINKER_WRAPPER" \
    "CC_${RUST_TARGET//-/_}=$LLVM_BIN/clang" \
    "AR_${RUST_TARGET//-/_}=$LLVM_BIN/llvm-ar" \
    "CFLAGS_${RUST_TARGET//-/_}=--target=$CLANG_TRIPLE --sysroot=$SYSROOT -D__MUSL__" \
    cargo build --release -p figma-ohos --features ohos-napi --target "$RUST_TARGET"

  cp "$ROOT_DIR/target/$RUST_TARGET/release/libfigma_ohos.so" "$OUT_DIR/libfigma_ohos.so"
else
  echo "Error: Neither 'ohrs' nor 'OHOS_NDK_HOME' is set." >&2
  echo "Set OHOS_NDK_HOME=/path/to/openharmony-6.1/native or install ohrs ('cargo install ohrs')." >&2
  exit 1
fi

echo "[build-ohos] Installed $OUT_DIR/libfigma_ohos.so"

if command -v hvigorw >/dev/null 2>&1; then
  echo "[build-ohos] Assembling OpenHarmony HAP via hvigorw..."
  (cd "$ROOT_DIR/ohos" && hvigorw assembleHap --mode module -p product=default -p buildMode=release --no-daemon)
else
  echo "[build-ohos] Native library ready. Open '$ROOT_DIR/ohos' in DevEco Studio (OpenHarmony 6.1+) or run hvigorw to build the .hap."
fi
