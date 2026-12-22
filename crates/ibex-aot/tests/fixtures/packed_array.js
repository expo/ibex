"use strict";
function tuple(source, a, b) { return [source.value, a, b]; }
const out = [];
const source = {value: null};
let x = tuple(source, "pair", 2);
let y = tuple(source, "pair", 3);
source.value = x;
const z = tuple(source, y, -1);
out.push(z[0] === x, z[1] === y, x !== y, JSON.stringify(z));
x.push(4, 5, 6);
x[2] = "changed";
delete y[1];
out.push(z[0].length, z[0][2], 1 in z[1], JSON.stringify(y));
let calls = 0;
const getter = { get value() { ++calls; if (calls > 1) throw "stop"; return "getter"; } };
out.push(tuple(getter, 0, 1)[0]);
try { tuple(getter, 2, 3); } catch (e) { out.push(e, calls); }
source.value = 3.5;
out.push(JSON.stringify(tuple(source, 1, 2)));
source.value = "again";
const mixed = tuple(source, -0, 1.25);
out.push(1 / mixed[1], mixed[2]);
console.log(out.join("|"));
