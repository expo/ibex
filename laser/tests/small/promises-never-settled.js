// Ends with 13
// An `await` at the top of the program that nothing ends: everything else goes on first, and then the program ends with code 13.
setTimeout(() => console.log("a timer"), 0); setTimeout(() => console.log("not even waited for"), 1e7).unref(); process.nextTick(() => console.log("a tick")); const p = new Promise(() => {}); p.finally(() => console.log("never"));
await Promise.race([p, 1]).then((x) => console.log("race", x)); try { await Promise.reject(2); } catch (e) { console.log("caught", e); }
const junk = () => { let l = []; for (let i = 0; i < 40; i++) l.push(new Promise(() => {}), Promise.resolve({ i }), [i]); return l; }; let waste; const pad = () => { waste = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20]; waste = null; };
setTimeout(() => { let l = junk(); setTimeout(() => { l = junk(); setImmediate(() => { console.log("nobody else knows what is waited for", junk().length + l.length); }); }, 1); }, 0);
const x = { then() { junk(); } }; console.log("before"); pad(); await x; console.log("never");
