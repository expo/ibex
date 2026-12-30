#!/usr/bin/env bash
set -euo pipefail

# Build libibex_jsi.a slices from crates/ibex-jsi for Android ABIs and stage them
# into crates/ibex-jsi/android/prebuilt/<abi>/libibex_jsi.a.
#
# Usage:
#   ./scripts/build-android.sh [--debug] [--size] [--no-compiler] [--no-intl] [--collator-data] [--abis <csv>] [--api <level>]

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRATE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$CRATE_DIR/../.." && pwd)"

PROFILE="release"
CARGO_PROFILE_FLAG=(--release)
WITH_COMPILER=1
WITH_INTL=1
WITH_COLLATOR_DATA=0
ABIS_ARG=""
ANDROID_API="${ANDROID_API_LEVEL:-24}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug)
      PROFILE="debug"
      CARGO_PROFILE_FLAG=()
      shift
      ;;
    --size)
      PROFILE="release-size"
      CARGO_PROFILE_FLAG=(--profile release-size)
      shift
      ;;
    --no-compiler)
      WITH_COMPILER=0
      shift
      ;;
    --no-intl)
      WITH_INTL=0
      shift
      ;;
    --collator-data)
      WITH_COLLATOR_DATA=1
      shift
      ;;
    --abis)
      if [[ $# -lt 2 ]]; then
        echo "Missing value for --abis" >&2
        exit 1
      fi
      ABIS_ARG="$2"
      shift 2
      ;;
    --api)
      if [[ $# -lt 2 ]]; then
        echo "Missing value for --api" >&2
        exit 1
      fi
      ANDROID_API="$2"
      shift 2
      ;;
    -h|--help)
      sed -n '3,9p' "$0"
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 1
      ;;
  esac
done

if [[ -n "${HOME:-}" ]]; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi

find_ndk() {
  local candidates=()
  if [[ -n "${ANDROID_NDK_HOME:-}" ]]; then
    candidates+=("$ANDROID_NDK_HOME")
  fi
  if [[ -n "${ANDROID_NDK_ROOT:-}" ]]; then
    candidates+=("$ANDROID_NDK_ROOT")
  fi
  local sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-${HOME:+$HOME/Library/Android/sdk}}}"
  if [[ -n "$sdk" && -d "$sdk/ndk" ]]; then
    local d
    while IFS= read -r d; do
      candidates+=("$d")
    done < <(find "$sdk/ndk" -mindepth 1 -maxdepth 1 -type d | sort -rV)
  fi
  for dir in ${candidates[@]+"${candidates[@]}"}; do
    if [[ -d "$dir/toolchains/llvm/prebuilt" ]]; then
      echo "$dir"
      return 0
    fi
  done
  return 1
}

NDK_DIR="$(find_ndk || true)"
if [[ -z "$NDK_DIR" ]]; then
  echo "Android NDK not found. Set ANDROID_NDK_HOME or install NDK under ANDROID_HOME/ndk." >&2
  exit 1
fi

HOST_TAG=""
for tag in darwin-arm64 darwin-x86_64 linux-x86_64; do
  if [[ -x "$NDK_DIR/toolchains/llvm/prebuilt/$tag/bin/llvm-ar" ]]; then
    HOST_TAG="$tag"
    break
  fi
done
if [[ -z "$HOST_TAG" ]]; then
  echo "Could not locate LLVM prebuilt toolchain under $NDK_DIR/toolchains/llvm/prebuilt" >&2
  exit 1
fi
TOOLCHAIN_BIN="$NDK_DIR/toolchains/llvm/prebuilt/$HOST_TAG/bin"

abi_to_triple() {
  case "$1" in
    arm64-v8a) echo "aarch64-linux-android" ;;
    x86_64) echo "x86_64-linux-android" ;;
    *)
      echo "Unsupported Android ABI: $1 (supported: arm64-v8a, x86_64)" >&2
      return 1
      ;;
  esac
}

abi_to_clang_prefix() {
  case "$1" in
    arm64-v8a) echo "aarch64-linux-android" ;;
    x86_64) echo "x86_64-linux-android" ;;
    *) return 1 ;;
  esac
}

INSTALLED_TARGETS="$(rustup target list --installed)"
ABIS=()
if [[ -n "$ABIS_ARG" ]]; then
  IFS=',' read -ra RAW_ABIS <<< "$ABIS_ARG"
  for abi in "${RAW_ABIS[@]}"; do
    abi="${abi// /}"
    [[ -z "$abi" ]] && continue
    triple="$(abi_to_triple "$abi")"
    if ! printf '%s\n' "$INSTALLED_TARGETS" | grep -qx "$triple"; then
      echo "Rust target $triple (for $abi) is not installed. Run: rustup target add $triple" >&2
      exit 1
    fi
    ABIS+=("$abi")
  done
else
  for abi in arm64-v8a x86_64; do
    triple="$(abi_to_triple "$abi")"
    if printf '%s\n' "$INSTALLED_TARGETS" | grep -qx "$triple"; then
      ABIS+=("$abi")
    fi
  done
fi

if [[ ${#ABIS[@]} -eq 0 ]]; then
  echo "No Android Rust targets installed. Install at least one, e.g.:" >&2
  echo "  rustup target add aarch64-linux-android" >&2
  exit 1
fi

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

OUT_DIR="$CRATE_DIR/android/prebuilt"
mkdir -p "$OUT_DIR"

build_abi() {
  local abi="$1"
  local triple
  triple="$(abi_to_triple "$abi")"
  local clang_prefix
  clang_prefix="$(abi_to_clang_prefix "$abi")"
  local cc_bin="$TOOLCHAIN_BIN/${clang_prefix}${ANDROID_API}-clang"
  local ar_bin="$TOOLCHAIN_BIN/llvm-ar"
  local ranlib_bin="$TOOLCHAIN_BIN/llvm-ranlib"

  if [[ ! -x "$cc_bin" ]]; then
    echo "NDK compiler not found: $cc_bin (try adjusting --api)" >&2
    exit 1
  fi

  local triple_under="${triple//-/_}"
  local triple_upper
  triple_upper="$(printf '%s' "$triple_under" | tr '[:lower:]' '[:upper:]')"

  echo "==> Building ibex-jsi ($PROFILE, api=$ANDROID_API, features=$FEATURES_CSV) for $abi ($triple)"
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

  local env_args=(
    "CC_${triple_under}=${cc_bin}"
    "AR_${triple_under}=${ar_bin}"
    "RANLIB_${triple_under}=${ranlib_bin}"
    "CARGO_TARGET_${triple_upper}_LINKER=${cc_bin}"
    "RUSTFLAGS=${extra_rustflags}"
  )

  (cd "$REPO_ROOT" && env "${env_args[@]}" "${cmd[@]}")

  local src_lib="$REPO_ROOT/target/$triple/$PROFILE/libibex_jsi.a"
  local dst_dir="$OUT_DIR/$abi"
  mkdir -p "$dst_dir"
  cp "$src_lib" "$dst_dir/libibex_jsi.a"
  echo "    Staged: $dst_dir/libibex_jsi.a ($(wc -c < "$dst_dir/libibex_jsi.a" | tr -d ' ') bytes)"
}

for abi in "${ABIS[@]}"; do
  build_abi "$abi"
done

echo "Done: $OUT_DIR (${ABIS[*]})"
