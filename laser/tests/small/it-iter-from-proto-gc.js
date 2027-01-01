// x (& was): iter_from_ (x/s/iter.lsr:1969) does not hold `q` across t_proto_val(q) in the prototype walk.
// A Proxy prototype whose `getPrototypeOf` getter triggers GC frees `q` before the trap runs.
const kept = [];
const mk = () => {
  for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] };
};
const up = (n, last) =>
  new Proxy(
    { n },
    {
      get getPrototypeOf() {
        mk();
        mk();
        return () => (n ? up(n - 1, last) : last);
      },
    }
  );
const out = [];
for (let k = 0; k < 6; k++) {
  for (const last of [null, Iterator.prototype]) {
    let i = 0;
    const o = { next: () => ({ done: i > 1, value: "v" + k + "_" + i++ }) };
    Object.setPrototypeOf(o, up(2, last));
    const it = Iterator.from(o);
    out.push((it === o) + ":" + it.next().value);
  }
}
console.log(out.join(","));
console.log("done");
