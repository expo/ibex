// y/s/iter.lsr:875 (`copied`):
// `copied` allocates a list of the full array length `n` before `laid` checks whether the EXTRA array's
// backing capacity is smaller than `n`, causing OOM on sparse arrays whose getter shrinks `length`.
const a = [];
a.length = 600000000;
Object.defineProperty(a, 0, {
  get() {
    a.length = 1;
    return 42;
  }
});
console.log([...a].join(","));
console.log("done");
