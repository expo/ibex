const P = Object.getPrototypeOf([].values()); let log = [];
const [a = (P.return = function () { log.push("return"); return {}; }, 5)] = [undefined, 2];
console.log(a, log.join()); console.log("end");
