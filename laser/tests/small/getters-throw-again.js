// A getter of a built-in kind that throws, again and again at the same place: the interpreter remembers it after the first time
const gone = new ArrayBuffer(8), view = new DataView(gone), bytes = new Uint8Array(gone); gone.transfer();
const size = v => { try { return v.length ?? v.byteLength; } catch (e) { return e.constructor.name; } };
const at = v => { try { return v.byteOffset; } catch (e) { return e.message; } finally { count++; } };
let count = 0;
for (let i = 0; i < 4; i++) console.log(size(view), at(view), size(bytes), at(bytes), size(gone));
const there = new DataView(new ArrayBuffer(4), 1);
for (const v of [there, view, there, view, view, there]) console.log(size(v), at(v), count);
const wrong = Object.create(Map.prototype), pattern = Object.create(RegExp.prototype), date = Object.create(DataView.prototype);
const all = o => { const l = []; for (const k of ['size', 'global', 'flags', 'byteLength', 'buffer', 'byteOffset']) { try { l.push(k, o[k]); } catch (e) { l.push(e.name); } } return l.join(' '); };
for (let i = 0; i < 4; i++) for (const o of [wrong, pattern, date, there, view]) console.log(all(o));
for (let i = 0; i < 4; i++) for (const o of [wrong, date, view]) {
  try { o.size; console.log('no size', i); } catch (e) { console.log('size', i); }
  try { o.byteLength; console.log('no length', i); } catch (e) { console.log('length', i); } finally { count--; }
}
function* each() { for (let i = 0; i < 3; i++) try { yield i; view.byteLength; } catch (e) { yield e.name; } }
console.log([...each()], count);
