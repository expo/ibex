// Writes random programs that call the built-in functions that compiled code knows with too few, too many and odd
// arguments, for comparing with Node. Each call is in a function of its own, so that one that has to be left to the
// interpreter does not keep the others from being compiled.
// usage: node tests/fuzz-builtins.mjs FIRST COUNT DIR [CALLS]
import { writeFileSync, mkdirSync } from "node:fs";
const [first, count, dir, calls] = [+process.argv[2], +process.argv[3], process.argv[4], +(process.argv[5] ?? 40)];
mkdirSync(dir, { recursive: true });

const words = (s) => s.split(" ");
const NUMBER = ["0", "1", "2", "-1", "-2", "1.5", "-0", "NaN", "100", "undefined", "3", "-7", "Infinity"];
const TEXT = ['"a"', '"b"', '""', '"ab"', '"é"', '"1"', '","'];
const ANY = [...NUMBER, ...TEXT, "null", "true", "false"];
const EACH = ["(x) => x", "(x, i) => i % 2", "(x, i, l) => l.length + i", "() => undefined", "(x) => x > 1"];
const NUMBERS = [
  "[1, 2, 3]", "[3, 1, 2, 1]", "[]", "[0.5, -0, NaN]", "[undefined, 1]", "[1, , 3]", "new Array(3)", "new Array(2).fill(7)",
  "(() => { const a = new Array(4); a[1] = 5; return a })()", "(() => { const a = new Array(3); for (let i = 0; i < 3; i++) a[i] = i; return a })()",
];
const TEXTS = ['["a", "b"]', '["b", "a", "b"]', "[]", '["", "é"]'];
const short = NUMBER.filter((x) => x !== "Infinity");
// By what they are called on: for each name, what each argument can be.
const each = (names, args) => Object.fromEntries(words(names).map((n) => [n, args]));
const arrays = {
  push: [NUMBER, NUMBER], unshift: [NUMBER, NUMBER], slice: [NUMBER, NUMBER], splice: [NUMBER, NUMBER, NUMBER, NUMBER], indexOf: [NUMBER, NUMBER], includes: [NUMBER, NUMBER],
  join: [[...TEXT, "undefined"]], concat: [NUMBERS, NUMBERS], fill: [NUMBER], sort: [["(a, b) => a - b", "(a, b) => b - a"]], flatMap: [["(x) => [x, x]", "(x) => []"]],
  reduce: [["(a, x) => a + x", "(a, x, i) => a * i + x"], NUMBER], ...each("pop shift reverse", []), ...each("map filter forEach some every find findIndex", [EACH]),
};
const textArrays = { indexOf: [TEXT, NUMBER], includes: [TEXT, NUMBER], join: [TEXT], sort: [], slice: [NUMBER, NUMBER], concat: [TEXTS], reverse: [] };
const strings = {
  ...each("charCodeAt charAt", [NUMBER]), ...each("slice substring", [NUMBER, NUMBER]), ...each("indexOf startsWith endsWith includes", [TEXT, NUMBER]), ...each("toUpperCase toLowerCase trim toString", []),
  repeat: [["0", "1", "2", "undefined", "1.5", "NaN"]], split: [[...TEXT, "undefined"], ["0", "1", "2", "undefined", "-1"]], ...each("padStart padEnd", [short, TEXT]),
};
const typed = { ...each("subarray slice", [NUMBER, NUMBER]), fill: [NUMBER, NUMBER, NUMBER], indexOf: [NUMBER, NUMBER], sort: [] };
const free = {
  ...each("Number.isInteger Number.isFinite Number.isNaN isNaN isFinite Number String Boolean", [ANY]), "Array.isArray": [[...ANY, "[]"]], "String.fromCharCode": [NUMBER, NUMBER],
  parseInt: [[...ANY, '"0x1f"', '" 12px"', '"-0"'], ["10", "16", "2", "0", "undefined", "1", "37"]], parseFloat: [[...ANY, '" 1.5e3x"', '"-.5"']],
  "Array.from": [[...NUMBERS, ...TEXTS, '"abc"', "{ length: 2 }"], ["(x, i) => i", "(x) => x"]], "JSON.stringify": [[...ANY, ...NUMBERS, "{ a: 1, b: undefined, c: null }"]],
};
const math = each("abs floor ceil trunc round max min sqrt cbrt log log2 log10 log1p exp expm1 pow hypot sin cos tan atan atan2 asin acos sinh cosh tanh sign imul fround clz32", [NUMBER, NUMBER, NUMBER]);
const all = [
  [arrays, NUMBERS, "o."], [textArrays, TEXTS, "o."], [strings, ['"abcab"', '""', '"Ünïcode ß"', '" pad "', '"1,2,,3"'], "o."],
  [typed, ["new Int32Array([5, 1, 9])", "new Float64Array([0.5, -1, NaN])", "new Uint8Array(0)"], "o."], [math, null, "Math."], [free, null, ""],
].flatMap(([names, on, before]) => Object.entries(names).map(([name, args]) => ({ name: before + name, on, args, changes: on && names !== strings })));

// Says of what type everything is, and tells -0 from 0. Long fractions are rounded, as their last digits can differ.
const show = `
function one(x) {
  if (typeof x === "object" && x !== null) return "object";
  if (typeof x === "number" && x % 1 && Math.abs(x) < 1e6) x = Math.round(x * 1e9) / 1e9;
  return typeof x + ":" + (x === 0 && 1 / x < 0 ? "-0" : String(x));
}
function show(x) {
  if (typeof x !== "object" || x === null || typeof x.length !== "number") return console.log(one(x));
  let s = "", n = 0;
  for (let i = 0; i < x.length; i++) s += one(x[i]) + " ";
  for (const k in x) n++;
  console.log("[" + s + "]", n);
}
`;
function program(seed) {
  let r = seed * 7919, functions = "", main = "";
  const int = (n) => { r = (r * 1103515245 + 12345) % 2147483648; return Math.floor(r / 2147483648 * n) }, pick = (l) => l[int(l.length)];
  for (let i = 0; i < calls; i++) {
    const { name, on, args, changes } = pick(all), kinds = [...args, NUMBER, NUMBER].slice(0, int(args.length + (int(6) ? 1 : 2)));
    // The arguments are written right there, or come from outside and are always the same, or not.
    const way = int(3), given = kinds.map(pick), use = way ? given.map((_, j) => "p" + j) : given;
    functions += `function f${i}(${way ? use : ""}) { ${on ? `const o = ${pick(on)}; ` : ""}try { show(${name}(${use}))${changes ? "; show(o)" : ""} } catch (e) { console.log(e.name) } }\n`;
    main += `f${i}(${way ? given : ""});${way === 2 ? ` f${i}(${kinds.map(pick)});` : ""}\n`;
  }
  return show + functions + main;
}
for (let i = first; i < first + count; i++) writeFileSync(`${dir}/b${i}.js`, program(i));
