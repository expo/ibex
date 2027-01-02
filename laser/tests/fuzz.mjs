// Writes random programs that mix integers, doubles, arrays, objects, closures and loops, for comparing with Node.
// The ones with an odd number also use Maps, Sets, objects as dictionaries, spread, iteration and JSON.
// With `risky` they also do what compiled code does not reckon with, so that it has to hand over to the interpreter.
// usage: node tests/fuzz.mjs FIRST COUNT DIR [risky]
import { writeFileSync, mkdirSync } from "node:fs";
const [first, count, dir, risky] = [+process.argv[2], +process.argv[3], process.argv[4], process.argv[5] === "risky"];
mkdirSync(dir, { recursive: true });
function program(seed) {
  let s = (seed * 2654435761) >>> 0 || 1;
  const rnd = () => { s ^= s << 13; s >>>= 0; s ^= s >>> 17; s ^= s << 5; s >>>= 0; return s / 4294967296; };
  const int = (n) => Math.floor(rnd() * n);
  const pick = (a) => a[int(a.length)];
  const consts = ["0", "1", "2", "3", "7", "10", "-1", "-3", "31", "32", "255", "0.5", "1.5", "-0.25", "2147483647", "-2147483648", "4294967295", "65536", "1e9", "9007199254740991", "1e21", "NaN", "Infinity", "-0", "0.1", "3.7"];
  const small = ["0", "1", "2", "3", "5", "7", "-1", "4", "0.5", "10"];
  const wide = seed % 2 === 1;
  let out = "", depth = 0, id = 0;
  const line = (x) => { out += "  ".repeat(depth) + x + "\n"; };
  // vars: { name, type: n number | s string | a array of numbers | t typed array | o object {p,q,r?} | b boolean | m number, undefined or null
  // | M Map | S Set | D dictionary of numbers | w array of strings }
  function num(v, d) {
    const n = v.filter((x) => x.type === "n");
    if (d <= 0 || rnd() < 0.2) return n.length && rnd() < 0.75 ? pick(n).name : pick(rnd() < 0.7 ? small : consts);
    const a = v.filter((x) => x.type === "a" || x.type === "t"), o = v.filter((x) => x.type === "o"), f = funcs;
    if (risky && rnd() < 0.2) {
      const l = v.filter((x) => x.type === "a");
      if (l.length) { const x = pick(l).name, y = pick(l).name; return pick([`${x}[${num(v, 1)}]`, `${x}[${int(9)}]`, `(${x}[${int(6)}] ?? ${num(v, 1)})`, `${x}.pop()`, `(${x}.shift() ?? 3)`, `(+${x})`, `(${x} * 1)`, `("" + ${x}).length`, `Math.max(...${x})`,
        `Array.from(${x}).map((e) => ${y}[e]).length`, `(Array.from(${x}).find((e) => ${y}[e] > ${num(v, 0)}) ?? 4)`, `Array.from(${x}).reduce((s, e, i) => s + ${y}[i + ${int(3)}], 0)`, `Array.from(${x}, (e, i) => ${y}[i] + e).filter((e) => e === e).length`]); }
      if (o.length) { const x = pick(o).name; return pick([`(+${x})`, `(${x} + "").length`, `(new Val(${num(v, 1)}) ${pick(["+", "*", "-", "%"])} ${num(v, 1)})`, `(${x} > 1 ? 1 : 2)`, `Math.abs(+${x}.p)`]); }
      return `(new Val(${num(v, 1)}) ${pick(["+", "*", "-", "&", "/"])} ${num(v, 1)})`;
    }
    switch (int(wide ? 20 : 16)) {
      case 0: case 1: case 2: return `(${num(v, d - 1)} ${pick(["+", "-", "*", "+", "-", "*", "/", "%"])} ${num(v, d - 1)})`;
      case 3: return `(${num(v, d - 1)} ${pick(["|", "&", "^", "<<", ">>", ">>>"])} ${num(v, d - 1)})`;
      case 4: return `(${bool(v, d - 1)} ? ${num(v, d - 1)} : ${num(v, d - 1)})`;
      case 5: return `Math.${pick(["floor", "ceil", "round", "trunc", "abs", "sign", "sqrt", "fround"])}(${num(v, d - 1)})`;
      case 6: return `Math.${pick(["max", "min", "imul", "max", "min"])}(${num(v, d - 1)}, ${num(v, d - 1)})`;
      case 7: return `${pick(["-", "+", "~"])}(${num(v, d - 1)})`;
      case 8: case 9: if (a.length) { const x = pick(a); return rnd() < 0.3 ? `${x.name}.length` : `at(${x.name}, ${num(v, d - 1)})`; } break;
      case 10: case 11: if (o.length) return `${pick(o).name}.${pick(["p", "q"])}`; break;
      case 12: if (o.length) return `(${pick(o).name}.r ?? ${num(v, d - 1)})`; break;
      case 13: if (f.length) { const g = pick(f); return `${g.name}(${g.args.map((t) => (t === "n" ? num(v, d - 1) : val(v, t))).join(", ")})`; } break;
      case 14: { const s = v.filter((x) => x.type === "s"); if (s.length) return pick([`${pick(s).name}.length`, `(${pick(s).name}.charCodeAt(${num(v, 0)}) | 0)`, `${pick(s).name}.indexOf("${pick(["1", "a", "."])}")`]); break; }
      case 15: { const m = v.filter((x) => x.type === "m"); if (m.length) { const x = pick(m).name; return pick([`(${x} ?? ${num(v, d - 1)})`, `(${x} === undefined ? ${num(v, d - 1)} : 1)`, `(${x} == null ? 3 : ${x} + 1)`, `(${x} || 2)`]); } break; }
      case 16: { const m = v.filter((x) => x.type === "M"); if (m.length) { const x = pick(m).name; return pick([`${x}.size`, `(${x}.get(${key(v)}) ?? ${num(v, d - 1)})`, `(${x}.get(${key(v)}) ?? ${num(v, d - 1)})`, `(${x}.has(${key(v)}) ? 1 : 2)`, `[...${x}.values()].reduce((a, b) => a + b, 0)`]); } break; }
      case 17: { const m = v.filter((x) => x.type === "S"); if (m.length) { const x = pick(m).name; return pick([`${x}.size`, `(${x}.has(${key(v)}) ? 5 : 6)`]); } break; }
      case 18: { const m = v.filter((x) => x.type === "D"); if (m.length) { const x = pick(m).name; return pick([`(${x}[${key(v)}] ?? ${num(v, d - 1)})`, `(${x}.a ?? ${num(v, d - 1)})`, `Object.keys(${x}).length`, `(Object.hasOwn(${x}, ${name(v)}) ? 8 : 9)`, `Object.values(${x}).reduce((a, b) => Math.max(a, b), -5)`]); } break; }
      case 19: { const m = v.filter((x) => x.type === "w"); if (m.length) { const x = pick(m).name; return pick([`${x}.length`, `${x}.indexOf(${name(v)})`, `${x}.join("").length`]); } break; }
    }
    return num(v, d - 1);
  }
  // A name for a property, and a key for a Map.
  function name(v) { return rnd() < 0.7 ? `"${pick(["a", "b", "k1", "10", "7", "x", "", "-1", "toString"])}"` : `("k" + ${num(v, 1)})`; }
  function key(v) { return rnd() < 0.5 ? name(v) : num(v, 1); }
  function bool(v, d) {
    if (d <= 0) return `${num(v, 0)} ${pick(["<", "<=", ">", ">=", "===", "!==", "==", "!="])} ${num(v, 0)}`;
    switch (int(6)) { case 0: return `(${bool(v, d - 1)} ${pick(["&&", "||"])} ${bool(v, d - 1)})`; case 1: return `!(${bool(v, d - 1)})`; case 2: { const b = v.filter((x) => x.type === "b"); if (b.length) return pick(b).name; } }
    return `(${num(v, d - 1)} ${pick(["<", "<=", ">", ">=", "===", "!=="])} ${num(v, d - 1)})`;
  }
  function val(v, t) {
    const same = v.filter((x) => x.type === t);
    if (t === "n") return num(v, 2);
    if (t === "b") return bool(v, 2);
    if (t === "s") return same.length && rnd() < 0.4 ? pick(same).name : pick([`"${pick(["a", "b1", "x.y", ""])}"`, `("" + ${num(v, 1)})`, `(${same.length ? pick(same).name : '"k"'} + ${num(v, 1)})`]);
    if (t === "m") return pick(["undefined", "null", num(v, 1), num(v, 1)]);
    if (same.length && rnd() < 0.5) return pick(same).name;
    const list = (n, f) => Array.from({ length: int(n) }, f).join(", ");
    if (t === "M") return pick([`new Map([[${key(v)}, ${num(v, 1)}], ${list(3, () => `[${key(v)}, ${num(v, 1)}]`)}])`, "new Map()", ...same.map((x) => `new Map(${x.name})`)]);
    if (t === "S") return pick([`new Set([${key(v)}, ${list(4, () => key(v))}])`, `new Set()`, ...same.map((x) => `new Set(${x.name})`), ...v.filter((x) => x.type === "w" || x.type === "a").map((x) => `new Set(${x.name})`)]);
    if (t === "D") return pick([`{ [${name(v)}]: ${num(v, 1)}, ${list(3, () => pick([`a: ${num(v, 1)}`, `[${name(v)}]: ${num(v, 1)}`]))} }`, `Object.assign({}, { [${name(v)}]: ${num(v, 1)} })`, ...same.flatMap((x) => [`{ ...${x.name}, [${name(v)}]: ${num(v, 1)} }`, `{ a: ${num(v, 1)}, ...${x.name} }`, `JSON.parse(JSON.stringify(${x.name}))`])]);
    if (t === "w") return pick([`[${name(v)}, ${list(3, () => name(v))}]`, ...v.filter((x) => x.type === "D").map((x) => `Object.keys(${x.name})`), ...same.map((x) => `[...${x.name}, ${name(v)}]`), ...v.filter((x) => x.type === "s").map((x) => `${x.name}.split(".")`)]);
    if (t === "a") return `[${Array.from({ length: 1 + int(4) }, () => num(v, 1)).join(", ")}]`;
    if (t === "t") return `new ${pick(["Int32Array", "Float64Array", "Uint8Array", "Uint32Array"])}([${Array.from({ length: 1 + int(4) }, () => num(v, 1)).join(", ")}])`;
    return `{ p: ${num(v, 1)}, q: ${num(v, 1)} }`;
  }
  function stmts(v, n, loop, ret) {
    v = v.slice();
    for (let i = 0; i < n; i++) stmt(v, loop, ret);
  }
  function stmt(v, loop, ret) {
    const set = v.filter((x) => x.set), nums = set.filter((x) => x.type === "n");
    if (risky && rnd() < 0.2) {
      const a = v.filter((x) => x.type === "a"), o = v.filter((x) => x.type === "o"), x = a.length && pick(a).name, i = "i" + id++;
      if (a.length && rnd() < 0.7) { line(pick([`${x}[(${num(v, 1)}) & 15] = ${num(v, 2)};`, `${x}[${x}.length + ${int(3)}] = ${num(v, 1)};`, `${x}.length = ${int(8)};`, `show(${x}.pop());`, `show(${x}[${int(8)}]);`, `show(Array.from(${x}).map((e) => ${pick(a).name}[e]).join("|"));`,
        `for (let ${i} = 0; ${i} < ${x}.length + ${int(3)}; ${i}++) show(${x}[${i}]${pick(["", " + 1", " | 0", ' + "."'])});`, `show(${x}.join("|"));`, `show("" + ${x});`, `show(Array.from(${x}).sort((p, q) => p - ${pick(a).name}[${int(4)}] - q).length);`, `Array.from(${x}).forEach((e, i) => show(${pick(a).name}[i + ${int(3)}]));`])); return; }
      if (o.length) { const y = pick(o).name; line(pick([`${y}.p = "${pick(["7", "x", ""])}";`, `${y}.r = ${pick(["undefined", "null", "true", '"5"'])};`, `show(${y}.p);`, `show(${y}.r);`, `show("" + ${y});`, `show(JSON.stringify([${y}.p, ${y}.q]));`])); return; }
      if (nums.length) { const y = pick(nums).name; line(pick([`${y} = "${pick(["3", "q"])}" ${pick(["*", "-"])} ${num(v, 1)};`, `show(new Val(${y}));`, `show(\`\${new Val(${y})}!\`);`])); return; }
    }
    switch (int(wide ? 20 : 15)) {
      case 0: case 1: case 2: { const type = pick(wide ? ["n", "n", "a", "o", "s", "m", "M", "S", "D", "w"] : ["n", "n", "n", "a", "t", "o", "b", "s", "m"]), name = "v" + id++; line(`let ${name} = ${val(v, type)};`); v.push({ name, type, set: true }); return; }
      case 3: case 4: case 5: if (nums.length) { const x = pick(nums).name; line(pick([`${x} = ${num(v, 3)};`, `${x} ${pick(["+=", "-=", "*=", "|=", "%="])} ${num(v, 2)};`, `${x}${pick(["++", "--"])};`])); return; } break;
      case 6: if (set.length) { const x = pick(set); if (x.type !== "n") { line(`${x.name} = ${val(v, x.type)};`); return; } } break;
      case 7: line(`if (${bool(v, 2)}) {`); depth++; stmts(v, 1 + int(2), loop, ret); depth--; if (rnd() < 0.5) { line("} else {"); depth++; stmts(v, 1 + int(2), loop, ret); depth--; } line("}"); return;
      case 8: case 9: { if (loop > 1) break; const i = "i" + id++; line(`for (let ${i} = ${int(3)}; ${i} < ${2 + int(12)}; ${i}${pick(["++", "++", " += 2"])}) {`); depth++; stmts([...v, { name: i, type: "n" }], 1 + int(3), loop + 1, ret); if (rnd() < 0.2) line(`if (${bool(v, 1)}) ${pick(["break", "continue"])};`); depth--; line("}"); return; }
      case 10: { const a = v.filter((x) => x.type === "a"); if (a.length) { const x = pick(a).name; line(pick([`if (${x}.length < 40) ${x}.push(${num(v, 2)});`, `put(${x}, ${num(v, 1)}, ${num(v, 2)});`, `put(${x}, ${num(v, 1)}, ${num(v, 2)});`, `${x}.sort((a, b) => a - b);`, `${x}.pop();`, `if (${x}.length < 40) ${x}.splice(1, 1, ${num(v, 1)}, ${num(v, 1)});`])); return; } break; }
      case 11: { const a = v.filter((x) => x.type === "t"); if (a.length) { line(`${pick(a).name}[${num(v, 1)}] = ${num(v, 2)};`); return; } break; }
      case 12: { const o = v.filter((x) => x.type === "o"); if (o.length) { line(`${pick(o).name}.${pick(["p", "q", "r"])} = ${num(v, 2)};`); return; } break; }
      case 13: { const type = pick(["a", "t"]), a = v.filter((x) => x.type === type); if (a.length && loop < 2) { const x = "e" + id++; line(`for (const ${x} of ${pick(a).name}.slice()) {`); depth++; stmts([...v, { name: x, type: "n" }], 1 + int(2), loop + 1, ret); depth--; line("}"); return; } break; }
      case 14: if (nums.length) { const f = "f" + id++; const x = pick(nums).name; line(`const ${f} = (y) => ${pick([`${x} + y`, `(${x} = y * 2)`, num([...v, { name: "y", type: "n" }], 2)])};`); line(`${pick(nums).name} = ${f}(${num(v, 1)});`); return; } break;
      case 15: { const m = v.filter((x) => x.type === "M"); if (m.length) { const x = pick(m).name; line(pick([`if (${x}.size < 40) ${x}.set(${key(v)}, ${num(v, 2)});`, `if (${x}.size < 40) ${x}.set(${key(v)}, ${num(v, 2)});`, `${x}.delete(${key(v)});`, `show(${x}.delete(${key(v)}));`, `show(JSON.stringify([...${x}]));`, `show([...${x}.keys()].join("|"));`])); return; } break; }
      case 16: { const m = v.filter((x) => x.type === "S"); if (m.length) { const x = pick(m).name; line(pick([`if (${x}.size < 40) ${x}.add(${key(v)});`, `if (${x}.size < 40) ${x}.add(${key(v)});`, `show(${x}.delete(${key(v)}));`, `show([...${x}].join("|"));`, `show(JSON.stringify(Array.from(${x})));`])); return; } break; }
      case 17: { const m = v.filter((x) => x.type === "D"); if (m.length) { const x = pick(m).name; line(pick([`${x}[${key(v)}] = ${num(v, 2)};`, `${x}[${name(v)}] = ${num(v, 2)};`, `delete ${x}[${name(v)}];`, `delete ${x}[${key(v)}];`, `${x}.a = ${num(v, 1)};`, `Object.assign(${x}, { b: ${num(v, 1)} });`, `show(JSON.stringify(${x}));`, `show(Object.keys(${x}).join("|"));`, `show(JSON.stringify(Object.entries(${x})));`])); return; } break; }
      case 18: { const m = v.filter((x) => "MSDw".includes(x.type)); if (m.length && loop < 2) {
        const x = pick(m), k = "k" + id++, y = "e" + id++, own = [...v.filter((z) => z.type === "n" && z.set)];
        const over = { M: `new Map(${x.name})`, S: `[...${x.name}]`, D: `Object.entries(${x.name})`, w: `${x.name}.slice()` }[x.type], pairs = x.type === "M" || x.type === "D";
        if (rnd() < 0.4) { line(`for (const ${pairs ? `[${k}, ${y}]` : k} of ${pairs && x.type === "D" ? over : x.name}) show(${pairs ? `${k} + ":" + ${y}` : `"" + ${k}`});`); return; }
        line(`for (const ${pairs ? `[${k}, ${y}]` : k} of ${over}) {`); depth++;
        stmts(pairs ? [...v, { name: y, type: "n" }] : v, 1 + int(2), loop + 1, ret);
        if (own.length && pairs) line(`${pick(own).name} += ${y};`);
        line(`show("" + ${k});`); depth--; line("}"); return; } break; }
      case 19: { const m = v.filter((x) => x.type === "w"); if (m.length) { const x = pick(m).name; line(pick([`if (${x}.length < 30) ${x}.push(${name(v)});`, `${x}.sort();`, `show(${x}.join("|"));`, `show(JSON.stringify(${x}.map((t) => t.length)));`, `${x}.pop();`])); return; } break; }
    }
    line(`show(${val(v, pick(["n", "n", "b", "s", "m"]))});`);
  }
  const funcs = [];
  line(`let shown = 0; function show(x) { if (shown++ < 300) console.log(typeof x === "number" && x === 0 ? "" + 1 / x : "" + x); }`);
  if (risky) line("class Val { constructor(n) { this.n = n; } valueOf() { return this.n; } toString() { return `<${this.n}>`; } }");
  line("function at(a, i) { const x = a[i]; return x === undefined ? -7 : x; }");
  line("function put(a, i, x) { if (i >= 0 && i < a.length) a[i | 0] = x; }");
  for (let f = 0; f < 2 + int(3); f++) {
    const args = Array.from({ length: 1 + int(3) }, () => pick(wide ? ["n", "n", "a", "o", "M", "S", "D", "w"] : ["n", "n", "n", "a", "t", "o", "m"]));
    const v = args.map((type, i) => ({ name: `a${f}_${i}`, type, set: rnd() < 0.5 }));
    line(`function g${f}(${v.map((x) => x.name).join(", ")}) {`); depth++;
    stmts(v, 2 + int(4), 1, true); line(`return ${num(v, 3)};`); depth--; line("}");
    funcs.push({ name: "g" + f, args });
  }
  line("function main() {"); depth++; stmts([], 10 + int(8), 0, false); depth--; line("}"); line("main();"); line("main();");
  return out;
}
for (let i = first; i < first + count; i++) writeFileSync(`${dir}/r${i}.js`, program(i));
