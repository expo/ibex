// A getter that is a bound function goes away while it runs, and with it the only one that knew its `this`.
let antiDCE = 0;
function pad() {
  const tmp = [];
  for (let k = 0; k < 12; k++) tmp.push({ a: k, b: k + 1, c: k + 2, d: k + 3 });
  antiDCE += tmp.length;
}
function makeStr(c, n) {
  let s = '';
  for (let i = 0; i < 700; i++) s += c;
  return s + n;
}
function churn() {
  const a = [];
  for (let i = 0; i < 8; i++) a.push({ x: i, s: makeStr('J', i) });
  antiDCE += a.length;
}
function access(key) { return this[key]; }

class NumBox { constructor(val) { this.val = val; } }
class Box { constructor(g) { this.g = g; } }

let sink = 0;
function helper(x) {
  let s = x.val + 1;
  for (let i = 0; i < 4; i++) s += i;
  sink = s;
  return s;
}

function test(o, x) {
  helper(x);
  return o.g;
}

function makeVictim() {
  pad();
  const b = new Box('init');
  pad();
  const nameObj = {
    toString() {
      delete b.g;
      churn();
      return 'E0';
    }
  };
  pad();
  const msg = makeStr('A', 0);
  pad();
  const inner = Object.create(Object.prototype);
  inner.name = nameObj;
  inner.message = msg;
  for (let k = 0; k < 12; k++) inner['z' + k] = k;
  Object.defineProperty(inner, 'q', { get: Error.prototype.toString, configurable: true });
  pad();
  Object.defineProperty(b, 'g', { get: access.bind(inner, 'q'), configurable: true });
  pad();
  return b;
}

for (let i = 0; i < 20; i++) test(new Box('warm'), new NumBox(i));

const nb = new NumBox(1);
Object.defineProperty(nb, 'val', { value: 'str', configurable: true });

const victim = makeVictim();
const s = test(victim, nb);
console.log(s.slice(0, 8), s.slice(-6), s.length);
