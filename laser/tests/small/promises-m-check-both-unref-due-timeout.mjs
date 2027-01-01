// An unreffed setTimeout that is already due when the script ends should not run when nothing keeps the event loop alive.
const t = setTimeout(() => console.log("unreffed timeout ran"), 1);
t.unref();
const end = Date.now() + 10;
while (Date.now() < end) {}
console.log("end");
