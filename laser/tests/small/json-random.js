// Deterministic JSON, including numbers whose round trip needs all the digits.
let seed = 72181;
function random(n) {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  return (seed >>> 5) % n;
}
const parts = ['a', 'x', '1', '9', '"', '\\', '/', '\n', '\r', '\t', '\f', '\b', '\0', '\u001f', 'ü', '英', '𐀂', '\ud800', '\udfff', '🙂'];
function string() {
  let out = '';
  for (let i = random(12); i; i--) out += parts[random(parts.length)];
  return out;
}
const names = ['0', '2', '01', '4294967295', '4294967294', 'a', 'z', 'constructor', 'toString', 'length', '', '日本'];
function value(depth) {
  switch (random(depth > 0 ? 10 : 6)) {
    case 0: return null;
    case 1: return random(2) === 1;
    case 2: return random(100000) - 50000;
    case 3: return (random(9999999) - 5000000) / (1 + random(10000));
    case 4: return [5e-324, -0, -1e-7, 1e21, 1.7976931348623157e308, 9007199254740992, NaN, Infinity][random(8)];
    case 5: return string();
    case 6: case 7: {
      const a = [];
      for (let j = random(5); j; j--) a.push(value(depth - 1));
      return a;
    }
    default: {
      const o = {};
      for (let j = random(6); j; j--) o[random(2) ? names[random(names.length)] : string()] = value(depth - 1);
      return o;
    }
  }
}
let sum = 0, different = 0;
function mix(s) {
  for (let i = 0; i < s.length; i++) sum = (Math.imul(sum, 16777619) ^ s.charCodeAt(i)) >>> 0;
}
for (let i = 0; i < 5000; i++) {
  const s = JSON.stringify(value(4));
  const v = JSON.parse(s);
  const t = JSON.stringify(v);
  if (s !== t) different++;
  mix(s);
  mix(t);
  if (i % 17 === 0) mix(JSON.stringify(v, (k, x) => k === 'z' ? undefined : x, i % 4));
  if (i % 1000 === 999) console.log(i + 1, sum, different);
}
for (let i = 0; i < 3000; i++) {
  let digits = '' + (1 + random(9)) + '.';
  for (let n = 1 + random(35); n; n--) digits += random(10);
  const s = (random(2) ? '-' : '') + digits + 'e' + (random(650) - 335);
  const x = JSON.parse(s);
  mix(JSON.stringify(x));
}
console.log(sum);
