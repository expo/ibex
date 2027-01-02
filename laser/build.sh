#!/bin/bash
# build.sh OUT LASER : the compiler for JavaScript and TypeScript, as OUT/cc, and beside it the C of the runtime. LASER: a checkout of ccheever/laser at the commit that stands in the file LASER
# Needs clang (on Linux LLVM's own, from 20 on, with lld), Python 3, and Lean (elan) for the checker of Laser. Takes about three minutes the first time.
set -e; mkdir -p "$1"; o=$(cd "$1" && pwd); l=$(cd "$2" && pwd)/r; cd "$(dirname "$0")"; L="python3 -B $l/laser.py"; g=$o/gen; mkdir -p "$g" "$o"/{front,later,s}
case ${SYSTEM:-$(uname -sm)} in # the largest stack that the compiler may need is said to the linker on macOS, and elsewhere driver.c makes one
  Darwin*) M="-mcpu=apple-m1"; S="-Wl,-stack_size,0x20000000"; sum() { shasum -a 256; };;
  *aarch64) M="-march=armv8-a+crc -fstack-clash-protection"; S="-fuse-ld=lld -lm -lpthread"; sum() { sha256sum; };;
  *) M="-march=x86-64-v2 -fstack-clash-protection"; S="-fuse-ld=lld -lm -lpthread"; sum() { sha256sum; };;
esac
F="-O3 $M -g -w -mllvm -vectorize-slp=false -fno-builtin-memset -DNO_SLP"
[ -x "$l/blocks/.lake/build/bin/blocks" ] || (cd "$l/blocks" && PATH=$HOME/.elan/bin:$PATH lake build > "$o/lake.log" 2>&1) || { tail -5 "$o/lake.log"; exit 1; }
python3 -B tools/ops.py; python3 -B compiler/lists.py --check
# The runtime: one file of C out of all that is in s/, and the headers of Laser under names of their own
$L build s/ibex.lsr -o "$g/s_ibex.c" & a=$!; $L build s/ibex.lsr --names S_ -o "$g/s_ibex.h" & b=$!
one() { # FOLDER FILE C : a program in Laser and the C around it as one piece
  $L build "compiler/$2.lsr" -o "$o/$1/$4.c" && $L build "compiler/$2.lsr" -o "$o/$1/$4.h" &&
  clang $F -I "$o/$1" -c "$o/$1/$4.c" -o "$o/$1/laser.o" && clang $F -I "$o/$1" -c "compiler/$3.c" -o "$o/$1/c.o"; }
one front stage_front door_front stage & c=$!; one later driver driver driver & e=$!; for x in $a $b $c $e; do wait $x; done
for h in rt lists share pieces tried; do sed -E 's|^( *# *include) "([a-z]+)\.h"|\1 "s_\2.h"|' "$l/$h.h" > "$g/s_$h.h"; done
python3 - "$g/s_ibex.c" <<'E2'
import re, sys
p = sys.argv[1]; n = re.sub(r'#include "[^"]*/r/(rt|lists)\.h"', r'#include "s_\1.h"', open(p).read())
# What only a training run calls and only a build that counts losses is there in no other build
n = re.sub(r"(?m)^(?<!#ifdef REC\n)(.* DOOR\(s_rec_\w+\)\(.*)$", r"#ifdef REC\n\1\n#endif", n)
n = re.sub(r"(?m)^(?<!#ifdef LOSSES\n)(.* DOOR\(s_loss_\w+\)\(.*)$", r"#ifdef LOSSES\n\1\n#endif", n)
# x86-64 makes a NaN with a sign of 0 / 0, and all NaN are to be the same one: see `made` in s/loop.lsr
n, k = re.subn(r"(?m)^(static INLINE u64 f_made\(f64 p_x\) \{\n)", r"\1#ifndef __aarch64__\n    if (p_x != p_x) return 0x7ff8000000000000; // 0 / 0\n#endif\n", n)
if k != 1: raise SystemExit("s_ibex.c doesn't have `made` of s/loop.lsr as build.sh expects it")
open(p, "w").write(n)
if re.search(r'#include "/', n): raise SystemExit("s_ibex.c still includes something by its full path")
E2
if [ "$(uname)" = Darwin ]; then ld -r "$o"/front/{laser,c}.o -exported_symbol _front_of -o "$o/front.o"
else ld.lld -r "$o"/front/{laser,c}.o -o "$o/front.all.o" && llvm-objcopy --keep-global-symbol=front_of "$o/front.all.o" "$o/front.o"; fi
clang $F "$o"/later/{laser,c}.o "$o/front.o" $S -o "$o/cc.new"
v=$o/vm.new; rm -rf "${v:?}"; mkdir "$v"; cp src/vm/*.c src/vm/*.h src/vm/library.profdata "$g"/s_* "$v/"; "$o/cc.new" --words -o "$v/words.h"
(cd "$v"; cat *.c *.h library.profdata | sum | cut -c1-64 > MARK)
grep -Ev '^[[:space:]]*(holds |undone by )' s/cage.lsr > "$o/s/cage.lsr"; cp s/kept.lsr s/with.lsr "$o/s/"; ln -sfn "$l" "$o/laser"
[ ! -d "$o/vm" ] || mv "$o/vm" "$o/vm.old.$$"; mv "$v" "$o/vm"; mv "$o/cc.new" "$o/cc"; rm -rf "$o"/vm.old.*
