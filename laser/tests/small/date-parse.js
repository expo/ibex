// ISO and legacy forms, with independent expected values where the
// grammar is fixed. Keep malformed cases visible for the Node comparison.
let sum = 0, seed = 0x922822b7, wrong = 0, count = 0
function r(n) { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed % n }
function parse(s, expected) {
  const v = Date.parse(s)
  if (!Object.is(v, +new Date(s)) || expected !== undefined && !Object.is(v, expected)) {
    if (wrong++ < 6) console.log('parse', JSON.stringify(s), v, expected)
  }
  sum = (Math.imul(sum, 33) + (isNaN(v) ? 31 : v % 1000003)) | 0
  count++
  return v
}
const forms = [
  '1970', '1970-01', '0000-01-01', '+001970-01-01', '-000001-12-31T24:00Z',
  '+275760-09-13T00:00:00.000Z', '-271821-04-20T00:00:00.000Z',
  '2001-02-29', '2024-01-01T24:00:00.0001Z', '2024-01-01T01:02:03.9999999999999Z',
  '2024-01-01T01:02:03,125Z', '2024-01-01 01:02:03.125', '2024-01-01t12:00z',
  '1995-12-17T03:24:00+2400', '1995-12-17T03:24:00-0460', '1995-12-17T03:24:00−0400',
  'Fri, 21 Nov 1997 09:55:06 -0600', 'Thursday, 01-Jan-70 00:00:00 GMT',
  'Thu Jan 01 1970 00:00:00 GMT+0000 (nested (note 1))', '2001/02/03 07:08:09.12 UTC',
  'Dec. 17, 1995 3:24:00 PM EST', '12/17/95 3:24 AM', '01.02.03', '2003-1-2', '12', '0', '99',
  ' Jan 1, 1970 ', '\tJan 1, 1970\t', '\n2024-01-02\n', '\u00a02024-01-02\u00a0',
  '\u20032024-01-02\u2003', '2024年1月2日', '2024-01-02\0x', '2024−01−02', '2024-01-02T00:00Z ',
  '2024-01-02T12:15:00.42+0545', '2024-01-02T12:30:00-04:30',
  '2001-01-01T00:00:00.' + '1'.repeat(230) + 'Z'
]
for (const s of forms) console.log(JSON.stringify(s).slice(0, 42), parse(s))
for (const z of ['EST','EDT','CST','CDT','MST','MDT','PST','PDT','GMT','UTC','Z','GMT+04','GMT-0230','-03:30']) {
  console.log(z, parse('January 1, 1970 00:00:00 ' + z))
}
for (const s of ['2024-03-10T01:59:59.123-05:00', '+002001-09-09T01:46:40.000Z', 'Tue, 17 Dec 1996 03:24:00 GMT', '12/31/99 11:59:59 PM PST']) {
  let row = ''
  for (let i = 0; i <= s.length; i++) row += ' ' + parse(s.slice(0, i))
  console.log(s, row)
}
function two(n) { return n < 10 ? '0' + n : '' + n }
for (let i = 0; i < 12000; i++) {
  const t = r(4000000000) * 1000 - 1500000000000 + r(1000)
  const d = new Date(t)
  const iso = d.toISOString()
  const h = r(24), m = r(60), east = r(11) < 5, off = (east ? 1 : -1) * (h * 60 + m) * 60000
  parse(iso.slice(0,-1) + (east ? '+' : '-') + two(h) + (r(5) < 2 ? ':' : '') + two(m), t - off)
  parse(iso.slice(0,-1) + r(1000000) + 'z', t)
  parse(d.toUTCString(), Math.floor(t / 1000) * 1000)
  parse(iso.slice(0,r(iso.length + 1)))
}
console.log('parse', count, sum, wrong)
