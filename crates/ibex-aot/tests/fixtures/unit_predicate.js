"use strict";
function accepts(c) {
    const n = c.charCodeAt(0);
    return n >= 65 && n <= 90 || n === 95;
}
function scan(s, i) { return accepts(s[i]); }
let calls = 0;
const result = [];
for (let i = 0; i < 6; ++i) result.push(scan("A_!é😀", i));
result.push(scan("Z", -0), scan("AZ", "1"));
for (const k of [0.5, -1, NaN, Infinity, 2]) {
    try { scan("AA", k); } catch (e) { result.push(e.name); }
}
result.push(scan({ get 0() { ++calls; return "B"; } }, 0));
result.push(scan([{ charCodeAt() { ++calls; return 33; } }], 0));
try { scan({ get 0() { ++calls; throw "stop"; } }, 0); } catch (e) { result.push(e); }
result.push(calls);
try {
    String.prototype.charCodeAt = function () { ++calls; return 65; };
    result.push(scan("!", 0), calls);
} catch (e) { result.push("locked"); }
console.log(result.join("|"));
