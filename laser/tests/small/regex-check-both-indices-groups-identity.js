// Spec 22.2.7.3 (MakeMatchIndicesIndexPairArray): m.indices.groups[name] must be the exact same Array object as m.indices[k].
const m = /(?<a>x)/d.exec("x");
console.log(m.indices[1] === m.indices.groups.a);
m.indices[1][0] = 99;
console.log(m.indices.groups.a[0]);
