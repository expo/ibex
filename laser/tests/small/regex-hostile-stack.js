// Expressions that are meant to break something. Each has to end, with an answer or with an error that can be caught.
const kind = f => { try { return String(f()); } catch (e) { return e instanceof SyntaxError ? "SyntaxError" : e instanceof RangeError ? "RangeError" : e.name + ": " + e.message; } };
const either = (what, f, ...ok) => { const x = kind(f); console.log(what, ok.includes(x) ? "ends well" : "ends with " + x.slice(0, 200)); }; // Node has other limits, so more than one way to end is right
const rep = (s, n) => s.repeat(n);
// Much to remember on the way
either("a long loop with a group", () => /^(?:(a)|b)*$/.exec(rep("ab", 1e6))[1], "undefined", "RangeError");
either("a long lazy loop", () => /^(?:a|b)*?$/.test(rep("ab", 5e5)), "true", "RangeError");
either("a long loop with a way back", () => /(?:a|b)*c/.test(rep("ab", 1500)), "false", "RangeError");
either("lookarounds in a loop", () => /^(?:(?=(a))\1(?<=a))*$/.test(rep("a", 2e5)), "true", "RangeError");
either("references that grow", () => /^(a+)\1*$/.test(rep("a", 1e5)), "true");
either("back to where it began", () => /(?<=^(?:a|b)*)c/.exec(rep("ab", 1000) + "c").index, "2000", "RangeError");
