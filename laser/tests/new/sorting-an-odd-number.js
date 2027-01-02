// The comparison changes the list that is being sorted, and what was sorted is put back: 33 objects or numbers, which compiled code keeps in 4 bytes each. What is made after that has to lie straight again.
// Each sort stands for itself, as compiled code only keeps them like that where it knows what is in the list.
const l = []; for (let i = 0; i < 33; i++) l.push({ i: (i * 7) % 33 });
let first = true; l.sort((x, y) => { if (first) { first = false; l.length = 0; for (let i = 0; i < 50; i++) l.push("extra" + i); l.tag = 3; } return x.i - y.i; });
console.log(l.length, l.tag, JSON.stringify(l.slice(0, 35)));
const k = []; for (let i = 0; i < 35; i++) k.push((i * 7) % 35);
let again = true; k.sort((x, y) => { if (again) { again = false; k.push("more"); } return x - y; });
console.log(k.length, k.join(" "));
const all = [], m = new Map(); for (let i = 0; i < 300; i++) { const o = { i, t: "t" + i, l: [i, i + 1] }; all.push(o); m.set(o, i); }
let s = 0; for (const o of all) s += o.i + o.t.length + o.l[1] + m.get(o); console.log(s);
