const IS_RUN = false;
function Old(n) { this.n = n; }
Old.prototype.x = IS_RUN ? Infinity : NaN;
let out = [];
for (let i = 0; i < 30; i++) {
  const o = new Old(i);
  out.push(o.x);
}
console.log(out[0], out[29]);
