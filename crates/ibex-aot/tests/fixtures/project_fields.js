const own = Object.prototype.hasOwnProperty;
const captured = [own];

function copy(source) {
  const output = {};
  for (const name in source) {
    if (captured[0].call(source, name) && name !== "secret" && name !== "β") {
      output[name] = source[name];
    }
  }
  return output;
}

function filter(source, predicate) {
  const result = {};
  for (const field in source) {
    if (predicate.call(source, field)) result[field] = source[field];
  }
  return result;
}

const result = [], ref = {}, sample = { z: ref, secret: 9, β: 7, y: "ok" };
for (let i = 0; i < 10; i++) {
  const a = copy(sample), b = filter(sample, own);
  if (a.z !== ref || a.y !== "ok" || b.z !== ref || b.secret !== 9) throw "bad copy";
  result.push(Object.keys(a).join(""));
}
result.push(Object.keys(copy(null)).length, Object.keys(copy({})).length);
result.push(copy({ x: -0.5 }).x, copy("abc")[1]);
const sparse = Object.create(null);
sparse.z = 3; sparse.x = 1; sparse[4] = 4;
result.push(Object.keys(copy(sparse)).join(""));
const inherited = Object.create({ a: 4 });
inherited.b = 5;
result.push(Object.keys(copy(inherited)).join(""));
const accessor = { get secret() { throw 42; }, x: 5 };
result.push(copy(accessor).x);
let log = "";
const dynamic = {
  get a() { log += "a"; delete this.b; return 1; },
  b: 2,
  get c() { log += "c"; return 3; }
};
result.push(Object.keys(copy(dynamic)).join(""), log);
try { copy({ z: 2, y: 4, get trouble() { throw "caught"; } }); }
catch (error) { result.push(error); }
const proxy = new Proxy({ x: 5 }, {
  ownKeys(obj) { log += "k"; return ["x"]; },
  get(obj, key) { log += "r"; return obj[key]; }
});
result.push(copy(proxy).x, log);
const wide = {};
for (let i = 0; i < 21; i++) wide["v"+i] = i;
result.push(copy(wide).v20);
captured[0] = function (field) { return field === "y"; };
result.push(Object.keys(copy(sample)).join(""));
captured[0] = own.bind({});
result.push(Object.keys(copy(sample)).length);
captured[0] = own;
if (!Object.isFrozen(own)) {
  let hits = 0;
  own.call = function (source, key) { hits++; return key === "z"; };
  result.push(Object.keys(copy(sample)).join(""), hits);
  delete own.call;
  Object.defineProperty(Object.prototype, "y", { configurable: true, set(v) { hits++; } });
  result.push(Object.keys(copy(sample)).join(""), hits);
  delete Object.prototype.y;
}
console.log(result.join("|"));
