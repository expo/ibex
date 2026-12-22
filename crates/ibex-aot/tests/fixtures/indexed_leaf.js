function clamp(a, i, ops, hi) {
    let value = a[i];
    if (value === 0) return -0;
    return ops.min(value * 2, hi);
}
function run(a, ops) {
    for (let i=0; i<5; ++i) print(1 / clamp(a, i, ops, 3));
}
let a = new Float64Array([2, 0, 4, NaN]);
run(a, Math);
run(a, Math);
let calls = 0;
let custom = {min(x, y) { ++calls; return y; }};
run(a, custom);
run({ get 0() { ++calls; return 3; } }, custom);
print(calls);
function choose(a,i,x,y) {
  let t = a[i];
  if (t === 0) return y;
  return Math.max(t + x, y);
}
function reduce(a,n,limit) {
  let x=0,y=-0,i=0;
  while (i<n) {
    let v=choose(a,i,x,y);
    i++;
    if (v>limit) x=v; else y=v;
  }
  return x + ":" + (1/y);
}
let values=new Float64Array([2,-1,0,3,-4,8,2,NaN]);
for(let n=1;n<11;n++) print(reduce(values,n,2));
print(reduce([3,5,7,9], 4, 3));
choose = function replacement(a,i,x,y) { ++calls; return i; };
print(reduce(values,7,2), calls);
function sample(a,i) {let v=a[i]; if(v===0)return v; return v*v;}
function energy(a,n) {
  let total=0,i=0;
  while (i<n) {
    total += sample(a,i);
    i++;
  }
  return total;
}
print(energy(new Float64Array([2,-3,4,0]),4));
function positiveEnergy(a,n,limit) {
  let total=0,i=0;
  while (i<n) {
    let v=sample(a,i);
    i++;
    if (v>limit) total+=v;
  }
  return total;
}
print(positiveEnergy(values,8,2),positiveEnergy([2,4,0],4,2));
function accumulate(a,i) {
    while (i > 1) { i >>= 1; a[i] = a[i << 1] + a[(i << 1) + 1]; }
    print(a[1], a[2], a[4]);
}
accumulate(new Float64Array([0,1,2,3,4,5,6,7,8,9]), 9);
accumulate(new Float64Array(6), 17);
accumulate([0,1,2,3,4,5], 5);
for (const start of [9.5, 4294967305, 2147483648, Infinity, NaN]) {
    accumulate(new Float64Array([0,1,2,3,4,5,6,7,8,9]), start);
}
function halve(a, i) {
    // The final store must run exactly once, including at a fuel boundary.
    let last = 0;
    while (i > 1) {
        i >>= 1;
        last = a[i] + 1;
        a[i] = last;
    }
    print(i, last, a[1]);
}
halve(new Float64Array([0,1,2,3,4,5]), 9);
halve(new Float64Array([0,-0,NaN]), 5);
function step(a, i, limit) {
    while (i < limit) {
        i += 2;
        a[i] = a[i] + 1;
    }
    print(i, a.join(","));
}
step(new Float64Array(12), 0, 10);
step(new Float64Array(5), 1, 7);
step([0,1,2,3], 0, 3);
function lookup(a,i) {
    let v = a[i << 1];
    if (v === 0) return v;
    return v * v;
}
function walk(a,start,n,limit) {
    let i = +start;
    let v=0;
    while (i<n) {
        v=lookup(a,i);
        i<<=1;
        if (v>limit) i++;
    }
    print(i,v);
}
let data=new Float64Array([1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1]);
for (const start of [1,2,1.5,-0]) walk(data,start,10,0);
function bounded(a,i,key) {
    let v=a[key];
    if (v===0) return v;
    return v+i;
}
function advance(a,start,n,key) {
    let i=+start, v=0;
    while (i<n) {
        v=bounded(a,i,key);
        i<<=1;
        i++;
        i++;
    }
    print(i,v);
}
advance(data,1073741823,2147483648,0);
advance(data,1073741823,2147483648,0);
advance(data,1.5,15,0);
advance(data,-0,15,0);
// The first shift goes negative. Continue with the wrapped cursor.
advance(data,1073741824,1073741825,0);
function scaled(a,n,bits) {
    let sum=0,i=0;
    while (i<n) {
        bits >>= 3;
        let v=sample(a,i);
        sum+=v*bits;
        i++;
    }
    print(bits,sum);
}
for (const bits of [1093.75,-1093.75,4294967305,Infinity,NaN]) {
    scaled(data,4,bits);
}
scaled(new Float64Array(0),1,257);
scaled(new Float64Array(1),2,-257);
function resetShift(a,n,bits) {
    let i=0;
    while (i<n) {
        bits >>= 2;
        bits+=sample(a,i);
        i++;
    }
    print(bits);
}
resetShift(data,5,1000);
// A shift and multiple offsets share one invariant length check. The
// second read may miss after the first succeeds, including on a subview.
function adjacent(a, k) {
    let v = a[k << 2];
    if (v === 0) return v;
    return v + a[(k << 2) + 2];
}
function descend(a, start, n) {
    let i = +start, v = 0;
    while (i < n) {
        v = adjacent(a, i);
        i <<= 2;
        i++;
    }
    print(i, v);
}
let cells = new Float64Array(32);
for (let k=0; k<32; k++) cells[k]=k;
for (let bound of [6, 6.5, 8, 9, NaN]) descend(cells, 1, bound);
descend(new Float64Array(cells.buffer, 8, 21), 1, 6);
descend(new Float64Array(0), 1, 8);
descend(cells, 1.5, 7);
descend(cells, -4294967295, 6);
// Different shifts in caller and callee require a per-read integer guard.
function stride(a, start, n) {
    let i = +start, v = 0;
    while (i < n) {
        v = adjacent(a, i);
        i <<= 1;
        i++;
    }
    print(i, v);
}
stride(cells, 1, 16);
stride(cells, 536870912, 536870913);
stride(new Float64Array(6), 1, 2);
// Re-resolve the view on every invocation, even after a successful chunk.
let backing = new ArrayBuffer(96, {maxByteLength: 128});
let changing = new Float64Array(backing);
changing[8] = -0;
changing[9] = -0;
accumulate(changing, 9);
print(1 / changing[4]);
changing[8] = NaN;
accumulate(changing, 9);
backing.resize(72);
accumulate(changing, 9);
backing.transfer();
accumulate(changing, 9);
// The caller can discard a speculative read on a miss, including a miss
// after complete loop iterations. Substituted callees run exactly once.
function pick(view,k,x,y) {
    let v=view[k << 1];
    if (v === 0) return y;
    return Math.max(v + x,y);
}
function reduceView(view,n,unused,initial) {
    let i=1, x=initial, y=view[0];
    while (i<n) {
        let v=pick(view,i,x,y);
        i<<=1;
        if (v>y) { x=v; i++; } else { y=v; }
    }
    return x;
}
function batch(view,n) {
    for(let i=0;i<5;i++) print(reduceView(view,n,1,i));
}
let view=new Float64Array([2,4,3,1,-1,3,7,-0,NaN,6,2,4]);
batch(view,6);
batch(view,12);
let realPick=pick, realReduce=reduceView, effects=0;
pick=function other(a,i,x,y){ ++effects; return x+y; };
batch(view,6);
pick=realPick;
view.buffer.transfer();
batch(view,6);
reduceView=function raise(){++effects; throw 17;};
try {batch(view,6);} catch(e) {print(e,effects);}
reduceView=realReduce;
function seedAndFold(view, origin, offset, value) {
    let k=origin+offset;
    view[k]=value;
    while(k>0) {
        k>>=4;
        view[k]=view[k<<4]-view[(k<<4)+2];
    }
}
function foldBatch(view, origin) {
    for(let j=0;j<4;j++) {
        let value = j === 0 ? -0 : j;
        seedAndFold(view,origin,j,value);
        print(view[0],view[1],view[2],view[4],view[8],1/view[33]);
    }
}
let target = new Float64Array(40);
target[2]=NaN;
foldBatch(target,33);
foldBatch(target,0.5);
foldBatch(new Float64Array(10),8);
target.buffer.transfer();
foldBatch(target,33);
seedAndFold=function changed(){ ++effects; throw 21; };
try { foldBatch(target,33); } catch(e) { print(e,effects); }
