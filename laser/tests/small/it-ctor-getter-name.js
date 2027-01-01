const d = Object.getOwnPropertyDescriptor(Iterator.prototype, "constructor"), t = Object.getOwnPropertyDescriptor(Iterator.prototype, Symbol.toStringTag);
console.log([d.get.name, d.set.name, t.get.name, t.set.name].join("|")); console.log("end");
