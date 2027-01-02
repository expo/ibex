// x (& was): s_q_step, next_val_slow, step_itrec, it_next_ accept mismatched Array/String
// iterator `next` methods on any G_AIT without checking `(what & 15) == 3`.
const arrItProto = Object.getPrototypeOf([][Symbol.iterator]());
const strItProto = Object.getPrototypeOf(""[Symbol.iterator]());
const origArrNext = arrItProto.next;
const origStrNext = strItProto.next;
const log = [];
try {
  arrItProto.next = origStrNext;
  try {
    for (const x of [1, 2]) log.push("arr:" + x);
    log.push("arr-no-throw");
  } catch (e) {
    log.push("arr:" + e.name);
  }
  try {
    log.push("arr-ta:" + JSON.stringify([1, 2].values().toArray()));
  } catch (e) {
    log.push("arr-ta:" + e.name);
  }
} finally {
  arrItProto.next = origArrNext;
}
try {
  strItProto.next = origArrNext;
  try {
    for (const x of "ab") log.push("str:" + x);
    log.push("str-no-throw");
  } catch (e) {
    log.push("str:" + e.name);
  }
  try {
    log.push("str-ta:" + JSON.stringify("ab"[Symbol.iterator]().toArray()));
  } catch (e) {
    log.push("str-ta:" + e.name);
  }
} finally {
  strItProto.next = origStrNext;
}
console.log(log.join(","));
console.log("done");
