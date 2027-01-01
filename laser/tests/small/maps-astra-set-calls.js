const kept = [];
function churn() {
  for (let i = 0; i < 36; ++i) kept[i] = { i, name: "x" + i, inner: { i }, a: [i] };
}
function exercise(op, small) {
  const s = new Set([1, 2, 3, 4]), log = [];
  const other = {
    get size() {
      log.push("size");
      return { valueOf() { log.push("num"); churn(); return small ? 1.8 : 101; } };
    },
    get has() {
      log.push("has");
      const state = { first: true, divisor: 2 };
      return function(x) {
        if (this !== other) throw Error("has receiver");
        log.push("h" + x);
        if (state.first) {
          state.first = false;
          s.delete(x); s.delete(2);
          for (let i = 0; i < 42; ++i) { s.add(100 + i); s.delete(100 + i); }
          s.add(5); s.add(x); churn();
        }
        churn();
        return x % state.divisor === 1 ? {} : "";
      };
    },
    get keys() {
      log.push("keys"); churn(); churn();
      return function() {
        if (this !== other) throw Error("keys receiver");
        log.push("k"); s.add(6); churn(); churn();
        return {
          words: [3, 3, 2, -0, NaN, NaN, 9],
          get next() {
            log.push("next"); s.add(7); churn();
            let j = 0;
            return function() {
              log.push("n" + j); churn();
              if (j === 0) s.delete(1);
              const end = j === this.words.length, x = this.words[j++];
              return {get done() { churn(); return end; }, get value() { churn(); return x; }};
            };
          },
          return() { log.push("close"); churn(); return {}; }
        };
      };
    }
  };
  const result = s[op](other);
  console.log(op, small, typeof result === "boolean" ? result : [...result].join(), log.join(), [...s].join());
}
for (const op of ["union", "intersection", "difference", "symmetricDifference", "isSubsetOf", "isSupersetOf", "isDisjointFrom"]) {
  exercise(op, true);
  exercise(op, false);
}
// A normal early return observes IteratorClose failures. A failing next
// must propagate immediately without calling return.
for (const how of ["next", "done", "value", "close", "primitive"]) {
  const log = [];
  const other = { size: 0, has() {}, keys() { return {
    next() {
      if (how === "next") throw "next";
      return { get done() { if (how === "done") throw "done"; return false; },
        get value() { if (how === "value") throw "value"; return 5; } };
    },
    return() { log.push("return"); if (how === "close") throw "close"; return 0; }
  }; } };
  try { new Set([1]).isSupersetOf(other); } catch (e) { log.push(e.name || e); }
  console.log(how, log.join());
}
// A transient held object disappears from its only container during has.
const source = new Set([{ id: 1 }, { id: 2 }, { id: 3 }]);
const hit = source.intersection({
  size: Infinity, has(x) { source.delete(x); churn(); return true; }, keys() {}
});
console.log("detached", [...hit].map(x => x.id).join(), source.size);
for (const n of [-0.9, -1.1, NaN, Infinity, -Infinity, 2n, Symbol()]) {
  try { console.log(new Set().isSubsetOf({ size: n, has() {}, keys() {} })); }
  catch (e) { console.log(e.name); }
}
