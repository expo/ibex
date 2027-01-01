const a = Int8Array.of(1, 2); const t = f => { try { return String(f()) } catch (e) { return e.name + ': ' + e.message } };
console.log(t(() => a.toString())); console.log(t(() => String(a))); console.log(t(() => a.join())); console.log(t(() => '' + a)); console.log(t(() => new Uint8Array(3).toString())); console.log(t(() => Int8Array.prototype.toString === Array.prototype.toString));
function f(x) { return x.toString() } console.log(t(() => f(a))); console.log(t(() => f([1, 2]))); console.log(t(() => f(new Float64Array(2)))); console.log(t(() => a['toString']()));
