// The same for what waits at the top of the program, and for the async context.
const kept = []; const junk = () => { const l = []; for (let i = 0; i < 40; i++) l.push(new Promise(() => {}), { i }, [i]); kept.push(l); };
const sys = globalThis.__sys ?? (() => { const s = new (process.getBuiltinModule("async_hooks").AsyncLocalStorage)(); return { context: (...a) => (a.length ? s.enterWith(a[0]) : s.getStore()) }; })();
const S = { getStore: () => sys.context(), enterWith: (x) => sys.context(x), run(x, f) { const was = sys.context(); sys.context(x); try { return f(); } finally { sys.context(was); } } };
const later = (n, x) => new Promise((yes) => setTimeout(() => { junk(); yes(x); }, n));
console.log(await later(0, { a: 1 })); console.log(await { then(a) { junk(); setTimeout(() => { junk(); a({ a: 2 }); }, 0); } }); console.log(await (async () => { await 0; junk(); return { a: 3 }; })());
try { await (async () => { junk(); await later(0); junk(); throw { a: 4 }; })(); } catch (e) { console.log(e); }
S.run({ s: 1 }, () => { setTimeout(() => { junk(); console.log(S.getStore()); }, 0); setInterval(function () { junk(); console.log(S.getStore()); clearInterval(this); }, 0); process.nextTick(() => { junk(); console.log(S.getStore()); }); });
S.enterWith({ s: 2 }); console.log(await later(1, { a: 5 }), S.getStore());
S.run({ s: 3 }, () => { for (let i = 0; i < 4; i++) setTimeout(() => { junk(); if (i > 2) Promise.resolve().then(() => { junk(); console.log(S.getStore()); }); }, 0); });
let open = 0; for (const l of kept) for (let i = 0; i < l.length; i += 3) if ((await Promise.race([l[i], "open"])) === "open" && l[i + 1].i === i / 3 && l[i + 2][0] === i / 3) open++; console.log(open); S.enterWith({ s: 4 });
