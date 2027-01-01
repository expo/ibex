// Reproduce the local workload and report each gap resolved backward.
// For a gap also show the first few wall times and the final checksum.
let seed = 3, sum = 0, wrong = 0, gap = 0
function pick(n) { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return seed % n }
const d = new Date(1e12), examples = []
function backward(y, m, day, hour, min) {
  if (wrong++ < 4) examples.push([y, m + 1, day, hour, min, d.toISOString()].join(' '))
}
for (let i = 0; i < 160000; i++) {
  d.setTime(9e11 + i * 3600000 * (1 + pick(3)))
  sum += d.getHours() + d.getDate() * 3 + d.getDay() * 7 + d.getTimezoneOffset()
  const hour = pick(48), minute = pick(60)
  const y = d.getFullYear(), m = d.getMonth(), day = d.getDate()
  d.setHours(hour, minute)
  if (d.getHours() !== hour % 24) {
    gap++
    if (d.getHours() < hour % 24) backward(y, m, day, hour, minute)
  }
  const h = d.getHours()
  d.setDate(d.getDate() + 1)
  if (d.getHours() !== h) {
    gap++
    if (d.getHours() < h) backward(y, m, day + 1, h, minute)
  }
  sum += d.getMonth() + d.getTime() % 1009
}
console.log('local', sum, gap, wrong)
for (const row of examples) console.log('backward', row)
