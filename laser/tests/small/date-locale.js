// Local and UTC are the two choices this runtime provides. Exercise all
// three methods, including temporary objects and errors during ToString.
for (const name of ['toLocaleDateString', 'toLocaleTimeString', 'toLocaleString']) {
  const d = new Date(0), log = []
  function run(opts) {
    try { console.log(name, d[name]('en-US', opts)) }
    catch (e) { console.log(name, e.name || e) }
  }
  run(null)
  run(undefined)
  run(3)
  run(Object.create({timeZone: 'uTc'}))
  for (const zone of ['UTC', 'utc', 'UtC', 'Unknown/Zone', 'UTC ', '', null, 5, Symbol(), undefined]) run({timeZone: zone})
  run({get timeZone() {
    log.push('get')
    d.setTime(86400000)
    return {[Symbol.toPrimitive](hint) {
      log.push(hint)
      const a = []
      for (let i = 0; i < 50; i++) a.push({k:i})
      return a[49].k === 49 ? 'UtC' : 'unknown'
    }}
  }})
  run({timeZone: {toString() {throw 'zone conversion'}}})
  run({get timeZone() {throw 'zone lookup'}})
  console.log(log.join(','))
  d.setTime(NaN)
  run(null)
  run({get timeZone() {throw 'unreachable'}})
}
