// A copy of what only the interpreter knows, with long names and many of them.
const from = JSON.parse('{"onStartShouldSetResponderCaptureAndSomethingElseThatIsLong":1,"data":[1,2,3],"b":"x"}');
function make(o, k) { const { b, ...rest } = o; const p = { ...rest, a: k, c: () => k }; return p; }
let t = 0;
for (let k = 0; k < 3000; k++) {
  const p = make(from, k);
  t += p.data.length + p.onStartShouldSetResponderCaptureAndSomethingElseThatIsLong + p.a + p.c();
  if (k % 1000 === 0) console.log(Object.keys(p).join(), JSON.stringify(p));
}
const many = {}; for (let i = 0; i < 200; i++) many["k" + i] = i;
for (let k = 0; k < 300; k++) { const p = make(many, k); t += p.k7 + p.k150 + Object.keys(p).length; }
console.log(t);
