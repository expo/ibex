function gather(ids, xy, j, f) {
  let result = 0;
  for (let k=0;k<2;k++) {
    const a=ids[0], b=ids[1], c=ids[2], d=ids[j];
    result += f(xy[a*2],xy[a*2+1],xy[b*2],xy[b*2+1],
                xy[c*2],xy[c*2+1],xy[d*2],xy[d*2+1]);
  }
  return result;
}
const ids = new Uint32Array([0,1,2,3]);
const xy = new Float64Array([99,1,2,3,4,5,6,7,8]).subarray(1);
let calls=0;
function observe(a,b,c,d,e,f,g,h) {
  calls++;
  xy[0]++;
  return a+b+c+d+e+f+g+h;
}
console.log(gather(ids,xy,3,observe), calls);
console.log(gather(ids,xy,4,observe), calls);
ids[3]=0xffffffff;
console.log(gather(ids,xy,3,observe), calls);
console.log(gather(new Int32Array([0,1,2,3]),xy,3,observe), calls);
let hits=0;
const array=[0,1,2,3];
Object.defineProperty(array,2,{get(){hits++;return 2}});
console.log(gather(array,xy,3,observe), calls, hits);
try { gather(ids,xy,2,()=>{throw "stop"}) } catch(e) { console.log(e,calls) }
