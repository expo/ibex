#!/usr/bin/env bash
# Report how much Ibex adds to a phone app, and how that changed since a base revision.
#
#   scripts/mobile-size.sh <android|ios> [<base revision>]
#
# Android needs ANDROID_NDK_HOME or ANDROID_NDK_LATEST_HOME. iOS needs Xcode.
# The report is Markdown on stdout. Growth over 32 KB adds a GitHub warning and never fails:
# iOS pads each segment to 16 KB, so a smaller step can be padding alone.
set -euo pipefail

WARN_BYTES=32768
platform="${1:-}"
base="${2:-}"
cd "$(dirname "$0")/.."
root="$PWD"
out="$root/target/mobile-size/$platform"

flags="-Cforce-unwind-tables=no"
case "$platform" in
  android)
    name=Android target=aarch64-linux-android file=libibex_mobile_size.so
    ndk="${ANDROID_NDK_HOME:-${ANDROID_NDK_LATEST_HOME:?set ANDROID_NDK_HOME}}"
    bin="$(echo "$ndk"/toolchains/llvm/prebuilt/*/bin)"
    export CC_aarch64_linux_android="$bin/aarch64-linux-android29-clang"
    export AR_aarch64_linux_android="$bin/llvm-ar"
    export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
    # The link flags of an Exact release build.
    flags="$flags -Clink-arg=-Wl,--gc-sections,--icf=all,--pack-dyn-relocs=android+relr,-z,max-page-size=16384"
    ;;
  ios)
    name=iOS target=aarch64-apple-ios file=libibex_mobile_size.dylib
    export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-17.0}"
    ;;
  *) sed -n '2,8s/^# \{0,1\}//p' "$0" >&2; exit 2 ;;
esac

# Sets `size` and `zipped` to the bytes of the library built from the checkout in $1.
measure() {
  (cd "$1" && RUSTFLAGS="$flags" cargo build --locked -p ibex-mobile-size --features phone \
    --profile release-size --target "$target" --target-dir "$out" >&2)
  size="$(wc -c < "$out/$target/release-size/$file")"
  zipped="$(gzip -9c "$out/$target/release-size/$file" | wc -c)"
}

measure "$root"
row() { awk -v n="$1" -v a="$2" -v b="$3" 'BEGIN { printf "| %s | %.1f KB | %.1f KB |\n", n, a / 1000, b / 1000 }'; }
echo "### Ibex on $name (arm64)"
echo
echo "| | On disk | Gzipped |"
echo "|---|---:|---:|"
if [[ -n "$base" ]] && git cat-file -e "$base:bench/mobile-size/Cargo.toml" 2>/dev/null; then
  tree="$(mktemp -d)"
  trap 'git worktree remove --force "$tree"' EXIT
  git worktree add --quiet --detach "$tree" "$base"
  new_size="$size" new_zipped="$zipped"
  measure "$tree"
  row "Before ($(git rev-parse --short "$base"))" "$size" "$zipped"
  row After "$new_size" "$new_zipped"
  row Change "$((new_size - size))" "$((new_zipped - zipped))"
  if ((new_size - size > WARN_BYTES)); then
    echo "::warning title=Ibex grew on $name::Every $name app that embeds Ibex gets $(((new_size - size) / 1000)) KB bigger than with $(git rev-parse --short "$base")." >&2
  fi
else
  row Size "$size" "$zipped"
  [[ -z "$base" ]] || printf '\n%s has no size probe to compare with.\n' "$base"
fi
