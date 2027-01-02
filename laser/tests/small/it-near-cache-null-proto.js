// y: near (y/s/iter.lsr:308) uses prop_get with a shared Place cache (W.it_near[0..2]).
// Reading an own property on a F_REALM native constructor writes (proto: 0, epoch: now, val)
// into W.it_near[place], which prop_get then returns for any G_OBJ with null prototype.
const log = [];
const re = /a/;
re.x = 1;
const Ctor = globalThis["Eval" + "Error"];
const empty = Object.create(null);
Ctor.next = function () {
  return { value: "HIJACKED", done: false };
};
try {
  Iterator.from(Ctor);
  const r = Iterator.from(empty).next();
  log.push("NO-THROW:" + JSON.stringify(r));
} catch (e) {
  log.push("threw:" + e.name);
} finally {
  delete Ctor.next;
}
console.log(log.join(","));
console.log("done");
