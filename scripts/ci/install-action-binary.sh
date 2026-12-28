#!/usr/bin/env bash
# Install rustmetrics and optional helper binaries for the composite action.
# Driven exclusively via environment variables (never inline ${{ inputs.* }}).
set -euo pipefail

ACTION_PATH="${RM_ACTION_PATH:-${GITHUB_ACTION_PATH:-}}"
if [ -z "$ACTION_PATH" ]; then
  ACTION_PATH="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
fi
TOOL_ROOT="${RUNNER_TEMP:-/tmp}/rustmetrics-tool"
BIN_DIR="$TOOL_ROOT/bin"
mkdir -p "$BIN_DIR" "$HOME/.cargo/bin"

RM_VERSION="${RM_VERSION:-v0.2.1}"
RM_REQUIRE_CHECKSUM="${RM_REQUIRE_CHECKSUM:-true}"
RM_COMMIT_SHA="${RM_COMMIT_SHA:-}"
RM_INSTALL_LLVM_COV="${RM_INSTALL_LLVM_COV:-true}"
RM_INSTALL_MACHETE="${RM_INSTALL_MACHETE:-false}"

case "$RM_REQUIRE_CHECKSUM" in
  true|false) ;;
  *)
    echo "::error::invalid require-checksum value '$RM_REQUIRE_CHECKSUM' (expected 'true' or 'false')" >&2
    exit 1
    ;;
esac

if [ -n "$RM_COMMIT_SHA" ] && [[ ! "$RM_COMMIT_SHA" =~ ^[0-9a-fA-F]{40}$ ]]; then
  echo "::error::invalid commit-sha '$RM_COMMIT_SHA': expected a full 40-character hexadecimal commit SHA" >&2
  exit 1
fi

# Prefer GitHub's RUNNER_OS for OS semantics so checksum tool selection and target
# mapping stay consistent (and testable on Linux with RUNNER_OS=macOS).
case "${RUNNER_OS:-}" in
  macOS) OS="Darwin" ;;
  Linux) OS="Linux" ;;
  *) OS="$(uname -s)" ;;
esac
ARCH="$(uname -m)"

TRIPLE=""
LLVM_COV_SHA=""
MACHETE_SHA=""
case "$OS/$ARCH" in
  Linux/x86_64)
    TRIPLE="x86_64-unknown-linux-musl"
    LLVM_COV_SHA="bbb821cd0a04d712d80a667724b86139373fdf534e51cdbf158ece6d90613267"
    MACHETE_SHA="785d381985140ffa172246d82089adeb7f2eb9c774d961c48f77a4494023afb5"
    ;;
  Linux/aarch64|Linux/arm64)
    TRIPLE="aarch64-unknown-linux-musl"
    LLVM_COV_SHA="b167ba9b715c7d250583b39e7f5c69ede91e68eafe0d40d2b447b13bb4278505"
    MACHETE_SHA="32271da65eee1b52af60aad7ed34c0466d05b58988fbaeadda510bcef5765282"
    ;;
  Darwin/x86_64)
    TRIPLE="x86_64-apple-darwin"
    LLVM_COV_SHA="00bd9128d1212c7643f7a9251313999f38d4ffa0dc1de309b8a83e92b7c54683"
    MACHETE_SHA="19c7384d636a27032ff0b4695b67e79b75a366e5c0573b220bd12bc71b59b435"
    ;;
  Darwin/arm64)
    TRIPLE="aarch64-apple-darwin"
    LLVM_COV_SHA="9e913b05b0c9760dd1149be824af3f57aa2f5123d546f6a15f200bd24f48ae21"
    MACHETE_SHA="0659860970e26179d730d1a2e99fc6513e41fea122ad5451d7ae43234fc1ebab"
    ;;
esac

WORK_DIR="$(mktemp -d "${RUNNER_TEMP:-/tmp}/rustmetrics-install.XXXXXX")"
trap 'rm -rf "$WORK_DIR"' EXIT

sha256_of() {
  if [ "$OS" = "Darwin" ]; then
    shasum -a 256 "$1" | cut -d' ' -f1
  else
    sha256sum "$1" | cut -d' ' -f1
  fi
}

verify_sha() {
  local file="$1" expected="$2" actual
  actual="$(sha256_of "$file")"
  if [ "$actual" != "$expected" ]; then
    echo "::error::sha256 mismatch for $file: expected $expected, got $actual" >&2
    exit 1
  fi
}

verify_tarball_sha256() {
  local asset="$1"
  if [ "$OS" = "Darwin" ]; then
    (cd "$WORK_DIR" && shasum -a 256 -c "${asset}.sha256")
  else
    (cd "$WORK_DIR" && sha256sum -c "${asset}.sha256")
  fi
}

