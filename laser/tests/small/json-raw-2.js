const raw = JSON.rawJSON, is = JSON.isRawJSON;
const attempt = f => { try { return f(); } catch(e) {return e.name + " " + e.message;} };
console.log(raw.name, raw.length, is.name, is.length, JSON.stringify(Object.keys(JSON)));
for (const s of [null, -0, 12, true, false, 9n, "1e4000", "-0", "12345678901234567890", "1.230e-1", '"€"', '"\\u0000"', '"\\ud800"', '"\ud800"']) {
  const r = raw(s), d = Object.getOwnPropertyDescriptor(r, "rawJSON");
  console.log(is(r), JSON.stringify(r) === r.rawJSON, Object.keys(r).join(), Object.getPrototypeOf(r) === null, Object.isFrozen(r), d.writable, d.configurable, d.enumerable);
  console.log(JSON.stringify([r, { r }]) === "["+r.rawJSON+',{"r":'+r.rawJSON+"}]", is({...r}), is(Object.create(r)), is(new Proxy(r,{})));
}
for (const v of [undefined, 1, "rawJSON", true, 2n, null, [], Symbol(), { get rawJSON(){throw 1} }]) console.log(is(v));
const pair = Proxy.revocable(raw("1"), {}); pair.revoke(); console.log(is(pair.proxy));
for (const s of ["", " ","\t0","true ", "1\n","[]","{}", "00","1e","1.", "-e","1 2","nullx","tru","NaN",undefined,Infinity,'"x','"\\q"',Symbol()]) console.log(attempt(() => raw(s)));
let seen = 0;
const r = raw({toString(){seen++;return "1.2300E2"}});
console.log(seen,JSON.stringify({a:r},["a"],1),JSON.stringify([r],(k,v)=>is(v)?"new":v));
console.log(JSON.stringify({toJSON(){return r}}),JSON.stringify([1],(k,v)=> k==="0"?raw("23e2"):v));
console.log(JSON.stringify(new Proxy(r,{})), JSON.stringify(Object.freeze(Object.assign(Object.create(null), {rawJSON:"false"}))));
console.log(JSON.stringify(JSON.parse("[1.000,2e3]", (k,v,c)=>typeof v==="number"?raw(c.source):v)));
