// The fast array and string walks use a cursor. A return method installed
// mid-walk can see both the iterator and where its last next() left it.
function late(input, stop) {
  const proto = Object.getPrototypeOf(input[Symbol.iterator]());
  const log = [];
  try {
    Map.groupBy(input, (x, i) => {
      log.push(x);
      if (i === stop) {
        proto.return = function() {
          const next = this.next();
          log.push(next.done, next.value);
          throw Error("closing");
        };
        throw Error("original");
      }
      return i;
    });
  } catch (e) { log.push(e.message); }
  finally { delete proto.return; }
  console.log("late", log.join());
}
late("a😺b", 1);
late(new Uint8Array([4, 5]), 1);
late(new Map([[1, 5], [2, 7], [3, 8]]), 0);
late(new Set([6, 7, 8]), 1);

const proto = Object.getPrototypeOf([][Symbol.iterator]());
const log = [];
try {
  new Map([[0, 1], { get 0() {
    Object.defineProperty(proto, "return", { configurable: true, get() {
      log.push(this.next().value[0]);
      return function() { log.push(this.next().done); return {}; };
    }});
    throw Error("bad key");
  } }, [3, 4]]);
} catch (e) { log.push(e.message); }
finally { delete proto.return; }
console.log("entry", log.join());
