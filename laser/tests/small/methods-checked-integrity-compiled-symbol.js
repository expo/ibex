const s = Symbol("x");
console.log(Object.isExtensible(s), Object.isSealed(s), Object.isFrozen(s));
console.log(Object.preventExtensions(s) === s, Object.seal(s) === s, Object.freeze(s) === s);
