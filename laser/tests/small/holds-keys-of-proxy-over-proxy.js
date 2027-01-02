// proxy.c, proxy_keys: `t`, the list of the target's keys, isn't held while the target, itself a proxy, is asked for each key that the outer trap left out.
const junk = () => { const a = []; for (let i = 0; i < 60; i++) a.push({ a: "x" + i, b: [i, "y" + i] }); return a.length; };
let asked = [];
const inner = () => new Proxy({}, {
  ownKeys() { const l = []; for (let i = 0; i < 12; i++) l.push("some key " + i); return l; },
  getOwnPropertyDescriptor(t, k) { junk(); if (k !== "some key 7") asked.push(k); return { value: k, enumerable: true, configurable: true }; },
});
const outer = () => new Proxy(inner(), { ownKeys() { return ["some key " + 7]; }, get(t, k) { return k === "toJSON" ? undefined : "value of " + String(k); } });
console.log(JSON.stringify(outer()));
console.log(asked.slice(0, 14).join()); asked = [];
console.log(Object.keys(outer()).join());
console.log(asked.slice(0, 14).join());
