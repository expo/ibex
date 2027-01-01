// Web legacy aliases and the 1900 adjustment, including recovery from NaN.
console.log(Date.prototype.toGMTString === Date.prototype.toUTCString, Date.prototype.setYear.length)
for (const year of [0, 1, -0.1, 10, 99.9, 100, -401, 2000, 2100, NaN, Infinity]) {
  for (const t of [NaN, 0, 951825600000]) {
    const d = new Date(t)
    console.log(d.setYear(year), d.getYear(), d.getFullYear(), d.toGMTString())
  }
}
for (const s of ['1 Jan 2001 01:02:03 UT', '2001-01-01 01:02:03.125PST', '2001-01-01-',
                 '2001-01-01 01:02:03,', 'Jan 1 2001 11:22:33.','2001-01-01 12:30(UTC)']) {
  console.log(s, Date.parse(s))
}
