// Numbers and JSON as text, many of them: every line stands for thousands, and shows where the first difference is.
let seed = 12345;
const rnd = () => (seed = (Math.imul(seed, 1103515245) + 12345) >>> 0) / 4294967296;
let h = 0;
const add = s => { for (let i = 0; i < s.length; i++) h = Math.imul(h, 31) + s.charCodeAt(i) | 0; };
const report = name => { console.log(name, h); h = 0; };

for (let digits = 0; digits <= 6; digits++) for (let part = 0; part < 4; part++) {
  for (let i = 0; i < 1500; i++) {
    const x = (rnd() - 0.4) * Math.pow(10, Math.floor(rnd() * 22) - 6), y = Math.round(rnd() * 1e6) / [1, 10, 100, 1000, 8, 16][i % 6];
    add(x.toFixed(digits)); add(y.toFixed(digits)); add((-y).toFixed(digits));
  }
  report('toFixed ' + digits);
}
console.log([0, -0, 0.5, 1.5, 2.5, -0.5, 1.005, 1.045, 8.345, 0.05, 0.25, 0.35, 5e-324, 4503599627370495.5, 4503599627370496, 9007199254740991, 9007199254740993, 1e20, 1e21, -1e-7, 0.0005, 0.00049999, 999.9995, 0.9995, 123.456, NaN, Infinity].map(x => [x.toFixed(), x.toFixed(1), x.toFixed(2), x.toFixed(3)].join()).join(' '));

const forms = [n => '' + n, n => n + '.' + Math.floor(rnd() * 1e4), n => '-' + n + '.5', n => '.' + n, n => n + '.', n => '000' + n, n => ' ' + n + '\n', n => '+' + n, n => n + 'e' + Math.floor(rnd() * 40 - 20), n => n + '.' + n + '1', n => '0x' + n, n => n + '..1', n => n + ' 1', n => '-' + n, n => n + '-', n => '0.' + '0'.repeat(n % 20) + n, n => n + '' + n + n, n => '\u00a0' + n, n => n + 'é'];
for (const f of forms) { for (let i = 0; i < 700; i++) add(String(Number(f(Math.floor(rnd() * Math.pow(10, 1 + i % 15)))))); report('Number ' + f(7)); }
console.log(['', ' ', '.', '-', '+', '-.', '-0', '0', '00', '-00.0', '9007199254740992', '9007199254740993', '9007199254740994', '9999999999999999999', '18446744073709551615', '18446744073709551616', '0.1234567890123456789', '.1234567890123456', 'Infinity', '-Infinity', 'infinity', '1_000', '1e', '1e5', '0b11', '0b12', '0o17', '-0x1', '5.', '.5', '5.5.5'].map(x => { const n = Number(x); return Object.is(n, -0) ? '-0' : n; }).join(' '));

// Objects that are alike, nearly alike, and with names twice, names that are numbers and more names than fit into the small form.
const word = () => ['id', 'name', 'x', 'y', 'price', 'aVeryLongNameOfAProperty', 'aVeryLongNameOfAPropertz', 'aVeryLongNamfOfAProperty', '7', '12', 'é', 'ab', 'ba', '__proto', 'q"q', 'tab\t', ''][Math.floor(rnd() * 17)];
function value(d) {
  const k = rnd();
  if (d > 3 || k < 0.35) return [1, -2.5, 'text', '', true, null, 'a\nb', 1e300, 0.1, 'ünï', '\u{1F600}'][Math.floor(rnd() * 11)];
  if (k < 0.6) { const l = [], n = Math.floor(rnd() * 5), one = Math.floor(rnd() * 3); for (let i = 0; i < n; i++) l.push(one ? { id: i, name: 'n' + i, price: { amount: i / 4, code: 'USD' }, tags: [i, word()] } : value(d + 1)); return l; }
  const o = {}; for (let i = Math.floor(rnd() * (k < 0.65 ? 24 : 6)); i > 0; i--) o[word() + (k < 0.65 ? i : '')] = value(d + 1);
  return o;
}
let read = 0;
for (let part = 0; part < 6; part++) {
  for (let i = 0; i < 400; i++) {
    const text = JSON.stringify(value(0), null, part % 3), back = JSON.parse(text);
    add(JSON.stringify(back)); if (back && typeof back === 'object') { add(Object.keys(back).join()); read += back.id === undefined ? 0 : 1; if (Array.isArray(back)) for (const e of back) if (e && e.price && e.price.code) { read += e.price.amount + e.id + e.name.length + e.tags[0]; e.extra = 1; e.id = 'changed'; add(JSON.stringify(e)); } }
  }
  report('JSON ' + part + ' ' + read);
}
const twice = JSON.parse('[{"a":1,"b":2},{"a":3,"b":4},{"a":5,"a":6},{"b":7,"a":8},{"a":9,"a":10},{"a":11,"b":12},{"2":1,"1":2},{"2":3,"1":4},{"1":5,"2":6},{},{"":1},{"":2}]');
console.log(JSON.stringify(twice), twice.map(o => o.a).join(), twice.map(o => Object.keys(o).join('|')).join());
twice[0].c = 1; delete twice[1].a; console.log(JSON.stringify(JSON.parse('[{"a":1,"b":2},{"a":3,"b":4}]')), JSON.stringify(twice.slice(0, 2)));
for (const bad of ['{"a":1,}', '{"a" 1}', '{a:1}', '["a', '["a\n"]', '[1 2]', '{"a":1', '"\\x"', '[01]', '{"a":tru}', '\u00a01', '']) try { console.log(JSON.stringify(JSON.parse(bad))); } catch (e) { console.log(e.name); }
