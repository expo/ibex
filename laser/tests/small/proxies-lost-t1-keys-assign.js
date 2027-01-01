// What `ownKeys` gives is handed on as it came, and no longer as the key that was made of it. So nobody holds the key that assign_from() and copy_into() have made
// of it, while a getter of the target runs that takes the property away.
const litter = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, s: "litter " + i }, ["junk" + i, i]); return l.length; };
const name = (n) => ("xxxxx" + "a long name of a getter ".repeat(15) + n).slice(5);
const make = (n) => {
  const target = {}, key = name(n);
  Object.defineProperty(target, name(n), { configurable: true, enumerable: true, get() { delete target[name(n)]; litter(); litter(); return n; } });
  return new Proxy(target, { ownKeys() { litter(); return [key]; } });
};
const say = (o, n) => { const l = Object.keys(o); console.log(l.length, l[0] === name(n), o[name(n)], l[0]); };
for (let n = 0; n < 3; n++) { const o = Object.assign({}, make(n)); say(o, n); }
for (let n = 3; n < 6; n++) { const o = { ...make(n) }; say(o, n); }
