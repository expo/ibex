// The options go through ToObject, and a time zone has to be one.
const f = g => { try { return g() } catch (e) { return e.name } }, d = new Date(0)
console.log(f(() => d.toLocaleString('en-US', null)), f(() => d.toLocaleString('en-US', { timeZone: 'Nowhere/There' })), f(() => d.toLocaleString('en-US', { timeZone: 'utc' })))
