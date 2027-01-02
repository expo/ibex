// Ends with 5
// What the `await` itself throws can be caught as before, also by functions around it that are no functions of their own.
const l = [];
try { await Promise.reject(new Error("a")); } catch (e) { l.push(e.message); }
try { await (async () => { await 1; throw new Error("b"); })(); } catch (e) { l.push(e.message); }
try { await new Promise((_, no) => setTimeout(() => no(new Error("c")), 1)); } catch (e) { l.push(e.message); }
try { const p = Promise.resolve(1); Object.defineProperty(p, "constructor", { get() { throw new Error("d"); } }); await p; } catch (e) { l.push(e.message); }
try { await { get then() { throw new Error("e"); } }; } catch (e) { l.push(e.message); }
try { await { then() { throw new Error("f"); } }; } catch (e) { l.push(e.message); }
try { for await (const x of [1, Promise.reject(new Error("g"))]) l.push(x); } catch (e) { l.push(e.message); }
try { await Promise.any([]); } catch (e) { l.push(e.constructor.name); }
setTimeout(() => { try { throw new Error("h"); } catch (e) { l.push(e.message); } }, 1); await new Promise(r => setTimeout(r, 9));
console.log(l.join()); process.exitCode = 5;
