// A getter that comes from bind(). Compiled code looks for those that only hand on a property, and may not take `this` for an object before it knows: with the C that ended the program.
const plain = function (a, b) { return [typeof this, this === null, a, b]; };
const get = (f) => { const o = Object.defineProperty({}, 'g', { get: f, configurable: true }); return [o.g, o['g'], o.g]; };
const show = (f) => { try { console.log(JSON.stringify(get(f))); } catch (e) { console.log(e.name); } };
for (const self of [undefined, null, 1, 0, -1.5, NaN, true, 'text', '', {}, [1], plain]) { show(plain.bind(self)); show(plain.bind(self, 'x')); show(plain.bind(self, 'x', 'y')); }
show(plain.bind(null, 'x').bind({ a: 1 }, 'y')); show(((...a) => a.length).bind(1, 'x'));
// the sort that it is there for
function access(key) { return this[key]; }
const inner = { p: 'here', get q() { return this === inner; } };
show(access.bind(inner, 'p')); show(access.bind(inner, 'q')); show(access.bind(inner, 'none')); show(access.bind('text', 'length')); show(access.bind(7, 'p')); show(access.bind(null, 'p'));
const chain = Object.defineProperty({}, 'p', { get: access.bind(inner, 'p'), configurable: true }); show(access.bind(chain, 'p'));
Object.defineProperty(chain, 'p', { get: access.bind(5, 'p') }); show(access.bind(chain, 'p'));
