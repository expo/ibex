// Properties that are deleted while a loop goes over them.
const o = Object.create(null); o.aa = 1; o.ba = 2; o.ca = 3; let t = "";
function del(h, c) { for (const k in h) if (k.indexOf(c) === 0) delete h[k] }
for (const k in o) { del(o, "b"); t += k + o[k] } console.log(t);
