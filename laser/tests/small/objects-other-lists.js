// Lists of every sort that compiled code knows, written far behind their end, made longer and shorter, and with an element that has to stay.
"use strict";
const look = l => { const k = Object.keys(l); return l.length + ":" + (k.length > 12 ? k.length + " keys" : k.join()) + " " + k.slice(0, 6).map(i => typeof l[i] === "object" && l[i] ? "o" + l[i].x : String(l[i])).join("|"); };
const say = (n, l) => console.log(n + ":", look(l));
{ const a = [1]; a[5000000] = 2; say("whole far", a); a.length = 3; say("whole cut", a); a.push(9); say("whole pushed", a); }
{ const a = [1.5, 2.5]; a[5000000] = 0.5; say("part far", a); a[4999999] = 1; say("part beside", a); a.length = 2; say("part cut", a); }
{ const a = ["a", "b"]; a[5000000] = "c"; say("text far", a); a.length = 1; a[1] = "d"; say("text again", a); }
{ const a = [true, false]; a[5000000] = true; say("yes far", a); }
{ const a = [{ x: 1 }, { x: 2 }]; a[5000000] = { x: 3 }; say("object far", a); }
{ const a = [[1], [2]]; a[5000000] = [3]; console.log("list far:", a.length, Object.keys(a).join()); }
{ const a = [1, 2]; a.length = 5000001; say("whole longer", a); a[2] = 5; say("whole filled", a); a[5000001] = 6; say("whole behind", a); }
{ const a = [0.5]; a.length = 5000001; say("part longer", a); a.length = 4; a[2] = 1; say("part shorter", a); }
{ const a = ["a"]; a.length = 5000001; say("text longer", a); }
{ const a = []; a.length = 5000001; say("empty longer", a); a[0] = 1; say("empty filled", a); }
{ const a = new Array(3); a[5000000] = 1; say("holes far", a); a[1] = 2; say("holes filled", a); }
{ const a = []; for (let i = 0; i < 10; i++) a[i] = i; a[3000000] = 1; for (let i = 10; i < 14; i++) a[i] = i; say("grown far", a); a.length = 12; say("grown cut", a); }
{ const a = [1, 2, 3]; a.name = "n"; a[4000000] = 4; say("named far", a); a.length = 4000005; say("named longer", a); a.length = 2; say("named cut", a); }
{ const a = [1, 2, 3]; a[1500000] = 4; a[1500001] = 5; a.pop(); say("popped", a); a.length = 1500000; say("just before", a); }
{ const a = [1, 2]; a.push(3); a[1000004] = 1; say("a little too far", a); const b = [1, 2]; b[1000001] = 1; say("nearly too far", b); const c = [1, 2]; c[999999] = 1; say("not too far", c); }
{ const a = [3, 1, 2]; a[2000000] = 0; a.sort(); say("sorted", a); }
{ const a = [1, 2, 3, 4]; Object.defineProperty(a, 2, { configurable: false }); let t = ""; try { a.length = 0; } catch (e) { t = e.name; } say("stays " + t, a); a.push(7); say("stays, pushed", a); }
{ const a = ["a", "b", "c"]; Object.defineProperty(a, 1, { configurable: false, value: "z" }); console.log("asked:", Reflect.set(a, "length", 0), look(a), Reflect.defineProperty(a, "length", { value: 1, writable: false }), look(a), Reflect.set(a, 5, "q")); }
{ const a = [1.5, 2]; Object.defineProperty(a, 5000000, { get() { return 7; }, configurable: true, enumerable: true }); say("a getter far", a); a.length = 1; say("a getter cut", a); }
{ const a = [1, 2, 3]; Object.seal(a); let t = ""; try { a.length = 1; } catch (e) { t = e.name; } say("sealed " + t, a); }
{ const a = [1, , 3]; Object.seal(a); a[0] = 5; let t = ""; try { a[1] = 1; } catch (e) { t = e.name; } say("sealed hole " + t, a); }
{ const a = []; a[4294967294] = 1; console.log("last:", a.length, Object.keys(a).join()); let t = ""; try { a.push(2); } catch (e) { t = e.name; } console.log(t, a.length, Object.keys(a).join()); a[4294967295] = 3; console.log(a.length, Object.keys(a).join()); }
for (let i = 0, a = [1], b = [1.5]; i < 3; i++) { a[2000000 * (i + 1)] = i; b.length = 2000000 * (i + 1); say("turn", a); say("turn", b); }
