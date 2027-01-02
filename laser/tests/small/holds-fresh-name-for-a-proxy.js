// lib_object.c: the name comes from toString of an argument, and nobody holds it while a getter gives the trap.
const junk = () => { const a = []; for (let i = 0; i < 60; i++) a.push({ a: "x" + i, b: [i, "y" + i] }); return a.length; };
const name = () => ({ toString() { return "a name " + "that is new"; } });
const said = [];
const px = () => new Proxy({}, new Proxy({}, { get(t, trap) { junk(); return (o, k) => { said.push(trap + ": " + String(k).slice(0, 30)); return trap === "has" || trap === "set" || trap === "deleteProperty" || trap === "defineProperty" ? true : undefined; }; } }));
const all = {
  getOwnPropertyDescriptor: () => Object.getOwnPropertyDescriptor(px(), name()), hasOwn: () => Object.hasOwn(px(), name()), hasOwnProperty: () => Object.prototype.hasOwnProperty.call(px(), name()),
  propertyIsEnumerable: () => Object.prototype.propertyIsEnumerable.call(px(), name()), rget: () => Reflect.get(px(), name()), rhas: () => Reflect.has(px(), name()), rset: () => Reflect.set(px(), name(), 1),
  rdelete: () => Reflect.deleteProperty(px(), name()), rdesc: () => Reflect.getOwnPropertyDescriptor(px(), name()), rdefine: () => Reflect.defineProperty(px(), name(), { value: 1 }), define: () => Object.defineProperty(px(), name(), { value: 1, configurable: true }) && 1,
  get: () => px()[name()], in: () => name() in px(), set: () => { px()[name()] = 1; }, delete: () => delete px()[name()],
};
for (const k in all) { said.length = 0; let r; try { r = all[k](); } catch (e) { r = e.message; } console.log(k, String(r).slice(0, 60), said.join()); }
