// A later object grows to the original number of tokens despite having a duplicate.
const sourceLog = [];
JSON.parse('{"hint":0,"data":{"a":1,"a":1.0,"x":2}}',function(k,v,c) {
  if (k === 'hint') this.data.z = 3;
  sourceLog.push([k, c && c.source]);
  return v;
});
console.log(JSON.stringify(sourceLog));
const test = (f) => { try { console.log(f()); } catch (e) { console.log(e.name, e.message); } };
const array = new Proxy([], {get(target,key) {
  if (key === 'length') return 268435445;
  if (key === 'toJSON') return;
  throw Error('must reject the length before indexing');
}});
test(() => JSON.stringify(array));
const reads = [];
const live = [1,2,3];
const dynamic = new Proxy(live, {get(t,k){ reads.push(k); if (k==='1') {t.length=1;t[2]=4;} return t[k]; }});
test(() => JSON.stringify(dynamic));
console.log(reads.join(' '));
const p = Proxy.revocable([], {});
p.revoke();
test(() => JSON.stringify([1],p.proxy));
test(() => JSON.stringify(p.proxy));
test(() => JSON.stringify([Object(123n)]));
test(() => JSON.stringify({x:new String('s'), y:1}, ['x',Object(Symbol()),Object(2n),Object(true),'y']));
for(const t of ['0', '-0', '1.23', 'true', '"abc"', '1e400', '1e-9999']) {
  console.log(JSON.parse(t, function(k,v,c) { return (c && c.source) + ':' + String(v); }));
}
const deep = '['.repeat(12000) + '1' + ']'.repeat(12000);
let x = JSON.parse(deep);
for(let i=0; i<12000; ++i) x=x[0];
console.log(x);
class Private {
  #secret = 3;
  start = 'ok';
  get() {return this.#secret;}
}
test(() => JSON.stringify(new Private()));
test(() => JSON.stringify(new Private(),(k,v) => v));
const values = ['\u0000a','\u0001','\u0002','\u0001a','\u0002b','\u00010:ordinary','\u001f','a\u0001','☃','😀','\ud800','\\','abc','é','0','-','00','01','4294967294','4294967295','__proto__',''];
const incoming = '{' + values.map((s,i) => JSON.stringify(s) + ':' + i).join(',') + '}';
console.log(JSON.stringify(JSON.parse(incoming)));
console.log(JSON.stringify(JSON.parse(incoming, (k,v)=>v), (k,v)=>v));
