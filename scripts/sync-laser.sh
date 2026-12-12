#!/usr/bin/env bash
# Regenerate opt-in Laser v2 C11/Rust artifacts inside ibex3 from a Laser checkout,
# verifying `laserc` git SHA, Lean coverage counts, deduplicated `#include "laser_rt.h"`,
# and mandatory `-ffp-contract=off` in every present Laser consumer `build.rs`.
#
# Usage:
#   ./scripts/sync-laser.sh --laser-repo /path/to/laser [--check-only]
set -euo pipefail

LASER_REPO=""
CHECK_ONLY=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --laser-repo)
      LASER_REPO="${2:-}"
      shift 2
      ;;
    --check-only)
      CHECK_ONLY=1
      shift
      ;;
    -h|--help)
      echo "usage: $0 --laser-repo <path-to-laser-repo> [--check-only]"
      exit 0
      ;;
    *)
      echo "unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

if [[ -z "$LASER_REPO" ]]; then
  echo "error: --laser-repo <path> is required" >&2
  exit 2
fi

IBEX_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LASER_ROOT="$(cd "$LASER_REPO" && pwd)"
LASER_BIN="$LASER_ROOT/target/release/laser"

if [[ ! -x "$LASER_BIN" ]]; then
  echo "error: missing release laser binary at $LASER_BIN (run \`cargo build --release --bin laser\` in $LASER_ROOT)" >&2
  exit 2
fi

HAS_A1=1
HAS_A2=0
HAS_A3=0
[[ -d "$IBEX_ROOT/crates/ibex-bc/src/laser" ]] && HAS_A2=1
[[ -d "$IBEX_ROOT/crates/ibex-vm/src/laser" ]] && HAS_A3=1

# 1. Verify mandatory `-ffp-contract=off` in every enabled consumer `build.rs`!
BUILD_FILES=("$IBEX_ROOT/crates/ibex-seam/build.rs")
[[ "$HAS_A2" -eq 1 ]] && BUILD_FILES+=("$IBEX_ROOT/crates/ibex-bc/build.rs")
[[ "$HAS_A3" -eq 1 ]] && BUILD_FILES+=("$IBEX_ROOT/crates/ibex-vm/build.rs")
for brs in "${BUILD_FILES[@]}"; do
  if ! grep -q -- "-ffp-contract=off" "$brs"; then
    echo "error: missing mandatory -ffp-contract=off in $brs" >&2
    exit 1
  fi
done
echo "[sync-laser] verified -ffp-contract=off across ${#BUILD_FILES[@]} build.rs file(s)"

LASER_SHA="$(git -C "$LASER_ROOT" rev-parse --short=12 HEAD)"
echo "[sync-laser] laserc commit: $LASER_SHA ($LASER_BIN)"

run_laser() {
  (cd "$LASER_ROOT" && "$LASER_BIN" "$@")
}

TMP_OUT="$(mktemp -d)"
trap 'rm -rf "$TMP_OUT"' EXIT

# 2. Build A1 (`ibex-seam`: std.utf8 + ascii_simd + ibsl_v1), verify 95/95 Lean coverage + deduped laser_rt.h!
A1_DIR="$TMP_OUT/a1"
mkdir -p "$A1_DIR"
A1_JSON="$(run_laser build targets/target_a1_seam/laser/ibsl_v1.lsr --std-dir std --release --lean --symbol-prefix ibex_seam_ --emit-abi "$A1_DIR" --json)"
echo "[sync-laser] A1 seam (std.utf8 + ascii_simd + ibsl_v1): $A1_JSON"

python3 - "$A1_JSON" <<'PY'
import json, sys
a1 = json.loads(sys.argv[1])
assert a1["lean_approved"] == a1["lean_total"] and a1["lean_total"] >= 95, f"A1 Lean coverage regressed: {a1}"
assert a1["checks_emitted"] == 0, f"A1 checks_emitted must be 0: {a1}"
print(f"[sync-laser] A1 Lean coverage verified: {a1['lean_approved']}/{a1['lean_total']}")
PY

for cf in "$A1_DIR/std.utf8.c" "$A1_DIR/ascii_simd.c" "$A1_DIR/ibsl_v1.c"; do
  grep -q '^#include "laser_rt.h"$' "$cf" || { echo "error: missing #include \"laser_rt.h\" in $cf" >&2; exit 1; }
  ! grep -q '^#define LASER_RT_H$' "$cf" || { echo "error: duplicated LASER_RT_H in $cf" >&2; exit 1; }
done

