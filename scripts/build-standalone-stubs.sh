#!/usr/bin/env bash
# Build the stripped `release-size` runtime libraries & prebuilt stubs (`cli`, `crypto`, `net`,
# `sqlite`) plus the unified `ibex` developer CLI (`LLP 0016`, `LLP 0018`, `LLP 0027`).
#
# Optional modes:
#   IBEX_TINY_STD=1     Rebuild Rust `std` with nightly `-Z build-std=std,panic_abort`,
#                       `-Z build-std-features=optimize_for_size`, and `-C panic=immediate-abort`
#                       to strip DWARF/gimli backtrace machinery and unwind tables (~25–30% savings).
#   IBEX_LLD_PACK=0     Disable auto-detected Linux `lld` `--icf=safe -z pack-relative-relocs`.
#   IBEX_TRIM_SQLITE=0  Keep full default SQLite extensions (FTS3/FTS5/RTREE/DBSTAT/SOUNDEX/STAT4).
#   --aot-rt-only       Build only `target/release-size/libibex_aot_rt.a` (`ibex3c --aot-size`).
set -euo pipefail

AOT_RT_ONLY=0
for arg in "$@"; do
  case "$arg" in
    --aot-rt-only) AOT_RT_ONLY=1 ;;
    *) echo "Unknown argument: $arg" >&2; exit 2 ;;
  esac
done

TINY_STD="${IBEX_TINY_STD:-0}"
LLD_PACK="${IBEX_LLD_PACK:-1}"
TRIM_SQLITE="${IBEX_TRIM_SQLITE:-1}"
HOST_TRIPLE="$(rustc -vV | awk '/^host:/{print $2}')"
SIZE_RUSTFLAGS="${RUSTFLAGS:-} -C force-unwind-tables=no"
BIN_EXTRA_RUSTFLAGS=""
CARGO_CMD=(cargo)
EXTRA_BUILD_ARGS=(--target "$HOST_TRIPLE")
OUT_DIR="target/${HOST_TRIPLE}/release-size"
mkdir -p target/release-size

# On Linux, probe `lld` with ICF + DT_RELR relative-relocation packing (`-z pack-relative-relocs`
# emits `GLIBC_ABI_DT_RELR` so glibc ld.so accepts it cleanly). Applied to standalone executables
# (`ibex-stub-*`), not `.a` staticlibs, and only when the host toolchain supports and runs it.
if [[ "$LLD_PACK" == "1" && "$HOST_TRIPLE" == *"-linux-"* ]]; then
  if command -v clang >/dev/null 2>&1 && command -v ld.lld >/dev/null 2>&1; then
    PROBE_BIN="$(mktemp "${TMPDIR:-/tmp}/ibex-lld-probe.XXXXXX")"
    if printf 'int main(void){return 0;}\n' \
      | clang -x c - -fuse-ld=lld -Wl,--icf=safe -Wl,-z,pack-relative-relocs -o "$PROBE_BIN" 2>/dev/null \
      && "$PROBE_BIN" 2>/dev/null; then
      BIN_EXTRA_RUSTFLAGS=" -C link-arg=-fuse-ld=lld -C link-arg=-Wl,--icf=safe -C link-arg=-Wl,-z,pack-relative-relocs"
      echo "Using Linux lld size flags (--icf=safe -z pack-relative-relocs)..."
    fi
    rm -f "$PROBE_BIN"
  fi
fi

# Trim unused bundled SQLite extensions (FTS3/FTS5/RTREE/DBSTAT/SOUNDEX/STAT4/LOAD_EXTENSION/
# COLUMN_METADATA) in `+sqlite` artifacts while keeping full SQLite core, WAL, and JSON1.
if [[ "$TRIM_SQLITE" == "1" && -z "${LIBSQLITE3_FLAGS:-}" ]]; then
  export LIBSQLITE3_FLAGS="-USQLITE_ENABLE_FTS3 -USQLITE_ENABLE_FTS3_PARENTHESIS -USQLITE_ENABLE_FTS5 -USQLITE_ENABLE_RTREE -USQLITE_ENABLE_DBSTAT_VTAB -USQLITE_SOUNDEX -USQLITE_ENABLE_STAT4 -USQLITE_ENABLE_COLUMN_METADATA -USQLITE_ENABLE_LOAD_EXTENSION -DSQLITE_OMIT_LOAD_EXTENSION"
  echo "Using trimmed bundled SQLite flags (core + WAL + JSON1, no FTS3/FTS5/RTREE/DBSTAT/SOUNDEX/STAT4/load_extension)..."
fi

if [[ "$TINY_STD" == "1" ]]; then
  if ! rustc +nightly --version >/dev/null 2>&1; then
    echo "IBEX_TINY_STD=1 requires a nightly Rust toolchain:" >&2
    echo "  rustup toolchain install nightly && rustup +nightly component add rust-src" >&2
    exit 1
  fi
  if ! rustup +nightly component list --installed 2>/dev/null | grep -q '^rust-src'; then
    echo "IBEX_TINY_STD=1 requires the nightly rust-src component:" >&2
    echo "  rustup +nightly component add rust-src" >&2
    exit 1
  fi
  SIZE_RUSTFLAGS="${SIZE_RUSTFLAGS} -Z location-detail=none -Z unstable-options -C panic=immediate-abort"
  CARGO_CMD=(cargo +nightly)
  EXTRA_BUILD_ARGS=(--target "$HOST_TRIPLE" -Z build-std=std,panic_abort -Z build-std-features=optimize_for_size)
  echo "Using IBEX_TINY_STD=1 (nightly build-std + panic=immediate-abort, target=${HOST_TRIPLE})..."
