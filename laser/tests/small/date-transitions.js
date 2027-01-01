// For each of 32 years sample both US transition hours and their neighbours.
// March and November use the rules since 2007, April/October the older ones.
let sum = 0, wrong = 0, seed = 48922, count = 0
function random(n) { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed % n }
function add(t) { sum = (Math.imul(sum, 65599) + t % 1000003) | 0 }
function compare(a, b) {
  if (a !== b && wrong++ < 5) console.log('transition', a, b)
  add(a)
}
function sunday(y, m, start) {
  return start + (7 - new Date(Date.UTC(y,m,start)).getUTCDay()) % 7
}
function season(year, month, day) {
  const midnight = new Date(year, month, day)
  const end = new Date(year, month, day + 1)
  const before = midnight.getTimezoneOffset(), after = end.getTimezoneOffset()
  let lo = +midnight, hi = +end
  while (hi - lo > 1) {
    const mid = Math.floor((lo + hi) / 2)
    if (new Date(mid).getTimezoneOffset() === before) lo = mid
    else hi = mid
  }
  const lastWall = hi - Math.min(before, after) * 60000
  for (let i = 0; i < 360; i++) {
    const h = i % 5, min = i < 5 ? 0 : random(60), sec = random(60), ms = random(1000)
    const local = Date.UTC(year, month, day, h, min, sec, ms)
    const d = new Date(year, month, day, h, min, sec, ms)
    // Both repeated and missing hours use the earlier offset. The hour
    // of the change itself has varied over time and across US zones.
    const old = local < lastWall
    compare(+d, local + (old ? before : after) * 60000)
    compare(new Date(year, month, 1).setDate(day), +midnight)
    compare(new Date(+midnight).setHours(h, min, sec, ms), +d)
    compare(Date.parse(new Date(local).toISOString().slice(0, -1)), +d)
    const u = new Date(local + after * 60000)
    add(u.getHours()); add(u.getTimezoneOffset()); add(u.getMinutes())
    add(u.setMilliseconds(ms)); add(d.getTimezoneOffset()); add(d.getHours())
    count++
  }
}
for (let i = 0; i < 32; i++) {
  const y = i < 6 ? 1964 + i : 2001 + i
  season(y, y < 1970 ? 3 : 2, y < 1970 ? sunday(y,3,24) : sunday(y,2,8))
  season(y, y < 1970 ? 9 : 10, y < 1970 ? sunday(y,9,25) : sunday(y,10,1))
}
console.log('transitions', count, sum, wrong)
