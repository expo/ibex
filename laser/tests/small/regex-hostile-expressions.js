// Expressions that are meant to break something. Each has to end, with an answer or with an error that can be caught.
const kind = f => { try { return String(f()); } catch (e) { return e instanceof SyntaxError ? "SyntaxError" : e instanceof RangeError ? "RangeError" : e.name + ": " + e.message; } };
const either = (what, f, ...ok) => { const x = kind(f); console.log(what, ok.includes(x) ? "ends well" : "ends with " + x.slice(0, 200)); }; // Node has other limits, so more than one way to end is right
const rep = (s, n) => s.repeat(n);
// Deep and long ones
either("deep groups", () => new RegExp(rep("(", 1e5) + rep(")", 1e5)).test(""), "true", "SyntaxError", "RangeError");
either("deep silent groups", () => new RegExp(rep("(?:", 5e4) + "a" + rep(")", 5e4)).test("a"), "true", "SyntaxError", "RangeError");
either("deep classes", () => new RegExp(rep("[", 1e5) + rep("]", 1e5), "v").test("a"), "false", "SyntaxError", "RangeError");
either("deep lookarounds", () => new RegExp(rep("(?=", 1500) + "a" + rep(")", 1500)).test("a"), "true", "SyntaxError", "RangeError");
either("open groups", () => new RegExp(rep("(", 3e5)), "SyntaxError", "RangeError");
either("many groups", () => new RegExp(rep("(a)", 2e4)).exec(rep("a", 2e4)).length, "20001", "SyntaxError", "RangeError");
either("many choices", () => new RegExp(Array.from({ length: 2e4 }, (_, i) => "w" + i).join("|")).exec("..w19999")[0], "w19999", "w1", "SyntaxError");
either("long text", () => new RegExp(rep("abc", 1e5)).test(rep("abc", 1e5)), "true", "SyntaxError");
either("rounds in rounds", () => new RegExp("(?:(?:(?:a{1,1000}){1,1000}){1,1000}){1,1000}b").test("aaa"), "false", "SyntaxError", "RangeError");
either("a huge count", () => new RegExp("a{0,4294967295}b").test("aab"), "true"); either("a larger one", () => new RegExp("a{99999999999999999999}").test("aab"), "false"); either("nothing often", () => new RegExp("(?:){1000000000}").test("") + "" + new RegExp("(?:a?){0,1000000000}?b").test("aab"), "truetrue");
either("sets with much in them", () => new RegExp("[" + Array.from({ length: 6e4 }, (_, i) => i % 2 ? "" : "\\u" + i.toString(16).padStart(4, "0")).join("") + "]").test("a"), "false", "true");
either("many names", () => Object.keys(new RegExp(Array.from({ length: 3000 }, (_, i) => `(?<n${i}>a)?`).join("")).exec("aaa").groups).length, "3000", "SyntaxError");
either("a name very often", () => new RegExp(Array.from({ length: 1500 }, (_, i) => "(?<n>a" + i + ")").join("|") + "|\\k<n>").exec("a7").groups.n, "a7", "SyntaxError");
