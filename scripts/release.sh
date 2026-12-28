    #!/usr/bin/env bash
    # Build a statically linked musl release tarball and sha256 sidecar.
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
    if [ "$TARGET" = "x86_64-unknown-linux-musl" ] && command -v musl-gcc >/dev/null 2>&1; then
      export CC_x86_64_unknown_linux_musl=musl-gcc
    fi

    cargo build --release --locked --target "$TARGET"
    rm -rf "$DIST_DIR"
    mkdir -p "$DIST_DIR"
    cp "target/${TARGET}/release/rustmetrics" "$DIST_DIR/rustmetrics"
    cp LICENSE-MIT LICENSE-APACHE "$DIST_DIR/"
    tar -czf "target/${ASSET}" -C "$DIST_DIR" rustmetrics LICENSE-MIT LICENSE-APACHE
    (cd target && sha256sum "$ASSET" > "${ASSET}.sha256")
    echo "Built target/${ASSET} and target/${ASSET}.sha256"
