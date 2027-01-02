try { Object.fromEntries(function* () { throw 1 }()) } catch (e) { console.log(e) }
