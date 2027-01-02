// rx_intact's still() does not check whether the property is an accessor or a data property.
const out = [];
const g = Object.getOwnPropertyDescriptor(RegExp.prototype, "global").get;
Object.defineProperty(RegExp.prototype, "global", { configurable: true, value: g });
out.push(/a/.flags);
Object.defineProperty(RegExp.prototype, "global", { configurable: true, get: g });

const rep = RegExp.prototype[Symbol.replace];
Object.defineProperty(RegExp.prototype, Symbol.replace, { configurable: true, get: rep });
try { "a".replace(/a/, "b"); out.push("ok"); } catch (e) { out.push(e.name); }
Object.defineProperty(RegExp.prototype, Symbol.replace, { configurable: true, writable: true, value: rep });

console.log(out.join(","));
