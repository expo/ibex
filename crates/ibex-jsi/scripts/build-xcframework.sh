#!/usr/bin/env bash
set -euo pipefail

# Build IbexJSICore.xcframework from crates/ibex-jsi for iOS device + iOS Simulator
# (and optionally macOS arm64).
#
# Usage:
#   ./scripts/build-xcframework.sh [--debug] [--no-compiler] [--with-macos]

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRATE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$CRATE_DIR/../.." && pwd)"

PROFILE="release"
CARGO_PROFILE_FLAG="--release"
CARGO_FEATURE_FLAGS=()
WITH_MACOS=0

for arg in "$@"; do
  case "$arg" in
    --debug)
      PROFILE="debug"
      CARGO_PROFILE_FLAG=""
      ;;
    --no-compiler)
      CARGO_FEATURE_FLAGS=(--no-default-features --features "intl,web-apis")
      ;;
    --with-macos)
      WITH_MACOS=1
      ;;
    -h|--help)
      sed -n '3,9p' "$0"
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 1
      ;;
  esac
done

export PATH="$HOME/.cargo/bin:$PATH"

OUT_DIR="$CRATE_DIR/apple/Products"
XCFRAMEWORK="$OUT_DIR/IbexJSICore.xcframework"
HEADERS_DIR="$CRATE_DIR/include"
STAGE_DIR="$REPO_ROOT/target/ibex-jsi-xcframework-stage"

rm -rf "$STAGE_DIR" "$XCFRAMEWORK"
mkdir -p "$OUT_DIR" "$STAGE_DIR"

build_target() {
  local triple="$1"
  echo "==> Building ibex-jsi ($PROFILE) for $triple"
  local cmd=(cargo build -p ibex-jsi --target "$triple" --offline)
  if [[ -n "$CARGO_PROFILE_FLAG" ]]; then
    cmd+=("$CARGO_PROFILE_FLAG")
  fi
  if [[ ${#CARGO_FEATURE_FLAGS[@]} -gt 0 ]]; then
    cmd+=("${CARGO_FEATURE_FLAGS[@]}")
  fi
  (cd "$REPO_ROOT" && "${cmd[@]}")
}

build_target "aarch64-apple-ios"
build_target "aarch64-apple-ios-sim"

IOS_DEVICE_LIB="$REPO_ROOT/target/aarch64-apple-ios/$PROFILE/libibex_jsi.a"
IOS_SIM_ARM64_LIB="$REPO_ROOT/target/aarch64-apple-ios-sim/$PROFILE/libibex_jsi.a"
IOS_SIM_LIB="$IOS_SIM_ARM64_LIB"

# If x86_64-apple-ios is installed, combine arm64 + x86_64 simulator slices via lipo.
if rustup target list --installed | grep -qx "x86_64-apple-ios"; then
  build_target "x86_64-apple-ios"
  IOS_SIM_LIB="$STAGE_DIR/libibex_jsi_sim.a"
  lipo -create \
    "$IOS_SIM_ARM64_LIB" \
    "$REPO_ROOT/target/x86_64-apple-ios/$PROFILE/libibex_jsi.a" \
    -output "$IOS_SIM_LIB"
fi

XC_ARGS=(
  -create-xcframework
  -library "$IOS_DEVICE_LIB" -headers "$HEADERS_DIR"
  -library "$IOS_SIM_LIB" -headers "$HEADERS_DIR"
)

if [[ "$WITH_MACOS" -eq 1 ]]; then
  build_target "aarch64-apple-darwin"
  XC_ARGS+=(
    -library "$REPO_ROOT/target/aarch64-apple-darwin/$PROFILE/libibex_jsi.a"
    -headers "$HEADERS_DIR"
  )
fi

XC_ARGS+=(-output "$XCFRAMEWORK")

echo "==> Creating $XCFRAMEWORK"
xcodebuild "${XC_ARGS[@]}"

echo "Done: $XCFRAMEWORK"
