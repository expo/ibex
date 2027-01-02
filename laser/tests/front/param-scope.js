function f(a = () => x) { var x = 1; return a() }
try { console.log(f()) } catch (e) { console.log(e.name) }
