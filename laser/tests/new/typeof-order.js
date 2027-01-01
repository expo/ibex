// `typeof x > "u"` is how minifiers write `typeof x === "undefined"`.
function a(n) { return typeof n > "u"; }
function b(n) { return typeof n < "u"; }
function c(n) { return "u" > typeof n; }
function d(n) { return typeof n >= "undefined" && typeof n <= "undefined"; }
function e(n) { if (typeof n > "u" || n === null) return "none"; return typeof n; }
const l = [undefined, null, 1, "x", true, {}, () => 1, Symbol("q"), 10n];
for (let k = 0; k < 50; k++) for (const x of l) { const s = [a(x), b(x), c(x), d(x), e(x)].join(); if (k === 49) console.log(s); }
console.log(typeof l > "o", typeof missing > "u", typeof missing < "u", typeof l > "ob", typeof l > "object", typeof "" > "string");
function g(n) { if (typeof n < "u") return typeof n; return "none"; }
function h(n) { if (typeof n >= "number") return 1; if (typeof n <= "boolean") return 2; if (!(typeof n > "function")) return 3; return 4; }
for (let k = 0; k < 50; k++) for (const x of l) { const s = [g(x), h(x)].join(); if (k === 49) console.log(s); }
