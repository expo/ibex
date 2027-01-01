const P = Object.getPrototypeOf([].values()); let log = [];
for (const x of [1, 2, 3]) { P.return = function () { log.push("return"); return {}; }; break; }
console.log(log.join()); console.log("end");
