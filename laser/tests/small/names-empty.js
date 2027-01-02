// A name without any character, on the global object and on a prototype that is built in.
globalThis[''] = 42;
Object.defineProperty(Array.prototype, '', { value: 99, configurable: true });
console.log(globalThis[''], [][""]);
delete Array.prototype[''];
