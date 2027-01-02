const junk = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, t: "x".repeat(30) + i }, [i, i], () => i); return l.length; };
// The getter is a bound function that only the property knows. It takes the property away while it runs, and then nobody has its `this`.
const make = () => {
  const o = {}, key = { toString() { delete o.x; junk(); return "far"; } }, a = [{ a: 0 }, { a: 1 }, { a: 2 }, { a: 3 }, { a: 4 }, { a: 5 }, { a: 6 }, { a: 7 }, { a: 8 }, { a: 9 }, { a: 10 }, { a: 11 }, { a: 12 }, { a: 13 }, { a: 14 }, { a: 15 }, { a: 16 }, { a: 17 }, { a: 18 }, { a: 19 }, { a: 20 }, { a: 21 }, { a: 22 }, { a: 23 }], l = { far: 1 }, b = [{ a: 0 }, { a: 1 }, { a: 2 }, { a: 3 }, { a: 4 }, { a: 5 }, { a: 6 }, { a: 7 }, { a: 8 }, { a: 9 }, { a: 10 }, { a: 11 }, { a: 12 }, { a: 13 }, { a: 14 }, { a: 15 }, { a: 16 }, { a: 17 }, { a: 18 }, { a: 19 }, { a: 20 }, { a: 21 }, { a: 22 }, { a: 23 }], g = Object.prototype.hasOwnProperty.bind(l, key), c = [{ a: 0 }, { a: 1 }, { a: 2 }, { a: 3 }, { a: 4 }, { a: 5 }, { a: 6 }, { a: 7 }, { a: 8 }, { a: 9 }, { a: 10 }, { a: 11 }, { a: 12 }, { a: 13 }, { a: 14 }, { a: 15 }, { a: 16 }, { a: 17 }, { a: 18 }, { a: 19 }, { a: 20 }, { a: 21 }, { a: 22 }, { a: 23 }];
  Object.defineProperty(o, "x", { configurable: true, get: g });
  return o;
};
console.log(Reflect.get(make(), "x"));
