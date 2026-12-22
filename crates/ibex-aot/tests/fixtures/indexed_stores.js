function halve(parent, dist, i) {
  for (;;) {
    const p = parent[i];
    if (i === p) return i;
    const g = parent[p];
    const w = dist[i] + dist[p];
    parent[i] = g;
    dist[i] = w;
    i = g;
  }
}
function bump(next, a, b, i) {
  let sum = 0;
  do {
    const j = next[i];
    const x = a[i] + 1;
    a[i] = x;
    b[i] = x * 10;
    sum += x;
    i = j;
  } while (i !== -1);
  return sum;
}
const p = new Uint32Array([1,2,3,4,5,5]);
const d = new Float64Array([3,4,5,6,7,0]);
console.log(halve(p,d,0), p.join(), d.join());
const links = new Int32Array([1,2,3,-1]);
const a = new Float64Array([1,3,5,7,9]);
console.log(bump(links,a,new Float64Array(2),0),a.join());
console.log(bump(links,a,a.subarray(1),0),a.join());
console.log(bump(links,a,a,0),a.join());
let seen = 0;
const b = {set 1(v) { seen += v; links[2] = -1; }};
console.log(bump(links,a,b,0),seen,a.join());
