// A number on the prototype of a function that is used as a class is another one than in the training run. It may give up.
const IS_RUN = true;
function Old(n) { this.n = n; }
Old.prototype.x = IS_RUN ? Infinity : NaN;
let out = [];
for (let i = 0; i < 30; i++) {
  const o = new Old(i);
  out.push(o.x);
}
console.log(out[0], out[29]);
