// Token spans, replacement identity, duplicate names and integer key order.
const events = [];
const revived = JSON.parse(' {"a":1,"2":2.0,"a":3e0,"b":-0,"t":"xx","x":{"c":false},"z":[1,2,"\\u0041"]} ', function(k,v,c){
  if (k === "2") { this.x = {c:false}; this.t = ['x','x'].join(''); }
  if (k === "0") { this[1] = 200; this.push(4); }
  events.push([k, arguments.length, c && c.source, Object.is(v,-0)]);
  return v;
});
console.log(JSON.stringify(events), JSON.stringify(revived));
const list = [0,1,2,3];
let calls = [];
list[0] = { toJSON(k){ calls.push('first '+k); list.length = 2; list[2] = 9; return 7; } };
list[1] = { get toJSON(){calls.push('get');return function(k){calls.push('call '+k);return this.x}}, x:10 };
console.log(JSON.stringify(list, function(k,v){ calls.push('replace '+k); return v; }), calls.join(','));
const obj = {hidden:'ok', a:1, get b(){delete this.c; this.d=4; return 2;}, c:3};
Object.defineProperty(obj,'hidden',{enumerable:false});
const proxy = new Proxy(obj, {
  ownKeys(t) { calls.push('keys');return ['b','c','a','hidden']; },
  getOwnPropertyDescriptor(t,k) {calls.push('desc '+k);return Object.getOwnPropertyDescriptor(t,k);},
  get(t,k){calls.push('get '+String(k));return t[k];}
});
calls = [];
console.log(JSON.stringify(proxy), calls.join(','));
console.log(JSON.stringify(proxy, [Object('hidden'), 'b', 'hidden', 'd', Symbol(), Object(false), Object(Symbol())]));
const parent = {p:3}, child = Object.create(parent);
child.a = 1;
console.log(JSON.stringify(child, [new String('p'), 'a', 'p']));
console.log(JSON.stringify(JSON.stringify([1, [2]], null, '日本語\ud8001234567')));
console.log(JSON.stringify(JSON.stringify([1, [2]], null, '123456789🙂')));
console.log(JSON.stringify({a:new Boolean(false), b:new String('hi'), c:new Number(Infinity), d:Object(Symbol())}));
const cycle = {}, long = [{x:{y:{z:{w:cycle}}}}];
cycle['0'] = long;
try { JSON.stringify(cycle); } catch(e){ console.log(e.message); }
for (const s of ['-0.0000e+12','1e-324','1.7976931348623157e308','1e309','5e-324','9007199254740993','2.2250738585072014e-308','0.' + '0'.repeat(800) + '1e801']) {
  const v = JSON.parse(s); console.log(v, Object.is(v,-0));
}
// Frozen or accessor replacements must invalidate a saved data slot.
console.log(JSON.stringify(JSON.parse('{"a":1,"b":2,"c":3}', function(k,v){
  if (k === 'a') {
    Object.defineProperty(this, 'a', {value:8, writable:false, configurable:false});
    Object.defineProperty(this, 'b', {configurable:true, get(){return 9}});
    Object.defineProperty(this, 'c', {value:7, enumerable:false});
  }
  return typeof v === 'number' ? 2*v : v;
})));
const contexts = [];
JSON.parse('[1,2,true,{}]', function(k,v,c) {
  if (c) { for(let i=0;i<18;i++) c['x'+i] = k+i; contexts.push(c); }
  return v;
});
console.log(JSON.stringify(contexts.map(c => [c.source, c.x8, c.x17])));
