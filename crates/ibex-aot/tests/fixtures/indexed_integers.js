function route(next, weights, pos) {
  let sum = 0;
  do {
    sum = sum + weights[pos];
    const slot = pos % 3 === 2 ? pos - 2 : pos + 1;
    pos = next[slot];
    if (pos === -1) return sum;
    if (5 < pos) return pos;
  } while (pos !== 0);
  return sum;
}
function remainder(next, weights, pos) {
  do {
    const value = weights[pos];
    pos = next[pos];
    const r = pos % 3;
    if (value === 0) return r;
  } while (pos !== 0);
  return pos;
}
function join(next, weights, pos, replacement) {
  do {
    const x = weights[pos];
    if (x === 0) return pos;
    pos = next[pos];
    if (pos === 3) pos = replacement;
  } while (pos !== 0);
  return pos;
}
const signed = new Int32Array([-1, 2, 0]);
const unsigned = new Uint32Array([-1, 2, 0]);
const w = new Float64Array([1, 2, 4]);
const z = new Float64Array([0, 1, 0]);
const chain = new Int32Array([1, 3, 0]);
console.log(route(signed,w,0),route(unsigned,w,0),route(signed,w,1),
            route(signed,new Float64Array([3]),0));
console.log(1/remainder(new Int32Array([-3]),z,0),
            remainder(new Uint32Array([-1]),z,0));
console.log(1/join(chain,z,-0,1), 1/join(chain,w,0,-0),join(chain,z,1,2));
