// x: unwrap_result (x/s/iter.lsr:979) drops `obj` before calling `t_get(obj, "value")`.
// Under GC=2, a Proxy result object whose handler `get` getter triggers GC is freed and
// overwritten with 0xDD before proxy_get reads its target.
const kept = [];
const mk = () => {
  for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] };
};
const out = [];
for (let k = 0; k < 6; k++) {
  let i = 0;
  const iter = {
    [Symbol.iterator]() {
      return {
        next() {
          if (i >= 2) return { done: true };
          const tag = "v" + k + "_" + i++;
          let seenDone = false;
          const p1 = new Array(64);
          const px = new Proxy(
            { done: false, value: { tag } },
            {
              get get() {
                if (seenDone) { mk(); mk(); }
                return (t, p) => {
                  if (p === "done") seenDone = true;
                  return t[p];
                };
              },
            }
          );
          const p2 = new Array(64);
          return p1.length + p2.length ? px : null;
        },
      };
    },
  };
  out.push([...iter].map((x) => x.tag).join("+"));
}
console.log(out.join(","));
console.log("done");
