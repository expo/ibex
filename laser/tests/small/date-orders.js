// far.py js compares these checksums to Node. Each row also checks that
// the string constructor and Date.parse agree on every input, including NaN.
let count = 0, valid = 0, sum = 0, wrong = 0
function check(s) {
  const t = Date.parse(s)
  if (!Object.is(+new Date(s), t) && wrong++ < 5) console.log(JSON.stringify(s), t, +new Date(s))
  count++
  if (!isNaN(t)) valid++
  sum = (Math.imul(sum, 65599) + (isNaN(t) ? 1000003 : t % 1000003)) | 0
}
function row(label) {
  console.log(label, count, valid, sum, wrong)
  count = valid = sum = wrong = 0
}
// Place each of the five parts in every position. Also repeat each one
// in turn, with the same value or a conflicting one.
function permute(parts, used, text, left) {
  if (!left) { check(text); return }
  for (let i = 0; i < parts.length; i++) {
    if (used & (1 << i)) continue
    permute(parts, used | (1 << i), text ? text + ' ' + parts[i] : parts[i], left - 1)
  }
}
function all(a) { permute(a, 0, '', a.length) }
for (const parts of [
  ['January 5, 2020', '9:30', 'PST', 'Sunday,', 'PM'],
  ['5-Jan-2020', '12:01:02', 'GMT', 'Sun', 'am'],
  ['2020-01-05', '10:00:00:123', '+03:30', 'Mon', 'AM'],
  ['1/5/2020', '1:02:03.456', 'Z', 'Fri,', 'pm']
]) {
  for (let mask = 1; mask < 32; mask++) {
    const a = []
    for (let i = 0; i < 5; i++) if (mask & (1 << i)) a.push(parts[i])
    all(a)
  }
  for (let i = 0; i < 5; i++) {
    all(parts.concat(parts[i]))
    all(parts.concat(['Jun 6 2002','11:07','EDT','Tue','PM'][i]))
  }
  row(parts[0])
}
// Signs where a date, clock or zone number would start, including a
// second sign on a zone and a negative year in a time-first string.
for (const s of ['2020-01-05 10:20:30.456 GMT+04:00', 'Sun, 05 Jan 2020 9:30 PM PST',
                 '1/5/20 9:30:42:007 -0430', '10:00 UTC 05-Jan-2020',
                 '10:00 2020-01-05', '-000500-03-01 12:00Z', '2020-01-05T10:20:30.123+04:30']) {
  for (let i = 0; i < s.length; i++) if (s[i] >= '0' && s[i] <= '9') {
    for (const sign of ['+', '-', ' +', ' -', '++', '--', '+-', '-+']) check(s.slice(0,i) + sign + s.slice(i))
  }
}
for (const a of ['','10:20 ','10:20:30.123 ']) for (const z of ['GMT','UTC','PST','Z','UT','GMT+0200','-0300','']) {
  for (const b of ['+01:30','-02','+0900','+:15','-00:00','+','-','+02: 35','+02:30 GMT']) check('2020-01-05 ' + a + z + b)
}
row('signs')
// Fall back after a whole or partial ISO field. Once T is consumed the
// time and offset must parse completely, even with a valid legacy suffix.
for (const year of ['-000001','-000500','-271821','+000001','+002020','0000','0050','2020','20201']) {
  for (const rest of ['', '-', '-03', '-03-', '-03-01', '-3-01', '-03-1', '-003-01', '-03-012', '-13-01', '/3/1']) {
    for (const tail of ['', ' ', 'Z', '-', ' GMT', ' 1 Mar', ' 10:20Z', ':10:20Z', ':10:20:30:9Z',
                        ' 10:20:30.987 PST', 'T10:20Z', 'T10:20Z ', 'T10:20:30:123Z', 'T1:20 PM', 'T10:20-08:60'])
      check(year + rest + tail)
  }
}
row('fallback')
for (const base of ['Jan 5 2020', '2020-01-05']) {
  for (const time of ['10:','10::05','10: 30','10:30:','10:30: 25','10:30:25:','10:30:25:1','10:30:25:012','10:30:25:999',
                      '10:30.01','10:30:25.1','10:30:25.0001','10:30:25::1','10:30:25:1234','24:00:00:1','00:04 PM']) {
    for (const zone of ['','Z',' PM GMT','+0230',' PDT']) {
      check(base + ' ' + time + zone)
      check(time + zone + ' ' + base)
    }
  }
}
row('clock')
for (let i = 0; i < 256; i++) {
  const c = String.fromCharCode(i)
  check(c + 'Jan 5 2020 GMT')
  check('Date' + c + ' Mon, 06 Jan 2020 10:00:00 GMT')
  check('Jan 5 ' + c + '20 GMT')
  check('2020-01-05' + c + '10:20Z')
  check('2020-01-05 10:20' + c + 'GMT')
}
for (const c of ['\u2003','\u2028','\ufeff','年','−','𝄞']) {
  check(c + ' Jan 5 2020')
  check('10:00' + c + 'GMT Jan 5 2020')
  check('2020-01-05 (' + c.repeat(10000) + ') GMT')
}
row('separators')
// Change each column of a UTC string. A damaged field must go through
// the same checks as the corresponding legacy input.
const header = 'Sun, 05 Jan 2020 10:20:30 GMT'
for (let i = 0; i < header.length; i++) {
  for (const c of ['0','3','9','X',' ','-',':','.',')','年']) check(header.slice(0,i) + c + header.slice(i+1))
}
row('UTC text')
