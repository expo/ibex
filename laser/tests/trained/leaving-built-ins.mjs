const odd = true; // may give up
// Leaving a loop over something built in asks its iterator for `return`. There is none, until a program puts one there.
const log = [], end = (what) => function () { log.push(what); return {}; };
const over = (x) => Object.getPrototypeOf(x[Symbol.iterator]());
const kinds = { list: [1, 2, 3, 4], map: new Map([[1, 2], [3, 4], [5, 6]]), set: new Set([1, 2, 3, 4]), text: "abcd", bytes: new Uint8Array([1, 2, 3, 4]) };
function first(l) { for (const x of l) return x; }
function third(l) { let n = 0; for (const x of l) if (++n > 2) break; return n; }
function two(l) { const [a, b] = l; return [a, b]; }
function all(l) { let n = 0; for (const x of l) n++; return n; }
function run(when) { for (const k of Object.keys(kinds)) { const l = kinds[k]; console.log(when, k, String(first(l)), third(l), String(two(l)), all(l), log.splice(0).join()); } }
run("before");
if (odd) for (const k of Object.keys(kinds)) over(kinds[k]).return = end(k);
run("after");
for (const x of kinds.map) { over(kinds.map).return = odd ? end("within") : undefined; break; }
console.log(log.join(), odd);
