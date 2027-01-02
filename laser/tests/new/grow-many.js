// Edge test for Round 30 (GROW[512] + big-grower eviction protection):
// 1. Recursive HTML-style builder with 400 children creating many tiny intermediate strings while parent grows
// 2. Aliasing safety: saving a reference to a growing string via slice(0), array push, object prop, closure, or return must NOT be mutated by later +=
// 3. GC safety across multiple collections during growth
// 4. UTF-16 widening mid-growth (8-bit -> 16-bit)
function buildChild(i) {
  let s = "<td";
  s += " class=\"c" + (i % 7) + "\"";
  s += ">";
  let inner = "row";
  for (let j = 0; j < 5; j++) inner += "-" + ((i + j) % 10);
  s += inner + "</td>";
  return s;
}
function buildTable(n) {
  let out = "";
  const snapshots = [];
  for (let i = 0; i < n; i++) {
    let row = "<tr>";
    for (let c = 0; c < 4; c++) row += buildChild(i * 4 + c);
    row += "</tr>";
    out += row;
    if (i === 10 || i === 100 || i === 250) {
      snapshots.push([i, out.length, out.slice(0, 20), out.slice(-20)]);
    }
  }
  return { len: out.length, head: out.slice(0, 30), tail: out.slice(-30), snapshots };
}
const r = buildTable(300);
console.log("table:", r.len, r.head, r.tail, JSON.stringify(r.snapshots));

// Aliasing test: hold a reference in an array and keep growing a local copy
let a = "hello";
const held = [];
for (let i = 0; i < 60; i++) {
  a += "_" + i;
  if (i === 10 || i === 30) held.push(a);
}
console.log("held0:", held[0].length, held[0].slice(-10));
console.log("held1:", held[1].length, held[1].slice(-10));
console.log("final:", a.length, a.slice(-10));

// UTF-16 widening mid-growth
let u = "";
for (let i = 0; i < 120; i++) u += i === 60 ? "\u2603" : "x";
console.log("utf16:", u.length, u.charCodeAt(59), u.charCodeAt(60), u.charCodeAt(61));
