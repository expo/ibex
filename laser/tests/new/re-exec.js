const r = /a(b)?/g; let n = 0; for (let i = 0; i < 2000; i++) { r.lastIndex = 0; const m = r.exec("xxab" + i); n += m.index; }
const e = r.exec; RegExp.prototype.exec = function (s) { return e.call(this, s) && { index: 100 }; }; for (let i = 0; i < 20; i++) { r.lastIndex = 0; n += r.exec("ab").index; }
r.exec = () => ({ index: 1000 }); for (let i = 0; i < 20; i++) n += r.exec("ab").index; delete r.exec; r.lastIndex = 0; n += r.exec("ab").index; RegExp.prototype.exec = e; r.lastIndex = 0; n += r.exec("ab").index;
r.foo = 5; n += r.foo; for (let i = 0; i < 20; i++) { r.lastIndex = 0; n += r.exec("ab").index; } console.log(n);
