// Numbers as text, long texts that grow, and texts put together from many parts.
let seed = 7; const rnd = () => (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648;
const ties = [2.5, 0.5, 1.5, 0.125, 0.375, 1.45, 8.345, 1.005, 1e20, 123.456, 1e-7, 0, 5e-324, 1.7976931348623157e308, 999.995, 9.5, 99.5, 0.95, 2 ** -22, 2 ** 52 + 0.5, 2 ** 53, 123456789012345680000, 0.000001, 4.35, 10.235];
for (const x of ties) console.log(x, [0, 1, 2, 3, 7, 19, 20, 21, 25, 60, 100].map((d) => x.toFixed(d) + "|" + (-x).toFixed(d)).join(" "));
let h = 0; const mix = (s) => { for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) | 0; };
for (let i = 0; i < 4000; i++) { const x = (rnd() - 0.5) * 10 ** Math.floor(rnd() * 24 - 6); mix(x.toFixed(i % 8)); mix(String(Math.trunc(x))); mix(`${x}`); mix((Math.round(rnd() * 4000) / 8).toFixed(i % 3)); }
console.log(h);
console.log([0, -0, 1, -1, 9, 10, -10, 4294967296, -4294967296, 999999999999999, 1e15, 1e21, 123456789012].map((x) => `${x}`).join());
// Texts that grow far beyond what is cleared, used as keys on the way.
const seen = new Map(); let long = "", wide = "";
for (let i = 0; i < 9000; i++) { long += "ab".slice(0, i % 3) + i; wide += i % 1000 ? "é" + i : "Ж"; if (i % 700 === 0) { seen.set(long, i); seen.set(wide, -i); } }
let a = "", b = "", ok = 0;
for (let i = 0; i < 9000; i++) { a = a + "ab".slice(0, i % 3) + i; b = b + (i % 1000 ? "é" + i : "Ж"); if (i % 700 === 0) ok += (seen.get(a.slice(0)) === i) + (seen.get(b.slice(0)) === -i || i === 0); }
console.log(long.length, wide.length, ok, seen.size, a === long, b === wide, { [a]: 1 }[long], a.indexOf("8999"), a.indexOf("zz"), a.indexOf(""), a.indexOf("b1", 40000), "aab".indexOf("ab"), "aab".indexOf("ab", 2), "".indexOf(""), "abc".indexOf("abcd"), "añb".indexOf("b"));
for (const n of [0, 1, 2, 31, 32, 33, 34, 500]) { const l = []; for (let i = 0; i < n; i++) l.push(i % 5 ? "x" + i : ""); const s = l.join("-"); mix(s); console.log(n, s.length, s.slice(0, 30)); }
console.log("ab".repeat(5), "é".repeat(3), "Ж".repeat(3), "x".repeat(1), "".repeat(9), "=".repeat(20000).length, "7".padStart(5, "0"), "7".padEnd(6, "ab"), "Ж".padStart(4, "xy"));
// Reading JSON while reading JSON.
const deep = JSON.parse('{"a":[1,[2,[3,{"b":"[1,2,{\\"c\\":3}]"}]]],"d":4}', (k, v) => (k === "b" ? JSON.parse(v, (q, w) => (q === "c" ? w + 1 : w)) : v));
console.log(JSON.stringify(deep), h);
for (const bad of ['{"a":[1,2', "[1,,2]", ""]) { try { JSON.parse(bad); console.log("no error"); } catch (e) { console.log(e.name); } }
console.log(JSON.stringify(JSON.parse("[" + Array.from({ length: 3000 }, (_, i) => `{"k${i % 9}":[${i}]}`).join() + "]")).length);
