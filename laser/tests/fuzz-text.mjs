// Writes random programs that put text together, keep it, copy it and go on, for comparing with Node. Text that grows is
// changed in place where nothing can see the old one, and these programs look at all they have ever seen.
// usage: node tests/fuzz-text.mjs FIRST COUNT DIR
import { writeFileSync, mkdirSync } from "node:fs";
const [first, count, dir] = [+process.argv[2], +process.argv[3], process.argv[4]];
mkdirSync(dir, { recursive: true });
function program(seed) {
  let s = (seed * 2654435761) >>> 0 || 1, out = "", depth = 0, id = 0, room = 0;
  const rnd = () => { s ^= s << 13; s >>>= 0; s ^= s >>> 17; s ^= s << 5; s >>>= 0; return s / 4294967296; };
  const int = (n) => Math.floor(rnd() * n), pick = (a) => a[int(a.length)];
  const line = (x) => { out += "  ".repeat(depth) + x + "\n"; };
  const block = (head, body) => { line(head + " {"); depth++; body(); depth--; line("}"); };
  // `v`: the variables with text in sight, `calls`: functions that change some of them and give text.
  function text(v, d = 2) {
    switch (int(d > 0 ? 11 : 4)) {
      case 0: case 1: return JSON.stringify(pick(["abcdefghijklmnopqrstuvwxyz0123456789", "<div class=item>", "x", "", "é", "→ wide", ", "]));
      case 2: case 3: return `cut(${pick(v.names)})`; // Everything that is added is short, or the text would double all the time.
      case 4: return `(${text(v, d - 1)} + ${text(v, d - 1)})`;
      case 5: return `cut(${pick(v.names)} + ${pick(["i", "1.5", "null", "true", '"!"'])})`;
      case 6: return "`<${" + text(v, d - 1) + "}>`";
      case 7: return `(${test(v)} ? ${text(v, d - 1)} : ${text(v, d - 1)})`;
      case 8: case 9: return v.calls.length ? `cut(${pick(v.calls)}(${text(v, 0)}))` : '"."';
      default: return `cut(String(${pick([pick(v.names), "i"])}))`;
    }
  }
  const test = (v) => pick([`i % ${2 + int(4)} === 1`, `${pick(v.names)}.length > ${50 * int(9)}`, `${pick(v.names)} === ${pick(v.names)}`, `${pick(v.names)}[${pick(v.names)}.length - 1] === "x"`, `n++ % 3 === 0`]);
  function step(v, d) {
    if (room-- <= 0) return;
    const a = pick(v.names);
    switch (int(d > 0 ? 22 : 15)) {
      case 0: case 1: case 2: case 3: case 4: case 5: return line(`${a} += ${text(v)};`);
      case 6: return line(`${a} = ${a} + ${text(v, 1)} + ${text(v, 1)};`);
      case 7: return line(`${a} = ${pick(v.names)};`);
      case 8: return line(`kept.push(${a});`);
      case 9: return line(`o.${pick(["p", "q"])} = ${a};`);
      case 10: { const t = "t" + id++; line(`const ${t} = ${pick([a, a + ' + "#"', `${a} + ${pick(v.names)}`])};`); v.names = [...v.names]; line(`n += ${t}.length;`); if (rnd() < 0.5) line(`kept.push(${t});`); return; }
      case 11: return line(`if (${a}.length > ${300 + int(900)}) ${pick([`{ kept.push(${a}); ${a} = ""; }`, `${a} = "";`, `${a} = ${a}.slice(-9);`])}`);
      case 12: return line(`o.p = o.p.slice(-200) + ${text(v, 1)};`);
      case 13: return line(`if (${test(v)}) ${a} += ${text(v, 1)};`);
      case 14: return line(`${pick(v.names)} = ${pick([text(v, 0), `(${a} += ${text(v, 0)})`])};`);
      case 15: case 16: case 17: return block(`for (let i = 0; i < ${2 + int(12)}; i++)`, () => steps({ ...v }, d - 1));
      case 18: return block(`if (${test(v)})`, () => steps({ ...v }, d - 1));
      case 19: line("try {"); depth++; steps({ ...v }, d - 1); if (rnd() < 0.5) line(`if (${test(v)}) throw ${a};`); depth--; line("} catch (e) {"); depth++; line(`${pick(v.names)} ${pick(["+=", "="])} e;`); depth--; return line("}");
      case 20: { const t = "u" + id++; line(`let ${t} = ${pick([text(v, 1), a])};`); const w = { ...v, names: [...v.names, t, t] }; block(`for (let i = 0; i < ${2 + int(9)}; i++)`, () => steps(w, d - 1)); return line(`kept.push(${t});`); }
      case 21: return block(`for (const c of ${pick(["[1, 2, 3]", '"xyz"'])})`, () => { line(`${a} += c;`); steps({ ...v }, d - 1); });
    }
  }
  const steps = (v, d) => { for (let k = 1 + int(4); k > 0; k--) step(v, d); };
  line('let g = "", h = "global", n = 0;'); line('const cut = (s) => (s.length > 60 ? s.slice(0, 9) + s.slice(-30) : s);'); line("const kept = [], o = { p: \"\", q: \"\" };");
  const funcs = [];
  for (let f = 0; f < 2 + int(3); f++) {
    const name = "f" + f; room = 14;
    block(`function ${name}(p)`, () => {
      line("if (n++ > 400) return p;"); line("const i = p.length;"); line(`let a = "", b = ${pick(['"b"', "p", '"start "'])}, c = "";`);
      const v = { names: ["a", "a", "b", "c", "p", "g", "h"], calls: [...funcs] };
      if (rnd() < 0.7) { line(`const add = (x) => { ${pick(["c", "b"])} += x; ${pick(["", "kept.push(c);", "a = c;"])} return ${pick(["c", '"."', "x"])}; };`); v.calls.push("add", "add"); }
      if (rnd() < 0.4) { line(`const get = () => ${pick(["c", "b + c", "c + \"$\""])};`); v.names.push("get()"); v.names = v.names.filter((x) => x !== "get()"); v.calls.push("get"); }
      for (let k = 0; k < 4; k++) steps({ ...v }, 2);
      line(`return ${pick(["a", "b", "c", "a + b", "c + a"])};`);
    });
    funcs.push(name);
  }
  line("const i = 1;"); room = 20;
  for (let k = 0; k < 5; k++) steps({ names: ["g", "h", "g"], calls: funcs }, 2);
  for (const f of funcs) line(`kept.push(${f}("last"));`);
  line("const sum = (s) => { let r = 7; for (let i = 0; i < s.length; i++) r = (r * 31 + s.charCodeAt(i)) >>> 0; return s.length + \":\" + r; };");
  line("console.log(n, kept.length, sum(g), sum(h), sum(o.p), sum(o.q));"); line("console.log(kept.slice(0, 400).map(sum).join(\" \"));");
  return out;
}
for (let i = first; i < first + count; i++) writeFileSync(`${dir}/t${i}.js`, program(i));
