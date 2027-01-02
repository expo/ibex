// Minimal reproduction of `x/s/literals.lsr:45` (`object_of`) regression vs `was/vm/run.c:1645` (`OP(OBJ)`):
// In `was/vm/run.c:1645`:
//   `if (p[0] == 3 && REF(fn_name(body(x))) != key) name_fn(x, key, "");`
// In `x/s/literals.lsr:45`:
//   `if kind == 3: ask_name_fn(edit m, x, key, 0)` (dropped the `REF(fn_name(body(x))) != key` guard!).
// When a computed property uses `O_OBJ` (non-const key `k` whose runtime value matches `static name`),
// `was` sees `REF(fn_name(body(x))) == key` and skips `name_fn`, preserving `static name`'s descriptor `{ writable: true, enumerable: true }`.
// `x` unconditionally calls `ask_name_fn`, overwriting the descriptor to `{ writable: false, enumerable: false }`!
function make(k) {
  return { [k]: class { static name = "custom"; } };
}
const k = "custom";
const o = make(k);
const d = Object.getOwnPropertyDescriptor(o[k], "name");
console.log(o[k].name, d.writable, d.enumerable, d.configurable);
