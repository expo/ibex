// Names in the notes of a training run. One beyond ASCII stands there as UTF-8, whether it has characters above 255 or not. One that can't stand in a line, as it has a space, an end of a line
// or half a pair in it, is left out, and never cut: `car\rret` was told as `car` once. tools/noted.sh looks for these lines:
//= ^pair 0 größe$
//= ^pair 0 日本$
//= ^pair 0 😀$
//= ^pair 0 g0$
//= ^pair 0 g299$
//! ^pair 0 (car|nul|two|half|tail|new)
//! ^pair 0 $
//= ^added größer$
//= ^added 長さ$
//! ^added (car|nul|two|half|tail|new)
//= ^global weltweit$
//= ^global 世界$
//! ^global (car|nul|two|half|tail|new)
class Box { constructor(n) { this.n = n } }
const odd = ['car\rret', 'nul\0', 'two words', 'half\ud800', 'tail\udc00x', 'new\nline', ''];
const box = new Box(1); let sum = 0;
for (const name of ['größe', '日本', '😀', ...odd]) { Object.defineProperty(box, name, { get() { return name.length }, enumerable: true }); sum += box[name] }
for (let i = 0; i < 300; i++) { const b = new Box(i); Object.defineProperty(b, 'g' + i, { get() { return i } }); sum += b['g' + i] }
console.log(sum, Object.keys(box).length);
for (const name of ['größer', '長さ', ...odd.slice(0, 6)]) Object.defineProperty(Array.prototype, name, { value: function () { return this.length + name.length }, configurable: true });
console.log([1, 2].größer(), [1].長さ(), odd.slice(0, 6).map((name) => [1, 2, 3][name]()).join(' '));
for (const name of ['größer', '長さ', ...odd.slice(0, 6)]) delete Array.prototype[name];
for (const name of ['weltweit', '世界', ...odd.slice(0, 6)]) globalThis[name] = name.length;
console.log(globalThis.weltweit, globalThis.世界, odd.slice(0, 6).map((name) => globalThis[name]).join(' '), [].größer);
