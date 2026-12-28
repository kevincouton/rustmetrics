#!/usr/bin/env bash
# Build a statically linked release tarball and sha256 sidecar.
# Usage: scripts/release.sh [version] [target]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="${1:-$(python3 - <<'PY'
import tomllib
with open("Cargo.toml", "rb") as f:
    print(tomllib.load(f)["package"]["version"])
PY
)}"
TARGET="${2:-x86_64-unknown-linux-musl}"
DIST_DIR="target/release-dist/${TARGET}"
ASSET="rustmetrics-${VERSION}-${TARGET}.tar.gz"

export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
if [[ "$TARGET" == *-linux-musl ]] && command -v musl-gcc >/dev/null 2>&1; then
  CC_KEY="CC_${TARGET//-/_}"
  export "$CC_KEY=musl-gcc"
fi

cargo build --release --locked --target "$TARGET"
rm -rf "$DIST_DIR"
mkdir -p "$DIST_DIR"
cp "target/${TARGET}/release/rustmetrics" "$DIST_DIR/rustmetrics"
cp LICENSE-MIT LICENSE-APACHE "$DIST_DIR/"
tar -czf "target/${ASSET}" -C "$DIST_DIR" rustmetrics LICENSE-MIT LICENSE-APACHE
if command -v sha256sum >/dev/null 2>&1; then
  (cd target && sha256sum "$ASSET" > "${ASSET}.sha256" && sha256sum -c "${ASSET}.sha256")
else
  (cd target && shasum -a 256 "$ASSET" > "${ASSET}.sha256" && shasum -a 256 -c "${ASSET}.sha256")
fi
echo "Built target/${ASSET} and target/${ASSET}.sha256"
