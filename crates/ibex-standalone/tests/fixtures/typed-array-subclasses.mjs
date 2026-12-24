// @ref LLP 0007.021#23-op_put_by_val-overflow-fix-mapset-subclass-synthetic-pics--4k-by_val_get-dispatch_objincc-dispatch_abih-dispatchc-objectrs-pic_cachers-abirs-vmrs —
// a cached property of a typed array subclass must agree with an uncached read.
import assert from 'node:assert/strict';

class A extends Uint8Array { who() { return 'A'; } }
class B extends Uint8Array { who() { return 'B'; } at() { return 'B.at'; } }
class C extends A {}
const cached = x => [x.who, x.at, x.byteLength, x.byteOffset, x.buffer, x.missing];
const plain = x => ['who', 'at', 'byteLength', 'byteOffset', 'buffer', 'missing'].map(k => Reflect.get(x, k));
function check(...views) {
  for (let i = 0; i < 4; i++)
    for (const view of views) cached(view).forEach((v, k) => assert(Object.is(v, plain(view)[k]), `${i} ${k}`));
}
const a = new A(4), b = new B(new ArrayBuffer(16), 8, 4), c = new C(2), u = new Uint8Array(3);
check(a, b, c, u);
A.prototype.missing = 'added';
check(a, b, c, u);
C.prototype.who = () => 'C';
check(a, c);
delete C.prototype.who;
check(c);
Object.defineProperty(B.prototype, 'byteLength', { get() { return -1; }, configurable: true });
check(a, b, c);
Object.setPrototypeOf(a, B.prototype);
check(a, b, c);
Object.setPrototypeOf(a, A.prototype);
a.who = 1;
check(a, new A(1));
Object.setPrototypeOf(C.prototype, B.prototype);
check(c);
const moved = new A(6);
check(moved);
structuredClone(moved.buffer, { transfer: [moved.buffer] });
check(moved, new A(1));
const growing = new ArrayBuffer(4, { maxByteLength: 8 }), tracking = new A(growing);
check(tracking);
growing.resize(8);
check(tracking);
Object.setPrototypeOf(u, null);
check(u);

// A collected prototype's address can be reused by the next class.
const tag = x => x.tag();
for (let i = 0; i < 4000; i++) {
  class T extends Uint8Array {}
  T.prototype.tag = () => i;
  const t = new T(1);
  assert(tag(t) === i && tag(t) === i && tag(t) === i);
  if (i % 7 === 0) new Array(200).fill(i);
}
console.log('ok');
