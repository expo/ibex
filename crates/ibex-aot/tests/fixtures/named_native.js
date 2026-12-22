function identityText(value) { return String(value); }
function actualArray(value) { return Array.isArray(value); }
function maximum(a, b) { return Math.max(a, b); }
function longer(a, b) { return Math.max(a.length, b.length); }
function root(p) { return Math.sqrt(p.x); }
function shorter(a, b) { return Math.min(a.length, b.length); }
const out = [];
out.push(identityText("ab"), identityText(-13), identityText({ toString() { return "converted"; } }));
const proxy = new Proxy([], {});
out.push(actualArray(2), actualArray({}), actualArray([]), actualArray(Array.prototype), actualArray(proxy));
const revocable = Proxy.revocable([], {});
revocable.revoke();
try { actualArray(revocable.proxy); } catch (error) { out.push(error.name); }
out.push(maximum(2, 4), maximum(Infinity, 7), maximum(-7, -5), maximum(0, -0));
out.push(1 / maximum(-0, -0), maximum(NaN, 3), maximum({ valueOf() { return 11; } }, 7));
let seen = "";
const left = { get length() { seen += "a"; return 3; } }, right = { get length() { seen += "b"; return 5; } };
out.push(longer(left, right), seen);
out.push(root({x: 25}), root({x: -1}), 1 / root({x: -0}), root({x: {valueOf() { return 49; }}}));
out.push(shorter("abc", "ab"), 1 / shorter({length: -0}, {length: 0}));
if (!Object.isFrozen(Math)) {
  const sqrt = Math.sqrt;
  out.push(root({get x() { Math.sqrt = () => 99; return 64; }}), root({x: 9}));
  Math.sqrt = sqrt;
  const max = Math.max, isArray = Array.isArray;
  Math.max = max.bind(null, 60);
  Array.isArray = function (value) { return value === 5; };
  out.push(longer(left, right), maximum(2, 1), actualArray(5), actualArray([]), seen);
  Math.max = max;
  Array.isArray = isArray;
}
console.log(out.join("|"));