# Helper: verify every generated .c/.h/.rs banner carries Lean-certified provenance and never UNVERIFIED --tier1-only!
verify_lean_provenance_dir() {
  local dir="$1"
  for gf in "$dir"/*.c "$dir"/*.h "$dir"/*.rs; do
    [[ -e "$gf" ]] || continue
    [[ "$(basename "$gf")" == "laser_rt.h" ]] && continue
    head -n 5 "$gf" | grep -q 'Lean-certified' || { echo "error: missing Lean-certified provenance banner in $gf" >&2; exit 1; }
    ! head -n 5 "$gf" | grep -q 'UNVERIFIED' || { echo "error: UNVERIFIED --tier1-only provenance forbidden in $gf" >&2; exit 1; }
  done
}
verify_lean_provenance_dir "$A1_DIR"

# 3. Optionally build A2 (`ibex-bc`: std.utf8 + ibc_manifest + ibc_header + ibc_decode + ibc_types + ibc_cfg + ibc_upvals) if present.
if [[ "$HAS_A2" -eq 1 ]]; then
  A2_DIR="$TMP_OUT/a2"
  mkdir -p "$A2_DIR"
  A2_JSON="$(run_laser build targets/target_a2_ibc/laser/ibc_upvals.lsr --std-dir std --release --lean --symbol-prefix ibex_bc_ --emit-abi "$A2_DIR" --json)"
  echo "[sync-laser] A2 ibc_*: $A2_JSON"
  python3 - "$A2_JSON" <<'PY'
import json, sys
a2 = json.loads(sys.argv[1])
assert a2["lean_approved"] == a2["lean_total"] and a2["lean_total"] >= 740, f"A2 Lean coverage regressed: {a2}"
assert a2["checks_emitted"] == 0, f"A2 checks_emitted must be 0: {a2}"
print(f"[sync-laser] A2 Lean coverage verified: {a2['lean_approved']}/{a2['lean_total']}")
PY
  for cf in "$A2_DIR/std.utf8.c" "$A2_DIR/ibc_manifest.c" "$A2_DIR/ibc_header.c" "$A2_DIR/ibc_decode.c" "$A2_DIR/ibc_types.c" "$A2_DIR/ibc_cfg.c" "$A2_DIR/ibc_upvals.c"; do
    grep -q '^#include "laser_rt.h"$' "$cf" || { echo "error: missing #include \"laser_rt.h\" in $cf" >&2; exit 1; }
    ! grep -q '^#define LASER_RT_H$' "$cf" || { echo "error: duplicated LASER_RT_H in $cf" >&2; exit 1; }
  done
  cmp -s "$A1_DIR/laser_rt.h" "$A2_DIR/laser_rt.h" || { echo "error: generated laser_rt.h differs between A1 and A2" >&2; exit 1; }
  verify_lean_provenance_dir "$A2_DIR"
fi

# 4. Optionally build A3 (`ibex-vm` dispatch inline header) + A4 (`ibex-vm` portable v128 SIMD) if present.
if [[ "$HAS_A3" -eq 1 ]]; then
  A3_DIR="$TMP_OUT/a3"
  mkdir -p "$A3_DIR"
  A3_JSON="$(run_laser build targets/target_a3_dispatch/laser/dispatch_arith_laser.lsr --release --lean --emit-inline-header "$A3_DIR/dispatch_arith_laser.h" --json)"
  echo "[sync-laser] A3 dispatch: $A3_JSON"
  python3 - "$A3_JSON" <<'PY'
import json, sys
a3 = json.loads(sys.argv[1])
assert a3["lean_approved"] == a3["lean_total"] and a3["lean_total"] >= 11, f"A3 Lean coverage regressed: {a3}"
print(f"[sync-laser] A3 Lean coverage verified: {a3['lean_approved']}/{a3['lean_total']}")
PY
  A4_JSON="$(run_laser build targets/target_a4_vm_simd/laser/vm_simd.lsr --release --lean --symbol-prefix ibex_vm_simd_ --emit-abi "$A3_DIR" --json)"
  echo "[sync-laser] A4 vm_simd: $A4_JSON"
  python3 - "$A4_JSON" <<'PY'
import json, sys
a4 = json.loads(sys.argv[1])
assert a4["lean_approved"] == a4["lean_total"] and a4["lean_total"] >= 150, f"A4 Lean coverage regressed: {a4}"
assert a4["checks_emitted"] == 0, f"A4 checks_emitted must be 0: {a4}"
print(f"[sync-laser] A4 Lean coverage verified: {a4['lean_approved']}/{a4['lean_total']}")
PY
  grep -q '^#include "laser_rt.h"$' "$A3_DIR/vm_simd.c" || { echo "error: missing #include \"laser_rt.h\" in vm_simd.c" >&2; exit 1; }
  ! grep -q '^#define LASER_RT_H$' "$A3_DIR/vm_simd.c" || { echo "error: duplicated LASER_RT_H in vm_simd.c" >&2; exit 1; }
  cmp -s "$A1_DIR/laser_rt.h" "$A3_DIR/laser_rt.h" || { echo "error: generated laser_rt.h differs between A1 and A4" >&2; exit 1; }
  # Emit dedicated Two-TU AVX2 companion (`ibex_vm_simd_avx2_*`), compiled with `-mavx2` ONLY on x86_64!
  A4_AVX2_DIR="$TMP_OUT/a4_avx2"
  mkdir -p "$A4_AVX2_DIR"
  A4_AVX2_JSON="$(run_laser build targets/target_a4_vm_simd/laser/vm_simd.lsr --release --lean --symbol-prefix ibex_vm_simd_avx2_ --emit-abi "$A4_AVX2_DIR" --json)"
  echo "[sync-laser] A4 vm_simd_avx2: $A4_AVX2_JSON"
  python3 - "$A4_AVX2_JSON" <<'PY'
import json, sys
a4 = json.loads(sys.argv[1])
assert a4["lean_approved"] == a4["lean_total"] and a4["lean_total"] >= 150, f"A4 AVX2 Lean coverage regressed: {a4}"
assert a4["checks_emitted"] == 0, f"A4 AVX2 checks_emitted must be 0: {a4}"
print(f"[sync-laser] A4 AVX2 Lean coverage verified: {a4['lean_approved']}/{a4['lean_total']}")
PY
  cmp -s "$A1_DIR/laser_rt.h" "$A4_AVX2_DIR/laser_rt.h" || { echo "error: generated laser_rt.h differs between A1 and A4 AVX2" >&2; exit 1; }
  cp "$A4_AVX2_DIR/vm_simd.c" "$A3_DIR/vm_simd_avx2.c"
  cp "$A4_AVX2_DIR/vm_simd.h" "$A3_DIR/vm_simd_avx2.h"
  cp "$A4_AVX2_DIR/vm_simd.rs" "$A3_DIR/vm_simd_avx2.rs"
  verify_lean_provenance_dir "$A3_DIR"
fi

if [[ "$CHECK_ONLY" -eq 1 ]]; then
  diff -ru "$IBEX_ROOT/crates/ibex-seam/src/laser" "$A1_DIR"
  if [[ "$HAS_A2" -eq 1 ]]; then
    diff -ru "$IBEX_ROOT/crates/ibex-bc/src/laser" "$A2_DIR"
    cmp -s "$IBEX_ROOT/crates/ibex-seam/src/laser/laser_rt.h" "$IBEX_ROOT/crates/ibex-bc/src/laser/laser_rt.h" || {
      echo "error: ibex-seam/src/laser/laser_rt.h and ibex-bc/src/laser/laser_rt.h drifted!" >&2
      exit 1
    }
  fi
  if [[ "$HAS_A3" -eq 1 ]]; then
    diff -ru "$IBEX_ROOT/crates/ibex-vm/src/laser" "$A3_DIR"
    cmp -s "$IBEX_ROOT/crates/ibex-seam/src/laser/laser_rt.h" "$IBEX_ROOT/crates/ibex-vm/src/laser/laser_rt.h" || {
      echo "error: ibex-seam/src/laser/laser_rt.h and ibex-vm/src/laser/laser_rt.h drifted!" >&2
      exit 1
    }
  fi
  echo "[sync-laser] --check-only PASSED (100% byte-identical + laser_rt.h parity verified)"
  exit 0
fi

mkdir -p "$IBEX_ROOT/crates/ibex-seam/src/laser"
rm -f "$IBEX_ROOT/crates/ibex-seam/src/laser/"*
cp "$A1_DIR"/* "$IBEX_ROOT/crates/ibex-seam/src/laser/"
if [[ "$HAS_A2" -eq 1 ]]; then
  mkdir -p "$IBEX_ROOT/crates/ibex-bc/src/laser"
  rm -f "$IBEX_ROOT/crates/ibex-bc/src/laser/"*
  cp "$A2_DIR"/* "$IBEX_ROOT/crates/ibex-bc/src/laser/"
fi
if [[ "$HAS_A3" -eq 1 ]]; then
  mkdir -p "$IBEX_ROOT/crates/ibex-vm/src/laser"
  rm -f "$IBEX_ROOT/crates/ibex-vm/src/laser/"*
  cp "$A3_DIR"/* "$IBEX_ROOT/crates/ibex-vm/src/laser/"
fi

echo "[sync-laser] synced Laser artifacts from laserc@$LASER_SHA successfully."
