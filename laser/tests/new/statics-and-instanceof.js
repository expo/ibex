// What functions and classes have of their own, read again and again while it changes, and `instanceof` while everything that it depends on changes.
const out = [];
class A { static one = 1; static two() { return 2; } static get three() { return ++A.n; } static n = 0; }
class B extends A { static one = 11; } function F() {} F.x = 5; F.y = () => 6; const arrow = () => 0; arrow.x = 7;
const read = (c) => [c.one, c.x, c.n, c.name, c.length, typeof c.two, typeof c.y, c.three, typeof c.call].join();
for (let i = 0; i < 40; i++) {
  const l = []; for (const c of [A, B, F, arrow, Math, { one: 9 }, [1], "text"]) l.push(read(c));
  if (i % 8 === 0) out.push(l.join(" ; "));
  if (i === 9) { A.one = 100; delete B.one; } if (i === 14) { delete F.x; F.z = 1; F.x = "again"; } if (i === 17) Object.defineProperty(A, "one", { get() { return "got"; }, configurable: true });
  if (i === 22) { F.name2 = 1; Object.defineProperty(F, "x", { value: "fixed", writable: false }); try { F.x = 3; } catch (e) { out.push(e.constructor.name); } } if (i === 25) Object.setPrototypeOf(arrow, { one: "from above", get three() { return this === arrow; } });
  if (i === 30) { delete arrow.x; Function.prototype.x = "all"; } if (i === 34) Object.defineProperty(A, "one", { value: 1, writable: true });
}
delete Function.prototype.x;
const is = (v, c) => { try { return v instanceof c; } catch (e) { return e.constructor.name; } };
function G() {} const old = new G(), a = new A(), b = new B(), odd = { [Symbol.hasInstance]: (v) => v === 3 };
const bound = G.bind(null), proxy = new Proxy(G, {}), values = [old, a, b, [1], {}, Object.create(null), 3, null, undefined, "s", F, new Proxy(a, {}), new Date(0), /x/, new Error("e")];
for (let i = 0; i < 40; i++) {
  const l = []; for (const c of [A, B, F, G, bound, proxy, odd, Object, Array, Function, Error, 5, {}, arrow]) l.push(values.map((v) => { const x = is(v, c); return x === true ? 1 : x === false ? 0 : x; }).join(""));
  if (i % 5 === 0 || i === 39) out.push(l.join(" "));
  if (i === 4) G.prototype = {}; if (i === 9) { values.push(new G()); Object.setPrototypeOf(old, B.prototype); } if (i === 14) Object.defineProperty(B, Symbol.hasInstance, { value: (v) => v === a, configurable: true });
  if (i === 19) delete B[Symbol.hasInstance]; if (i === 24) { F.prototype = A.prototype; Object.setPrototypeOf(B.prototype, null); } if (i === 29) { G.prototype = 7; Object.setPrototypeOf(b, []); } if (i === 34) G.prototype = Array.prototype;
}
console.log(out.join("\n"));
