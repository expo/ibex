#!/usr/bin/env bash
# Build and run the standalone C++ JSI adapter regression suite against React Native's
# JSI headers/sources under -O2, ASan+UBSan, and TSan.
#
# Usage:
#   ./crates/ibex-jsi/scripts/test-cpp.sh
#   RN_JSI_DIR=/path/to/ReactCommon/jsi ./crates/ibex-jsi/scripts/test-cpp.sh
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../../.." && pwd)"
cd "$REPO_ROOT"

CXX="${CXX:-clang++}"
RN_TAG="v0.89.1"
RN_BASE_URL="https://raw.githubusercontent.com/facebook/react-native/${RN_TAG}/packages/react-native/ReactCommon/jsi/jsi"

# Pinned SHA-256 digests for React Native v0.89.1 self-contained JSI sources.
SHA_JSI_H="db2f1ee9291340f3d05b11abdcdc3d12ac84c239e58599d4ef2ac06dbaa14d92"
SHA_JSI_INL_H="a6cbf72ee25991a25cd43049e96fb275c900e24da67d5c2b9581faaca11f06a4"
SHA_INSTRUMENTATION_H="1395779ad53ec372518b977d077e65a876215bc31a94cf049ed55d0a3d2426f4"
SHA_JSI_CPP="776c081489045bfe61d25d786e30adef2b1d3a0fb3b61e2afcf9f9cd2d0335cf"

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

fetch_and_verify() {
  local name="$1"
  local expected="$2"
  local dest="$3"
  curl -fsSL --retry 5 --retry-all-errors "${RN_BASE_URL}/${name}" -o "$dest"
  local actual
  actual="$(sha256_file "$dest")"
  if [[ "$actual" != "$expected" ]]; then
    echo "error: SHA-256 mismatch for ${name}: expected ${expected}, got ${actual}" >&2
    exit 1
  fi
}

if [[ -n "${RN_JSI_DIR:-}" ]]; then
  JSI_INCLUDE_ROOT="$RN_JSI_DIR"
else
  JSI_INCLUDE_ROOT="$TMP_DIR/rn-jsi"
  mkdir -p "$JSI_INCLUDE_ROOT/jsi"
  echo "Downloading pinned React Native ${RN_TAG} JSI headers/sources..."
  fetch_and_verify "jsi.h" "$SHA_JSI_H" "$JSI_INCLUDE_ROOT/jsi/jsi.h"
  fetch_and_verify "jsi-inl.h" "$SHA_JSI_INL_H" "$JSI_INCLUDE_ROOT/jsi/jsi-inl.h"
  fetch_and_verify "instrumentation.h" "$SHA_INSTRUMENTATION_H" "$JSI_INCLUDE_ROOT/jsi/instrumentation.h"
  fetch_and_verify "jsi.cpp" "$SHA_JSI_CPP" "$JSI_INCLUDE_ROOT/jsi/jsi.cpp"
fi

echo "Building libibex_jsi.a..."
# shellcheck disable=SC2086
cargo build -p ibex-jsi ${CARGO_ARGS:-}

TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
LIB_IBEX_JSI="$TARGET_DIR/debug/libibex_jsi.a"
if [[ ! -f "$LIB_IBEX_JSI" ]]; then
  echo "error: expected staticlib at $LIB_IBEX_JSI" >&2
  exit 1
fi

UNAME_S="$(uname -s)"
if [[ "$UNAME_S" == "Darwin" ]]; then
  PLATFORM_LIBS=(-framework CoreFoundation -framework Security)
else
  PLATFORM_LIBS=(-lpthread -ldl -lm)
fi

COMMON_INCLUDES=(
  -I"$REPO_ROOT/crates/ibex-jsi/cpp/include"
  -I"$REPO_ROOT/crates/ibex-jsi/cpp"
  -I"$REPO_ROOT/crates/ibex-jsi/include"
  -isystem "$JSI_INCLUDE_ROOT"
)

IBEX_SOURCES=(
  "$REPO_ROOT/crates/ibex-jsi/tests/cpp_adapter_tests.cpp"
  "$REPO_ROOT/crates/ibex-jsi/cpp/IbexRuntime.cpp"
  "$REPO_ROOT/crates/ibex-jsi/cpp/IbexRuntimeHost.cpp"
  "$REPO_ROOT/crates/ibex-jsi/cpp/IbexRuntimeObjects.cpp"
)
if [[ "$UNAME_S" == "Darwin" ]]; then
  COMMON_INCLUDES+=(-I"$REPO_ROOT/crates/ibex-jsi/apple")
  IBEX_SOURCES+=("$REPO_ROOT/crates/ibex-jsi/apple/IbexCollator.mm")
fi

run_config() {
  local label="$1"
  shift
  local bin="$TMP_DIR/ibex_cpp_tests_${label}"
  local jsi_obj="$TMP_DIR/jsi_${label}.o"
  echo "=== C++ adapter tests (${label}) ==="
  "$CXX" -std=c++20 "$@" -isystem "$JSI_INCLUDE_ROOT" \
    -c "$JSI_INCLUDE_ROOT/jsi/jsi.cpp" -o "$jsi_obj"
  "$CXX" -std=c++20 -Wall -Wextra -Werror "$@" \
    "${COMMON_INCLUDES[@]}" \
    "${IBEX_SOURCES[@]}" \
    "$jsi_obj" \
    "$LIB_IBEX_JSI" \
    "${PLATFORM_LIBS[@]}" \
    -o "$bin"
  "$bin"
}

run_config "O2" -O2

ASAN_OPTIONS="detect_leaks=0:halt_on_error=1:abort_on_error=1" \
UBSAN_OPTIONS="print_stacktrace=1:halt_on_error=1" \
  run_config "asan_ubsan" -O1 -g -fno-omit-frame-pointer \
    -fsanitize=address,undefined -fno-sanitize-recover=undefined

# TSan instruments only the C++ sources. Races with the Rust GC on `rawValue` are not detected.
TSAN_OPTIONS="halt_on_error=1" \
  run_config "tsan" -O1 -g -fno-omit-frame-pointer -fsanitize=thread