cargo_install_git() {
  local args=(install --locked --git https://github.com/kevincouton/rustmetrics --root "$TOOL_ROOT")
  if [ -n "$RM_COMMIT_SHA" ]; then
    echo "Installing rustmetrics from git commit $RM_COMMIT_SHA (--rev)..." >&2
    args+=(--rev "$RM_COMMIT_SHA")
  else
    echo "Installing rustmetrics from git tag $RM_VERSION (--tag; set commit-sha to pin a commit digest)..." >&2
    args+=(--tag "$RM_VERSION")
  fi
  cargo "${args[@]}"
}

install_rustmetrics_source_checkout() {
  echo "Building rustmetrics from action source at $ACTION_PATH..." >&2
  CARGO_TARGET_DIR="$ACTION_PATH/target" cargo build --release --locked --manifest-path "$ACTION_PATH/Cargo.toml"
  cp "$ACTION_PATH/target/release/rustmetrics" "$BIN_DIR/rustmetrics"
  chmod +x "$BIN_DIR/rustmetrics"
}

install_rustmetrics_prebuilt_or_fallback() {
  if [ -z "$TRIPLE" ]; then
    echo "::notice::No prebuilt rustmetrics target for $OS/$ARCH; falling back to cargo install from git." >&2
    cargo_install_git
    return
  fi

  local version_num asset url tar_path sum_path
  version_num="${RM_VERSION#v}"
  asset="rustmetrics-${version_num}-${TRIPLE}.tar.gz"
  url="https://github.com/kevincouton/rustmetrics/releases/download/${RM_VERSION}/${asset}"
  tar_path="$WORK_DIR/$asset"
  sum_path="$WORK_DIR/${asset}.sha256"

  if ! curl -fsSL "$url" -o "$tar_path"; then
    echo "::notice::Prebuilt asset $asset download failed at $RM_VERSION; falling back to source cargo install from git." >&2
    cargo_install_git
    return
  fi

  if [ "$RM_REQUIRE_CHECKSUM" = "true" ]; then
    if ! curl -fsSL "${url}.sha256" -o "$sum_path"; then
      echo "::error::checksum asset ${asset}.sha256 is missing or unreachable and require-checksum is 'true'; refusing unverified binary and refusing source fallback after a successful tarball download" >&2
      exit 1
    fi
    if ! verify_tarball_sha256 "$asset"; then
      echo "::error::checksum mismatch for $asset (sha256 verification failed); refusing to install unverified binary" >&2
      exit 1
    fi
    echo "sha256 checksum verified for $asset" >&2
  else
    echo "::warning::require-checksum is 'false'; installing $asset WITHOUT sha256 verification (only for trusted custom forks)" >&2
  fi

  tar -xzf "$tar_path" -C "$BIN_DIR" rustmetrics
  chmod +x "$BIN_DIR/rustmetrics"
}

install_helpers() {
  if [ "$RM_INSTALL_LLVM_COV" = "true" ]; then
    if command -v rustup >/dev/null 2>&1; then
      rustup component add llvm-tools-preview
    fi
    if ! command -v cargo-llvm-cov >/dev/null 2>&1; then
      if [ -n "$LLVM_COV_SHA" ]; then
        echo "Installing cargo-llvm-cov v0.9.4 prebuilt binary (sha256-verified)..." >&2
        local llvm_name="cargo-llvm-cov-$TRIPLE"
        local llvm_tar="$WORK_DIR/${llvm_name}.tar.gz"
        curl -fsSL "https://github.com/taiki-e/cargo-llvm-cov/releases/download/v0.9.4/${llvm_name}.tar.gz" -o "$llvm_tar"
        verify_sha "$llvm_tar" "$LLVM_COV_SHA"
        tar -xzf "$llvm_tar" -C "$HOME/.cargo/bin" cargo-llvm-cov
        chmod +x "$HOME/.cargo/bin/cargo-llvm-cov"
      else
        cargo install --locked --version 0.9.4 cargo-llvm-cov
      fi
    fi
  fi

  if [ "$RM_INSTALL_MACHETE" = "true" ] && ! command -v cargo-machete >/dev/null 2>&1; then
    if [ -n "$MACHETE_SHA" ]; then
      echo "Installing cargo-machete v0.10.1 prebuilt binary (sha256-verified)..." >&2
      local machete_name="cargo-machete-v0.10.1-$TRIPLE"
      local machete_tar="$WORK_DIR/${machete_name}.tar.gz"
      curl -fsSL "https://github.com/bnjbvr/cargo-machete/releases/download/v0.10.1/${machete_name}.tar.gz" -o "$machete_tar"
      verify_sha "$machete_tar" "$MACHETE_SHA"
      mkdir -p "$WORK_DIR/machete-x"
      tar -xzf "$machete_tar" -C "$WORK_DIR/machete-x"
      cp "$WORK_DIR/machete-x/${machete_name}/cargo-machete" "$HOME/.cargo/bin/cargo-machete"
      chmod +x "$HOME/.cargo/bin/cargo-machete"
    else
      cargo install --locked --version 0.10.1 cargo-machete
    fi
  fi
}

if [ "$RM_VERSION" = "source" ]; then
  install_rustmetrics_source_checkout
else
  install_rustmetrics_prebuilt_or_fallback
fi

install_helpers
export PATH="$HOME/.cargo/bin:$PATH"
"$BIN_DIR/rustmetrics" --help >/dev/null
echo "rustmetrics binary ready at $BIN_DIR/rustmetrics" >&2
