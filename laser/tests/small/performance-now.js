// The clock of `performance.now()` is one, wherever it is asked, and never goes back
const p = performance;
const deep = (n) => n ? deep(n - 1) : performance.now();
class A { at() { return performance.now(); } }
const via = performance["now"].bind(performance), all = [];
for (let i = 0; i < 300; i++) all.push(performance.now(), deep(i % 9), new A().at(), via(), p.now(), Reflect.apply(p.now, p, []));
let back = 0; for (let i = 1; i < all.length; i++) if (all[i] < all[i - 1]) back++;
console.log(back, all[0] > 0, all.at(-1) < 60000, all.every((x) => typeof x === "number"));
const a = performance.now(), u = process.uptime() * 1000, b = performance.now(); console.log(a <= u + 50 && u <= b + 50);
const l = []; l.push(l); Object.setPrototypeOf(l, null); try { JSON.stringify(l); } catch (e) { console.log(e.message); }
class Mine { constructor() { this.me = { me: this }; } } try { JSON.stringify(new Mine()); } catch (e) { console.log(e.message); }
const far = Object.create(Object.create({ constructor: function Far() {} })); far.x = far; try { JSON.stringify(far); } catch (e) { console.log(e.message); }
