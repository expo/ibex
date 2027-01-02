// Independent Gregorian checks from January 1, plus a Node checksum of
// every UTC part, each local part and both kinds of ISO round trip.
let seed = 0x1097b7d3, sum = 0, count = 0, wrong = 0
function random(n) {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
  return seed % n
}
function mix(x) { sum = Math.imul(sum ^ (x | 0), 16777619) | 0 }
const sizes = [31,28,31,30,31,30,31,31,30,31,30,31]
function leap(y) { return y % 4 === 0 && (y % 100 !== 0 || y % 400 === 0) }
function start(y) {
  const n = y - 1
  return n * 365 + Math.floor(n / 4) - Math.floor(n / 100) + Math.floor(n / 400) - 719162
}
function check(t) {
  const date = new Date(t)
  const y = date.getUTCFullYear(), m = date.getUTCMonth(), d = date.getUTCDate()
  const h = date.getUTCHours(), min = date.getUTCMinutes(), s = date.getUTCSeconds(), ms = date.getUTCMilliseconds()
  const w = date.getUTCDay()
  let day = start(y) + d - 1
  for (let j = 0; j < m; j++) day += sizes[j] + (j === 1 && leap(y) ? 1 : 0)
  const back = (((day * 24 + h) * 60 + min) * 60 + s) * 1000 + ms
  const iso = date.toISOString()
  if (t !== back || (day % 7 + 11) % 7 !== w || d < 1 || d > sizes[m] + (m === 1 && leap(y) ? 1 : 0)
      || +new Date(iso) !== t || Date.parse(iso) !== t || +new Date(date) !== t
      || (y < 0 || y > 99) && Date.UTC(y, m, d, h, min, s, ms) !== t) {
    if (wrong++ < 5) console.log('calendar', t, iso, back, Date.parse(iso))
  }
  mix(y); mix(m); mix(d); mix(h); mix(min); mix(s); mix(ms); mix(w)
  mix(date.getFullYear()); mix(date.getMonth()); mix(date.getDate()); mix(date.getDay())
  mix(date.getHours()); mix(date.getMinutes()); mix(date.getSeconds()); mix(date.getMilliseconds()); mix(date.getTimezoneOffset())
  mix(iso.charCodeAt(0)); mix(iso.charCodeAt(iso.length - 3))
  count++
}
for (const t of [-8640000000000000, -8640000000000000+1, -86400001, -86400000, -1001, -1, 0, 1, 999, 1000, 86400000, 8640000000000000-1, 8640000000000000]) check(t)
for (const y of [-271820,-10000,-4001,-400,-100,-4,-1,0,1,4,99,100,400,1500,1582,1600,1700,1800,1899,1900,1969,1970,1999,2000,2001,2100,2400,9999,10000,275759]) {
  let t = start(y) * 86400000
  for (let m = 0; m < 12; m++) {
    check(t)
    t += 86400000 * (sizes[m] + (m === 1 && leap(y) ? 1 : 0))
    check(t - 1)
  }
}
for (let i = 0; i < 24000; i++) check((random(200000000) - 100000000) * 86400000 + random(86400000))
console.log('calendar', count, sum, wrong)
