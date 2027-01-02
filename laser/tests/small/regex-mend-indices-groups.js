// The places of a group with a name are the same array in `indices` and in `indices.groups`.
const m = /(?<a>a)|(?<b>b)/d.exec("xb");
console.log(m.indices.groups.b === m.indices[2], m.indices.groups.a === undefined, m.groups.b === m[2]);
