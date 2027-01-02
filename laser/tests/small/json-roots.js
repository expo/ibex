// A collection in a nested call loses any state kept only in native locals.
let round = 0;
function churn() {
  const garbage = [];
  for (let i = 0; i < 30; i++) garbage.push({value: String(++round), extra: [round, i]});
  JSON.stringify(JSON.parse('{"call":[1,2,3],"inside":"again"}'));
  return garbage.length;
}
function fresh() {
  return {a: 11, get b() { churn(); return 13; }, c: 17};
}
const events = [];
// The input text, wrapper, original value identities and pending names all have to survive.
const o = JSON.parse({toString() { return ['{"start":0,"next":-0,', '"later":{"z":44},"rest":1.23e2}'].join(''); }},
  function(k, v, context) {
    churn();
    if (k === 'start') {
      delete this.later;
      Object.defineProperty(this, 'later', {configurable:true, get:fresh});
      this.next = 0;
      this.newKey = 'late';
    }
    events.push([k, typeof v, context && context.source]);
    return k === 'b' ? undefined : v;
  });
console.log(JSON.stringify(o), JSON.stringify(events));
// The reviver sees a fresh array. Its children empty the array and change the holder.
let root;
const change = JSON.parse('{"first":1,"values":[0,1],"tail":9}', function(k, v) {
  if (k === 'first') { root = this; Object.defineProperty(root,'values',{get() {return [2,3,4]}, configurable:true}); }
  if (k === '0') { delete root.values; this.length = 0; churn(); }
  return k === '2' ? 37 : v;
});
console.log(JSON.stringify(change));
// The property list is distinct from the replacer, and generated keys are freshly allocated.
const repl = [new Number(1), 2, 1, 3, 'missing', 'last'];
repl[0].toString = function () { return ['na','me'].join(''); };
Object.defineProperty(repl, 1, {get() {delete repl[0]; churn(); return 'later';}});
const gap = new String('unused');
gap.toString = function () { churn(); return '  '; };
console.log(JSON.stringify({name: 'ok', get later(){churn();return 5;}, last: 3}, repl, gap));
// A temporary returned from a getter or toJSON must survive later getters and key-list walks.
const top = {get object(){return fresh()}, get array(){return [fresh(),fresh()]}, end:'fin'};
console.log(JSON.stringify(top));
console.log(JSON.stringify({get obj(){return {toJSON(){churn();return fresh()}}}, end:1}, (k,v) => {churn(); return v;}));
const temp = {get first(){return 1}, get second(){return 2}, third:3};
console.log(JSON.stringify(temp, function(k, v) {
  if(k === 'first'){delete this.third; for(let i=0;i<100;i++) this['p'+i]=i; churn();}
  return k === 'third' ? 'visited' : v;
}));
for(const fail of [false,true]) {
  try {
    JSON.stringify({a:{b:[{get x(){churn(); if(fail)throw 31;return 1;}}]}}, ['a','b','x']);
    JSON.parse('{"a":{"b":1}}', (k,v) => { if(k === 'b')throw 42;return v; });
  } catch(e) { console.log(e); }
  console.log(JSON.stringify(fresh()));
}
// In the deepest callback the temporary parent is neither this nor an argument.
const wrapped = { get node() {
  return { child: { toJSON() { churn(); return [91]; } }, after: 'still here' };
}};
console.log(JSON.stringify(wrapped));
console.log(JSON.stringify(JSON.parse('{"init":1,"node":0,"tail":2}', function (k, v) {
  if (k === 'init') Object.defineProperty(this, 'node', {configurable:true, get() {
    return { first: { child: 23 }, second: 'needed after child' };
  }});
  if (k === 'child') { churn(); return 41; }
  return v;
})));
// Put the temporary parent's middle slots on GC lines of their own. Its first
// child's nested callback is the only executing code, and can't reach the parent.
function transient() {
  const parent = new Array(97).fill(29);
  parent[0] = { nested: { leaf: 31 } };
  parent[35] = 35;
  parent[75] = 75;
  return parent;
}
const retained = JSON.parse('{"open":0,"after":null}',function(k,v) {
  if (k === 'open') Object.defineProperty(this,'after',{configurable:true, get:transient});
  if (k === 'leaf') { churn(); return 47; }
  return v;
});
console.log(retained.after[0].nested.leaf,retained.after[35],retained.after[75],retained.after.length);
const retainedText = JSON.stringify({get temp(){return transient();}},function(k,v){
  if (k === 'leaf') { churn(); return 69; }
  return v;
});
console.log(retainedText);
// Neither the copied replacer names nor the own-key snapshot is reachable from JS.
const manyKeys = {}, filter = [];
for(let j=0;j<73;j++){
  const k = 'k' + j;
  manyKeys[k] = j;
  filter.push(k);
}
const numberGap = new Number(0);
numberGap.valueOf = function(){ filter.length=0; churn(); return 0; };
console.log(JSON.stringify(manyKeys, filter, numberGap));
console.log(JSON.stringify(manyKeys, function(k,v) {
  if (k === 'k0') { churn(); delete this.k35; }
  if (k === 'k35') return 'visited';
  return v;
}));
// Reordered/duplicate object with many heap-allocated keys: the `sources` map's
// interned key atoms must stay held across callbacks when earlier keys are deleted
// and later keys only exist as fresh strings or behind a proxy.
const dynPairs = [];
for (let j = 0; j < 80; j++) dynPairs.push('"dyn_key_' + j + '":' + (j + 1) + '.5');
const dynText = '{"trigger":0,"dup":1,"dup":2,' + dynPairs.join(',') + '}';
const dynSources = [];
JSON.parse(dynText, function(k, v, c) {
  if (k === 'trigger') {
    for (let j = 0; j < 79; j++) delete this['dyn_key_' + j];
    churn();
  }
  if (k === 'dup') {
    delete this.dyn_key_79;
    this['dyn_' + 'key_' + 79] = 80.5;
    churn();
  }
  if (k === 'dyn_key_79') dynSources.push(c && c.source);
  return v;
});
// Proxy supplying fresh uninterned string keys for a reordered parsed object.
const reordPairs = [];
for (let j = 0; j < 40; j++) reordPairs.push('"fresh_k_' + j + '":' + (j + 10) + '.25');
const reordText = '{"first":0,' + reordPairs.join(',') + '}';
const reordGot = [];
JSON.parse(reordText, function(k, v, c) {
  if (k === 'first') {
    // Delete all keys except the last, re-add one at the front, forcing `sources` map build on key 0,
    // while keeping `fresh_k_39` out of `this` until after churn!
    const saved = {};
    for (let j = 0; j < 40; j++) { const nm = 'fresh_k_' + j; saved[nm] = this[nm]; delete this[nm]; }
    this.fresh_k_39 = saved.fresh_k_39;
    this.fresh_k_0 = saved.fresh_k_0;
    churn();
  }
  if (k === 'fresh_k_0' || k === 'fresh_k_39') { churn(); reordGot.push(k + '=' + (c && c.source)); }
  return v;
});
// Also check non-atom keys returned from a getter/proxy? Wait: ownKeys on parsed object with reordered keys
// where `sources` holds heap atoms from `r.text` that are NOT in `this` at all until after GC!
const ghostPairs = [];
for (let j = 0; j < 50; j++) ghostPairs.push('"ghost_name_' + j + '":' + (j + 1) + '.75');
const ghostText = '{"open":0,"inner":{' + ghostPairs.join(',') + '}}';
const ghostGot = [];
JSON.parse(ghostText, function(k, v, c) {
  if (k === 'open') {
    const inner = this.inner;
    for (let j = 0; j < 49; j++) delete inner['ghost_name_' + j];
    inner.z_extra = 1;
    // Now inner has only ghost_name_49 and z_extra. When reviver starts on inner:
    // ordered fails at i=0 ('ghost_name_49' != 'ghost_name_0'), so `sources` maps all 50 ghost_name_j!
    // During callback for ghost_name_49, churn runs GC. Only held keeps ghost_name_0..48 alive in AT!
    churn();
  }
  if (k === 'ghost_name_49') { churn(); ghostGot.push(c && c.source); }
  return v;
});
console.log(dynSources.join(','), reordGot.join(','), ghostGot.join(','));
