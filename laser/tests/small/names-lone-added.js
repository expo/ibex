// U+10FFFE is the character with which the compiler writes half a pair. In the notes of a training run it stands twice.
Array.prototype['\u{10fffe}'] = 42;
function f(a) { return a['\u{10fffe}']; }
let out = [];
for (let i = 0; i < 30; i++) out.push(f([1, i]));
delete Array.prototype['\u{10fffe}'];
console.log(out[0], out[29]);
