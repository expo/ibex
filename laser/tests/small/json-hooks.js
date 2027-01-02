// Which effects happen, and in which order, when hooks return more hooks.
const log = [];
function note(x) { log.push(x); }
function flush() { console.log(log.join('|')); log.length = 0; }
const input = {
  toJSON(key) { note('t' + key); return {a:2, b:3, c:4}; }
};
const first = JSON.stringify(input, function(k,v) {
  if (k === '') note('holder ' + (this[''] === input));
  note('r' + k);
  if(k === 'a') {
    delete this.b;
    this.d = 44;
    return { toJSON(){throw Error('second toJSON')}, z:99 };
  }
  if(k === 'b') return v === undefined ? 'missing' : v;
  return v;
});
console.log(first);
flush();
const names = new Proxy([new String('x'), 'x', 2, 'y'], {
  get(a,k) {
    note('names ' + k);
    if(k === 'length') return {valueOf(){note('length');return 4;}};
    if(k === '1') {a.length = 2; a[2] = 'z';}
    return a[k];
  }
});
const gap = new Number(3);
gap.valueOf = function() { note('gap'); return 1.8; };
console.log(JSON.stringify({get x(){note('x');return [0]}, y:1, z:42}, names, gap));
flush();
const proto = BigInt.prototype;
proto.toJSON = function(k) { note('big ' + k); return String(this); };
try { console.log(JSON.stringify({a:123n, b:Object(456n)})); }
finally { delete proto.toJSON; }
flush();
// A nested object can turn into a proxy before the reviver reaches it.
const t = {a:2, b:3, c:4};
const replacement = new Proxy(t,{
  ownKeys() {note('keys');return ['c','b','a'];},
  getOwnPropertyDescriptor(t,k) {note('desc '+k);return Object.getOwnPropertyDescriptor(t,k);},
  get(t,k) {note('read '+k);return t[k];},
  defineProperty(t,k,d) {note('define '+k+' '+d.value);return Reflect.defineProperty(t,k,d);},
  deleteProperty(t,k) {note('delete '+k);return delete t[k];}
});
JSON.parse('{"first":0,"data":{"a":2}}',function(k,v,c){
  note('visit '+k+' '+(c && c.source));
  if(k === 'first') this.data = replacement;
  return k === 'a' ? undefined : typeof v === 'number' ? v + 10 : v;
});
flush();
console.log(JSON.stringify(t));
// Throw out of each step and run the same functions again afterwards.
for (const f of [
  () => JSON.parse({toString(){throw 11}}),
  () => JSON.stringify(1, [Object.assign(new String('a'), {toString(){throw 22}})]),
  () => JSON.stringify(1, null, Object.assign(new Number(1), {valueOf(){throw 33}})),
  () => JSON.stringify({x:{get toJSON(){throw 44}}}),
  () => JSON.stringify([0,1],function(k,v){if(k === '1') throw 55; return v;}),
  () => JSON.parse('[0,1]',function(k,v){if(k === '1') throw 66; return v;})
]) {
  try { f(); } catch(e) { console.log(e, JSON.stringify(JSON.parse('{"ok":true}'))); }
}
