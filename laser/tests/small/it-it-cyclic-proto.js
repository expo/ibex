// x/s/iter.lsr:405 + x/vm/object.c:226 (`set_proto` / `extras`):
// s_iterator_props forwards r to a new G_OTHER dictionary d, leaving `r` stale in set_proto,
// so the cycle check `q == r` fails and Object.setPrototypeOf(it, it) does not throw TypeError.
const it = [1, 2].values();
try {
  Object.setPrototypeOf(it, it);
  console.log("no throw");
} catch (e) {
  console.log("caught:", e.name);
}
console.log("done");
