class NumFields {
  constructor(v) {
    this.b = v;
    this["2"] = v + 1;
    this.a = v + 2;
    this["0"] = v + 3;
  }
}
const o = new NumFields(1);
console.log(JSON.stringify(Object.keys(o)));
console.log(JSON.stringify(Object.values(o)));
console.log(JSON.stringify(Object.entries(o)));
