exports.make = (T, ...a) => a.length === 0 ? new T() : a.length === 1 ? new T(a[0]) : a.length === 2 ? new T(a[0], a[1]) : new T(...a);
exports.sub = (T, i) => { class S extends T { y = 2; constructor(v) { super(v); } } return new S(i); };

exports.Guarded = class Guarded {
  #v = 0;
  get v() { return this.#v; }
  set v(value) {
    if (value < 0) throw new RangeError('negative');
    if (value > 100) this.v = value - 100;
    else this.#v = value;
    return 'ignored';
  }
};
