class Chain {
  constructor(size){
    this.a = new Uint32Array(size);
    this.b = new Int32Array(size);
    this.count = 0;
  }
  write(x, k){
    this.a[k] = this.a[k] + x;
    this.count += 1;
    this.b[k] = this.count + x;
  }
  run(ids){
    this.runs = 1;
    let n = 0;
    for(let k = 0; k < ids.length; k++){
      this.write(ids[k], k);
      n += this.b[k];
    }
    return n;
  }
}
const inputs = new Uint32Array(240);
for (let i=0;i<inputs.length;i++) inputs[i]=i;
const out=[];
const main = new Chain(240);
out.push(main.run(inputs), main.count, main.a[238], main.b[239]);
const alt = new Chain(240);
alt.a=new Uint32Array(alt.b.buffer);
out.push(alt.run(inputs), alt.count, alt.a[200]);
const cap = new Chain(240);
cap.count = 268435414;
out.push(cap.run(inputs),cap.count,cap.a[219],cap.b[219]);
const big = new Chain(240);
inputs[98] = 3000000000;
out.push(big.run(inputs),big.count,big.a[98],big.b[98]);
inputs[98]=98;
const clipped = new Chain(205);
out.push(clipped.run(inputs),clipped.count,clipped.a[204],clipped.b[204]);
const watch = new Chain(240);
let calls=0;
Object.defineProperty(watch, 'b', {get() {calls++;throw 97;}});
try { watch.run(inputs); } catch(x) { out.push(x,calls,watch.count,watch.a[0]); }
Chain.prototype.write = function(x,k){ this.b[k]=x+100;};
const changed = new Chain(240);
out.push(changed.run(inputs),changed.count,changed.a[138],changed.b[138]);
console.log(JSON.stringify(out));
