// A fast path for sorting ordinary dates must disappear as soon as
// valueOf becomes an accessor, is replaced, or a different prototype wins.
const d = new Date(413), saved = Object.getOwnPropertyDescriptor(Date.prototype, 'valueOf')
let calls = 0
const value = n => function () { calls++; return n }
console.log(+d, +new Date(NaN), Number(new Date(-10)), new Date(5) - new Date(10))
Date.prototype.valueOf = value(1)
console.log(+d, +d, calls)
Object.defineProperty(Date.prototype, 'valueOf', {configurable:true, get() {
  calls++
  Object.defineProperty(Date.prototype, 'valueOf', saved)
  return value(2)
}})
console.log(+d, +d, calls)
d.valueOf = value(3)
console.log(+d, calls)
delete d.valueOf
console.log(+d)
const alt = Object.create(Date.prototype)
alt.valueOf = value(4)
Object.setPrototypeOf(d, alt)
console.log(+d, calls)
Object.setPrototypeOf(d, Date.prototype)
console.log(+d)
Date.prototype.valueOf = new Proxy(saved.value, {apply(f, self) {calls++; return f.call(self) + 5}})
console.log(+d, calls)
Object.defineProperty(Date.prototype, 'valueOf', saved)
const x = new Date(21)
Object.defineProperty(x, 'valueOf', {get() { calls++; return () => ({}) }})
x.toString = value('51')
console.log(+x, calls)
const hint = ['num','ber'].join('')
console.log(Date.prototype[Symbol.toPrimitive].call(d, hint))
