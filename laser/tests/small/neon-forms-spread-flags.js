const src = Object.defineProperties({ a: 1 }, {
  ro: { value: 9, writable: false, enumerable: true, configurable: false },
  hid: { value: 8, writable: true, enumerable: false, configurable: true },
});
function spread(o) { return { ...o }; }
const c = spread(src);
const d = Object.getOwnPropertyDescriptor(c, 'ro');
console.log(d.value, d.writable, d.enumerable, d.configurable);