fi

BIN_RUSTFLAGS="${SIZE_RUSTFLAGS}${BIN_EXTRA_RUSTFLAGS}"

echo "Building ibex-aot-rt (release-size staticlib for ibex3c --aot-size)..."
RUSTFLAGS="$SIZE_RUSTFLAGS" "${CARGO_CMD[@]}" build --profile release-size "${EXTRA_BUILD_ARGS[@]}" -p ibex-aot-rt
cp "${OUT_DIR}/libibex_aot_rt.a" target/release-size/libibex_aot_rt.a

if [[ "$AOT_RT_ONLY" == "1" ]]; then
  echo ""
  echo "Built AOT size runtime:"
  ls -lh target/release-size/libibex_aot_rt.a
  exit 0
fi

echo "Building ibex-stub-cli (web-fetch, zlib)..."
RUSTFLAGS="$BIN_RUSTFLAGS" "${CARGO_CMD[@]}" build --profile release-size "${EXTRA_BUILD_ARGS[@]}" -p ibex-standalone --no-default-features --features web-fetch,zlib --bin ibex-stub
cp "${OUT_DIR}/ibex-stub" target/release-size/ibex-stub-cli

echo "Building ibex-stub-crypto (+crypto)..."
RUSTFLAGS="$BIN_RUSTFLAGS" "${CARGO_CMD[@]}" build --profile release-size "${EXTRA_BUILD_ARGS[@]}" -p ibex-standalone --no-default-features --features web-fetch,zlib,crypto --bin ibex-stub
cp "${OUT_DIR}/ibex-stub" target/release-size/ibex-stub-crypto

echo "Building ibex-stub-net (+net: tokio/hyper/rustls/platform-verifier/WebSocket)..."
RUSTFLAGS="$BIN_RUSTFLAGS" "${CARGO_CMD[@]}" build --profile release-size "${EXTRA_BUILD_ARGS[@]}" -p ibex-standalone --no-default-features --features web-fetch,zlib,crypto,net --bin ibex-stub
cp "${OUT_DIR}/ibex-stub" target/release-size/ibex-stub-net

echo "Building ibex-stub-sqlite (+sqlite: bundled SQLite / node:sqlite DatabaseSync)..."
RUSTFLAGS="$BIN_RUSTFLAGS" "${CARGO_CMD[@]}" build --profile release-size "${EXTRA_BUILD_ARGS[@]}" -p ibex-standalone --no-default-features --features web-fetch,zlib,crypto,net,sqlite --bin ibex-stub
cp "${OUT_DIR}/ibex-stub" target/release-size/ibex-stub-sqlite

echo "Building per-profile ibex-standalone-aot-rt archives (cli, crypto, net, sqlite)..."
RUSTFLAGS="$SIZE_RUSTFLAGS" "${CARGO_CMD[@]}" build --profile release-size "${EXTRA_BUILD_ARGS[@]}" -p ibex-standalone-aot-rt --no-default-features --features web-fetch,zlib
cp "${OUT_DIR}/libibex_standalone_aot_rt.a" target/release-size/libibex_standalone_aot_rt-cli.a

RUSTFLAGS="$SIZE_RUSTFLAGS" "${CARGO_CMD[@]}" build --profile release-size "${EXTRA_BUILD_ARGS[@]}" -p ibex-standalone-aot-rt --no-default-features --features web-fetch,zlib,crypto
cp "${OUT_DIR}/libibex_standalone_aot_rt.a" target/release-size/libibex_standalone_aot_rt-crypto.a

RUSTFLAGS="$SIZE_RUSTFLAGS" "${CARGO_CMD[@]}" build --profile release-size "${EXTRA_BUILD_ARGS[@]}" -p ibex-standalone-aot-rt --no-default-features --features web-fetch,zlib,crypto,net
cp "${OUT_DIR}/libibex_standalone_aot_rt.a" target/release-size/libibex_standalone_aot_rt-net.a

RUSTFLAGS="$SIZE_RUSTFLAGS" "${CARGO_CMD[@]}" build --profile release-size "${EXTRA_BUILD_ARGS[@]}" -p ibex-standalone-aot-rt --no-default-features --features web-fetch,zlib,crypto,net,sqlite
cp "${OUT_DIR}/libibex_standalone_aot_rt.a" target/release-size/libibex_standalone_aot_rt-sqlite.a
cp target/release-size/libibex_standalone_aot_rt-sqlite.a target/release-size/libibex_standalone_aot_rt.a

echo "Building ibex (release, full in-process features: net,sqlite)..."
cargo build --release -p ibex-standalone --features builder,web-fetch,zlib,crypto,net,sqlite --bin ibex

echo ""
echo "Built standalone artifacts:"
ls -lh target/release-size/libibex_aot_rt.a target/release-size/ibex-stub-cli target/release-size/ibex-stub-crypto target/release-size/ibex-stub-net target/release-size/ibex-stub-sqlite target/release-size/libibex_standalone_aot_rt-cli.a target/release-size/libibex_standalone_aot_rt-crypto.a target/release-size/libibex_standalone_aot_rt-net.a target/release-size/libibex_standalone_aot_rt-sqlite.a target/release/ibex
