// An object that has a proxy of itself in its chain of prototypes, which has no end, and very many exceptions while something is shown.
const T = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, e.name, e.message.slice(0, 40)); } };
const t = {}; const p = new Proxy(t, {}); Object.setPrototypeOf(t, p);
T("log", () => { console.log(t); return 1; }); T("clone", () => structuredClone(t)); T("%s", () => { console.log("%s", t); return 1; }); T("table", () => { console.table([t]); return 1; });
T("own", () => { const o = Object.create(t, { a: { value: 1, enumerable: true } }); console.log(o); return 1; });
{
  T("keyFor", () => Symbol.keyFor(t)); T("map", () => new Map([t, t])); T("map 2", () => new Map(t)); T("in", () => "a" in 5); T("reduce", () => [].concat(t).reduce(t)); T("proto", () => Object.create(5, t));
  const bad = { get x() { throw new Error("no"); }, [Symbol.for("nodejs.util.inspect.custom")]() { throw new RangeError("c"); } }; let n = 0;
  const deep = [[[[new Map([[1, [bad]]])]]]], F = (f) => { try { f(); } catch { n++; } };
  for (let i = 0; i < 100000; i++) { F(() => console.dir(deep, { depth: 9, customInspect: true })); F(() => structuredClone([{ a: [bad] }])); F(() => console.table([bad, { get a() { throw 1; } }])); F(() => encodeURIComponent({ toString() { throw 1; } })); F(() => console.log("%d", { valueOf() { throw 1; } })); }
  console.log(n); console.log(deep.length);
}
