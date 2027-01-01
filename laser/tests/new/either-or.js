// Conditions with several halves, which lead to the same place in different ways, and long rows of comparisons with things that are written in the program.
const out = [];
function key(k, mode) {
  let n = 0, last = "none";
  if (k === "a" || k === "b") n = 1; else if (k === "c" || k === "d" || k === "e" || k === 5 || k === null) n = 2; else if (k !== "f" && k !== "g") n = 3;
  if (mode && (k === "a" || k === undefined || k === "h" || k === true)) { last = k; n += 10; } else if (!mode && (k === -0 || k === "x" || k === "y" || k === "z" || k === "w")) last = "row";
  const either = k === "a" || k === "z" || n > 10, both = k !== "a" && k !== "z" && n < 3, mixed = (k === "a" || k === "b") && (mode || n) || "neither";
  return [n, last, either, both, mixed];
}
const words = ["a", "b", "c", "d", "e", "f", "g", "h", "w", "x", "y", "z", 5, 0, -0, NaN, null, undefined, true, false, "x" + "yz".slice(1), ["a"].join(), {}, [], "a" + "", String.fromCharCode(98)];
for (let r = 0; r < 60; r++) for (const mode of [true, false]) { const l = words.map((w) => key(w, mode).map(String).join(":")); if (r % 59 === 0) out.push(l.join(" ")); }
function step(k) { switch (k) { case "up": case "down": return "vertical"; case "left": return "left"; case "right": case 1: case 2: case 3: break; case null: k = "nothing"; default: return "other " + String(k); } return "right or " + String(k); }
out.push(["up", "down", "left", "right", 1, 2, 3, 4, null, undefined, "1"].map(step).join());
function loop(l) { let n = 0; for (const x of l) { if (x === 1 || x === 2) continue; if (x === 9 || x === "stop") break; while (n < 100 && (x === 3 || x === 4 || n % 7 !== 0)) n += x === 3 ? 5 : 1; n += 2; } return n; }
out.push(loop([1, 2, 3, 4, 5, 6, 9, 3]), loop([4, "stop", 4]), loop([]), loop([2, 5, 5, 5]));
function caught(x) { try { if (x === 1 || x === 2) throw x; if (x === 3 || x === 4) return "returned"; } catch (e) { if (e === 1 || e === 5) return "one"; return "caught " + e; } finally { if (x === 2 || x === 4) x = "last"; out.push(x); } return "end"; }
for (const x of [1, 2, 3, 4, 5]) out.push(caught(x));
function assign(a, b, c) { a ??= b || c; let d = a && b || c; d ||= a === b || b === c; return [a, b, d, a || b && c, (a || b) ?? c, a ? b ? 1 : 2 : c ? 3 : 4]; }
for (const a of [0, 1, null, ""]) for (const b of [0, 2, undefined]) for (const c of [0, 3]) out.push(assign(a, b, c).map(String).join(":"));
console.log(out.join("\n"));
