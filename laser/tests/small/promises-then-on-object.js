// What Object.prototype.then does to everything that is resolved with an object.
const log = []; const L = (...x) => log.push(x.join(" ")); let on = false;
async function* gen() { yield 1; return 2; }
async function main() {
  const g = gen(); const a = [1, Promise.resolve(2)];
  Object.defineProperty(Object.prototype, "then", { configurable: true, get() { if (on) L("then of", Array.isArray(this) ? "list" : Object.keys(this).join()); return undefined; } });
  on = true; L("gen", JSON.stringify(await g.next())); L("gen", JSON.stringify(await g.next())); L("gen", JSON.stringify(await g.next())); L("gen return", JSON.stringify(await g.return(5)));
  for await (const x of a) L("from list", x);
  L("all", await Promise.all(a)); L("settled", (await Promise.allSettled(a)).length); L("object", Object.keys(await { x: 1 })); L("async", Object.keys(await (async () => ({ y: 1 }))()));
  const sync = { [Symbol.iterator]() { return { next() { return { value: 1, done: false }; } }; } }; async function* over() { yield* sync; } const o = over(); await o.next(); L("return", JSON.stringify(await o.return(9)));
  on = false; delete Object.prototype.then;
  Array.prototype.then = function (yes) { L("list then", this.length); yes("from list"); }; L(await Promise.all([1, 2])); L(await Promise.allSettled([1])); delete Array.prototype.then;
  console.log(log.join("\n"));
}
main();
