// An array proxy can supply a length beyond the last index. Stop on the
// first index in an ordinary run. checks/high-index.md describes the test
// that skips the first 2^32-1 callbacks to reach the string keys.
const first = 4294967295;
let count = 0;
const proxy = new Proxy([], {
  get(t, k) {
    if (k === "length") return first + 64;
    if (k === "0") throw "first";
    if (Number(k) !== first + count) throw "get";
    return count;
  },
  defineProperty(t,k,desc) {
    if (k !== String(first + count) || desc.value !== count++) throw "define";
    return true;
  },
  deleteProperty(t,k) {
    if (k !== String(first + count++)) throw "delete";
    return true;
  }
});
try {
  JSON.parse("[0,1]", function(k, v) {
    if (this === proxy) {
      if (Number(k) !== first + count) throw "key";
      for(let i=0; i<16; i++) JSON.parse('{"data":[1,2,3,4,5]}');
      return (count & 1) ? undefined : v;
    }
    if(k === "0") this[1] = proxy;
    return v;
  });
  if (count !== 64) throw "length";
} catch (e) { if (e !== "first") throw e; }
console.log("keys survived");
