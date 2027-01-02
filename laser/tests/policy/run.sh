#!/bin/bash
# What the policy of a program and its limits do, in compiled code and in the interpreter alone, compared with
# expected.txt. usage: tests/policy/run.sh [name...] ; CC5: the compiler
cd "$(dirname "$0")/../.." || exit 1; C=${CC5:-$PWD/target/release/ibex5-aot}; only=" $* "; O=$PWD/out/policy; mkdir -p $O; cd tests/policy
go() { # name file "compile flags" "env"
  n=$1; f=$2; [ "$only" != "  " ] && [[ "$only" != *" $n "* ]] && return
  while [ $(jobs -rp | wc -l) -ge 9 ]; do sleep 0.05; done
  (for w in native plain; do
    if [ $w = native ]; then LIB=1 $C $f.js -o $O/$n $3 > $O/$n.log 2>&1 || { echo "$n: BUILD"; tail -2 $O/$n.log; exit; }; env $4 timeout 20 $O/$n > $O/$n.o 2> $O/$n.e; else LIB=1 env $4 timeout 20 $C run $f.js $3 > $O/$n.o 2> $O/$n.e; fi
    c=$?; echo "$n $w: exit $c | $(grep -v 'functions,\|clang took' $O/$n.e | head -1 | cut -c1-110)"; sed "s/^/$n $w: /" $O/$n.o; done) & }
all() {
go denied-end denied-end "" ""
go fake fake "" ""
for m in objects bytes text array regex jobs shift map garbage; do go mem-$m mem-$m "" ""; done
go mem-small mem-garbage "--max-heap-mb=8" ""
go deep deep "" ""
go time-loop time-loop "--timeout-ms=300" ""
go time-launch time-loop "" "IBEX_TIMEOUT_MS=300"
go time-catch time-catch "--timeout-ms=300" ""
go time-regex time-regex "--timeout-ms=300" ""
go time-timer time-timer "--timeout-ms=300 --allow=print,timers" ""
go time-long time-long "--timeout-ms=300 --max-heap-mb=1024" ""
go time-big mem-big "--timeout-ms=300 --max-heap-mb=1024" ""
go time-steps time-steps "--timeout-ms=1500 --max-heap-mb=1024" ""
go fuel time-loop "--fuel=1000000" ""
go fuel-big mem-big "--fuel=1000000" ""
go fuel-steps time-steps "--fuel=3000000 --max-heap-mb=1024" ""
go fuel-launch time-catch "" "IBEX_FUEL=5000"
go more-not-granted denied-end "" "IBEX_MAX_HEAP_MB=9999 IBEX_FUEL=99999999999999999"
go launch-less denied-end "--allow-all" "IBEX_DENY=clock"
go await time-await "--timeout-ms=300" ""
go locked locked "" ""
go denied denied "--allow=print --allow-env=HOME" "HOME=home SECRET=1"
go rejected rejected "" ""
go rejected-on rejected "--allow-unhandled-rejections --allow=print" ""
# The same program again in the same place with another policy: the linker must not take the old one from what it keeps.
if [ "$only" = "  " ] || [[ "$only" = *" again "* ]]; then
  (for p in --allow-all --allow=print --allow-all; do LIB=3 $C denied-end.js -o $O/again $p > $O/again.log 2>&1; $O/again > $O/again.o 2> $O/again.e; echo "again $p: exit $? | $(head -1 $O/again.e | cut -c1-110)"; done) &
fi
# Texts that look like the private name of a class: a program that has one is no program for either way.
if [ "$only" = "  " ] || [[ "$only" = *" private "* ]]; then
  (i=0; while IFS= read -r line; do i=$((i + 1)); printf 'class C { #x = 42; }\nconst c = new C();\n%s\n' "$line" > $O/private$i.js
    $C $O/private$i.js -o $O/private$i > $O/private$i.log 2>&1; echo "private$i native: exit $? | $(grep -o 'not supported.*' $O/private$i.log | head -1)"
    $C run $O/private$i.js --allow-all > $O/private$i.o 2> $O/private$i.e; echo "private$i plain: exit $? | $(grep -o 'not supported.*' $O/private$i.e | head -1)"; done < private.txt) &
fi
if [ "$only" = "  " ] || [[ "$only" = *" refused "* ]]; then
  # What isn't there yet or can't be right has to be refused, or the program stops when it gets there. It is never left out without a word.
  # A line of refused.txt is a program in TypeScript
  (i=0; while IFS= read -r line; do i=$((i + 1)); echo "$line" > $O/refused$i.ts
    $C $O/refused$i.ts -o $O/refused$i > $O/refused$i.log 2>&1 && $O/refused$i > $O/refused$i.log 2>&1; echo "refused$i native: exit $? | $(sed -n 's/^.*line 1: //p' $O/refused$i.log | head -1)"
    $C run $O/refused$i.ts --allow-all > $O/refused$i.o 2> $O/refused$i.e; echo "refused$i plain: exit $? | $(sed -n 's/^.*line 1: //p' $O/refused$i.e | head -1)"; done < refused.txt) &
fi
wait; }
all | sort -s -k1,2 > $O/got.txt
if [ "$only" = "  " ]; then diff expected.txt $O/got.txt > $O/diff.txt && echo "ok: all $(grep -c ': exit' $O/got.txt)" || { echo DIFFERS; head -20 $O/diff.txt; }; else cat $O/got.txt; fi
