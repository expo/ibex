#!/bin/bash
# test.sh CC [aot] : every program in tests/ against Node 24, interpreted, or with `aot` compiled. J at a time. Reports all that fail
C=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); cd "$(dirname "$0")" || exit 1; export C AOT=$2 O; O=$(mktemp -d); echo 'console.log(1)' > "$O/1.js"; "$C" run "$O/1.js" --allow-all > /dev/null # builds the interpreter once
one() { f=$1; n=$O/$(echo "${f%.*}" | tr / -); a="--allow-all --no-lockdown --max-heap-mb=4095"; node --input-type=module < "$f" > "$n.want" 2> /dev/null
  if [ "$AOT" ]; then "$C" "$f" -o "$n" $a > "$n.log" 2>&1 && perl -e 'alarm 100; exec @ARGV' "$n" > "$n.got" 2> "$n.err" < /dev/null; else perl -e 'alarm 100; exec @ARGV' "$C" run "$f" $a > "$n.got" 2> "$n.err" < /dev/null; fi
  cmp -s "$n.want" "$n.got" && echo ok || echo "DIFFERS $f"; rm -rf "$n" "$n.build"; }
# promises-held-top and promises-order-context are about node:async_hooks, and the text- ones need the same version of Unicode as Node has
export -f one; ls tests/*.js tests/new/*.js tests/small/*.js | grep -v -e promises-held-top -e promises-order-context -e text-context -e text-unicode | xargs -P "${J:-10}" -I{} bash -c 'one {}' > "$O/all"; grep DIFFERS "$O/all" | sort; echo "$(grep -c '^ok' "$O/all") of $(grep -c . "$O/all") ok"
