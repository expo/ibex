// Objects whose fields all begin with one value, changed by a function that nothing is known about: the place that writes
// them sees the first as it was made, then as a dictionary, and then the next one as it was made.
const work = {
  runs(d, start, end) { d.previousStart = d.start; d.previousEnd = d.end; d.start = start; d.end = end; return Math.min(start + 256, end); },
  swap(d, a, b) { d.end = d.start; d.previousEnd = a; d.start = b; return d.end; },
};
const names = JSON.parse('["runs","swap"]');
function trim(text) {
  const d = { start: -1, end: -1, previousStart: -1, previousEnd: -1 }; const l = [];
  for (let i = 0; i < text.length; i += 2) { l.push(work[names[i % 4 >> 1]](d, i, i + 1)); }
  return JSON.stringify(d) + ' ' + l.join();
}
for (const t of ['5.1.0', '3.0.0', '1', '', '10.20.30-rc.1', '3.4']) console.log(trim(t));
// Properties and elements of something that is never an object.
function add(d) { d.counter += 1; return d.counter; }
function at(d, k) { d[k] = 1; return d[k]; }
for (const f of [() => add(true), () => at(true, 'x'), () => at(5, 0), () => add('text'), () => at(false, 1)]) { try { console.log(String(f())); } catch (e) { console.log(e instanceof TypeError); } }
console.log(add({ counter: 1 }), at([], 0));
