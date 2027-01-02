// Object.keys where a program has changed what arrays do. Run with --no-lockdown.
'use strict';
const out = []; const say = (...a) => out.push(a.map((x) => typeof x === 'string' ? x : JSON.stringify(x) ?? String(x)).join(' '));
const objs = Array.from({ length: 20 }, (_, i) => { const o = { a: i }; if (i & 1) o.b = i * 2; if (i & 2) o.c = 'c' + i; return o; });
const read = (o) => { const ks = Object.keys(o); let r = ks.length + ':'; for (let i = 0; i < ks.length; i++) r += ks[i] + '=' + String(o[ks[i]]) + ','; return r; };
const over = (o) => { let r = ''; for (const k of Object.keys(o)) { if (k === 'c') continue; r += k + String(o[k]); if (r.length > 40) break; } return r; };
const inn = (o) => { let r = ''; for (const k in o) r += k + '/'; return r; };
for (let t = 0; t < 30; t++) for (const o of objs) { const r = [read(o), over(o), inn(o)]; if (!t) say(...r); }
// A program that wants to know what goes over an array gets one of its own.
const iterator = Array.prototype[Symbol.iterator]; let got = [];
Array.prototype[Symbol.iterator] = function () { got.push(this.length); if (this.length) this[0] = 'seen'; return iterator.call(this); };
const patched = [over(objs[3]), over(objs[3]), read(objs[3]), inn(objs[3])]; Array.prototype[Symbol.iterator] = iterator; say(patched, got, over(objs[3]), read(objs[3]));
Object.defineProperty(Array.prototype, 9, { get() { this[0] = 'hit'; return 'nine'; }, configurable: true });
const nine = (o) => { const ks = Object.keys(o); return ks[9] + ks[0]; }; say(nine(objs[3]), nine(objs[3]), read(objs[3])); delete Array.prototype[9]; say(nine(objs[3]), read(objs[3]));
console.log(out.join('\n'));
