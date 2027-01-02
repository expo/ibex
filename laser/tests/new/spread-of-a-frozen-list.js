const a = [{ x: 1 }]; a.push({ x: 2 }); Object.freeze(a); const l = [...a]; l.push(null); console.log(l)
