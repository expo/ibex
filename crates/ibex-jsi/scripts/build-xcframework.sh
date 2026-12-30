#!/usr/bin/env bash
set -euo pipefail

# Build IbexJSICore.xcframework from crates/ibex-jsi for iOS device + iOS Simulator
# (and optionally macOS arm64).
#
# Usage:
#   ./scripts/build-xcframework.sh [--debug] [--size] [--no-compiler] [--no-intl] [--collator-data] [--with-macos]

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRATE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$CRATE_DIR/../.." && pwd)"

PROFILE="release"
CARGO_PROFILE_FLAG=(--release)
WITH_COMPILER=1
WITH_INTL=1
WITH_COLLATOR_DATA=0
WITH_MACOS=0

for arg in "$@"; do
  case "$arg" in
    --debug)
      PROFILE="debug"
      CARGO_PROFILE_FLAG=()
      ;;
    --size)
      PROFILE="release-size"
      CARGO_PROFILE_FLAG=(--profile release-size)
      ;;
    --no-compiler)
      WITH_COMPILER=0
      ;;
    --no-intl)
      WITH_INTL=0
      ;;
    --collator-data)
      WITH_COLLATOR_DATA=1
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

FEATURES_LIST=("web-apis")
if [[ "$WITH_COMPILER" -eq 1 ]]; then
  FEATURES_LIST+=("compiler")
fi
if [[ "$WITH_INTL" -eq 1 ]]; then
  FEATURES_LIST+=("intl")
fi
# The order of strings from ICU4X, the same on all devices, instead of the platform (LLP 0038 §7).
if [[ "$WITH_COLLATOR_DATA" -eq 1 ]]; then
  if [[ "$WITH_INTL" -eq 0 ]]; then
    echo "--collator-data needs Intl, so it does not work with --no-intl" >&2
    exit 1
  fi
  FEATURES_LIST+=("collator-data")
fi
FEATURES_CSV="$(IFS=,; echo "${FEATURES_LIST[*]}")"
CARGO_FEATURE_FLAGS=(--no-default-features --features "$FEATURES_CSV")

export PATH="$HOME/.cargo/bin:$PATH"

OUT_DIR="$CRATE_DIR/apple/Products"
XCFRAMEWORK="$OUT_DIR/IbexJSICore.xcframework"
HEADERS_DIR="$CRATE_DIR/include"
STAGE_DIR="$REPO_ROOT/target/ibex-jsi-xcframework-stage"

rm -rf "$STAGE_DIR" "$XCFRAMEWORK"
mkdir -p "$OUT_DIR" "$STAGE_DIR"

build_target() {
  local triple="$1"
  echo "==> Building ibex-jsi ($PROFILE, features=$FEATURES_CSV) for $triple"
  # Use `cargo rustc --lib --crate-type staticlib` so Cargo does not co-build the
  # `rlib` target, which silently disables fat LTO on `libibex_jsi.a`.
  local cmd=(cargo rustc --locked --offline -p ibex-jsi --lib --crate-type staticlib --target "$triple")
  if [[ ${#CARGO_PROFILE_FLAG[@]} -gt 0 ]]; then
    cmd+=("${CARGO_PROFILE_FLAG[@]}")
  fi
  if [[ ${#CARGO_FEATURE_FLAGS[@]} -gt 0 ]]; then
    cmd+=("${CARGO_FEATURE_FLAGS[@]}")
  fi
  local extra_rustflags="${RUSTFLAGS:-}"
  if [[ "$PROFILE" != "debug" ]]; then
    extra_rustflags="-Cforce-unwind-tables=no${extra_rustflags:+ $extra_rustflags}"
  fi
  local env_args=(RUSTFLAGS="$extra_rustflags")
  if [[ "$triple" == *"-apple-ios"* ]]; then
    env_args+=(IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-15.1}")
  fi
  (cd "$REPO_ROOT" && env "${env_args[@]}" "${cmd[@]}")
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
