// Setters with missing and non-finite arguments, calendar and clock overflow.
let seed = 0x33a0074f, sum = 0, wrong = 0, count = 0
function r(n) { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return seed % n }
function mix(x) {
  sum = (Math.imul(sum, 31) + (isNaN(x) ? 999919 : x % 1000003)) | 0
  if (Object.is(x, -0)) sum ^= 0x3531
}
function compare(t, v, tag) {
  count++
  mix(t)
  if (!Object.is(t, v) && wrong++ < 5) console.log(tag, t, v)
}
const edge = [undefined, NaN, Infinity, -Infinity, -0, -0.7, 0.4, 1.5, 99.9, 100.1, -30, 1e40, -1e80, 8640000000000000, -8640000000000000]
for (const x of edge) {
  const bad = new Date(NaN)
  mix(bad.setMonth(x)); mix(bad.setUTCFullYear(x)); mix(bad.setTime(x))
  compare(bad.valueOf(), +new Date(x), 'setTime')
  mix(new Date(x, 1, 29).getTime()); mix(Date.UTC(x, 1, 29))
  mix(new Date(0).setFullYear(x)); mix(new Date(-500).setUTCMinutes(x))
  mix(new Date(5).setUTCSeconds(x, 9.1)); mix(new Date(100).setMilliseconds(x))
  for (const y of edge) mix(Date.UTC(1999, x, y, 12, -3, 1, 2))
}
for (const name of ['FullYear','Month','Date','Hours','Minutes','Seconds','Milliseconds']) {
  for (const prefix of ['set','setUTC']) {
    const d = new Date(42)
    mix(d[prefix + name]()); mix(+d)
    for (const x of edge) { d.setTime(-1); mix(d[prefix + name](x)); mix(+d) }
  }
}
for (let i = 0; i < 16000; i++) {
  const year = r(540000) - 270000 + 0.1
  const month = r(4200000) - 2100000 - 0.9
  const day = r(40000000) - 20000000 + 0.9
  const h = r(18000) - 9000.5, min = r(9000) - 4500.1, sec = r(400) - 200.8, ms = r(4000) - 2000.2
  const d = new Date(0)
  const y = Math.trunc(year)
  d.setUTCHours(h, min, sec, ms)
  const carry = Math.floor(+d / 86400000)
  const t = d.setUTCFullYear(y >= 0 && y <= 99 ? 1900 + y : y, month, Math.trunc(day) + carry)
  compare(t, Date.UTC(year, month, day, h, min, sec, ms), 'parts')
  const start = r(4000000000) * 1000 - 2000000000000
  d.setTime(start)
  const target = Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate(), h, min, sec, ms)
  compare(d.setUTCHours(h, min, sec, ms), target, 'hours')
  mix(d.setUTCMonth(month, day)); mix(d.setUTCDate(day))
  d.setTime(start)
  mix(d.setFullYear(year, month, day)); mix(d.setHours(h, min, sec, ms))
  d.setTime(start)
  mix(d.setMinutes(min, sec, ms)); mix(d.setSeconds(sec, ms)); mix(d.setMilliseconds(ms))
  mix(d.setMonth(month, day)); mix(d.setDate(day))
}
console.log('parts', count, sum, wrong)
