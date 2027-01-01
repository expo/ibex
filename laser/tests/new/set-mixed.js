// A property that is put on what can be an array, a function or an object.
let hook = null;
function use(v) { hook = { state: v, next: hook }; return hook.state; }
class Press { constructor(c) { this.c = c; } get() { return this.c * 2; } }
function ref(first) { return use({ current: first }); }
function memo(f, deps) { return use([f, deps]); }
function either(k) { return k % 3 === 0 ? ref(null) : k % 3 === 1 ? memo(null, k) : () => k; }
let t = 0;
for (let k = 0; k < 3000; k++) {
  const x = either(k);
  x.current = k % 2 ? new Press(k) : k;
  const y = x.current;
  t += typeof y === "number" ? y : y.get();
  if (Array.isArray(x)) t += x.length + x[1] + Object.keys(x).length;
  if (typeof x === "function") t += x();
  const z = ref(null); if (z.current == null) z.current = new Press(k); t += z.current.get();
}
console.log(t, hook.state.current.get(), Object.keys(either(1)).join());
const f = Object.freeze({ current: 1 });
try { for (const o of [ref(1), [1], f]) { o.current = 5; console.log(o.current); } } catch (e) { console.log(e instanceof TypeError); }
const a = [1, 2, 3]; for (const o of [a, { length: 7 }]) { o.length = 1; console.log(o.length); } console.log(a);
