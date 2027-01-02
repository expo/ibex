// The methods of what `Iterator.from` gives name themselves when they are called on something else.
const w = Object.getPrototypeOf(Iterator.from({ next() { return { done: true }; } }));
for (const name of ["next", "return"]) for (const self of [undefined, 1, "a", {}, [], w, [].values()]) { try { w[name].call(self); console.log("no error"); } catch (e) { console.log(name, e.message); } }
