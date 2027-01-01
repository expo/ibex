// Map iterator prototype gets return during a for-of
const P = Object.getPrototypeOf(new Map().entries()); let log = [];
for (const x of new Map([[1, 2], [3, 4]])) { P.return = function () { log.push("return"); return {}; }; break; }
console.log(log.join()); console.log("end");
