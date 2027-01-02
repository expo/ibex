#!/bin/bash
# same_notes.sh A B < LIST OF PROGRAMS : do training runs with both compilers note the same? J=8 processes
export A=$1 B=$2 D=$(mktemp -d)
one() { n=$(echo "$1" | tr / - | tail -c 200); h=$(sed -n '1s|^// Heap \([0-9]*\).*|\1|p' "$1"); for c in $A $B; do k=$([ $c = $A ] && echo a || echo b); perl -e 'alarm 100; exec @ARGV' $c "$1" --record "$D/$n.$k" --allow-all --no-lockdown --max-heap-mb=${h:-4095} > "$D/$n.$k.out" 2>&1 < /dev/null; echo $? >> "$D/$n.$k.out"; done
  if ! cmp -s "$D/$n.a" "$D/$n.b"; then echo "NOTES $1"; elif ! cmp -s "$D/$n.a.out" "$D/$n.b.out"; then echo "OUTPUT $1 $(diff "$D/$n.a.out" "$D/$n.b.out" | head -4 | tr '\n' ' ' | cut -c1-200)"; else echo "same $1"; fi; rm -f "$D/$n".*; }
export -f one; read -r first; one "$first"; xargs -P ${J:-8} -I{} bash -c 'one "{}"' > "$D/log"; grep -v ^same "$D/log" | sort | head -40; echo "$(grep -c ^same "$D/log") of $(wc -l < "$D/log" | tr -d ' ') the same, and the first one"
