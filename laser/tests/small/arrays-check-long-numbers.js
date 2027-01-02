// Numbers that take 25 characters, sorted as texts
"use strict";
const a = [-0.0000012345678901234567, -0.0000012345678901234565, 1.2345678901234567e-300, -1.2345678901234567e-300, -123456789012345680000, 10, 9, -0, 1e21];
console.log(a.sort().join(","));
console.log(a.toSorted().join(","));
const many = [];
for (let i = 0; i < 300; i++) many.push(-(1234567890123456 + i * 7) / 1e21);
console.log(many.sort().join(","), many.map(String).every((x, i, l) => i === 0 || l[i - 1] <= x));
