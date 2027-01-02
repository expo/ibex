// Receiver made by ToObject, a short-lived method returned by a getter,
// constructor prototype changes and re-entry from conversion.
const collect = () => {
  const a = []
  for (let i = 0; i < 100; i++) a.push({k: i, arr: [i, 'v' + i]})
  return a[99].k
}
const json = Date.prototype.toJSON
Object.defineProperty(Number.prototype, 'toISOString', {configurable:true, get() {
  collect()
  return function () { collect(); return this.valueOf() + 2 }
}})
console.log(json.call(40), json.call(Infinity), json.call(-Infinity))
delete Number.prototype.toISOString
const log = []
const o = {
  get [Symbol.toPrimitive]() { collect(); log.push('prim'); return undefined },
  get valueOf() { collect(); log.push('value'); return function () {collect(); return {}} },
  get toString() { collect(); log.push('string'); return function () {collect(); return '2001-01-01T00:00Z'} },
  get toISOString() { collect(); log.push('iso'); return function () {collect(); return this === o ? 25 : 24} }
}
console.log(json.call(o), new Date(o).toISOString(), Date.parse(o), log.join(','))
const prim = Date.prototype[Symbol.toPrimitive]
const text = ['def','ault'].join('')
console.log(prim.call(o, text), prim.call(o, 'num' + 'ber'), prim.call(o, 'string'))
function attempt(f) {
  try { console.log('value', f()) } catch (e) { console.log('threw', e.name || e) }
}
attempt(() => prim.call(o, new String('number')))
attempt(() => prim.call(1, 'number'))
attempt(() => prim.call({valueOf: 7, toString: () => ({})}, 'default'))
attempt(() => json.call({toISOString: 1}))
attempt(() => json.call({get toISOString() {throw 'iso'}}))
attempt(() => json.call({[Symbol.toPrimitive]() {return NaN}, get toISOString(){throw 'oops'}}))
const d = new Date(-1)
d.valueOf = () => 22
d.toString = () => 'overridden'
console.log(new Date(d).getTime(), +d, '' + d)
const target = new Proxy(function () {}, {get(t, k) {
  if (k !== 'prototype') return t[k]
  collect()
  log.push('prototype')
  return Object.create(Date.prototype, {mark: {value: 123}})
}})
const n = v => ({valueOf() { log.push(v); collect(); new Date(123); return v }})
const other = Reflect.construct(Date, [n(2020), n(0), n(2)], target)
console.log(other.mark, other.getFullYear(), other.getDate(), log.join(','))
function change(x) {
  return {valueOf() { for (let i = 0; i < 50; i++) d['k' + i] = i; collect(); return x }}
}
console.log(d.setUTCHours(change(2), n(3), n(4), n(5)), d.toISOString(), d.k49)
console.log(d.setTime(change(123.9)), d.getTime())
attempt(() => d.setUTCMinutes(n(NaN), {valueOf(){throw 'minutes'}}))
attempt(() => Date.UTC(n(Infinity), {valueOf(){throw 'month'}}))
attempt(() => new Date(1n))
attempt(() => Date.prototype.setTime.call({}, {valueOf(){throw 'unreachable'}}))
attempt(() => new Proxy(d, {}).getTime())
console.log(d.toLocaleString('en-US', {get timeZone() {collect(); return 'UTC'}}))
attempt(() => d.toLocaleTimeString('en-US', {get timeZone() {throw 'zone'}}))
console.log(new Date(NaN).toLocaleString('en-US', {get timeZone() {throw 'unreachable'}}))
console.log(typeof Date.now(), typeof Date({valueOf(){throw 'ignored'}}), Number.isFinite(new Date().valueOf()))
