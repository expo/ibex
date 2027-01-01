// A place of arguments that no list reaches
function f() { return arguments[5000000000]; }
function g() { return [arguments[7], arguments[1], arguments[4294967295], arguments[4294967296], arguments[0]]; }
function h(a, b) { return [arguments[1], arguments[2], arguments[8], arguments[2 ** 40]]; }
console.log(f(1, 2), g(1, 2).join(), h(1, 2, 3).join());
// The same of lists, texts and bytes: constants around the longest that a list can be
const tell = k => { try { return k(); } catch (e) { return e.constructor.name + ' ' + e.message; } };
const a = [1, 2, 3], s = 'abc', b = new Uint8Array(3);
console.log(a[4294967294], a[4294967295], a[4294967296], s[4294967295], s[5000000000], s.charAt(4294967295), s.charCodeAt(4294967296), s.at(4294967295), b[4294967295], b[4294967296], a.at(-4294967296), a.at(4294967295));
console.log(4294967295 in a, 4294967296 in a, tell(() => { a.length = 5000000000; return a.length; }), tell(() => { a.length = 4294967296; return a.length; }), a.length);
b[4294967295] = 7; b[4294967296] = 7; console.log(b.join(), a.slice(4294967295).length, a.slice(0, 4294967295).length, s.slice(4294967296).length, s.substring(0, 4294967295), a.indexOf(1, 4294967295), s.indexOf('a', 5000000000));
