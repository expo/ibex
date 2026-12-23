exports.make = (T, ...a) => a.length === 0 ? new T() : a.length === 1 ? new T(a[0]) : a.length === 2 ? new T(a[0], a[1]) : new T(...a);
exports.sub = (T, i) => { class S extends T { y = 2; constructor(v) { super(v); } } return new S(i); };
