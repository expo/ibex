// Built-in methods without the arguments that they need.
var o = {}; o.length = Symbol(1);
function t(f) { try { f(); console.log("nothing") } catch (e) { console.log(e.name) } }
t(function () { [].find.call(o, function () {}) });
t(function () { Array.from(null) });
t(() => { [0].includes(); console.log([0].includes(), [undefined].includes(), [undefined].indexOf(), [1].fill()[0], String.fromCharCode() === "") });
