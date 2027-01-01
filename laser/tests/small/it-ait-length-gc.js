// x (& was): ait_next_slow (x/s/iter.lsr:913) holds `r` across t_len_of(of), not `of`.
// If `of.length` ends `r` (clearing r.of = 0) and triggers GC, `of` is collected before t_at(of, i).
const kept = [];
const mk = () => {
  for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] };
};
const makeIt = (v) => {
  let n = 0, it;
  it = Array.prototype.values.call({
    v: { v },
    get length() {
      if (n++ === 0) {
        it.next();
        mk();
        mk();
        return 2;
      }
      return 0;
    },
    get 0() {
      return this.v.v;
    },
  });
  return it;
};
const res = [];
for (let k = 0; k < 10; k++) {
  const it = makeIt("a" + k);
  res.push(it.next().value + ":" + it.next().done);
}
console.log(res.join(","));
console.log("done");
