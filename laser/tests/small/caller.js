// The property `caller` of functions.
const f = () => {}; console.log(f.hasOwnProperty("caller"));
const t = (g) => { try { g(); console.log("no") } catch (e) { console.log(e.name) } };
t(() => f.caller); t(() => { f.caller = {} });
