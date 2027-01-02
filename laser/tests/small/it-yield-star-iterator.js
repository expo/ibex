// The same with a `Symbol.iterator` from a getter.
const o = { get [Symbol.iterator]() { const z = { l: [1, 2] }; return () => z.l.values(); } };
console.log([...(function* () { yield* o; })()].join());
console.log("end");
