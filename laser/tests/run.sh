#!/bin/sh
# Compiles every test, or the ones named, and compares what it prints with Node. usage: tests/run.sh [file.js...]
# OPT: flags for clang, -O3 unless given. OUT: where to build, so that several runs can go on at once.
# CRACK=1 with STRESS=1 and FIRM=1: the copies that count on objects to keep their form end after a while.
# OPT="-DLATE …": a program stops if a loop goes round and round while a collection is due and doesn't come (ideas/collections-that-do-not-come.md).
# STRESS=1: compiled code gives up every so often for no reason, and the interpreter has to go on from there.
cd "$(dirname "$0")/.." || exit 1
[ $# = 0 ] && set -- tests/*.js tests/new/*.js tests/small/*.js tests/small/*.mjs
export OUT=${OUT:-out/tests}
mkdir -p "$OUT"
one() {
  n=$OUT/$(echo "${1%.*js}" | tr / -)
  # The first line can say which Node a test needs, where an older one gives other answers, or which Unicode: two builds of one version of Node can differ in that.
  need=$(sed -n '1s,^// Node \([0-9.]*\)$,\1,p' "$1")
  [ "$need" ] && [ "$(printf '%s\n' "$need" "$(node -p process.versions.node)" | sort -V | head -1)" != "$need" ] && { echo "ok $1 (not run: it needs Node $need)"; exit; }
  need=$(sed -n '1s,^// Unicode \([0-9]*\)$,\1,p' "$1"); [ "$need" ] && [ "$(node -p "parseInt(process.versions.unicode)")" -lt "$need" ] && { echo "ok $1 (not run: it needs Unicode $need)"; exit; }
  # A program about how programs end says so in its first line. The others have to end well.
  # What is read from standard input keeps Node's loop going a little longer, which shows with timers. Such programs are files for Node, too: .mjs
  case $1 in *.mjs) node "$1" < /dev/null > "$n.want" 2> "$n.node";; *) node --input-type=module < "$1" > "$n.want" 2> "$n.node";; esac; code=$?
  [ $code = 0 ] || head -1 "$1" | grep -q "^// Ends with $code\\b" || { echo "NODE FAILS $1 ($code)"; exit 1; }
  # And one that needs much memory: how many megabytes.
  heap=$(sed -n '1s,^// Heap \([0-9]*\)$,\1,p' "$1")
  ${CC5:-./target/release/ibex5-aot} "$1" -o "$n" ${OPT:--O3} ${heap:+--max-heap-mb=$heap} ${STRESS:+--stress} > "$n.log" 2>&1 || { echo "NOT COMPILED $1: $(grep -m2 -E 'error|line|panicked' "$n.log" | tr '\n' ' ')"; exit 1; }
  for every in ${STRESS:+1 2 3 7 50 1001} 0; do for break in ${STRESS:+1} 0; do for crack in ${CRACK:+3 40 700} 0; do
    LEAVE_EVERY=$every LEAVE_BREAK=$break LEAVE_CRACK=$crack perl -e 'alarm shift; exec @ARGV' "${SECS:-60}" "$n" > "$n.got" 2> "$n.err"; got=$?
    [ $got = $code ] && cmp -s "$n.want" "$n.got" || { echo "DIFFERS $1${STRESS:+ every $every break $break crack $crack}: $([ $got = $code ] || echo "ends with $got and not $code") $(diff "$n.want" "$n.got" | head -${LINES_SHOWN:-6}) $(cat "$n.err")"; exit 1; }
  done; done; done
  echo "ok $1"
}
if [ "$ONE" ]; then one "$1"; exit; fi
printf '%s\n' "$@" | ONE=1 xargs -P ${J:-8} -n 1 tests/run.sh | sort
